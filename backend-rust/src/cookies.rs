//! Aturan tunggal atribut cookie sesi (admin_sess, finance_sess, tenant_sess).
//!
//! - Aplikasi dan frontend berjalan satu origin: tidak pernah memakai `SameSite=None`.
//! - `admin_sess` & `finance_sess` memakai `COOKIE_SAMESITE` (`strict` atau `lax`, default `strict`).
//! - `tenant_sess` memakai `SameSite=Lax` agar sesi kasir stabil di satu origin tanpa celah CSRF lintas situs.
//! - Atribut `Secure` ditentukan secara eksplisit dari `config.cookie_secure`
//!   (bukan diabaikan oleh `env == "dev"`).

use axum_extra::extract::cookie::{Cookie, SameSite};
use time::Duration;

use crate::config::Config;

pub const TENANT_COOKIE: &str = "tenant_sess";
pub const DEVICE_COOKIE: &str = "device_sess";

pub fn parse_same_site(val: &str) -> SameSite {
    if val.eq_ignore_ascii_case("lax") {
        SameSite::Lax
    } else {
        SameSite::Strict
    }
}

pub fn session_cookie_secure(config: &Config) -> bool {
    config.cookie_secure
}

pub fn session_cookie_same_site(config: &Config) -> SameSite {
    parse_same_site(&config.cookie_samesite)
}

/// Mode satu-origin: `tenant_sess` memakai `SameSite=Lax` (atau sesuai `COOKIE_SAMESITE`), tidak pernah `SameSite=None`.
pub fn tenant_cookie_same_site(_config: &Config) -> SameSite {
    SameSite::Lax
}

pub fn tenant_cookie_secure(config: &Config) -> bool {
    config.cookie_secure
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

pub fn build_device_session_cookie<'c>(config: &Config, token: String) -> Cookie<'c> {
    Cookie::build((DEVICE_COOKIE, token))
        .path("/")
        .http_only(true)
        .max_age(Duration::days(30))
        .same_site(tenant_cookie_same_site(config))
        .secure(tenant_cookie_secure(config))
        .build()
}

pub fn clear_device_session_cookie<'c>(config: &Config) -> Cookie<'c> {
    Cookie::build((DEVICE_COOKIE, ""))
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
        assert!(!cookie.contains("SameSite=None"));
    }

    #[test]
    fn test_tenant_cookie_non_dev_uses_lax_and_secure() {
        let cfg = test_config_for_env("prod");
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(cookie.contains("SameSite=Lax"));
        assert!(cookie.contains("Secure"));
        assert!(!cookie.contains("SameSite=None"));
    }

    #[test]
    fn test_tenant_cookie_never_emits_samesite_none() {
        let mut cfg = test_config_for_env("prod");
        cfg.tenant_cookie_cross_site = true;
        cfg.cookie_secure = false;
        let cookie = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        assert!(!cookie.contains("SameSite=None"));
        assert!(cookie.contains("SameSite=Lax"));
        assert!(!cookie.contains("Secure"));
    }

    #[test]
    fn test_explicit_cookie_secure_respected_in_both_prod_and_dev() {
        let mut prod_cfg = test_config_for_env("prod");
        assert!(session_cookie_secure(&prod_cfg));
        prod_cfg.cookie_secure = false;
        assert!(!session_cookie_secure(&prod_cfg));
        assert!(!tenant_cookie_secure(&prod_cfg));

        let mut dev_cfg = test_config_for_env("dev");
        assert!(!session_cookie_secure(&dev_cfg));
        dev_cfg.cookie_secure = true;
        assert!(session_cookie_secure(&dev_cfg));
        assert!(build_tenant_session_cookie(&dev_cfg, "tok".to_string())
            .to_string()
            .contains("Secure"));
    }

    #[test]
    fn test_clear_tenant_cookie_matches_created_attributes() {
        let mut cfg = test_config_for_env("prod");
        cfg.cookie_samesite = "lax".to_string();
        cfg.cookie_secure = true;
        let created = build_tenant_session_cookie(&cfg, "tok".to_string()).to_string();
        let cleared = clear_tenant_session_cookie(&cfg).to_string();

        for attr in ["Path=/", "HttpOnly", "SameSite=Lax", "Secure"] {
            assert!(created.contains(attr), "created hilang {attr}");
            assert!(cleared.contains(attr), "clear hilang {attr}");
        }
        assert!(cleared.contains("Max-Age=-1"));
        assert!(cleared.starts_with("tenant_sess=;"));
    }
}
