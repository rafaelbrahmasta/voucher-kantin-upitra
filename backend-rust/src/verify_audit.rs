use crate::config::Config;
use crate::db::compute_audit_row_hash;
use crate::mail::{build_mail_provider, MailPayload};
use sqlx::{PgPool, Row};

pub const DEFAULT_VERIFY_BATCH_SIZE: i64 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyAuditReport {
    pub checked_rows: i64,
    pub valid: bool,
    pub first_broken_id: Option<i64>,
    pub reason: Option<String>,
}

/// Memverifikasi integritas seluruh rantai hash `audit_log` secara bertahap (batch)
/// agar tidak memuat seluruh tabel ke memori sekaligus.
pub async fn verify_audit_chain_batched(
    pool: &PgPool,
    batch_size: i64,
) -> Result<VerifyAuditReport, String> {
    verify_audit_chain_from_checkpoint(pool, 0, &[0u8; 32], batch_size).await
}

/// Memverifikasi rantai mulai dari checkpoint (id baris terakhir yang sudah
/// dipercaya dan `row_hash`-nya). Dipakai oleh tes untuk memeriksa hanya
/// segmen yang baru ditulis tanpa terpengaruh data historis database uji.
pub async fn verify_audit_chain_from_checkpoint(
    pool: &PgPool,
    start_id: i64,
    expected_prev: &[u8],
    batch_size: i64,
) -> Result<VerifyAuditReport, String> {
    if batch_size <= 0 {
        return Err("batch_size harus lebih besar dari 0".to_string());
    }
    if expected_prev.len() != 32 {
        return Err("expected_prev harus berupa 32 byte".to_string());
    }

    let mut last_id: i64 = start_id;
    let mut expected_prev: Vec<u8> = expected_prev.to_vec();
    let mut checked_rows: i64 = 0;

    loop {
        let rows = sqlx::query(
            r#"
            SELECT id, created_at, user_id, action, voucher_id, detail, reason, host(ip) AS ip_str, prev_hash, row_hash
            FROM audit_log
            WHERE id > $1
            ORDER BY id ASC
            LIMIT $2
            "#,
        )
        .bind(last_id)
        .bind(batch_size)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("Gagal membaca batch audit_log (after id={}): {}", last_id, e))?;

        if rows.is_empty() {
            break;
        }

        for row in rows {
            let id: i64 = row.get("id");
            let created_at: chrono::DateTime<chrono::Utc> = row.get("created_at");
            let user_id: Option<i64> = row.get("user_id");
            let action: String = row.get("action");
            let voucher_id: Option<i64> = row.get("voucher_id");
            let detail: serde_json::Value = row.get("detail");
            let reason: Option<String> = row.get("reason");
            let ip: Option<String> = row.get("ip_str");
            let prev_hash: Vec<u8> = row.get("prev_hash");
            let row_hash: Vec<u8> = row.get("row_hash");

            checked_rows += 1;

            if prev_hash != expected_prev {
                let reason = if checked_rows == 1 && start_id == 0 {
                    "prev_hash baris pertama tidak bernilai 32 byte nol (genesis)".to_string()
                } else {
                    "prev_hash tidak sama dengan row_hash baris sebelumnya/checkpoint".to_string()
                };
                return Ok(VerifyAuditReport {
                    checked_rows,
                    valid: false,
                    first_broken_id: Some(id),
                    reason: Some(reason),
                });
            }

            let expected_hash = compute_audit_row_hash(
                &prev_hash,
                &action,
                user_id,
                voucher_id,
                created_at,
                &detail,
                reason.as_deref(),
                ip.as_deref(),
            );
            if row_hash != expected_hash {
                return Ok(VerifyAuditReport {
                    checked_rows,
                    valid: false,
                    first_broken_id: Some(id),
                    reason: Some(
                        "row_hash tidak cocok dengan perhitungan SHA-256 isi baris".to_string(),
                    ),
                });
            }

            expected_prev = row_hash;
            last_id = id;
        }
    }

    Ok(VerifyAuditReport {
        checked_rows,
        valid: true,
        first_broken_id: None,
        reason: None,
    })
}

async fn resolve_admin_alert_recipients(pool: &PgPool, cfg: &Config) -> Vec<String> {
    let mut recipients: Vec<String> = Vec::new();

    if let Ok(raw) = std::env::var("ADMIN_ALERT_EMAIL") {
        for part in raw.split(',') {
            let trimmed = part.trim();
            if trimmed.contains('@') && !recipients.iter().any(|x| x.eq_ignore_ascii_case(trimmed))
            {
                recipients.push(trimmed.to_string());
            }
        }
    }

    if let Ok(rows) = sqlx::query_as::<_, (String,)>(
        "SELECT username FROM users WHERE role = 'admin' AND is_active = true AND username LIKE '%@%' ORDER BY id ASC",
    )
    .fetch_all(pool)
    .await
    {
        for (email,) in rows {
            let trimmed = email.trim();
            if !trimmed.is_empty() && !recipients.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
                recipients.push(trimmed.to_string());
            }
        }
    }

    if recipients.is_empty() {
        let fallback = cfg
            .mail_sender
            .as_deref()
            .map(str::trim)
            .filter(|s| s.contains('@'))
            .unwrap_or("admin@upitra.ac.id")
            .to_string();
        recipients.push(fallback);
    }

    recipients
}

