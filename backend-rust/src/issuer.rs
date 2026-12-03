use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Timelike, Utc};
use sqlx::{PgPool, Row};

use crate::config::Config;
use crate::crypto;
use crate::db::{self, EnqueueOutboxInput};
use crate::employee_normalization::is_valid_email;
use crate::mail::template::{
    build_voucher_email_html, build_voucher_email_text, generate_qr_png_base64, VoucherEmailData,
};

#[derive(Clone, Debug, serde::Serialize)]
pub struct IssueSummary {
    pub date: String,
    pub total_staff: usize,
    pub issued_count: usize,
    pub skipped_count: usize,
    pub failed_count: usize,
    pub skipped_holiday_or_weekend: bool,
    pub message: String,
    pub details: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueScope {
    /// Hanya staf yang secara eksplisit diaktifkan `auto_issue = true` (dipakai scheduler latar belakang).
    AutoSchedulerOnly,
    /// Semua staf aktif (`is_active = true`) (dipakai tombol terbitkan manual & CLI).
    ManualAllActive,
}

/// Menentukan apakah waktu WIB berada dalam jendela auto-scheduler hari kerja:
/// Senin-Jumat, mulai pukul 09:55 WIB sampai sebelum 16:00 WIB (menit >= 9*60+55 dan < 16*60).
pub fn is_auto_issue_window_wib(now_wib: DateTime<FixedOffset>) -> bool {
    let is_weekday =
        now_wib.weekday() != chrono::Weekday::Sat && now_wib.weekday() != chrono::Weekday::Sun;
    let minute_of_day = now_wib.hour() * 60 + now_wib.minute();
    is_weekday && ((9 * 60 + 55)..(16 * 60)).contains(&minute_of_day)
}

/// Menghitung jam berlaku voucher (10:00 s.d 16:00 WIB dikonversi ke UTC)
pub fn calculate_voucher_validity(date: NaiveDate) -> (DateTime<Utc>, DateTime<Utc>) {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let valid_from = date
        .and_hms_opt(10, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    let valid_until = date
        .and_hms_opt(16, 0, 0)
        .unwrap()
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&Utc);
    (valid_from, valid_until)
}

struct GeneratedVoucher {
    token_hash: Vec<u8>,
    qr_payload: String,
    short_code: String,
    short_code_hash: Vec<u8>,
}

fn generate_voucher_crypto(cfg: &Config, date_str: &str) -> GeneratedVoucher {
    let token = crypto::generate_token();
    let token_hash = crypto::hash_token(&token);
    let qr_payload = crypto::create_qr_payload(&cfg.qr_key, &token);

    let short_code = crypto::generate_short_code();
    let raw_code = short_code.replace(['-', ' '], "");
    let short_code_hash = crypto::short_code_hash(&cfg.short_key, date_str, &raw_code);

    GeneratedVoucher {
        token_hash,
        qr_payload,
        short_code,
        short_code_hash,
    }
}

/// Helper privat terpusat: membuat/memutar token voucher di DB dan memasukkan tugas pengiriman ke `email_outbox`
/// dalam satu transaksi database (cepat, tidak memanggil Graph API di dalam transaksi).
async fn issue_or_regenerate_voucher_to_outbox(
    pool: &PgPool,
    cfg: &Config,
    existing_voucher_id: Option<i64>,
    explicit_resend: bool,
    employee_id: Option<i64>,
    staff_id: i64,
    staff_name: &str,
    staff_email: &str,
    date: NaiveDate,
) -> Result<(i64, bool, bool), String> {
    let date_str = date.format("%Y-%m-%d").to_string();
    let (valid_from, valid_until) = calculate_voucher_validity(date);
    let g = generate_voucher_crypto(cfg, &date_str);

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("Gagal memulai transaksi penerbitan voucher: {}", e))?;

