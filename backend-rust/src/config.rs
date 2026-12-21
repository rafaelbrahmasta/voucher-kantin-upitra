use std::env;
use std::fmt;

use crate::employee_normalization::is_valid_email;

#[derive(Clone)]
pub struct Config {
    pub env: String,
    pub addr: String,
    pub database_url: String,
    pub qr_key: Vec<u8>,
    pub short_key: Vec<u8>,
    pub dev_tenant_id: i64,
    pub dev_user_id: i64,
    pub cookie_samesite: String,
    // Ditentukan secara eksplisit via COOKIE_SECURE (default true di non-dev, false hanya jika APP_ENV=dev).
    pub cookie_secure: bool,
    // Dipertahankan untuk kompatibilitas pembacaan env lama; single-origin tidak lagi memakai SameSite=None.
    pub tenant_cookie_cross_site: bool,
    // TRUST_PROXY=true: baca X-Real-IP dari reverse proxy tepercaya; false: pakai alamat socket ConnectInfo.
    pub trust_proxy: bool,
    // TODO: matikan (false) sebelum pilot produksi setelah izin Admin IT dan
    // MFA Microsoft siap. Default: true saat APP_ENV=dev, false saat non-dev.
    pub allow_password_login: bool,

    // Pengaman penjadwal otomatis
    pub voucher_auto_issue_enabled: bool,

    // Mode Demo (hanya boleh aktif jika APP_ENV=dev): bypass 16:00 WIB & jam berlaku scan
    pub demo_mode: bool,

    // Integrasi SIMPEG: filter penerbitan voucher berdasarkan kehadiran hari ini.
    pub simpeg_base_url: String,
    pub simpeg_api_key: String,
    pub simpeg_enabled: bool,
    pub simpeg_fail_open: bool,
    pub simpeg_timeout_secs: u64,
    pub simpeg_retry_count: u32,

    // Konfigurasi email outbox & provider (dry_run | graph | smtp)
    pub mail_provider: String,
    pub mail_sender: Option<String>,
    pub mail_sender_name: String,
    pub graph_tenant_id: Option<String>,
    pub graph_client_id: Option<String>,
    pub graph_client_secret: Option<String>,
    pub mail_rate_per_minute: u32,
    pub mail_max_attempts: i32,
    pub mail_dry_run_log: bool,
    pub mail_helpdesk_contact: Option<String>,
    pub mail_test_allowed_domains: Vec<String>,
    pub mail_outbox_retention_days: i32,
    pub mail_save_to_sent_items: bool,

    // SMTP lokal (hanya localhost / 127.0.0.1 yang diizinkan)
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_user: Option<String>,
    pub smtp_pass: Option<String>,

    // Entra ID SSO Login (dipertahankan untuk auth.rs)
    pub ms_tenant_id: Option<String>,
    pub ms_client_id: Option<String>,
    pub ms_client_secret: Option<String>,
    pub ms_redirect_uri: Option<String>,
    pub ms_mail_from: Option<String>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("env", &self.env)
            .field("addr", &self.addr)
            .field("cookie_samesite", &self.cookie_samesite)
            .field("cookie_secure", &self.cookie_secure)
            .field("trust_proxy", &self.trust_proxy)
            .field("mail_provider", &self.mail_provider)
            .field("mail_sender", &self.mail_sender)
            .field("mail_sender_name", &self.mail_sender_name)
            .field("graph_tenant_id", &self.graph_tenant_id)
            .field("graph_client_id", &self.graph_client_id)
            .field(
                "graph_client_secret",
                &self.graph_client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("ms_tenant_id", &self.ms_tenant_id)
            .field("ms_client_id", &self.ms_client_id)
            .field(
                "ms_client_secret",
                &self.ms_client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("ms_redirect_uri", &self.ms_redirect_uri)
            .field("mail_rate_per_minute", &self.mail_rate_per_minute)
            .field("mail_max_attempts", &self.mail_max_attempts)
            .field(
                "mail_outbox_retention_days",
                &self.mail_outbox_retention_days,
            )
            .field(
                "voucher_auto_issue_enabled",
                &self.voucher_auto_issue_enabled,
            )
            .field("demo_mode", &self.demo_mode)
            .field("simpeg_base_url", &self.simpeg_base_url)
            .field(
                "simpeg_api_key",
                &(!self.simpeg_api_key.is_empty()).then_some("[REDACTED]"),
            )
            .field("simpeg_enabled", &self.simpeg_enabled)
            .field("simpeg_fail_open", &self.simpeg_fail_open)
            .field("simpeg_timeout_secs", &self.simpeg_timeout_secs)
            .field("simpeg_retry_count", &self.simpeg_retry_count)
            .finish()
    }
}

pub fn get_env_val(key: &str) -> Option<String> {
    if let Ok(val) = env::var(key) {
        let v = val.trim().to_string();
        if !v.is_empty() {
            return Some(v);
        }
    }
    for p in &[".env", "../.env", "../../.env"] {
        if let Ok(content) = std::fs::read_to_string(p) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = trimmed.split_once('=') {
                    if k.trim() == key {
                        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                        if !val.is_empty() {
                            return Some(val);
                        }
                    }
                }
            }
        }
    }
    None
}

