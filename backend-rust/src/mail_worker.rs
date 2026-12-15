use sqlx::PgPool;
use std::sync::Arc;
use std::time::Duration;

use crate::config::Config;
use crate::db;
use crate::mail::{MailPayload, MailProvider, MailSendError};

#[derive(Clone, Debug, Default)]
pub struct OutboxBatchStats {
    pub recovered_stale: u64,
    pub claimed: usize,
    pub sent: usize,
    pub retried: usize,
    pub failed: usize,
}

/// Hitung jeda backoff eksponensial (detik) dengan menghormati header `Retry-After` bila lebih besar.
pub fn compute_backoff_secs(attempts: i32, retry_after_secs: Option<u64>) -> i64 {
    let shift = attempts.saturating_sub(1).clamp(0, 6) as u32;
    let exp_secs = 30_i64.saturating_mul(1_i64 << shift).min(1800);
    match retry_after_secs {
        Some(ra) => (ra as i64).clamp(1, 3600).max(exp_secs),
        None => exp_secs,
    }
}

/// Proses satu batch antrean `email_outbox` dengan pengambilan baris aman multi-instance (`FOR UPDATE SKIP LOCKED`),
/// batas percobaan (`max_attempts`), dan throttle antar email (`rate_delay_override` untuk tes vs `MAIL_RATE_PER_MINUTE`).
pub async fn process_outbox_batch(
    pool: &PgPool,
    provider: &dyn MailProvider,
    cfg: &Config,
    max_items: usize,
    rate_delay_override: Option<Duration>,
) -> Result<OutboxBatchStats, String> {
    let mut stats = OutboxBatchStats::default();

    let recovered = db::recover_stale_sending_outbox(pool, 300)
        .await
        .map_err(|e| format!("Gagal memulihkan outbox macet: {}", e))?;
    stats.recovered_stale = recovered;

    let min_interval = rate_delay_override.unwrap_or_else(|| {
        let rpm = cfg.mail_rate_per_minute.max(1) as f64;
        Duration::from_secs_f64(60.0 / rpm)
    });

    for idx in 0..max_items {
        let job = db::claim_next_outbox_item(pool)
            .await
            .map_err(|e| format!("Gagal mengklaim antrean email outbox: {}", e))?;

        let Some(item) = job else {
            break;
        };

        if idx > 0 && !min_interval.is_zero() {
            tokio::time::sleep(min_interval).await;
        }

        stats.claimed += 1;

        let payload = MailPayload {
            to_email: item.to_email.clone(),
            to_name: None,
            subject: item.subject.clone(),
            html_body: item.body.clone(),
            text_body: item.body_text.clone(),
            inline_png_b64: item.inline_png_b64.clone(),
            inline_cid: item.inline_cid.clone(),
        };

        match provider.send(&payload).await {
            Ok(outcome) => {
                db::mark_outbox_sent(
                    pool,
                    item.id,
                    item.voucher_id,
                    &outcome.provider,
                    outcome.graph_request_id.as_deref(),
                )
                .await
                .map_err(|e| format!("Gagal mencatat status sent outbox #{}: {}", item.id, e))?;
                stats.sent += 1;
            }
            Err(MailSendError::Permanent(msg)) => {
                db::mark_outbox_failed(pool, item.id, &msg)
                    .await
                    .map_err(|e| {
                        format!("Gagal mencatat status failed outbox #{}: {}", item.id, e)
                    })?;
                stats.failed += 1;
            }
            Err(MailSendError::Transient {
                message,
                retry_after_secs,
            }) => {
                if item.attempts >= cfg.mail_max_attempts {
                    let final_msg = format!(
                        "Batas percobaan ({}) tercapai: {}",
                        cfg.mail_max_attempts, message
                    );
                    db::mark_outbox_failed(pool, item.id, &final_msg)
                        .await
                        .map_err(|e| {
                            format!("Gagal mencatat failed final outbox #{}: {}", item.id, e)
                        })?;
                    stats.failed += 1;
                } else {
                    let delay = compute_backoff_secs(item.attempts, retry_after_secs);
                    db::reschedule_outbox_pending(pool, item.id, &message, delay)
                        .await
                        .map_err(|e| {
                            format!("Gagal menjadwalkan ulang outbox #{}: {}", item.id, e)
                        })?;
                    stats.retried += 1;
                }
            }
        }
    }

    Ok(stats)
}