    let voucher_id = if let Some(target_id) = existing_voucher_id {
        let upd_sql = r#"
            UPDATE vouchers
            SET token_hash = $1, short_code_hash = $2, short_code = $3, qr_payload = $4,
                valid_from = $5, valid_until = $6, email_sent_at = NULL
            WHERE id = $7 AND status = 'issued'
        "#;
        let res = sqlx::query(upd_sql)
            .bind(&g.token_hash)
            .bind(&g.short_code_hash)
            .bind(&g.short_code)
            .bind(&g.qr_payload)
            .bind(valid_from)
            .bind(valid_until)
            .bind(target_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Gagal update voucher retry #{}: {}", target_id, e))?;

        if res.rows_affected() == 0 {
            return Err("Voucher tidak ditemukan atau tidak berstatus 'issued'".to_string());
        }
        target_id
    } else {
        let ins_sql = r#"
            INSERT INTO vouchers (
                staff_id, employee_id, voucher_date, amount, token_hash, short_code_hash,
                short_code, qr_payload, valid_from, valid_until, status, email_sent_at
            )
            VALUES ($1, $2, $3, 5000, $4, $5, $6, $7, $8, $9, 'issued', NULL)
            RETURNING id
        "#;
        sqlx::query_scalar(ins_sql)
            .bind(staff_id)
            .bind(employee_id)
            .bind(date)
            .bind(&g.token_hash)
            .bind(&g.short_code_hash)
            .bind(&g.short_code)
            .bind(&g.qr_payload)
            .bind(valid_from)
            .bind(valid_until)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| format!("Gagal insert voucher: {}", e))?
    };

    // Jika ini pengiriman ulang / retry token baru, batalkan antrean lama yang belum sent
    // agar tidak mengirim token lama yang sudah tidak valid.
    if existing_voucher_id.is_some() {
        sqlx::query(
            r#"
            UPDATE email_outbox
            SET status = 'skipped',
                sending_started_at = NULL,
                last_error = 'Digantikan oleh permintaan penerbitan/kirim ulang token baru'
            WHERE voucher_id = $1
              AND status IN ('pending', 'failed')
            "#,
        )
        .bind(voucher_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Gagal menandai outbox lama: {}", e))?;
    }

    let trimmed_email = staff_email.trim().to_lowercase();
    let email_valid = is_valid_email(&trimmed_email);

    let (
        status,
        to_email,
        subject,
        html_body,
        text_body,
        inline_b64,
        inline_cid,
        err_note,
        queued_ok,
    ) = if email_valid {
        let qr_b64 = generate_qr_png_base64(&g.qr_payload)?;
        let data = VoucherEmailData {
            staff_name,
            staff_email: &trimmed_email,
            date_str: &date_str,
            qr_payload: &g.qr_payload,
            short_code: &g.short_code,
        };
        let helpdesk = cfg.mail_helpdesk_contact.as_deref();
        let html = build_voucher_email_html(&data, helpdesk);
        let txt = build_voucher_email_text(&data, helpdesk);
        let subj = format!("Voucher Makan Kantin UPITRA - {}", date_str);
        (
            "pending",
            trimmed_email.clone(),
            subj,
            html,
            txt,
            Some(qr_b64),
            Some("voucher-qr".to_string()),
            String::new(),
            true,
        )
    } else {
        (
            "skipped",
            trimmed_email.clone(),
            format!(
                "Voucher Makan Kantin UPITRA - {} (Email Tidak Tersedia)",
                date_str
            ),
            String::new(),
            String::new(),
            None,
            None,
            "Pegawai belum memiliki alamat email yang valid di sistem".to_string(),
            false,
        )
    };

    let idempotency_key = if existing_voucher_id.is_none() {
        format!("voucher:{}:init", voucher_id)
    } else if explicit_resend {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        format!("voucher:{}:resend:{}", voucher_id, nanos)
    } else {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        format!("voucher:{}:retry:{}", voucher_id, nanos)
    };

    let outbox_in = EnqueueOutboxInput {
        employee_id,
        staff_id: Some(staff_id),
        voucher_id: Some(voucher_id),
        to_email,
        subject,
        body: html_body,
        body_text: text_body,
        inline_png_b64: inline_b64,
        inline_cid,
        status: status.to_string(),
        last_error: err_note,
        provider: cfg.mail_provider.clone(),
        idempotency_key,
    };

    let inserted_id = db::enqueue_email_outbox_tx(&mut tx, &outbox_in)
        .await
        .map_err(|e| format!("Gagal memasukkan email ke antrean outbox: {}", e))?;

    tx.commit()
        .await
        .map_err(|e| format!("Gagal commit transaksi voucher & outbox: {}", e))?;

    Ok((voucher_id, queued_ok, inserted_id.is_some()))
}

pub async fn run_issue_vouchers(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
    force: bool,
    resend: bool,
) -> Result<IssueSummary, String> {
    run_issue_vouchers_with_scope(
        pool,
        cfg,
        target_date,
        force,
        resend,
        IssueScope::ManualAllActive,
    )
    .await
}

/// Jalur khusus penjadwal otomatis: hanya memproses `staff WHERE is_active = true AND auto_issue = true`.
pub async fn run_auto_issue_vouchers(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
) -> Result<IssueSummary, String> {
    run_issue_vouchers_with_scope(
        pool,
        cfg,
        target_date,
        false,
        false,
        IssueScope::AutoSchedulerOnly,
    )
    .await
}

pub async fn run_issue_vouchers_with_scope(
    pool: &PgPool,
    cfg: &Config,
    target_date: Option<NaiveDate>,
    force: bool,
    resend: bool,
    scope: IssueScope,
) -> Result<IssueSummary, String> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let date = target_date.unwrap_or_else(|| Utc::now().with_timezone(&wib).date_naive());
    let date_str = date.format("%Y-%m-%d").to_string();

