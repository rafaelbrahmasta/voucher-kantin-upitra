use chrono::{FixedOffset, NaiveDate, Utc};
use sqlx::{PgPool, Row};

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

/// Menjalankan penutupan harian. Jika `target_date` kosong, dipakai tanggal hari ini WIB.
pub async fn run_close_day(
    pool: &PgPool,
    target_date: Option<NaiveDate>,
) -> Result<CloseDaySummary, String> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let business_date = target_date.unwrap_or_else(|| Utc::now().with_timezone(&wib).date_naive());
    close_day_for_date(pool, business_date).await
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
