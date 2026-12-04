//! Aturan tunggal atribut cookie sesi (admin_sess, finance_sess, tenant_sess).
//!
//! - Dev (`APP_ENV=dev`): cookie tidak memakai Secure.
//! - Non-dev: Secure default aktif. `COOKIE_SECURE=false` hanya untuk pilot
//!   `http://IP-KAMPUS` di jaringan kampus tertutup (kurang aman).
//! - `tenant_sess` di dev selalu `SameSite=Lax`; di non-dev mengikuti
//!   `COOKIE_SAMESITE`, atau `SameSite=None;Secure` bila
//!   `TENANT_COOKIE_CROSS_SITE=true` (frontend & backend beda domain).

use axum_extra::extract::cookie::{Cookie, SameSite};
use time::Duration;

use crate::config::Config;

pub const TENANT_COOKIE: &str = "tenant_sess";

pub fn parse_same_site(val: &str) -> SameSite {
    if val.eq_ignore_ascii_case("lax") {
        SameSite::Lax
    } else {
        SameSite::Strict
    }
}

pub fn is_dev(config: &Config) -> bool {
    config.env == "dev"
}

/// Secure untuk cookie sesi admin/finance/tenant. Dev selalu tanpa Secure;
/// non-dev memakai `COOKIE_SECURE` (default true).
pub fn session_cookie_secure(config: &Config) -> bool {
    if is_dev(config) {
        false
    } else {
        config.cookie_secure.unwrap_or(true)
    }
}

pub fn session_cookie_same_site(config: &Config) -> SameSite {
    parse_same_site(&config.cookie_samesite)
}

/// SameSite untuk tenant_sess. Karena `SameSite=None` wajib disertai Secure,
/// mode cross-site memaksa Secure walau `COOKIE_SECURE=false`.
pub fn tenant_cookie_same_site(config: &Config) -> SameSite {
    if is_dev(config) {
        SameSite::Lax
    } else if config.tenant_cookie_cross_site {
        SameSite::None
    } else {
        session_cookie_same_site(config)
    }
}

pub fn tenant_cookie_secure(config: &Config) -> bool {
    if !is_dev(config) && config.tenant_cookie_cross_site {
        true
    } else {
        session_cookie_secure(config)
    }
}

pub fn build_tenant_session_cookie<'c>(config: &Config, token: String) -> Cookie<'c> {
    Cookie::build((TENANT_COOKIE, token))
        .path("/")
        .http_only(true)
        .max_age(Duration::days(30))
        .same_site(tenant_cookie_same_site(config))
        .secure(tenant_cookie_secure(config))
        .build()
}

/// Cookie hapus harus memakai atribut yang sama dengan cookie yang dibuat agar
/// browser benar-benar menghapusnya.
pub fn clear_tenant_session_cookie<'c>(config: &Config) -> Cookie<'c> {
    Cookie::build((TENANT_COOKIE, ""))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(-1))
        .same_site(tenant_cookie_same_site(config))
        .secure(tenant_cookie_secure(config))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config_for_env;

    #[test]
    fn test_tenant_cookie_dev_lax_and_insecure() {
        let cfg = test_config_for_env("dev");
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("Path=/"));
        assert!(cookie.contains("Max-Age=2592000"));
        assert!(cookie.contains("SameSite=Lax"));
        assert!(!cookie.contains("Secure"));
    }

    #[test]
    fn test_tenant_cookie_non_dev_uses_configured_samesite_and_secure() {
        let mut cfg = test_config_for_env("prod");
        cfg.cookie_samesite = "lax".to_string();
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(cookie.contains("SameSite=Lax"));
        assert!(cookie.contains("Secure"));

        cfg.cookie_samesite = "strict".to_string();
        let strict_cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(strict_cookie.contains("SameSite=Strict"));
        assert!(strict_cookie.contains("Secure"));
    }

    #[test]
    fn test_tenant_cookie_cross_site_forces_none_and_secure() {
        let mut cfg = test_config_for_env("prod");
        cfg.tenant_cookie_cross_site = true;
        cfg.cookie_secure = Some(false);
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(cookie.contains("SameSite=None"));
        assert!(cookie.contains("Secure"));
    }

    #[test]
    fn test_cookie_secure_false_in_non_dev_disables_secure() {
        let mut cfg = test_config_for_env("prod");
        cfg.cookie_secure = Some(false);
        assert!(!tenant_cookie_secure(&cfg));
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(!cookie.contains("Secure"));
    }

    #[test]
    fn test_clear_tenant_cookie_matches_created_attributes() {
        let mut cfg = test_config_for_env("prod");
        cfg.cookie_samesite = "lax".to_string();
        cfg.cookie_secure = Some(false);
        let created = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        let cleared = clear_tenant_session_cookie(&cfg).to_string();

        for attr in ["Path=/", "HttpOnly", "SameSite=Lax"] {
            assert!(created.contains(attr), "created hilang {attr}");
            assert!(cleared.contains(attr), "clear hilang {attr}");
        }
        assert!(!created.contains("Secure"));
        assert!(!cleared.contains("Secure"));
        assert!(cleared.contains("Max-Age=-1"));
        assert!(cleared.starts_with("tenant_sess=;"));
    }

    #[test]
    fn test_dev_ignores_cookie_secure_true() {
        let mut cfg = test_config_for_env("dev");
        cfg.cookie_secure = Some(true);
        assert!(!session_cookie_secure(&cfg));
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(!cookie.contains("Secure"));
    }
}