    // 1. Cek apakah akhir pekan (Sabtu / Minggu)
    let is_weekend =
        date.weekday() == chrono::Weekday::Sat || date.weekday() == chrono::Weekday::Sun;

    // 2. Cek apakah terdaftar di tabel hari libur (holidays)
    let holiday_check: Option<String> =
        sqlx::query_scalar("SELECT description FROM holidays WHERE date = $1")
            .bind(date)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Gagal memeriksa tabel holidays: {}", e))?;

    if (is_weekend || holiday_check.is_some()) && !force {
        let reason = if is_weekend {
            "Akhir Pekan (Sabtu/Minggu)"
        } else {
            holiday_check.as_deref().unwrap_or("Hari Libur Nasional")
        };
        return Ok(IssueSummary {
            date: date_str.clone(),
            total_staff: 0,
            issued_count: 0,
            skipped_count: 0,
            failed_count: 0,
            skipped_holiday_or_weekend: true,
            message: format!(
                "Penerbitan voucher dilewati: tanggal {} adalah {}",
                date_str, reason
            ),
            details: vec![format!("Tanggal {} adalah {}", date_str, reason)],
        });
    }

    // 3. Ambil penerima sesuai scope (AutoSchedulerOnly memfilter auto_issue = true)
    let staff_sql = match scope {
        IssueScope::AutoSchedulerOnly => {
            "SELECT id, employee_id, COALESCE(nip, '') AS nip, name, email, unit FROM staff WHERE is_active = true AND auto_issue = true ORDER BY id"
        }
        IssueScope::ManualAllActive => {
            "SELECT id, employee_id, COALESCE(nip, '') AS nip, name, email, unit FROM staff WHERE is_active = true ORDER BY id"
        }
    };