/// Mengirim email peringatan ke admin saat rantai hash `audit_log` terputus.
/// Pada mode `dry_run`, peringatan dicatat ke log oleh provider dan fungsi ini.
pub async fn notify_audit_chain_broken(pool: &PgPool, cfg: &Config, report: &VerifyAuditReport) {
    let broken_id = report.first_broken_id.unwrap_or(0);
    let reason = report
        .reason
        .as_deref()
        .unwrap_or("Ketidakcocokan hash chain");

    let provider = match build_mail_provider(cfg) {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(
                "Gagal menginisialisasi mail provider untuk peringatan audit_log (id={}): {}",
                broken_id,
                e
            );
            return;
        }
    };

    let recipients = resolve_admin_alert_recipients(pool, cfg).await;
    let wib = chrono::FixedOffset::east_opt(7 * 3600).expect("valid WIB offset");
    let detected_at = chrono::Utc::now()
        .with_timezone(&wib)
        .format("%d/%m/%Y %H:%M:%S WIB")
        .to_string();

    let subject = format!(
        "[PERINGATAN AUDIT] Rantai Hash audit_log Terputus pada id={}",
        broken_id
    );
    let text_body = format!(
        "PERINGATAN INTEGRITAS AUDIT LOG\n\n\
         Sistem verifikasi mendeteksi rantai hash audit_log terputus.\n\
         - ID baris pertama yang rusak: {}\n\
         - Jumlah baris diperiksa hingga temuan: {}\n\
         - Keterangan: {}\n\
         - Waktu deteksi: {}\n\n\
         Harap segera lakukan pemeriksaan integritas database dan backup.",
        broken_id, report.checked_rows, reason, detected_at
    );
    let html_body = format!(
        "<h3>Peringatan Integritas Audit Log</h3>\
         <p>Sistem verifikasi mendeteksi rantai hash <code>audit_log</code> terputus.</p>\
         <ul>\
           <li><strong>ID baris pertama yang rusak:</strong> {}</li>\
           <li><strong>Baris diperiksa hingga temuan:</strong> {}</li>\
           <li><strong>Keterangan:</strong> {}</li>\
           <li><strong>Waktu deteksi:</strong> {}</li>\
         </ul>\
         <p>Harap segera lakukan pemeriksaan integritas database dan backup.</p>",
        broken_id, report.checked_rows, reason, detected_at
    );

    if provider.provider_name() == "dry_run" {
        tracing::warn!(
            broken_id,
            checked_rows = report.checked_rows,
            reason = reason,
            recipients = ?recipients,
            "[DRY-RUN] Peringatan rantai hash audit_log terputus hanya dicatat di log (tidak mengirim email sungguhan)"
        );
    }

    for recipient in recipients {
        let payload = MailPayload {
            to_email: recipient.clone(),
            to_name: Some("Admin Voucher Kantin".to_string()),
            subject: subject.clone(),
            html_body: html_body.clone(),
            text_body: text_body.clone(),
            inline_png_b64: None,
            inline_cid: None,
        };

        match provider.send(&payload).await {
            Ok(outcome) => {
                tracing::info!(
                    provider = outcome.provider,
                    recipient = %recipient,
                    broken_id,
                    "Peringatan audit_log terputus diproses ({})",
                    outcome.accepted_note
                );
            }
            Err(e) => {
                tracing::error!(
                    recipient = %recipient,
                    broken_id,
                    "Gagal mengirim email peringatan audit_log terputus: {}",
                    e.message()
                );
            }
        }
    }
}

/// Menjalankan verifikasi audit log lengkap (verifikasi bertahap + logging tracing + notifikasi admin jika rusak).
pub async fn run_verify_audit_with_pool(
    pool: &PgPool,
    cfg: &Config,
    batch_size: i64,
) -> Result<VerifyAuditReport, String> {
    let report = verify_audit_chain_batched(pool, batch_size).await?;

    if report.valid {
        tracing::info!(
            checked_rows = report.checked_rows,
            "Verifikasi audit_log VALID: {} baris diperiksa",
            report.checked_rows
        );
    } else {
        tracing::error!(
            first_broken_id = ?report.first_broken_id,
            checked_rows = report.checked_rows,
            reason = ?report.reason,
            "Verifikasi audit_log GAGAL: rantai hash terputus pada id={}",
            report.first_broken_id.unwrap_or(0)
        );
        notify_audit_chain_broken(pool, cfg, &report).await;
    }

    Ok(report)
}