/// Kirim SEMUA baris `email_outbox` berstatus `pending` saat ini tanpa throttle.
/// Dipakai endpoint demo manual `POST /api/admin/email/flush` dan pengiriman
/// otomatis tepat setelah voucher diterbitkan. Tidak pernah panic: kegagalan
/// SMTP dicatat sebagai `failed` + log error.
pub async fn flush_pending_outbox(
    pool: &PgPool,
    provider: &dyn MailProvider,
) -> Result<OutboxBatchStats, String> {
    let mut stats = OutboxBatchStats::default();

    stats.recovered_stale = db::recover_stale_sending_outbox(pool, 300)
        .await
        .map_err(|e| format!("Gagal memulihkan outbox macet: {}", e))?;

    loop {
        let item = match db::claim_next_outbox_item(pool).await {
            Ok(Some(item)) => item,
            Ok(None) => break,
            Err(e) => return Err(format!("Gagal mengklaim antrean email outbox: {}", e)),
        };

        stats.claimed += 1;

        let payload = MailPayload {
            to_email: item.to_email.clone(),
            to_name: None,
            subject: item.subject.clone(),
            html_body: item.body.clone(),
            text_body: item.body_text.clone(),
            inline_png_b64: item.inline_png_b64.clone(),
            inline_cid: item.inline_cid.clone(),
        };

        match provider.send(&payload).await {
            Ok(outcome) => match db::mark_outbox_sent(
                pool,
                item.id,
                item.voucher_id,
                &outcome.provider,
                outcome.graph_request_id.as_deref(),
            )
            .await
            {
                Ok(()) => stats.sent += 1,
                Err(e) => {
                    tracing::error!(
                        "Gagal mencatat status sent outbox #{} setelah kirim: {}",
                        item.id,
                        e
                    );
                    stats.failed += 1;
                }
            },
            Err(err) => {
                let msg = err.message().to_string();
                tracing::error!(
                    "Gagal mengirim email outbox #{} ke {}: {}",
                    item.id,
                    item.to_email,
                    msg
                );
                if let Err(e) = db::mark_outbox_failed(pool, item.id, &msg).await {
                    tracing::error!("Gagal mencatat status failed outbox #{}: {}", item.id, e);
                }
                stats.failed += 1;
            }
        }
    }

    Ok(stats)
}

/// Loop latar belakang pengirim email outbox + pembersihan retensi isi body sensitif.
pub fn spawn_mail_worker(pool: PgPool, cfg: Config, provider: Arc<dyn MailProvider>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        let mut purge_counter: u32 = 0;

        loop {
            tick.tick().await;
            purge_counter += 1;

            if let Err(e) = process_outbox_batch(&pool, provider.as_ref(), &cfg, 10, None).await {
                tracing::warn!("⚠️ [MAIL WORKER] Error siklus outbox: {}", e);
            }

            // Jalankan pembersihan retensi body sensitif kira-kira setiap 30 menit (900 x 2 detik)
            if purge_counter >= 900 {
                purge_counter = 0;
                match db::purge_expired_outbox_bodies(&pool, cfg.mail_outbox_retention_days).await {
                    Ok(n) if n > 0 => {
                        tracing::info!(
                            "🧹 [MAIL RETENTION] Menghapus body/QR sensitif dari {} baris outbox (> {} hari)",
                            n,
                            cfg.mail_outbox_retention_days
                        );
                    }
                    Err(e) => tracing::warn!("⚠️ [MAIL RETENTION] Gagal purge body outbox: {}", e),
                    _ => {}
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_backoff_secs_respects_exponential_and_retry_after() {
        assert_eq!(compute_backoff_secs(1, None), 30);
        assert_eq!(compute_backoff_secs(2, None), 60);
        assert_eq!(compute_backoff_secs(3, None), 120);
        assert_eq!(compute_backoff_secs(10, None), 1800);
        // Header Retry-After lebih besar -> dipatuhi
        assert_eq!(compute_backoff_secs(1, Some(150)), 150);
        // Header Retry-After terlalu besar -> dibatasi maksimal 3600 detik
        assert_eq!(compute_backoff_secs(1, Some(99999)), 3600);
    }
}