    let staff_rows = sqlx::query(staff_sql)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("Gagal membaca data staff: {}", e))?;

    let total_staff = staff_rows.len();
    let mut issued_count = 0;
    let mut skipped_count = 0;
    let mut failed_count = 0;
    let mut details = Vec::new();

    for s in &staff_rows {
        let staff_id: i64 = s.get("id");
        let employee_id: Option<i64> = s.get("employee_id");
        let staff_name: String = s.get("name");
        let staff_email: String = s.get("email");

        let existing_res: Result<Option<(i64, Option<DateTime<Utc>>, String)>, _> = sqlx::query_as(
            "SELECT id, email_sent_at, status::text FROM vouchers WHERE staff_id = $1 AND voucher_date = $2",
        )
        .bind(staff_id)
        .bind(date)
        .fetch_optional(pool)
        .await;

        let existing = match existing_res {
            Ok(opt) => opt,
            Err(e) => {
                failed_count += 1;
                details.push(format!("Gagal: {} - Gagal cek voucher: {}", staff_name, e));
                continue;
            }
        };

        let (target_voucher_id, is_retry) = if let Some((vid, email_sent_at, status_str)) = existing
        {
            if status_str != "issued" {
                skipped_count += 1;
                details.push(format!(
                    "Lewati: {} ({}) voucher hari ini berstatus '{}'",
                    staff_name, staff_email, status_str
                ));
                continue;
            }
            if email_sent_at.is_some() {
                if !resend {
                    skipped_count += 1;
                    details.push(format!(
                        "Lewati: {} ({}) sudah menerima voucher aktif hari ini",
                        staff_name, staff_email
                    ));
                    continue;
                }
                (Some(vid), true)
            } else {
                // Jangan menggandakan email jika sudah ada baris outbox 'pending'/'sending'/'sent' untuk voucher ini,
                // kecuali explicit resend=true atau sebelumnya gagal permanen ('failed').
                let active_outbox: Option<String> = sqlx::query_scalar(
                    r#"
                    SELECT status::text
                    FROM email_outbox
                    WHERE voucher_id = $1
                      AND status IN ('pending', 'sending', 'sent')
                    ORDER BY id DESC
                    LIMIT 1
                    "#,
                )
                .bind(vid)
                .fetch_optional(pool)
                .await
                .unwrap_or(None);

                if let Some(st) = active_outbox {
                    if !resend {
                        skipped_count += 1;
                        details.push(format!(
                            "Lewati: {} ({}) email voucher sudah dalam status '{}'",
                            staff_name, staff_email, st
                        ));
                        continue;
                    }
                }
                (Some(vid), true)
            }
        } else {
            (None, false)
        };

        match issue_or_regenerate_voucher_to_outbox(
            pool,
            cfg,
            target_voucher_id,
            resend,
            employee_id,
            staff_id,
            &staff_name,
            &staff_email,
            date,
        )
        .await
        {
            Ok((voucher_id, queued_ok, _)) => {
                issued_count += 1;
                let action_tag = if is_retry { "Kirim Ulang" } else { "Terbit" };
                let mail_note = if queued_ok {
                    "Masuk Antrean Outbox"
                } else {
                    "Email Dilewati (alamat kosong/tidak valid)"
                };
                details.push(format!(
                    "Voucher #{} [Rp5.000] ({}, {}) -> {} ({})",
                    voucher_id, action_tag, mail_note, staff_name, staff_email
                ));
            }
            Err(e) => {
                failed_count += 1;
                details.push(format!("Gagal: {} - {}", staff_name, e));
            }
        }
    }

    let message = format!(
        "Penerbitan voucher selesai untuk tanggal {}: {} diterbitkan, {} dilewati, {} gagal (total {} staf target).",
        date_str, issued_count, skipped_count, failed_count, total_staff
    );

    Ok(IssueSummary {
        date: date_str,
        total_staff,
        issued_count,
        skipped_count,
        failed_count,
        skipped_holiday_or_weekend: false,
        message,
        details,
    })
}

// ── Kirim Ulang / Buat Ulang Voucher Tunggal ────────────────────────────

pub async fn resend_single_voucher(
    pool: &PgPool,
    cfg: &Config,
    staff_id: i64,
) -> Result<String, String> {
    let wib = FixedOffset::east_opt(7 * 3600).unwrap();
    let now_wib = Utc::now().with_timezone(&wib);
    resend_single_voucher_at(pool, cfg, staff_id, now_wib).await
}

