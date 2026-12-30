use chrono::NaiveDate;
use std::env;
use voucher_kantin_backend::{close_day, config, db};

fn parse_cli_args(args: &[String]) -> Result<Option<NaiveDate>, String> {
    let mut target_date = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--date" | "-d" => {
                if i + 1 < args.len() {
                    i += 1;
                    let d = NaiveDate::parse_from_str(&args[i], "%Y-%m-%d").map_err(|_| {
                        format!(
                            "Format tanggal salah: {}. Gunakan format YYYY-MM-DD",
                            args[i]
                        )
                    })?;
                    target_date = Some(d);
                } else {
                    return Err("Flag --date membutuhkan nilai YYYY-MM-DD".to_string());
                }
            }
            val if val.starts_with("--date=") => {
                let raw = &val["--date=".len()..];
                let d = NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| {
                    format!("Format tanggal salah: {}. Gunakan format YYYY-MM-DD", raw)
                })?;
                target_date = Some(d);
            }
            unknown => {
                return Err(format!(
                    "Argumen tidak dikenal: '{}'. Flag yang didukung: --date YYYY-MM-DD, --date=YYYY-MM-DD, -d YYYY-MM-DD",
                    unknown
                ));
            }
        }
        i += 1;
    }
    Ok(target_date)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("============================================================");
    println!(" UPITRA Voucher Kantin: Job Penutupan Harian (Close Day)    ");
    println!("============================================================");

    let args: Vec<String> = env::args().collect();
    let target_date = parse_cli_args(&args).unwrap_or_else(|err| {
        eprintln!("❌ {}", err);
        std::process::exit(1);
    });

    let cfg = config::Config::from_env().map_err(|e| format!("Konfigurasi gagal: {}", e))?;
    let pool = db::create_pool(&cfg.database_url)
        .await
        .map_err(|e| format!("Gagal menghubungkan ke database PostgreSQL: {}", e))?;

    match close_day::run_close_day_with_mode(&pool, target_date, cfg.demo_mode).await {
        Ok(res) => {
            if res.closed.is_empty() {
                println!("Tidak ada tanggal kerja yang perlu ditutup.");
            }
            for summary in &res.closed {
                println!("📅 Tanggal bisnis: {}", summary.business_date);
                println!("⏰ Voucher issued -> expired: {}", summary.expired_count);
                println!(
                    "🏪 Settlement dibuat/diperbarui: {}",
                    summary.settlement_count
                );
                println!(
                    "🔗 Voucher terhubung ke settlement: {}",
                    summary.linked_voucher_count
                );
                println!("🎟️  Total voucher klaim: {}", summary.total_voucher_count);
                println!("💰 Total nominal: Rp{}", summary.total_amount);
                println!("------------------------------------------------------------");
                for line in &summary.details {
                    println!("  * {}", line);
                }
            }
            for skipped in &res.skipped_dates {
                println!("⏭️  Dilewati: {}", skipped);
            }
            for failure in &res.failures {
                eprintln!(
                    "❌ Gagal menutup {}: {}",
                    failure.business_date, failure.error
                );
            }
            println!("============================================================");
            if res.has_failures() {
                std::process::exit(1);
            }
        }
        Err(err) => {
            eprintln!("❌ Error saat penutupan harian: {}", err);
            std::process::exit(1);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cli_args_no_args_returns_auto_mode() {
        let args = vec!["close_day".to_string()];
        assert_eq!(parse_cli_args(&args).unwrap(), None);
    }

    #[test]
    fn test_parse_cli_args_supports_date_flag_forms() {
        let expected = Some(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());

        let long_flag = vec![
            "close_day".to_string(),
            "--date".to_string(),
            "2026-12-15".to_string(),
        ];
        assert_eq!(parse_cli_args(&long_flag).unwrap(), expected);

        let short_flag = vec![
            "close_day".to_string(),
            "-d".to_string(),
            "2026-12-15".to_string(),
        ];
        assert_eq!(parse_cli_args(&short_flag).unwrap(), expected);

        let inline_flag = vec!["close_day".to_string(), "--date=2026-12-15".to_string()];
        assert_eq!(parse_cli_args(&inline_flag).unwrap(), expected);
    }

    #[test]
    fn test_parse_cli_args_rejects_missing_date_value() {
        let missing_long = vec!["close_day".to_string(), "--date".to_string()];
        assert!(parse_cli_args(&missing_long).is_err());

        let missing_short = vec!["close_day".to_string(), "-d".to_string()];
        assert!(parse_cli_args(&missing_short).is_err());
    }

    #[test]
    fn test_parse_cli_args_rejects_invalid_date_format() {
        let empty_inline = vec!["close_day".to_string(), "--date=".to_string()];
        assert!(parse_cli_args(&empty_inline).is_err());

        let bad_date = vec![
            "close_day".to_string(),
            "--date".to_string(),
            "2026-13-40".to_string(),
        ];
        assert!(parse_cli_args(&bad_date).is_err());
    }

    #[test]
    fn test_parse_cli_args_rejects_unknown_argument() {
        let unknown = vec!["close_day".to_string(), "--dte".to_string()];
        assert!(parse_cli_args(&unknown).is_err());
    }
}
