use voucher_kantin_backend::{config, db, verify_audit};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    tracing::info!("=== VOUCHER KANTIN — VERIFY AUDIT LOG ===");

    let cfg = config::Config::from_env().unwrap_or_else(|e| {
        tracing::error!("Gagal memuat konfigurasi environment: {}", e);
        std::process::exit(1);
    });

    let pool = db::create_pool(&cfg.database_url).await.unwrap_or_else(|e| {
        tracing::error!("Gagal koneksi ke database PostgreSQL: {}", e);
        std::process::exit(1);
    });

    match verify_audit::run_verify_audit_with_pool(
        &pool,
        &cfg,
        verify_audit::DEFAULT_VERIFY_BATCH_SIZE,
    )
    .await
    {
        Ok(report) if report.valid => {
            tracing::info!(
                checked_rows = report.checked_rows,
                "Semua rantai hash audit_log valid ({} baris diperiksa)",
                report.checked_rows
            );
            std::process::exit(0);
        }
        Ok(report) => {
            tracing::error!(
                first_broken_id = ?report.first_broken_id,
                reason = ?report.reason,
                "Rantai hash audit_log terputus pada baris pertama id={}",
                report.first_broken_id.unwrap_or(0)
            );
            std::process::exit(1);
        }
        Err(e) => {
            tracing::error!("Proses verify_audit gagal dijalankan: {}", e);
            std::process::exit(1);
        }
    }
}