fn parse_bool_env(val: Option<String>, default: bool) -> bool {
    match val.map(|s| s.to_lowercase()).as_deref() {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

pub fn is_local_smtp_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// Ambil daftar origin yang diizinkan dari ALLOWED_ORIGINS di .env
/// Format: comma-separated URL, contoh: https://myapp.trycloudflare.com,https://voucher.upitra.ac.id
pub fn get_allowed_origins() -> Option<String> {
    get_env_val("ALLOWED_ORIGINS")
}

impl Config {
    pub fn resolve_env_mode(raw: Option<String>) -> String {
        match raw
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
        {
            Some(v) => v,
            // Default aman: bila APP_ENV tidak diisi, anggap PRODUKSI.
            None => "prod".to_string(),
        }
    }

    pub fn is_valid_ms_tenant(tid: &str) -> bool {
        let lower = tid.trim().to_ascii_lowercase();
        !lower.is_empty()
            && !matches!(lower.as_str(), "common" | "organizations" | "consumers" | "changeme")
            && !lower.starts_with("your-")
    }

    pub fn ms_sso_config_issue(&self) -> Option<&'static str> {
        let tid = match self.ms_tenant_id.as_deref().map(str::trim) {
            Some(v) if Self::is_valid_ms_tenant(v) => v,
            Some(_) => {
                return Some(
                    "MS_TENANT_ID tidak valid (tidak boleh placeholder, 'common', 'organizations', atau 'consumers')",
                )
            }
            None => return Some("MS_TENANT_ID belum diisi"),
        };
        let _ = tid;
        if self.ms_client_id.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Some("MS_CLIENT_ID belum diisi");
        }
        if self
            .ms_client_secret
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Some("MS_CLIENT_SECRET belum diisi");
        }
        let redirect_ok = self
            .ms_redirect_uri
            .as_deref()
            .map(str::trim)
            .and_then(|u| reqwest::Url::parse(u).ok())
            .is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
        if !redirect_ok {
            return Some("MS_REDIRECT_URI belum diisi atau bukan URL http/https yang valid");
        }
        None
    }

    pub fn is_ms_sso_enabled(&self) -> bool {
        self.ms_sso_config_issue().is_none()
    }

    pub fn validate_demo_mode(demo_mode: bool, env_mode: &str) -> Result<(), String> {
        if demo_mode && env_mode != "dev" {
            return Err("KEAMANAN: DEMO_MODE=true tidak diperbolehkan saat APP_ENV bukan 'dev'. Matikan DEMO_MODE atau set APP_ENV=dev.".to_string());
        }
        Ok(())
    }

    pub fn validate_cookie_samesite(&self) -> Result<(), String> {
        match self.cookie_samesite.as_str() {
            "strict" | "lax" => Ok(()),
            other => Err(format!(
                "COOKIE_SAMESITE='{}' tidak valid. Pilihan yang didukung: strict atau lax.",
                other
            )),
        }
    }

    pub fn validate_mail_config(&self) -> Result<(), String> {
        match self.mail_provider.as_str() {
            "dry_run" => Ok(()),
            "graph" => {
                let mut missing = Vec::new();
                if self.graph_tenant_id.as_deref().unwrap_or("").trim().is_empty() {
                    missing.push("GRAPH_TENANT_ID");
                }
                if self.graph_client_id.as_deref().unwrap_or("").trim().is_empty() {
                    missing.push("GRAPH_CLIENT_ID");
                }
                if self.graph_client_secret.as_deref().unwrap_or("").trim().is_empty() {
                    missing.push("GRAPH_CLIENT_SECRET");
                }
                match self.mail_sender.as_deref().map(str::trim) {
                    Some(sender) if !sender.is_empty() => {
                        if !is_valid_email(sender) {
                            return Err(format!(
                                "Konfigurasi MAIL_PROVIDER=graph tidak valid: MAIL_SENDER ('{}') bukan alamat email yang valid.",
                                sender
                            ));
                        }
                    }
                    _ => missing.push("MAIL_SENDER"),
                }

                if !missing.is_empty() {
                    return Err(format!(
                        "Konfigurasi MAIL_PROVIDER=graph tidak lengkap ({} belum diisi). Aplikasi menolak aktif dalam mode graph agar tidak diam-diam beralih ke mode lain.",
                        missing.join(", ")
                    ));
                }
                Ok(())
            }
            "smtp" => {
                let host = self.smtp_host.as_deref().unwrap_or("localhost");
                if !is_local_smtp_host(host) {
                    return Err(format!(
                        "KEAMANAN SMTP: Driver smtp (TCP mentah tanpa TLS) hanya diizinkan untuk host lokal (localhost / 127.0.0.1), ditolak untuk host '{}'. Gunakan MAIL_PROVIDER=graph untuk pengiriman produksi.",
                        host
                    ));
                }
                Ok(())
            }
            other => Err(format!(
                "MAIL_PROVIDER='{}' tidak dikenali. Pilihan yang didukung: dry_run, graph, atau smtp (localhost).",
                other
            )),
        }
    }

    pub fn is_graph_configured(&self) -> bool {
        self.graph_tenant_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            && self
                .graph_client_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            && self
                .graph_client_secret
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            && self
                .mail_sender
                .as_deref()
                .is_some_and(|s| is_valid_email(s.trim()))
    }

    pub fn is_mock_mail_mode(&self) -> bool {
        // Provider yang dipilih secara eksplisit (graph/smtp) selalu dipakai.
        // Mode mock hanya untuk provider default "dry_run".
        if self.mail_provider == "graph" || self.mail_provider == "smtp" {
            return false;
        }
        self.env == "dev"
            || self
                .graph_client_id
                .as_deref()
                .map(str::trim)
                .map(str::is_empty)
                .unwrap_or(true)
    }

    pub fn from_env() -> Result<Self, String> {
        // Muat file .env dari folder saat ini atau folder parent
        let _ = dotenvy::from_filename(".env");
        let _ = dotenvy::from_filename("../.env");
        let _ = dotenvy::dotenv();

        let env_mode = Self::resolve_env_mode(get_env_val("APP_ENV"));
        let addr = get_env_val("APP_ADDR").unwrap_or_else(|| {
            let port = get_env_val("PORT").unwrap_or_else(|| "8080".to_string());
            format!("0.0.0.0:{}", port)
        });
        let database_url = get_env_val("DATABASE_URL")
            .ok_or_else(|| "DATABASE_URL wajib diatur di .env".to_string())?;

        let qr_str = get_env_val("QR_KEY")
            .ok_or_else(|| "QR_KEY wajib diatur di .env (minimal 32 karakter)".to_string())?;
        let short_str = get_env_val("SHORT_KEY")
            .ok_or_else(|| "SHORT_KEY wajib diatur di .env (minimal 32 karakter)".to_string())?;

        if qr_str.len() < 32 || short_str.len() < 32 {
            return Err("QR_KEY dan SHORT_KEY harus minimal 32 karakter".to_string());
        }

        if env_mode != "dev"
            && (qr_str.contains("dev-only")
                || qr_str.contains("change-me")
                || short_str.contains("dev-only")
                || short_str.contains("change-me"))
        {
            return Err("KEAMANAN: Di mode produksi, QR_KEY dan SHORT_KEY TIDAK boleh menggunakan kunci rahasia default/contoh! Buat kunci baru acak (misal: openssl rand -hex 32).".to_string());
        }

        let dev_tenant_id = get_env_val("DEV_TENANT_ID")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);

        let dev_user_id = get_env_val("DEV_TENANT_USER_ID")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);

        let cookie_samesite = get_env_val("COOKIE_SAMESITE")
            .unwrap_or_else(|| "strict".to_string())
            .to_lowercase();

        // Secure ditentukan oleh COOKIE_SECURE secara eksplisit (default true di non-dev, false hanya jika APP_ENV=dev).
        let cookie_secure = parse_bool_env(get_env_val("COOKIE_SECURE"), env_mode != "dev");
        let tenant_cookie_cross_site =
            parse_bool_env(get_env_val("TENANT_COOKIE_CROSS_SITE"), false);
        let trust_proxy = parse_bool_env(get_env_val("TRUST_PROXY"), false);
        // TODO: matikan login kata sandi (ALLOW_PASSWORD_LOGIN=false) sebelum
        // pilot produksi setelah izin Admin IT dan MFA Microsoft siap.
        let allow_password_login =
            parse_bool_env(get_env_val("ALLOW_PASSWORD_LOGIN"), env_mode == "dev");

        let voucher_auto_issue_enabled =
            parse_bool_env(get_env_val("VOUCHER_AUTO_ISSUE_ENABLED"), false);
        let demo_mode = parse_bool_env(get_env_val("DEMO_MODE"), false);
        Self::validate_demo_mode(demo_mode, &env_mode)?;

        let simpeg_base_url = get_env_val("SIMPEG_BASE_URL")
            .unwrap_or_else(|| "http://127.0.0.1:5000".to_string())
            .trim_end_matches('/')
            .to_string();
        let simpeg_api_key = get_env_val("SIMPEG_API_KEY").unwrap_or_default();
        let simpeg_enabled = parse_bool_env(get_env_val("SIMPEG_ENABLED"), false);
        let simpeg_fail_open = parse_bool_env(get_env_val("SIMPEG_FAIL_OPEN"), true);
        let simpeg_timeout_secs = get_env_val("SIMPEG_TIMEOUT_SECS")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(10)
            .clamp(1, 120);
        let simpeg_retry_count = get_env_val("SIMPEG_RETRY_COUNT")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1)
            .min(5);

        // Default HARUS dry_run. `MAIL_DRIVER` dipertahankan sebagai alias kompatibilitas.
        let mail_provider = get_env_val("MAIL_PROVIDER")
            .or_else(|| get_env_val("MAIL_DRIVER"))
            .unwrap_or_else(|| "dry_run".to_string())
            .to_lowercase();

        let filter_placeholder = |v: Option<String>| -> Option<String> {
            v.map(|s| s.trim().to_string()).filter(|s| {
                !s.is_empty()
                    && !s.starts_with("your-azure-")
                    && !s.eq_ignore_ascii_case("changeme")
            })
        };

        let graph_tenant_id = filter_placeholder(get_env_val("GRAPH_TENANT_ID"));
        let graph_client_id = filter_placeholder(get_env_val("GRAPH_CLIENT_ID"));
        let graph_client_secret = filter_placeholder(get_env_val("GRAPH_CLIENT_SECRET"));
        let mail_sender = get_env_val("MAIL_SENDER")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                // Kompatibilitas: MAIL_FROM boleh berformat `Nama <email@domain>`.
                get_env_val("MAIL_FROM").and_then(|raw| {
                    let candidate = raw
                        .split('<')
                        .nth(1)
                        .and_then(|s| s.split('>').next())
                        .unwrap_or(raw.as_str())
                        .trim()
                        .to_string();
                    is_valid_email(&candidate).then_some(candidate)
                })
            });
        let mail_sender_name =
            get_env_val("MAIL_SENDER_NAME").unwrap_or_else(|| "Voucher Kantin UPITRA".to_string());

        let mail_rate_per_minute = get_env_val("MAIL_RATE_PER_MINUTE")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(20)
            .clamp(1, 600);
        let mail_max_attempts = get_env_val("MAIL_MAX_ATTEMPTS")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(5)
            .clamp(1, 20);
        let mail_dry_run_log = parse_bool_env(get_env_val("MAIL_DRY_RUN_LOG"), true);
        let mail_helpdesk_contact = get_env_val("MAIL_HELPDESK_CONTACT")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mail_test_allowed_domains: Vec<String> = get_env_val("MAIL_TEST_ALLOWED_DOMAINS")
            .unwrap_or_default()
            .split(',')
            .map(|d| d.trim().trim_start_matches('@').to_lowercase())
            .filter(|d| !d.is_empty())
            .collect();
        let mail_outbox_retention_days = get_env_val("MAIL_OUTBOX_RETENTION_DAYS")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(30)
            .clamp(1, 3650);
        let mail_save_to_sent_items = parse_bool_env(get_env_val("MAIL_SAVE_TO_SENT_ITEMS"), false);

        let smtp_host = get_env_val("SMTP_HOST");
        let smtp_port = get_env_val("SMTP_PORT")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1025);
        let smtp_user = get_env_val("SMTP_USER");
        let smtp_pass = get_env_val("SMTP_PASS");

        let ms_tenant_id = filter_placeholder(get_env_val("MS_TENANT_ID"));
        let ms_client_id = filter_placeholder(get_env_val("MS_CLIENT_ID"));
        let ms_client_secret = filter_placeholder(get_env_val("MS_CLIENT_SECRET"));
        let ms_redirect_uri = filter_placeholder(get_env_val("MS_REDIRECT_URI"));
        let ms_mail_from = get_env_val("MS_MAIL_FROM");

        let cfg = Config {
            env: env_mode,
            addr,
            database_url,
            qr_key: qr_str.into_bytes(),
            short_key: short_str.into_bytes(),
            dev_tenant_id,
            dev_user_id,
            cookie_samesite,
            cookie_secure,
            tenant_cookie_cross_site,
            trust_proxy,
            allow_password_login,
            voucher_auto_issue_enabled,
            demo_mode,
            simpeg_base_url,
            simpeg_api_key,
            simpeg_enabled,
            simpeg_fail_open,
            simpeg_timeout_secs,
            simpeg_retry_count,
            mail_provider,
            mail_sender,
            mail_sender_name,
            graph_tenant_id,
            graph_client_id,
            graph_client_secret,
            mail_rate_per_minute,
            mail_max_attempts,
            mail_dry_run_log,
            mail_helpdesk_contact,
            mail_test_allowed_domains,
            mail_outbox_retention_days,
            mail_save_to_sent_items,
            smtp_host,
            smtp_port,
            smtp_user,
            smtp_pass,
            ms_tenant_id,
            ms_client_id,
            ms_client_secret,
            ms_redirect_uri,
            ms_mail_from,
        };

        cfg.validate_cookie_samesite()?;
        if !cfg.is_mock_mail_mode() {
            cfg.validate_mail_config()?;
        }
        Ok(cfg)
    }
}

