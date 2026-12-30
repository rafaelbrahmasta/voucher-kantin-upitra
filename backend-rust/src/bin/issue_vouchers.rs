use chrono::NaiveDate;
use std::env;
use tracing_subscriber::EnvFilter;
use voucher_kantin_backend::simpeg_client::SimpegClient;
use voucher_kantin_backend::{config, db, issuer};

#[derive(Debug, Default, PartialEq, Eq)]
struct CliArgs {
    force: bool,
    resend: bool,
    simpeg_ping: bool,
    simpeg_preview: bool,
    target_date: Option<NaiveDate>,
}

fn parse_cli_args(args: &[String]) -> Result<CliArgs, String> {
    let mut parsed = CliArgs::default();
    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--force" | "-f" => {
                parsed.force = true;
            }
            "--resend" | "-r" => {
                parsed.resend = true;
            }
            "--simpeg-ping" => {
                parsed.simpeg_ping = true;
            }
            "--simpeg-preview" => {
                parsed.simpeg_preview = true;
            }
            "--date" | "-d" => {
                if i + 1 < args.len() {
                    i += 1;
                    let d = NaiveDate::parse_from_str(&args[i], "%Y-%m-%d").map_err(|_| {
                        format!(
                            "Format tanggal salah: {}. Gunakan format YYYY-MM-DD",
                            args[i]
                        )
                    })?;
                    parsed.target_date = Some(d);
                } else {
                    return Err("Flag --date membutuhkan nilai YYYY-MM-DD".to_string());
                }
            }
            val if val.starts_with("--date=") => {
                let raw = &val["--date=".len()..];
                let d = NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| {
                    format!("Format tanggal salah: {}. Gunakan format YYYY-MM-DD", raw)
                })?;
                parsed.target_date = Some(d);
            }
            unknown => {
                return Err(format!(
                    "Argumen tidak dikenal: '{}'. Flag yang didukung: --simpeg-ping, --simpeg-preview, --date YYYY-MM-DD, --force, --resend",
                    unknown
                ));
            }
        }
        i += 1;
    }
    Ok(parsed)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    println!("============================================================");
    println!(" UPITRA Voucher Kantin: Job Penerbitan Voucher Harian      ");
    println!("============================================================");

    let args: Vec<String> = env::args().collect();
    let cli = parse_cli_args(&args).unwrap_or_else(|err| {
        eprintln!("❌ {}", err);
        std::process::exit(1);
    });

    let cfg = config::Config::from_env().map_err(|e| format!("Konfigurasi gagal: {}", e))?;

    println!(
        "⚙️  SIMPEG: enabled={} | url={} | fail_open={} | api_key={}",
        cfg.simpeg_enabled,
        cfg.simpeg_base_url,
        cfg.simpeg_fail_open,
        if cfg.simpeg_api_key.trim().is_empty() {
            "(kosong)"
        } else {
            "[TERISI]"
        }
    );

    if cli.simpeg_ping {
        println!("📡 Menguji koneksi SIMPEG (SimpegClient::ping)...");
        let client = match SimpegClient::from_config(&cfg) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("❌ Konfigurasi client SIMPEG gagal: {}", e);
                std::process::exit(1);
            }
        };

        match client.ping().await {
            Ok(json) => {
                let pretty =
                    serde_json::to_string_pretty(&json).unwrap_or_else(|_| json.to_string());
                println!("✅ SIMPEG ping berhasil! Respons:");
                println!("{}", pretty);
                println!("============================================================");
                return Ok(());
            }
            Err(e) => {
                eprintln!("❌ SIMPEG ping gagal: {}", e);
                std::process::exit(1);
            }
        }
    }

    let issue_mode = issuer::resolve_cli_issue_mode(
        cfg.voucher_auto_issue_enabled,
        cli.force,
        cli.resend,
    );
    if !cli.simpeg_ping && !cli.simpeg_preview && issue_mode == issuer::CliIssueMode::AutoDisabled {
        println!(
            "⏸️  Penerbitan otomatis dilewati (VOUCHER_AUTO_ISSUE_ENABLED=false). Gunakan --force atau --resend untuk penerbitan manual."
        );
        println!("============================================================");
        return Ok(());
    }

    let pool = db::create_pool(&cfg.database_url)
        .await
        .map_err(|e| format!("Gagal menghubungkan ke database PostgreSQL: {}", e))?;

    if cli.simpeg_preview {
        match issuer::run_simpeg_preview(&pool, &cfg, cli.target_date, cli.resend).await {
            Ok(res) => {
                println!("📅 Tanggal: {}", res.date);
                println!("👥 Total Item SIMPEG: {}", res.total_staff);
                println!("🎟️  Akan Diterbitkan (Preview): {}", res.issued_count);
                println!("⏩ Dilewati: {}", res.skipped_count);
                println!("❌ Gagal: {}", res.failed_count);
                println!("ℹ️  Status: {}", res.message);
                println!("------------------------------------------------------------");
                for line in res.details {
                    println!("  * {}", line);
                }
                println!("============================================================");
                return Ok(());
            }
            Err(err) => {
                eprintln!("❌ Error saat SIMPEG preview: {}", err);
                std::process::exit(1);
            }
        }
    }

    match issuer::run_cli_issue_vouchers(&pool, &cfg, cli.target_date, cli.force, cli.resend).await {
        Ok(None) => {
            println!(
                "⏸️  Penerbitan otomatis dilewati (VOUCHER_AUTO_ISSUE_ENABLED=false)."
            );
            println!("============================================================");
        }
        Ok(Some(res)) => {
            let mode_label = if issue_mode == issuer::CliIssueMode::ManualAllActive {
                "Manual (semua staf aktif)"
            } else {
                "Otomatis (hanya staf auto_issue=true)"
            };
            println!("🔧 Mode: {}", mode_label);
            println!("📅 Tanggal: {}", res.date);
            println!("👥 Total Staf Target: {}", res.total_staff);
            println!("🎟️  Voucher Diterbitkan: {}", res.issued_count);
            println!("⏩ Dilewati: {}", res.skipped_count);
            println!("❌ Gagal: {}", res.failed_count);
            println!("ℹ️  Status: {}", res.message);
            println!("------------------------------------------------------------");
            for line in res.details {
                println!("  * {}", line);
            }
            println!("============================================================");
        }
        Err(err) => {
            eprintln!("❌ Error saat menerbitkan voucher: {}", err);
            std::process::exit(1);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cli_args_simpeg_ping_preview_and_flags() {
        let ping_args = vec!["issue_vouchers".to_string(), "--simpeg-ping".to_string()];
        let parsed_ping = parse_cli_args(&ping_args).unwrap();
        assert!(parsed_ping.simpeg_ping);
        assert!(!parsed_ping.simpeg_preview);

        let args = vec![
            "issue_vouchers".to_string(),
            "--simpeg-preview".to_string(),
            "--date".to_string(),
            "2026-12-14".to_string(),
            "--resend".to_string(),
            "--force".to_string(),
        ];
        let parsed = parse_cli_args(&args).unwrap();
        assert!(!parsed.simpeg_ping);
        assert!(parsed.simpeg_preview);
        assert!(parsed.resend);
        assert!(parsed.force);
        assert_eq!(
            parsed.target_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap())
        );

        let inline_date = vec![
            "issue_vouchers".to_string(),
            "--date=2026-12-15".to_string(),
        ];
        assert_eq!(
            parse_cli_args(&inline_date).unwrap().target_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap())
        );
    }

    #[test]
    fn test_parse_cli_args_rejects_unknown_flag_fail_closed() {
        let bad = vec!["issue_vouchers".to_string(), "--simpeg-pign".to_string()];
        assert!(parse_cli_args(&bad).is_err());
    }

    #[test]
    fn test_cli_issue_mode_auto_disabled_without_manual_flags() {
        assert_eq!(
            issuer::resolve_cli_issue_mode(false, false, false),
            issuer::CliIssueMode::AutoDisabled
        );
    }

    #[test]
    fn test_cli_issue_mode_auto_only_when_enabled_without_manual_flags() {
        assert_eq!(
            issuer::resolve_cli_issue_mode(true, false, false),
            issuer::CliIssueMode::AutoOnly
        );
    }

    #[test]
    fn test_cli_issue_mode_manual_with_force_or_resend() {
        assert_eq!(
            issuer::resolve_cli_issue_mode(false, true, false),
            issuer::CliIssueMode::ManualAllActive
        );
        assert_eq!(
            issuer::resolve_cli_issue_mode(false, false, true),
            issuer::CliIssueMode::ManualAllActive
        );
        assert_eq!(
            issuer::resolve_cli_issue_mode(true, true, true),
            issuer::CliIssueMode::ManualAllActive
        );
    }
}