pub async fn resend_single_voucher_at(
    pool: &PgPool,
    cfg: &Config,
    staff_id: i64,
    now_wib: DateTime<FixedOffset>,
) -> Result<String, String> {
    let date = now_wib.date_naive();

    let q = r#"
        SELECT s.id AS staff_id, s.employee_id, s.name AS staff_name, s.email AS staff_email, s.is_active,
               v.id AS voucher_id, v.status::text AS voucher_status
        FROM staff s
        LEFT JOIN vouchers v ON v.staff_id = s.id AND v.voucher_date = $2
        WHERE s.id = $1
    "#;

    let row = sqlx::query(q)
        .bind(staff_id)
        .bind(date)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Gagal memeriksa staf & voucher: {}", e))?
        .ok_or_else(|| "Staf tidak ditemukan.".to_string())?;

    let is_active: bool = row.get("is_active");
    let employee_id: Option<i64> = row.get("employee_id");
    let staff_name: String = row.get("staff_name");
    let staff_email: String = row.get("staff_email");

    // Tolak jika staf tidak aktif (diperiksa sebelum kedaluwarsa agar status nonaktif selalu terdeteksi)
    if !is_active {
        return Err(format!(
            "Staf {} berstatus nonaktif, tidak dapat mengirim ulang voucher.",
            staff_name
        ));
    }

    // Tolak jika sekarang sudah melewati valid_until (16:00 WIB)
    let (_, valid_until) = calculate_voucher_validity(date);
    let now_utc = now_wib.with_timezone(&Utc);
    if now_utc >= valid_until {
        return Err(
            "Voucher hari ini sudah kedaluwarsa (melewati batas pukul 16:00 WIB), tidak dapat dikirim ulang."
                .to_string(),
        );
    }

    let voucher_id: Option<i64> = row.get("voucher_id");
    let voucher_id = voucher_id.ok_or_else(|| {
        "Staf ini belum memiliki voucher yang diterbitkan untuk hari ini.".to_string()
    })?;

    let voucher_status: Option<String> = row.get("voucher_status");
    let status = voucher_status.unwrap_or_default();
    if status != "issued" {
        return Err(format!(
            "Voucher staf {} sudah berstatus '{}' (misal sudah digunakan di kantin), tidak dapat dibuat ulang.",
            staff_name, status
        ));
    }

    let (_, queued_ok, _) = issue_or_regenerate_voucher_to_outbox(
        pool,
        cfg,
        Some(voucher_id),
        true,
        employee_id,
        staff_id,
        &staff_name,
        &staff_email,
        date,
    )
    .await?;

    if queued_ok {
        Ok(format!(
            "Voucher baru berhasil dibuat dan dimasukkan ke antrean pengiriman email ke {}",
            staff_email
        ))
    } else {
        Err(format!(
            "Token voucher baru dibuat, namun pengiriman ke '{}' dilewati karena alamat email tidak valid/kosong.",
            staff_email
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_issue_window_wib_boundaries() {
        let wib = FixedOffset::east_opt(7 * 3600).unwrap();
        // 2026-12-03 adalah hari Kamis (weekday)
        let weekday = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let make_wib = |d: NaiveDate, h: u32, m: u32, s: u32| {
            d.and_hms_opt(h, m, s)
                .unwrap()
                .and_local_timezone(wib)
                .unwrap()
        };

        assert!(
            !is_auto_issue_window_wib(make_wib(weekday, 9, 54, 59)),
            "09:54 WIB tidak boleh jalan"
        );
        assert!(
            is_auto_issue_window_wib(make_wib(weekday, 9, 55, 0)),
            "09:55 WIB harus mulai jalan"
        );
        assert!(
            is_auto_issue_window_wib(make_wib(weekday, 15, 59, 59)),
            "15:59 WIB masih harus jalan"
        );
        assert!(
            !is_auto_issue_window_wib(make_wib(weekday, 16, 0, 0)),
            "16:00 WIB harus berhenti"
        );

        // Akhir pekan (Sabtu/Minggu) tetap tidak jalan
        let saturday = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert!(!is_auto_issue_window_wib(make_wib(saturday, 10, 0, 0)));

        // Masa berlaku voucher tetap 10:00 - 16:00 WIB
        let (valid_from, valid_until) = calculate_voucher_validity(weekday);
        assert_eq!(valid_from.with_timezone(&wib).hour(), 10);
        assert_eq!(valid_from.with_timezone(&wib).minute(), 0);
        assert_eq!(valid_until.with_timezone(&wib).hour(), 16);
        assert_eq!(valid_until.with_timezone(&wib).minute(), 0);
    }
}
