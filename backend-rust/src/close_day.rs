use chrono::{
    DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveTime, Timelike, Utc, Weekday,
};
use sqlx::{PgPool, Row};
use std::collections::HashSet;

/// Batas mundur maksimum saat mengejar tanggal yang terlewat.
pub const CATCH_UP_MAX_DAYS: i64 = 7;

/// Job close-day baru boleh menyentuh hari ini setelah pukul 16:05 WIB.
pub const CLOSE_DAY_CUTOFF_HOUR: u32 = 16;
pub const CLOSE_DAY_CUTOFF_MINUTE: u32 = 5;

fn wib_offset() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).unwrap()
}

/// Waktu "sekarang" dalam zona WIB.
pub fn wib_now() -> DateTime<FixedOffset> {
    Utc::now().with_timezone(&wib_offset())
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CloseDaySummary {
    pub business_date: String,
    pub expired_count: u64,
    pub linked_voucher_count: u64,
    pub settlement_count: usize,
    pub total_voucher_count: i64,
    pub total_amount: i64,
    pub details: Vec<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CloseDayFailure {
    pub business_date: String,
    pub error: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CloseDayBatchSummary {
    pub closed: Vec<CloseDaySummary>,
    pub skipped_dates: Vec<String>,
    pub failures: Vec<CloseDayFailure>,
}

impl CloseDayBatchSummary {
    pub fn has_failures(&self) -> bool {
        !self.failures.is_empty()
    }
}

/// Menjalankan penutupan harian dengan jam sistem WIB (`demo_mode = false`).
///
/// - `target_date = Some(...)`: tutup satu tanggal eksplisit (menolak masa depan dan hari ini sebelum 16:05 WIB).
/// - `target_date = None`: kejar semua tanggal kerja yang belum tertutup dalam
///   jendela 7 hari terakhir, dan sertakan hari ini hanya jika sudah >= 16:05 WIB.
pub async fn run_close_day(
    pool: &PgPool,
    target_date: Option<NaiveDate>,
) -> Result<CloseDayBatchSummary, String> {
    run_close_day_with_mode(pool, target_date, false).await
}

/// Menjalankan penutupan harian dengan mempertimbangkan `DEMO_MODE`.
/// Saat `demo_mode = true`, tanggal hari ini tidak boleh ditutup (baik lewat `--date` maupun otomatis)
/// karena voucher demo berlaku `00:00–23:59:59 WIB`; tanggal lampau tetap bisa ditutup.
pub async fn run_close_day_with_mode(
    pool: &PgPool,
    target_date: Option<NaiveDate>,
    demo_mode: bool,
) -> Result<CloseDayBatchSummary, String> {
    run_close_day_at_with_mode(pool, target_date, wib_now(), demo_mode).await
}

/// Varian yang menerima waktu "sekarang" secara eksplisit agar mudah diuji (`demo_mode = false`).
pub async fn run_close_day_at(
    pool: &PgPool,
    target_date: Option<NaiveDate>,
    now: DateTime<FixedOffset>,
) -> Result<CloseDayBatchSummary, String> {
    run_close_day_at_with_mode(pool, target_date, now, false).await
}

/// Varian yang menerima waktu "sekarang" dan flag `demo_mode` secara eksplisit.
pub async fn run_close_day_at_with_mode(
    pool: &PgPool,
    target_date: Option<NaiveDate>,
    now: DateTime<FixedOffset>,
    demo_mode: bool,
) -> Result<CloseDayBatchSummary, String> {
    let today = now.date_naive();
    let cutoff =
        NaiveTime::from_hms_opt(CLOSE_DAY_CUTOFF_HOUR, CLOSE_DAY_CUTOFF_MINUTE, 0).unwrap();

    if let Some(business_date) = target_date {
        if business_date > today {
            return Err(format!(
                "Penutupan harian ditolak: tanggal {} berada di masa depan (hari ini {} WIB).",
                business_date, today
            ));
        }
        if demo_mode && business_date == today {
            return Err(format!(
                "Penutupan harian ditolak: saat DEMO_MODE aktif, tanggal hari ini ({}) tidak boleh ditutup karena voucher berlaku 00:00–23:59:59 WIB.",
                business_date
            ));
        }
        if business_date == today && now.time() < cutoff {
            return Err(format!(
                "Penutupan harian ditolak: tanggal hari ini ({}) baru dapat ditutup mulai pukul {:02}:{:02} WIB (sekarang {:02}:{:02} WIB).",
                business_date,
                CLOSE_DAY_CUTOFF_HOUR,
                CLOSE_DAY_CUTOFF_MINUTE,
                now.hour(),
                now.minute()
            ));
        }
        let summary = close_day_for_date(pool, business_date).await?;
        return Ok(CloseDayBatchSummary {
            closed: vec![summary],
            skipped_dates: Vec::new(),
            failures: Vec::new(),
        });
    }

    let today_is_due = !demo_mode && now.time() >= cutoff;
    let earliest = today - Duration::days(CATCH_UP_MAX_DAYS);
    let end = if today_is_due {
        today
    } else {
        today - Duration::days(1)
    };

    let (last_closed, closed_dates) = load_closed_dates(pool, today).await?;
    let start = first_pending_business_date(pool, earliest, last_closed, &closed_dates).await?;

    let mut result = CloseDayBatchSummary {
        closed: Vec::new(),
        skipped_dates: Vec::new(),
        failures: Vec::new(),
    };

    let mut business_date = start;
    while business_date <= end {
        match is_business_day(pool, business_date).await {
            Ok(false) => {
                result
                    .skipped_dates
                    .push(format!("{} (akhir pekan/hari libur)", business_date));
            }
            Err(err) => {
                result.failures.push(CloseDayFailure {
                    business_date: business_date.to_string(),
                    error: err,
                });
            }
            Ok(true) => {
                if closed_dates.contains(&business_date) {
                    result
                        .skipped_dates
                        .push(format!("{} (sudah tertutup)", business_date));
                } else {
                    match close_day_for_date(pool, business_date).await {
                        Ok(summary) => result.closed.push(summary),
                        Err(err) => result.failures.push(CloseDayFailure {
                            business_date: business_date.to_string(),
                            error: err,
                        }),
                    }
                }
            }
        }
        business_date += Duration::days(1);
    }

    if demo_mode && now.time() >= cutoff {
        result.skipped_dates.push(format!(
            "{} (DEMO_MODE aktif: hari ini tidak ditutup)",
            today
        ));
    }

    Ok(result)
}

/// Tanggal dianggap sudah tertutup jika audit_log memiliki aksi `CLOSE_DAY`
/// dengan `detail.business_date` yang sama. Audit log dipilih karena selalu
/// ditulis job ini (termasuk saat tidak ada voucher), sedangkan settlement bisa
/// tidak ada bila tidak ada voucher `used`.
async fn load_closed_dates(
    pool: &PgPool,
    today: NaiveDate,
) -> Result<(Option<NaiveDate>, HashSet<NaiveDate>), String> {
    let rows: Vec<(String,)> = sqlx::query_as(
        r#"
        SELECT DISTINCT detail->>'business_date'
        FROM audit_log
        WHERE action = 'CLOSE_DAY'
          AND detail ? 'business_date'
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Gagal membaca riwayat CLOSE_DAY dari audit_log: {}", e))?;

    let mut closed = HashSet::new();
    let mut last_closed = None;
    for (value,) in rows {
        if let Ok(date) = NaiveDate::parse_from_str(&value, "%Y-%m-%d") {
            closed.insert(date);
            if date <= today && last_closed.map_or(true, |last: NaiveDate| date > last) {
                last_closed = Some(date);
            }
        }
    }
    Ok((last_closed, closed))
}

/// Cari hari kerja pertama yang belum tertutup. Biasanya mulai dari tanggal
/// setelah CLOSE_DAY terakhir, tetapi bila ada lubang (mis. kegagalan tanggal
/// sebelumnya) pencarian mundur sampai batas `earliest` agar tanggal itu ikut
/// dikejar pada eksekusi berikutnya.
async fn first_pending_business_date(
    pool: &PgPool,
    earliest: NaiveDate,
    last_closed: Option<NaiveDate>,
    closed: &HashSet<NaiveDate>,
) -> Result<NaiveDate, String> {
    if let Some(last) = last_closed {
        if last >= earliest {
            let mut date = earliest;
            while date <= last {
                if is_business_day(pool, date).await? && !closed.contains(&date) {
                    return Ok(date);
                }
                date += Duration::days(1);
            }
            return Ok(last + Duration::days(1));
        }
    }
    Ok(earliest)
}

async fn is_business_day(pool: &PgPool, date: NaiveDate) -> Result<bool, String> {
    if matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
        return Ok(false);
    }
    let holiday: Option<String> =
        sqlx::query_scalar("SELECT description FROM holidays WHERE date = $1")
            .bind(date)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Gagal memeriksa tabel holidays: {}", e))?;
    Ok(holiday.is_none())
}

/// Satu transaksi atomik:
/// 1. semua voucher `issued` pada tanggal tersebut -> `expired`;
/// 2. upsert satu settlement `ready` per tenant yang punya voucher `used`;
/// 3. hubungkan voucher `used` ke settlement yang masih `ready` tanpa payout;
/// 4. tulis audit_log sebagai langkah terakhir sebelum commit.
///
/// Idempotent: ON CONFLICT (tenant_id, business_date) hanya meng-update baris
/// yang masih `ready` dan `payout_id IS NULL`.
pub async fn close_day_for_date(
    pool: &PgPool,
    business_date: NaiveDate,
) -> Result<CloseDaySummary, String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("Gagal memulai transaksi close-day: {}", e))?;

    let expired_count = crate::db::auto_expire_vouchers_for_date_tx(&mut tx, business_date)
        .await
        .map_err(|e| format!("Gagal mengubah voucher issued menjadi expired: {}", e))?;

    let rows = sqlx::query(
        r#"
        WITH used AS (
            SELECT used_by_tenant_id AS tenant_id,
                   count(*)::int AS voucher_count,
                   COALESCE(sum(amount), 0)::int AS total_amount
            FROM vouchers
            WHERE voucher_date = $1
              AND status = 'used'
              AND used_by_tenant_id IS NOT NULL
            GROUP BY used_by_tenant_id
        )
        INSERT INTO settlements (
            tenant_id, business_date, voucher_count, total_amount, status, payout_id, closed_at
        )
        SELECT tenant_id, $1, voucher_count, total_amount,
               'ready'::settlement_status, NULL, now()
        FROM used
        ON CONFLICT (tenant_id, business_date)
        DO UPDATE SET voucher_count = EXCLUDED.voucher_count,
                      total_amount = EXCLUDED.total_amount,
                      status = 'ready'::settlement_status
        WHERE settlements.status = 'ready'
          AND settlements.payout_id IS NULL
        RETURNING id, tenant_id, voucher_count, total_amount
        "#,
    )
    .bind(business_date)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| format!("Gagal membuat/memperbarui settlement: {}", e))?;

    // Hanya voucher yang terhubung ke settlement `ready` tanpa payout yang di-link.
    // Settlement `paid` atau yang sudah punya payout tidak disentuh sama sekali.
    let linked_voucher_count = sqlx::query(
        r#"
        UPDATE vouchers v
        SET settlement_id = s.id
        FROM settlements s
        WHERE s.business_date = $1
          AND s.status = 'ready'
          AND s.payout_id IS NULL
          AND v.used_by_tenant_id = s.tenant_id
          AND v.voucher_date = s.business_date
          AND v.status = 'used'
          AND (v.settlement_id IS NULL OR v.settlement_id = s.id)
        "#,
    )
    .bind(business_date)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("Gagal menghubungkan voucher ke settlement: {}", e))?
    .rows_affected();

    let mut total_voucher_count: i64 = 0;
    let mut total_amount: i64 = 0;
    let mut details = Vec::new();
    let mut settlements_json = Vec::new();

    for row in &rows {
        let settlement_id: i64 = row.get("id");
        let tenant_id: i64 = row.get("tenant_id");
        let voucher_count: i32 = row.get("voucher_count");
        let total: i32 = row.get("total_amount");

        total_voucher_count += voucher_count as i64;
        total_amount += total as i64;

        details.push(format!(
            "Settlement #{} tenant #{}: {} voucher, Rp{}",
            settlement_id, tenant_id, voucher_count, total
        ));
        settlements_json.push(serde_json::json!({
            "settlement_id": settlement_id,
            "tenant_id": tenant_id,
            "voucher_count": voucher_count,
            "total_amount": total,
        }));
    }

    crate::db::write_audit_log_tx(
        &mut tx,
        None,
        "CLOSE_DAY",
        None,
        serde_json::json!({
            "business_date": business_date.to_string(),
            "expired_count": expired_count,
            "linked_voucher_count": linked_voucher_count,
            "settlement_count": rows.len(),
            "total_voucher_count": total_voucher_count,
            "total_amount": total_amount,
            "settlements": settlements_json,
        }),
        Some("Penutupan harian otomatis: voucher issued menjadi expired dan settlement tenant dibuat"),
        None,
    )
    .await
    .map_err(|e| format!("Gagal mencatat audit_log close-day: {}", e))?;

    tx.commit()
        .await
        .map_err(|e| format!("Gagal commit transaksi close-day: {}", e))?;

    Ok(CloseDaySummary {
        business_date: business_date.to_string(),
        expired_count,
        linked_voucher_count,
        settlement_count: rows.len(),
        total_voucher_count,
        total_amount,
        details,
    })
}
