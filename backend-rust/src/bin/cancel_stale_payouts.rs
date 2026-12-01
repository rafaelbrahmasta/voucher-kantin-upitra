use voucher_kantin_backend::{cancel_stale_payouts, config, db};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("============================================================");
    println!(" UPITRA Voucher Kantin: Batalkan Payout Pending Kedaluwarsa ");
    println!("============================================================");

    let cfg = config::Config::from_env().map_err(|e| format!("Konfigurasi gagal: {}", e))?;
    let pool = db::create_pool(&cfg.database_url)
        .await
        .map_err(|e| format!("Gagal menghubungkan ke database PostgreSQL: {}", e))?;

    match cancel_stale_payouts::run_cancel_stale_payouts(&pool).await {
        Ok(res) => {
            println!("⌛ Payout dibatalkan: {}", res.cancelled_count);
            println!("🔓 Settlement dilepas: {}", res.released_settlement_count);
            if !res.details.is_empty() {
                println!("------------------------------------------------------------");
                for line in res.details {
                    println!("  * {}", line);
                }
            }
            println!("============================================================");
        }
        Err(err) => {
            eprintln!("❌ Error saat membatalkan payout kedaluwarsa: {}", err);
            std::process::exit(1);
        }
    }

    Ok(())
}