/// Konfigurasi minimal untuk unit test. Hanya tersedia saat `cfg(test)` agar
/// modul lain (mis. cookies/csrf) dapat menguji aturan tanpa membaca `.env`.
#[cfg(test)]
pub(crate) fn test_config_for_env(env: &str) -> Config {
    Config {
        env: env.to_string(),
        addr: "127.0.0.1:8080".to_string(),
        database_url: "postgres://localhost/test".to_string(),
        qr_key: vec![0; 32],
        short_key: vec![0; 32],
        dev_tenant_id: 1,
        dev_user_id: 1,
        cookie_samesite: "strict".to_string(),
        cookie_secure: env != "dev",
        tenant_cookie_cross_site: false,
        trust_proxy: false,
        allow_password_login: env == "dev",
        voucher_auto_issue_enabled: false,
        demo_mode: false,
        simpeg_base_url: "http://127.0.0.1:5000".to_string(),
        simpeg_api_key: String::new(),
        simpeg_enabled: false,
        simpeg_fail_open: true,
        simpeg_timeout_secs: 10,
        simpeg_retry_count: 1,
        mail_provider: "dry_run".to_string(),
        mail_sender: None,
        mail_sender_name: "Voucher Kantin UPITRA".to_string(),
        graph_tenant_id: None,
        graph_client_id: None,
        graph_client_secret: None,
        mail_rate_per_minute: 20,
        mail_max_attempts: 5,
        mail_dry_run_log: true,
        mail_helpdesk_contact: None,
        mail_test_allowed_domains: vec![],
        mail_outbox_retention_days: 30,
        mail_save_to_sent_items: false,
        smtp_host: Some("localhost".to_string()),
        smtp_port: 1025,
        smtp_user: None,
        smtp_pass: None,
        ms_tenant_id: None,
        ms_client_id: None,
        ms_client_secret: None,
        ms_redirect_uri: None,
        ms_mail_from: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_test_cfg() -> Config {
        test_config_for_env("dev")
    }

    #[test]
    fn test_validate_mail_config_graph_rejects_incomplete() {
        let mut cfg = base_test_cfg();
        cfg.mail_provider = "graph".to_string();
        let err = cfg.validate_mail_config().unwrap_err();
        assert!(err.contains("GRAPH_TENANT_ID"));
        assert!(err.contains("MAIL_SENDER"));
        assert!(err.contains("menolak"));

        cfg.graph_tenant_id = Some("tid".to_string());
        cfg.graph_client_id = Some("cid".to_string());
        cfg.graph_client_secret = Some("secret".to_string());
        cfg.mail_sender = Some("bukan-email".to_string());
        assert!(cfg.validate_mail_config().is_err());

        cfg.mail_sender = Some("voucher@upitra.ac.id".to_string());
        assert!(cfg.validate_mail_config().is_ok());
    }

    #[test]
    fn test_validate_mail_config_smtp_local_only() {
        let mut cfg = base_test_cfg();
        cfg.mail_provider = "smtp".to_string();
        cfg.smtp_host = Some("127.0.0.1".to_string());
        assert!(cfg.validate_mail_config().is_ok());

        cfg.smtp_host = Some("smtp.office365.com".to_string());
        let err = cfg.validate_mail_config().unwrap_err();
        assert!(err.contains("host lokal"));
    }

    #[test]
    fn test_config_debug_masks_secrets() {
        let mut cfg = base_test_cfg();
        cfg.graph_client_secret = Some("super-secret-value-123".to_string());
        cfg.simpeg_api_key = "simpeg-secret-key-456".to_string();
        let dbg = format!("{:?}", cfg);
        assert!(!dbg.contains("super-secret-value-123"));
        assert!(!dbg.contains("simpeg-secret-key-456"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn test_is_mock_mail_mode_rules() {
        let mut cfg = base_test_cfg();
        cfg.env = "dev".to_string();
        cfg.graph_client_id = None;
        assert!(cfg.is_mock_mail_mode());

        cfg.env = "prod".to_string();
        cfg.graph_client_id = None;
        assert!(cfg.is_mock_mail_mode());

        cfg.graph_client_id = Some("cid".to_string());
        assert!(!cfg.is_mock_mail_mode());

        cfg.mail_provider = "graph".to_string();
        cfg.graph_client_id = None;
        assert!(!cfg.is_mock_mail_mode());

        cfg.env = "dev".to_string();
        assert!(!cfg.is_mock_mail_mode());
    }

    #[test]
    fn test_validate_cookie_samesite() {
        let mut cfg = base_test_cfg();
        assert_eq!(cfg.cookie_samesite, "strict");
        assert!(cfg.validate_cookie_samesite().is_ok());

        cfg.cookie_samesite = "lax".to_string();
        assert!(cfg.validate_cookie_samesite().is_ok());

        cfg.cookie_samesite = "none".to_string();
        assert!(cfg.validate_cookie_samesite().is_err());

        cfg.cookie_samesite = "invalid".to_string();
        assert!(cfg.validate_cookie_samesite().is_err());
    }

    #[test]
    fn test_app_env_defaults_to_prod_and_sso_requires_tenant_id() {
        assert_eq!(Config::resolve_env_mode(None), "prod");
        assert_eq!(Config::resolve_env_mode(Some("   ".to_string())), "prod");
        assert_eq!(Config::resolve_env_mode(Some("dev".to_string())), "dev");

        let mut cfg = base_test_cfg();
        assert!(!cfg.is_ms_sso_enabled());
        cfg.ms_tenant_id = Some("common".to_string());
        cfg.ms_client_id = Some("cid".to_string());
        cfg.ms_client_secret = Some("secret".to_string());
        cfg.ms_redirect_uri = Some("https://voucher.upitra.ac.id/auth/microsoft/callback".to_string());
        assert!(!cfg.is_ms_sso_enabled());

        cfg.ms_tenant_id = Some("11111111-2222-3333-4444-555555555555".to_string());
        assert!(cfg.is_ms_sso_enabled());
        assert!(!cfg.trust_proxy);
    }

    #[test]
    fn test_demo_mode_rejected_outside_dev() {
        assert!(Config::validate_demo_mode(false, "prod").is_ok());
        assert!(Config::validate_demo_mode(false, "dev").is_ok());
        assert!(Config::validate_demo_mode(true, "dev").is_ok());
        assert!(Config::validate_demo_mode(true, "prod").is_err());
        assert!(Config::validate_demo_mode(true, "staging").is_err());
    }
}
