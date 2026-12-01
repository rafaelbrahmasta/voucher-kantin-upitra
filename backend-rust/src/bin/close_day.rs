use chrono::NaiveDate;
use std::env;
use voucher_kantin_backend::{close_day, config, db};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("============================================================");
    println!(" UPITRA Voucher Kantin: Job Penutupan Harian (Close Day)    ");
    println!("============================================================");

    let cfg = config::Config::from_env().map_err(|e| format!("Konfigurasi gagal: {}", e))?;
    let pool = db::create_pool(&cfg.database_url)
        .await
        .map_err(|e| format!("Gagal menghubungkan ke database PostgreSQL: {}", e))?;

    let args: Vec<String> = env::args().collect();
    let mut target_date = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--date" | "-d" => {
                if i + 1 < args.len() {
                    i += 1;
                    if let Ok(d) = NaiveDate::parse_from_str(&args[i], "%Y-%m-%d") {
                        target_date = Some(d);
                    } else {
                        eprintln!(
                            "Format tanggal salah: {}. Gunakan format YYYY-MM-DD",
                            args[i]
                        );
                        std::process::exit(1);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }

    match close_day::run_close_day(&pool, target_date).await {
        Ok(res) => {
            println!("📅 Tanggal bisnis: {}", res.business_date);
            println!("⏰ Voucher issued -> expired: {}", res.expired_count);
            println!("🏪 Settlement dibuat/diperbarui: {}", res.settlement_count);
            println!(
                "🔗 Voucher terhubung ke settlement: {}",
                res.linked_voucher_count
            );
            println!("🎟️  Total voucher klaim: {}", res.total_voucher_count);
            println!("💰 Total nominal: Rp{}", res.total_amount);
            println!("------------------------------------------------------------");
            for line in res.details {
                println!("  * {}", line);
            }
            println!("============================================================");
        }
        Err(err) => {
            eprintln!("❌ Error saat penutupan harian: {}", err);
            std::process::exit(1);
        }
    }

    Ok(())
}
