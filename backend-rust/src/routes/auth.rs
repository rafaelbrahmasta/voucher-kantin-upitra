use axum::extract::{ConnectInfo, Extension, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use time::Duration;

use crate::crypto::{self, AdminSession, AdminSessionDecodeError};
use crate::AppState;
pub const SESSION_MAX_AGE_SECONDS: i64 = 900; // 15 * 60 detik batas tidak aktif
const ABSOLUTE_MAX_SECS: i64 = 8 * 3600;
const OAUTH_STATE_COOKIE: &str = "oauth_state";
const OAUTH_VERIFIER_COOKIE: &str = "pkce_verifier";
const OAUTH_NONCE_COOKIE: &str = "oauth_nonce";

/// Helper: buat cookie sesi admin/finance (HttpOnly, SameSite=Strict/Lax, Secure hanya non-dev, Max-Age dibatasi sisa waktu)
fn make_auth_cookie<'c>(
    name: &'c str,
    value: String,
    is_https: bool,
    same_site: SameSite,
    max_age_secs: i64,
) -> Cookie<'c> {
    Cookie::build((name, value))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(max_age_secs.max(0)))
        .same_site(same_site)
        .secure(is_https)
        .build()
}

fn build_initial_session_cookie<'c>(
    config: &crate::config::Config,
    cookie_name: &'c str,
    sess: &AdminSession,
    now_unix: i64,
) -> Cookie<'c> {
    let abs_exp_unix = now_unix + ABSOLUTE_MAX_SECS;
    let exp_unix = (now_unix + SESSION_MAX_AGE_SECONDS).min(abs_exp_unix);
    let token = crypto::encode_admin_session_with_abs(&config.qr_key, sess, exp_unix, abs_exp_unix);
    let secure = crate::cookies::session_cookie_secure(config);
    let same_site = crate::cookies::session_cookie_same_site(config);
    make_auth_cookie(cookie_name, token, secure, same_site, exp_unix - now_unix)
}

fn is_polling_request(req: &axum::extract::Request) -> bool {
    if req.method() != axum::http::Method::GET {
        return false;
    }
    let raw_path = req
        .extensions()
        .get::<axum::extract::OriginalUri>()
        .map(|u| u.0.path())
        .unwrap_or_else(|| req.uri().path());
    let path = raw_path.trim_end_matches('/');
    matches!(
        path,
        "/api/admin/summary"
            | "/api/employees/summary"
            | "/api/admin/staff"
            | "/api/finance/summary"
            | "/api/finance/payouts"
            | "/api/auth/me"
    )
}

fn attach_sliding_cookie(
    headers: &mut axum::http::HeaderMap,
    config: &crate::config::Config,
    cookie_name: &str,
    decoded: &crypto::DecodedAdminSession,
    now_unix: i64,
) {
    let new_exp_unix = (now_unix + SESSION_MAX_AGE_SECONDS).min(decoded.abs_exp_unix);
    let max_age_secs = (new_exp_unix - now_unix).max(0);
    let token = crypto::encode_admin_session_with_abs(
        &config.qr_key,
        &decoded.session,
        new_exp_unix,
        decoded.abs_exp_unix,
    );
    let secure = crate::cookies::session_cookie_secure(config);
    let same_site = crate::cookies::session_cookie_same_site(config);
    let cookie = make_auth_cookie(cookie_name, token, secure, same_site, max_age_secs);
    if let Ok(val) = axum::http::HeaderValue::from_str(&cookie.to_string()) {
        headers.append(axum::http::header::SET_COOKIE, val);
    }
}

fn make_clear_cookie<'c>(name: &'c str, is_https: bool, same_site: SameSite) -> Cookie<'c> {
    Cookie::build((name, ""))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(-1))
        .same_site(same_site)
        .secure(is_https)
        .build()
}

fn make_oauth_state_cookie<'c>(value: String, is_https: bool) -> Cookie<'c> {
    Cookie::build((OAUTH_STATE_COOKIE, value))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(600))
        .same_site(SameSite::Lax)
        .secure(is_https)
        .build()
}

fn make_clear_oauth_state_cookie<'c>(is_https: bool) -> Cookie<'c> {
    Cookie::build((OAUTH_STATE_COOKIE, ""))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(-1))
        .same_site(SameSite::Lax)
        .secure(is_https)
        .build()
}

fn make_pkce_verifier_cookie<'c>(value: String, is_https: bool) -> Cookie<'c> {
    Cookie::build((OAUTH_VERIFIER_COOKIE, value))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(600))
        .same_site(SameSite::Lax)
        .secure(is_https)
        .build()
}

fn make_clear_pkce_verifier_cookie<'c>(is_https: bool) -> Cookie<'c> {
    Cookie::build((OAUTH_VERIFIER_COOKIE, ""))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(-1))
        .same_site(SameSite::Lax)
        .secure(is_https)
        .build()
}

fn make_oauth_nonce_cookie<'c>(value: String, is_https: bool) -> Cookie<'c> {
    Cookie::build((OAUTH_NONCE_COOKIE, value))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(600))
        .same_site(SameSite::Lax)
        .secure(is_https)
        .build()
}

fn make_clear_oauth_nonce_cookie<'c>(is_https: bool) -> Cookie<'c> {
    Cookie::build((OAUTH_NONCE_COOKIE, ""))
        .path("/")
        .http_only(true)
        .max_age(Duration::seconds(-1))
        .same_site(SameSite::Lax)
        .secure(is_https)
        .build()
}

fn clear_ms_oauth_cookies(jar: CookieJar, is_https: bool) -> CookieJar {
    jar.add(make_clear_oauth_state_cookie(is_https))
        .add(make_clear_pkce_verifier_cookie(is_https))
        .add(make_clear_oauth_nonce_cookie(is_https))
}

const ADMIN_COOKIE: &str = "admin_sess";
const FINANCE_COOKIE: &str = "finance_sess";
const TENANT_COOKIE: &str = "tenant_sess";

pub fn verify_session_against_db_state(
    sess: &AdminSession,
    db_state: Option<&crate::db::AuthUserState>,
    allowed_roles: &[&str],
) -> Option<crate::db::AuthUserState> {
    let user = db_state?;
    if !user.is_active {
        return None;
    }
    if user.session_version != sess.session_version {
        return None;
    }
    if user.role != sess.role || !allowed_roles.contains(&user.role.as_str()) {
        return None;
    }
    Some(user.clone())
}

#[derive(Serialize)]
pub struct AuthMeResponse {
    pub authenticated: bool,
    pub role: String,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(rename = "userId", skip_serializing_if = "Option::is_none")]
    pub user_id: Option<i64>,
    #[serde(rename = "tenantId", skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall: Option<String>,
}

pub async fn handle_auth_me(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Json<AuthMeResponse> {
    let now_unix = Utc::now().timestamp();

    // 1. Cek Admin Sesi + validasi ulang DB (is_active, role, session_version)
    if let Some(cookie) = jar.get(ADMIN_COOKIE) {
        if let Some(sess) =
            crypto::decode_admin_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(db_state) = crate::db::get_auth_user_state(&state.pool, sess.user_id).await {
                if let Some(u) =
                    verify_session_against_db_state(&sess, db_state.as_ref(), &["admin"])
                {
                    return Json(AuthMeResponse {
                        authenticated: true,
                        role: "admin".to_string(),
                        display_name: Some(u.display_name),
                        user_id: Some(u.id),
                        tenant_id: None,
                        stall: None,
                    });
                }
            }
        }
    }

    // 2. Cek Finance Sesi + validasi ulang DB (is_active, role, session_version)
    if let Some(cookie) = jar.get(FINANCE_COOKIE) {
        if let Some(sess) =
            crypto::decode_admin_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(db_state) = crate::db::get_auth_user_state(&state.pool, sess.user_id).await {
                if let Some(u) =
                    verify_session_against_db_state(&sess, db_state.as_ref(), &["finance"])
                {
                    return Json(AuthMeResponse {
                        authenticated: true,
                        role: "finance".to_string(),
                        display_name: Some(u.display_name),
                        user_id: Some(u.id),
                        tenant_id: None,
                        stall: None,
                    });
                }
            }
        }
    }

    // 3. Cek Tenant Sesi
    if let Some(cookie) = jar.get(TENANT_COOKIE) {
        if let Some(sess) =
            crypto::decode_tenant_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(true) =
                crate::db::is_session_valid(&state.pool, sess.tenant_id, sess.version).await
            {
                let tenant_name = match crate::db::get_tenant(&state.pool, sess.tenant_id).await {
                    Ok(Some(t)) => t.name,
                    _ => "Stan Kantin".to_string(),
                };
                return Json(AuthMeResponse {
                    authenticated: true,
                    role: "tenant".to_string(),
                    display_name: Some(tenant_name.clone()),
                    user_id: None,
                    tenant_id: Some(sess.tenant_id),
                    stall: Some(tenant_name),
                });
            }
        }
    }

    Json(AuthMeResponse {
        authenticated: false,
        role: String::new(),
        display_name: None,
        user_id: None,
        tenant_id: None,
        stall: None,
    })
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub role: String,
    pub email: Option<String>,
    pub password: Option<String>,
}

#[derive(Serialize)]
pub struct LoginResponse {
    pub ok: bool,
    pub role: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub async fn handle_auth_login(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<LoginRequest>,
) -> Result<(CookieJar, Json<LoginResponse>), (StatusCode, Json<LoginResponse>)> {
    let role = payload.role.as_str();
    if role != "admin" && role != "finance" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(LoginResponse {
                ok: false,
                role: payload.role,
                display_name: String::new(),
                error: Some("Peran harus 'admin' atau 'finance'".to_string()),
            }),
        ));
    }

    // TODO: matikan login kata sandi (ALLOW_PASSWORD_LOGIN=false) sebelum pilot
    // produksi setelah izin Admin IT dan MFA Microsoft siap. Saat nonaktif kami
    // menolak lebih awal tanpa menyentuh verifikasi password/lockout.
    if !state.config.allow_password_login {
        return Err((
            StatusCode::FORBIDDEN,
            Json(LoginResponse {
                ok: false,
                role: payload.role,
                display_name: String::new(),
                error: Some(
                    "Login dengan kata sandi dinonaktifkan demi keamanan. Silakan masuk menggunakan Microsoft SSO (akun UPITRA)."
                        .to_string(),
                ),
            }),
        ));
    }

    let identifier = payload.email.as_deref().unwrap_or("").trim();
    // Password tidak di-trim agar karakter spasi yang disengaja tetap diverifikasi apa adanya.
    let password = payload.password.as_deref().unwrap_or("");

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let mut rate_keys = vec![format!("ip:{}", client_ip)];
    if !identifier.is_empty() {
        rate_keys.push(format!("acct:{}", identifier.to_ascii_lowercase()));
    }
    if state.rate_limiter_login.is_any_blocked(&rate_keys).await {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(LoginResponse {
                ok: false,
                role: payload.role,
                display_name: String::new(),
                error: Some(
                    "Terlalu banyak percobaan login salah. Silakan tunggu 1 menit.".to_string(),
                ),
            }),
        ));
    }

    // Verifikasi kredensial ke database
    let user = match crate::db::verify_user_login(&state.pool, role, identifier, password).await {
        Ok(u) => {
            state.rate_limiter_login.reset_keys(&rate_keys).await;
            u
        }
        Err(err) => {
            state.rate_limiter_login.record_failure_keys(&rate_keys).await;
            if let crate::db::LoginError::NewlyLocked { user_id } = &err {
                let _ = crate::db::write_audit_log(
                    &state.pool,
                    Some(*user_id),
                    "LOGIN_LOCKED",
                    None,
                    serde_json::json!({}),
                    None,
                    Some(&client_ip),
                )
                .await;
            }
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(LoginResponse {
                    ok: false,
                    role: payload.role,
                    display_name: String::new(),
                    error: Some(err.to_string()),
                }),
            ));
        }
    };

    let now_unix = Utc::now().timestamp();
    let cookie_name = if role == "admin" {
        ADMIN_COOKIE
    } else {
        FINANCE_COOKIE
    };
    let opposing_cookie = if role == "admin" {
        FINANCE_COOKIE
    } else {
        ADMIN_COOKIE
    };

    let sess = AdminSession {
        user_id: user.id,
        display_name: user.display_name.clone(),
        role: role.to_string(),
        session_version: user.session_version,
    };

    let secure = crate::cookies::session_cookie_secure(&state.config);
    let same_site = crate::cookies::session_cookie_same_site(&state.config);
    let updated_jar = jar
        .add(build_initial_session_cookie(
            &state.config,
            cookie_name,
            &sess,
            now_unix,
        ))
        .add(make_clear_cookie(opposing_cookie, secure, same_site));

    Ok((
        updated_jar,
        Json(LoginResponse {
            ok: true,
            role: payload.role,
            display_name: user.display_name,
            error: None,
        }),
    ))
}

async fn run_with_sliding_session(
    state: &AppState,
    cookie_name: &str,
    decoded: &crypto::DecodedAdminSession,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let skip_renew = is_polling_request(&req);
    let mut res = next.run(req).await;
    if !skip_renew && res.status() != StatusCode::UNAUTHORIZED {
        let renew_now = Utc::now().timestamp();
        attach_sliding_cookie(
            res.headers_mut(),
            &state.config,
            cookie_name,
            decoded,
            renew_now,
        );
    }
    res
}

fn unauthorized_json(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": msg })),
    )
}

pub async fn admin_auth_middleware(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    if let Some(cookie) = jar.get(ADMIN_COOKIE) {
        match crypto::decode_admin_session_checked(&state.config.qr_key, cookie.value(), now_unix) {
            Ok(mut decoded) if decoded.session.role == "admin" => {
                let db_state =
                    match crate::db::get_auth_user_state(&state.pool, decoded.session.user_id).await
                    {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::error!(
                                "Gagal memverifikasi status user admin di database: {}",
                                e
                            );
                            return Err(unauthorized_json(
                                "Sesi tidak dapat diverifikasi saat ini. Silakan login kembali.",
                            ));
                        }
                    };
                if let Some(u) =
                    verify_session_against_db_state(&decoded.session, db_state.as_ref(), &["admin"])
                {
                    decoded.session.display_name = u.display_name;
                    return Ok(
                        run_with_sliding_session(&state, ADMIN_COOKIE, &decoded, req, next).await,
                    );
                }
                return Err(unauthorized_json(
                    "Sesi Admin tidak lagi aktif atau telah dicabut. Silakan login kembali.",
                ));
            }
            Err(AdminSessionDecodeError::Expired) => {
                return Err(unauthorized_json(
                    "Sesi Admin telah kedaluwarsa karena tidak aktif lebih dari 15 menit. Silakan login kembali.",
                ));
            }
            _ => {}
        }
    }

    Err(unauthorized_json(
        "Akses ditolak: Anda harus login sebagai Admin Super IT terlebih dahulu.",
    ))
}

pub async fn finance_auth_middleware(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let mut saw_expired = false;

    for (cookie_name, allowed_roles) in [
        (FINANCE_COOKIE, ["finance", "admin"]),
        (ADMIN_COOKIE, ["admin", "finance"]),
    ] {
        if let Some(cookie) = jar.get(cookie_name) {
            match crypto::decode_admin_session_checked(&state.config.qr_key, cookie.value(), now_unix)
            {
                Ok(mut decoded) if allowed_roles.contains(&decoded.session.role.as_str()) => {
                    let db_state = match crate::db::get_auth_user_state(
                        &state.pool,
                        decoded.session.user_id,
                    )
                    .await
                    {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::error!(
                                "Gagal memverifikasi status user keuangan di database: {}",
                                e
                            );
                            return Err(unauthorized_json(
                                "Sesi tidak dapat diverifikasi saat ini. Silakan login kembali.",
                            ));
                        }
                    };
                    if let Some(u) = verify_session_against_db_state(
                        &decoded.session,
                        db_state.as_ref(),
                        &allowed_roles,
                    ) {
                        decoded.session.display_name = u.display_name;
                        return Ok(run_with_sliding_session(
                            &state,
                            cookie_name,
                            &decoded,
                            req,
                            next,
                        )
                        .await);
                    }
                    return Err(unauthorized_json(
                        "Sesi Biro Keuangan tidak lagi aktif atau telah dicabut. Silakan login kembali.",
                    ));
                }
                Err(AdminSessionDecodeError::Expired) => saw_expired = true,
                _ => {}
            }
        }
    }

    if saw_expired {
        return Err(unauthorized_json(
            "Sesi Biro Keuangan telah kedaluwarsa karena tidak aktif lebih dari 15 menit. Silakan login kembali.",
        ));
    }

    Err(unauthorized_json(
        "Akses ditolak: Anda harus login sebagai Biro Keuangan atau Admin Super IT.",
    ))
}

/// Middleware ketat khusus manajemen akun Finance: HANYA role `finance` (tidak mengizinkan `admin`).
pub async fn strict_finance_auth_middleware(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    if let Some(cookie) = jar.get(FINANCE_COOKIE) {
        match crypto::decode_admin_session_checked(&state.config.qr_key, cookie.value(), now_unix) {
            Ok(mut decoded) if decoded.session.role == "finance" => {
                let db_state = match crate::db::get_auth_user_state(
                    &state.pool,
                    decoded.session.user_id,
                )
                .await
                {
                    Ok(s) => s,
                    Err(e) => {
                        tracing::error!(
                            "Gagal memverifikasi status user finance di database: {}",
                            e
                        );
                        return Err(unauthorized_json(
                            "Sesi tidak dapat diverifikasi saat ini. Silakan login kembali.",
                        ));
                    }
                };
                if let Some(u) = verify_session_against_db_state(
                    &decoded.session,
                    db_state.as_ref(),
                    &["finance"],
                ) {
                    decoded.session.display_name = u.display_name;
                    return Ok(run_with_sliding_session(
                        &state,
                        FINANCE_COOKIE,
                        &decoded,
                        req,
                        next,
                    )
                    .await);
                }
                return Err(unauthorized_json(
                    "Sesi Biro Keuangan tidak lagi aktif atau telah dicabut. Silakan login kembali.",
                ));
            }
            Err(AdminSessionDecodeError::Expired) => {
                return Err(unauthorized_json(
                    "Sesi Biro Keuangan telah kedaluwarsa karena tidak aktif lebih dari 15 menit. Silakan login kembali.",
                ));
            }
            _ => {}
        }
    }

    // Jika hanya membawa sesi admin tanpa sesi finance, tolak dengan 403 Forbidden.
    if let Some(cookie) = jar.get(ADMIN_COOKIE) {
        if let Ok(decoded) =
            crypto::decode_admin_session_checked(&state.config.qr_key, cookie.value(), now_unix)
        {
            if decoded.session.role == "admin" {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({
                        "error": "Akses ditolak: endpoint ini khusus akun Biro Keuangan."
                    })),
                ));
            }
        }
    }

    Err(unauthorized_json(
        "Akses ditolak: Anda harus login sebagai Biro Keuangan terlebih dahulu.",
    ))
}

pub fn get_strict_finance_user_id(jar: &CookieJar, key: &[u8]) -> Option<i64> {
    get_strict_finance_identity(jar, key).map(|(user_id, _)| user_id)
}

pub fn get_strict_finance_identity(jar: &CookieJar, key: &[u8]) -> Option<(i64, String)> {
    let now_unix = Utc::now().timestamp();
    jar.get(FINANCE_COOKIE)
        .and_then(|c| crypto::decode_admin_session(key, c.value(), now_unix))
        .filter(|s| s.role == "finance")
        .map(|s| (s.user_id, s.display_name))
}

/// Mengembalikan `true` jika permintaan membawa cookie sesi portal yang valid
/// namun bukan role `finance` (misalnya `admin`).
pub fn has_non_finance_portal_session(jar: &CookieJar, key: &[u8]) -> bool {
    let now_unix = Utc::now().timestamp();
    let finance_non_fin = jar
        .get(FINANCE_COOKIE)
        .and_then(|c| crypto::decode_admin_session(key, c.value(), now_unix))
        .is_some_and(|s| s.role != "finance");
    let admin_non_fin = jar
        .get(ADMIN_COOKIE)
        .and_then(|c| crypto::decode_admin_session(key, c.value(), now_unix))
        .is_some_and(|s| s.role != "finance");
    finance_non_fin || admin_non_fin
}

pub async fn handle_auth_logout(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> (CookieJar, Json<serde_json::Value>) {
    let now_unix = Utc::now().timestamp();
    for cookie_name in [ADMIN_COOKIE, FINANCE_COOKIE] {
        if let Some(cookie) = jar.get(cookie_name) {
            if let Some(sess) =
                crypto::decode_admin_session(&state.config.qr_key, cookie.value(), now_unix)
            {
                let _ = crate::db::bump_user_session_version(&state.pool, sess.user_id).await;
            }
        }
    }
    let secure = crate::cookies::session_cookie_secure(&state.config);
    let same_site = crate::cookies::session_cookie_same_site(&state.config);
    let updated_jar = jar
        .add(make_clear_cookie(ADMIN_COOKIE, secure, same_site))
        .add(make_clear_cookie(FINANCE_COOKIE, secure, same_site));
    (updated_jar, Json(serde_json::json!({ "ok": true })))
}

// ── Microsoft OAuth 2.0 SSO (Admin & Finance) ────────────────────────

fn parse_requested_ms_role(raw: Option<&str>) -> Option<&'static str> {
    match raw.map(str::trim) {
        None | Some("") | Some("finance") => Some("finance"),
        Some("admin") => Some("admin"),
        _ => None,
    }
}

fn parse_ms_state_role(state_val: &str) -> Option<&'static str> {
    let (role_part, nonce_part) = state_val.split_once(':')?;
    if nonce_part.trim().is_empty() {
        return None;
    }
    match role_part {
        "admin" => Some("admin"),
        "finance" => Some("finance"),
        _ => None,
    }
}

fn resolve_ms_redirect_target(
    requested_role: &str,
    db_role: &str,
    ms_email: &str,
) -> Result<&'static str, String> {
    match requested_role {
        "admin" if db_role == "admin" => Ok("/admin"),
        "admin" => Err(format!(
            "Akses ditolak: Akun Microsoft '{}' tidak memiliki izin sebagai Admin Super IT.",
            ms_email
        )),
        "finance" if db_role == "finance" || db_role == "admin" => Ok("/finance"),
        _ => Err(
            "Akses ditolak: Peran akun Anda tidak memiliki izin akses portal yang diminta."
                .to_string(),
        ),
    }
}

fn is_allowed_portal_ms_email(email: &str) -> bool {
    let clean = email.trim().to_ascii_lowercase();
    let Some((_, domain)) = clean.split_once('@') else {
        return false;
    };
    if clean.starts_with('@') || domain == "student.upitra.ac.id" || domain.ends_with(".student.upitra.ac.id") {
        return false;
    }
    domain == "upitra.ac.id"
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedMsIdClaims {
    pub oid: Option<String>,
    pub email: Option<String>,
}

/// Memvalidasi klaim OIDC `id_token` yang diterima langsung lewat back-channel HTTPS
/// dari token endpoint Entra ID tenant-spesifik (`/oauth2/v2.0/token`).
pub fn validate_microsoft_id_token_claims(
    id_token: &str,
    expected_tid: &str,
    expected_client_id: &str,
    expected_nonce: &str,
    now_unix: i64,
) -> Result<VerifiedMsIdClaims, &'static str> {
    use base64::Engine as _;

    let parts: Vec<&str> = id_token.split('.').collect();
    if parts.len() != 3 {
        return Err("Format id_token Microsoft tidak valid.");
    }

    let header_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[0])
        .map_err(|_| "Header id_token tidak valid.")?;
    let header_json: serde_json::Value =
        serde_json::from_slice(&header_bytes).map_err(|_| "Header id_token bukan JSON valid.")?;
    if header_json["alg"].as_str() != Some("RS256") {
        return Err("Algoritma id_token tidak didukung.");
    }

    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| "Payload id_token tidak valid.")?;
    let claims: serde_json::Value = serde_json::from_slice(&payload_bytes)
        .map_err(|_| "Payload id_token bukan JSON valid.")?;

    let tid = claims["tid"].as_str().unwrap_or("");
    if tid.is_empty() || tid != expected_tid {
        return Err("Tenant Microsoft tidak cocok dengan instansi terdaftar.");
    }

    let aud = claims["aud"].as_str().unwrap_or("");
    if aud.is_empty() || aud != expected_client_id {
        return Err("Audiens token Microsoft tidak cocok.");
    }

    let expected_iss = format!("https://login.microsoftonline.com/{}/v2.0", expected_tid);
    let iss = claims["iss"].as_str().unwrap_or("");
    if iss != expected_iss {
        return Err("Issuer token Microsoft tidak valid.");
    }

    let exp = claims["exp"].as_i64().ok_or("Klaim exp token tidak ada.")?;
    if now_unix > exp + 60 {
        return Err("Token Microsoft sudah kedaluwarsa.");
    }
    if let Some(nbf) = claims["nbf"].as_i64() {
        if now_unix + 60 < nbf {
            return Err("Token Microsoft belum berlaku.");
        }
    }

    let token_nonce = claims["nonce"].as_str().unwrap_or("");
    if expected_nonce.is_empty() || token_nonce != expected_nonce {
        return Err("Nonce autentikasi Microsoft tidak cocok.");
    }

    let oid = claims["oid"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let email = claims["email"]
        .as_str()
        .or_else(|| claims["preferred_username"].as_str())
        .or_else(|| claims["upn"].as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    Ok(VerifiedMsIdClaims { oid, email })
}

#[derive(Deserialize)]
pub struct MicrosoftLoginQuery {
    pub role: Option<String>,
}

pub async fn handle_microsoft_login(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<MicrosoftLoginQuery>,
) -> Result<(CookieJar, axum::response::Redirect), (StatusCode, String)> {
    if !state.config.is_ms_sso_enabled() {
        tracing::warn!(
            "Permintaan login Microsoft SSO ditolak karena SSO dinonaktifkan: {:?}",
            state.config.ms_sso_config_issue()
        );
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Login Microsoft SSO saat ini dinonaktifkan karena konfigurasi Entra ID belum lengkap."
                .to_string(),
        ));
    }

    let tenant_id = state.config.ms_tenant_id.as_deref().unwrap();
    let client_id = state.config.ms_client_id.as_deref().unwrap();
    let redirect_uri = state.config.ms_redirect_uri.as_deref().unwrap();

    let role = parse_requested_ms_role(query.role.as_deref()).ok_or((
        StatusCode::BAD_REQUEST,
        "Parameter role login Microsoft tidak valid. Gunakan 'admin' atau 'finance'.".to_string(),
    ))?;
    let state_token = crypto::generate_token();
    let state_param = format!("{}:{}", role, state_token);
    let oidc_nonce = crypto::generate_token();
    let code_verifier = crypto::generate_pkce_verifier();
    let code_challenge = crypto::pkce_s256_challenge(&code_verifier);

    let mut auth_url = match reqwest::Url::parse(&format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/authorize",
        tenant_id
    )) {
        Ok(u) => u,
        Err(e) => {
            tracing::error!("Gagal menyusun URL otorisasi Microsoft: {}", e);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memulai sesi login Microsoft.".to_string(),
            ));
        }
    };

    auth_url
        .query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_mode", "query")
        .append_pair("scope", "openid profile email User.Read")
        .append_pair("state", &state_param)
        .append_pair("nonce", &oidc_nonce)
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "S256");

    let secure = crate::cookies::session_cookie_secure(&state.config);
    let state_cookie = make_oauth_state_cookie(state_param, secure);
    let verifier_cookie = make_pkce_verifier_cookie(code_verifier, secure);
    let nonce_cookie = make_oauth_nonce_cookie(oidc_nonce, secure);

    Ok((
        jar.add(state_cookie).add(verifier_cookie).add(nonce_cookie),
        axum::response::Redirect::temporary(auth_url.as_str()),
    ))
}

#[derive(Deserialize)]
pub struct MicrosoftCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

pub async fn handle_microsoft_callback(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<MicrosoftCallbackQuery>,
    req: axum::extract::Request,
) -> impl IntoResponse {
    let client_ip = crate::net::extract_client_ip(
        req.headers(),
        req.extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0),
        state.config.trust_proxy,
    );
    let secure = crate::cookies::session_cookie_secure(&state.config);
    // Hapus cookie state/nonce/PKCE agar bersifat sekali pakai sejak callback diterima.
    let cleared_jar = clear_ms_oauth_cookies(jar.clone(), secure);

    if !state.config.is_ms_sso_enabled() {
        tracing::warn!(
            "Callback Microsoft SSO ditolak karena SSO dinonaktifkan: {:?}",
            state.config.ms_sso_config_issue()
        );
        return (
            cleared_jar,
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Login Microsoft SSO saat ini dinonaktifkan.".to_string(),
            ),
        )
            .into_response();
    }

    let err_resp = |j: CookieJar, status: StatusCode, msg: String| -> axum::response::Response {
        (j, (status, msg)).into_response()
    };

    if let Some(err) = query.error {
        let desc = query.error_description.unwrap_or_default();
        tracing::warn!(
            ip = %client_ip,
            ms_error = %err,
            ms_error_description = %desc,
            "Microsoft OAuth callback melaporkan error"
        );
        return err_resp(
            cleared_jar,
            StatusCode::BAD_REQUEST,
            "Login Microsoft dibatalkan atau gagal. Silakan ulangi login.".to_string(),
        );
    }

    let Some(code) = query.code else {
        return err_resp(
            cleared_jar,
            StatusCode::BAD_REQUEST,
            "Parameter otorisasi dari Microsoft tidak ditemukan.".to_string(),
        );
    };

    // Validasi CSRF state & nonce (sekali pakai)
    let query_state = query.state.as_deref().unwrap_or("");
    let expected_state = jar
        .get(OAUTH_STATE_COOKIE)
        .map(|c| c.value())
        .unwrap_or("");
    let expected_nonce = jar
        .get(OAUTH_NONCE_COOKIE)
        .map(|c| c.value())
        .unwrap_or("");
    if expected_state.is_empty() || query_state != expected_state || expected_nonce.is_empty() {
        return err_resp(
            cleared_jar,
            StatusCode::BAD_REQUEST,
            "Sesi login Microsoft tidak valid atau kedaluwarsa. Silakan ulangi login.".to_string(),
        );
    }

    let code_verifier = jar
        .get(OAUTH_VERIFIER_COOKIE)
        .map(|c| c.value().to_string())
        .unwrap_or_default();
    if code_verifier.is_empty() {
        let _ = crate::db::write_audit_log(
            &state.pool,
            None,
            "MICROSOFT_LOGIN_FAILED",
            None,
            serde_json::json!({ "reason": "missing_pkce_verifier" }),
            None,
            Some(&client_ip),
        )
        .await;
        return err_resp(
            cleared_jar,
            StatusCode::BAD_REQUEST,
            "Sesi login Microsoft tidak valid atau kedaluwarsa. Silakan ulangi login.".to_string(),
        );
    }

    let Some(requested_role) = parse_ms_state_role(expected_state) else {
        return err_resp(
            cleared_jar,
            StatusCode::BAD_REQUEST,
            "State peran login Microsoft tidak valid. Silakan ulangi login.".to_string(),
        );
    };

    let tenant_id = state.config.ms_tenant_id.as_deref().unwrap();
    let client_id = state.config.ms_client_id.as_deref().unwrap();
    let client_secret = state.config.ms_client_secret.as_deref().unwrap();
    let redirect_uri = state.config.ms_redirect_uri.as_deref().unwrap();

    // 1. Pertukaran kode langsung over TLS ke token endpoint Entra ID tenant-spesifik
    let token_url = format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
        tenant_id
    );
    let client = reqwest::Client::new();
    let token_res = match client
        .post(&token_url)
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri),
            ("code_verifier", code_verifier.as_str()),
        ])
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("Koneksi token Microsoft gagal: {}", e);
            return err_resp(
                cleared_jar,
                StatusCode::BAD_GATEWAY,
                "Gagal terhubung ke layanan autentikasi Microsoft.".to_string(),
            );
        }
    };

    if !token_res.status().is_success() {
        let status_code = token_res.status();
        let err_text = token_res.text().await.unwrap_or_default();
        tracing::warn!(
            ip = %client_ip,
            ms_status = %status_code,
            ms_body = %err_text,
            "Pertukaran token Microsoft ditolak"
        );
        return err_resp(
            cleared_jar,
            StatusCode::UNAUTHORIZED,
            "Otorisasi Microsoft gagal. Silakan ulangi login.".to_string(),
        );
    }

    let token_json: serde_json::Value = match token_res.json().await {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("Gagal parse JSON token Microsoft: {}", e);
            return err_resp(
                cleared_jar,
                StatusCode::BAD_GATEWAY,
                "Respons autentikasi Microsoft tidak valid.".to_string(),
            );
        }
    };

    // 2. Validasi klaim id_token yang diterima langsung lewat back-channel HTTPS (tid, aud, iss, exp, nbf, nonce)
    let now_unix = Utc::now().timestamp();
    let Some(id_token) = token_json["id_token"].as_str() else {
        return err_resp(
            cleared_jar,
            StatusCode::FORBIDDEN,
            "Akses ditolak: id_token Microsoft tidak tersedia.".to_string(),
        );
    };
    let id_claims = match validate_microsoft_id_token_claims(
        id_token,
        tenant_id,
        client_id,
        expected_nonce,
        now_unix,
    ) {
        Ok(c) => c,
        Err(msg) => {
            tracing::warn!(ip = %client_ip, reason = %msg, "Validasi klaim id_token Microsoft gagal");
            return err_resp(
                cleared_jar,
                StatusCode::FORBIDDEN,
                format!("Akses ditolak: {}", msg),
            );
        }
    };

    let ms_oid_str = match id_claims.oid.as_deref() {
        Some(oid) if uuid_looks_valid(oid) => Some(oid.to_string()),
        _ => None,
    };

    // Ambil email lengkap dari klaim id_token; jika tidak ada, gunakan Graph /v1.0/me (hanya fallback email)
    let mut ms_email = id_claims.email.unwrap_or_default();
    if ms_email.is_empty() {
        if let Some(access_token) = token_json["access_token"].as_str() {
            if let Ok(user_info_res) = client
                .get("https://graph.microsoft.com/v1.0/me")
                .header("Authorization", format!("Bearer {}", access_token))
                .send()
                .await
            {
                if let Ok(user_info) = user_info_res.json::<serde_json::Value>().await {
                    ms_email = user_info["mail"]
                        .as_str()
                        .or_else(|| user_info["userPrincipalName"].as_str())
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                }
            }
        }
    }

    // Domain student.upitra.ac.id DILARANG untuk portal Admin & Keuangan
    if !is_allowed_portal_ms_email(&ms_email) {
        return err_resp(
            cleared_jar,
            StatusCode::FORBIDDEN,
            "Akses ditolak: Hanya akun pegawai @upitra.ac.id yang diizinkan (akun mahasiswa/eksternal tidak diterima).".to_string(),
        );
    }

    // 3. Cocokkan akun berdasar microsoft_oid ATAU email LENGKAP persis (TIDAK pernah SPLIT_PART sebelum '@')
    let db_user = crate::db::find_portal_user_by_ms(
        &state.pool,
        ms_oid_str.as_deref(),
        &ms_email,
        requested_role,
    )
    .await
    .unwrap_or(None);

    let (user_id, role, final_display_name, session_version) = match db_user {
        Some(row) => row,
        None => {
            return err_resp(
                cleared_jar,
                StatusCode::FORBIDDEN,
                "Akses ditolak: Akun Microsoft Anda belum terdaftar atau nonaktif di sistem.".to_string(),
            );
        }
    };

    // Kaitkan microsoft_oid jika login cocok lewat email lengkap namun microsoft_oid masih kosong
    if let Some(ref oid_val) = ms_oid_str {
        let _ = sqlx::query(
            "UPDATE users SET microsoft_oid = $2::uuid WHERE id = $1 AND microsoft_oid IS NULL",
        )
        .bind(user_id)
        .bind(oid_val)
        .execute(&state.pool)
        .await;
    }

    let target_page = match resolve_ms_redirect_target(requested_role, &role, &ms_email) {
        Ok(p) => p,
        Err(msg) => return err_resp(cleared_jar, StatusCode::FORBIDDEN, msg),
    };

    let _ = crate::db::write_audit_log(
        &state.pool,
        Some(user_id),
        "MICROSOFT_LOGIN_SUCCESS",
        None,
        serde_json::json!({ "role": role, "email": ms_email }),
        None,
        Some(&client_ip),
    )
    .await;

    // 4. Terbitkan Sesi Cookie
    let cookie_name = if role == "admin" {
        ADMIN_COOKIE
    } else {
        FINANCE_COOKIE
    };
    let opposing_cookie = if role == "admin" {
        FINANCE_COOKIE
    } else {
        ADMIN_COOKIE
    };

    let sess = AdminSession {
        user_id,
        display_name: final_display_name,
        role: role.to_string(),
        session_version,
    };

    let same_site = crate::cookies::session_cookie_same_site(&state.config);
    let updated_jar = cleared_jar
        .add(build_initial_session_cookie(
            &state.config,
            cookie_name,
            &sess,
            now_unix,
        ))
        .add(make_clear_cookie(opposing_cookie, secure, same_site));

    (
        updated_jar,
        axum::response::Redirect::temporary(target_page),
    )
        .into_response()
}

fn uuid_looks_valid(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() == 36
        && trimmed.chars().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cookies::parse_same_site;

    #[test]
    fn test_auth_and_clear_cookie_attributes() {
        assert_eq!(parse_same_site("strict"), SameSite::Strict);
        assert_eq!(parse_same_site("LAX"), SameSite::Lax);

        let dev_strict =
            make_auth_cookie(ADMIN_COOKIE, "tok".into(), false, SameSite::Strict, 900).to_string();
        assert!(dev_strict.contains("HttpOnly"));
        assert!(dev_strict.contains("Path=/"));
        assert!(dev_strict.contains("SameSite=Strict"));
        assert!(dev_strict.contains("Max-Age=900"));
        assert!(!dev_strict.contains("Secure"));

        let prod_strict =
            make_auth_cookie(FINANCE_COOKIE, "tok".into(), true, SameSite::Strict, 300).to_string();
        assert!(prod_strict.contains("HttpOnly"));
        assert!(prod_strict.contains("Path=/"));
        assert!(prod_strict.contains("SameSite=Strict"));
        assert!(prod_strict.contains("Max-Age=300"));
        assert!(prod_strict.contains("Secure"));

        let dev_lax_clear = make_clear_cookie(ADMIN_COOKIE, false, SameSite::Lax).to_string();
        assert!(dev_lax_clear.contains("HttpOnly"));
        assert!(dev_lax_clear.contains("SameSite=Lax"));
        assert!(dev_lax_clear.contains("Max-Age=-1"));
        assert!(!dev_lax_clear.contains("Secure"));

        let prod_strict_clear =
            make_clear_cookie(FINANCE_COOKIE, true, SameSite::Strict).to_string();
        assert!(prod_strict_clear.contains("HttpOnly"));
        assert!(prod_strict_clear.contains("SameSite=Strict"));
        assert!(prod_strict_clear.contains("Max-Age=-1"));
        assert!(prod_strict_clear.contains("Secure"));
    }

    #[test]
    fn test_oauth_state_cookie_always_lax_and_secure_only_non_dev() {
        let dev_state = make_oauth_state_cookie("state-val".into(), false).to_string();
        assert!(dev_state.contains("HttpOnly"));
        assert!(dev_state.contains("Path=/"));
        assert!(dev_state.contains("SameSite=Lax"));
        assert!(!dev_state.contains("SameSite=Strict"));
        assert!(!dev_state.contains("Secure"));

        let prod_state = make_oauth_state_cookie("state-val".into(), true).to_string();
        assert!(prod_state.contains("HttpOnly"));
        assert!(prod_state.contains("SameSite=Lax"));
        assert!(prod_state.contains("Secure"));

        let dev_clear = make_clear_oauth_state_cookie(false).to_string();
        assert!(dev_clear.contains("SameSite=Lax"));
        assert!(dev_clear.contains("Max-Age=-1"));
        assert!(!dev_clear.contains("Secure"));

        let prod_clear = make_clear_oauth_state_cookie(true).to_string();
        assert!(prod_clear.contains("SameSite=Lax"));
        assert!(prod_clear.contains("Max-Age=-1"));
        assert!(prod_clear.contains("Secure"));
    }

    #[test]
    fn test_is_polling_request_only_get_and_supports_original_uri() {
        use axum::body::Body;
        use axum::extract::OriginalUri;
        use axum::http::{Method, Request, Uri};

        let make_req = |method: Method, uri: &str, orig_uri: Option<&str>| {
            let mut builder = Request::builder().method(method).uri(uri);
            if let Some(orig) = orig_uri {
                let parsed: Uri = orig.parse().unwrap();
                builder = builder.extension(OriginalUri(parsed));
            }
            builder.body(Body::empty()).unwrap()
        };

        // Router nested (/summary dengan OriginalUri=/api/admin/summary)
        assert!(is_polling_request(&make_req(
            Method::GET,
            "/summary",
            Some("/api/admin/summary"),
        )));
        assert!(is_polling_request(&make_req(
            Method::GET,
            "/api/employees/summary",
            Some("/api/employees/summary"),
        )));
        assert!(is_polling_request(&make_req(
            Method::GET,
            "/staff",
            Some("/api/admin/staff"),
        )));
        assert!(is_polling_request(&make_req(
            Method::GET,
            "/summary?date=2026-12-01",
            Some("/api/finance/summary?date=2026-12-01"),
        )));
        assert!(is_polling_request(&make_req(
            Method::GET,
            "/payouts",
            Some("/api/finance/payouts"),
        )));
        assert!(is_polling_request(&make_req(
            Method::GET,
            "/api/auth/me",
            None,
        )));

        // Non-GET pada path polling tetap harus memperpanjang
        assert!(!is_polling_request(&make_req(
            Method::POST,
            "/staff",
            Some("/api/admin/staff"),
        )));
        assert!(!is_polling_request(&make_req(
            Method::POST,
            "/summary",
            Some("/api/admin/summary"),
        )));

        // Endpoint biasa (GET) harus memperpanjang
        assert!(!is_polling_request(&make_req(
            Method::GET,
            "/tenants",
            Some("/api/admin/tenants"),
        )));
        assert!(!is_polling_request(&make_req(
            Method::GET,
            "/transactions",
            Some("/api/finance/transactions"),
        )));
    }

    #[test]
    fn test_microsoft_role_parsing_and_redirect_resolution() {
        assert_eq!(parse_requested_ms_role(None), Some("finance"));
        assert_eq!(parse_requested_ms_role(Some("")), Some("finance"));
        assert_eq!(parse_requested_ms_role(Some("finance")), Some("finance"));
        assert_eq!(parse_requested_ms_role(Some("admin")), Some("admin"));
        assert_eq!(parse_requested_ms_role(Some("tenant")), None);
        assert_eq!(parse_requested_ms_role(Some("admin:hack")), None);

        assert_eq!(parse_ms_state_role("finance:nonce123"), Some("finance"));
        assert_eq!(parse_ms_state_role("admin:nonce123"), Some("admin"));
        assert_eq!(parse_ms_state_role("admin:"), None);
        assert_eq!(parse_ms_state_role("tenant:nonce123"), None);
        assert_eq!(parse_ms_state_role("malformed"), None);

        // Admin login dari /admin/masuk -> /admin
        assert_eq!(
            resolve_ms_redirect_target("admin", "admin", "admin@upitra.ac.id"),
            Ok("/admin")
        );
        // Admin login dari /finance/masuk -> /finance (tidak dilempar ke /admin)
        assert_eq!(
            resolve_ms_redirect_target("finance", "admin", "admin@upitra.ac.id"),
            Ok("/finance")
        );
        // Finance login dari /finance/masuk -> /finance
        assert_eq!(
            resolve_ms_redirect_target("finance", "finance", "fin@upitra.ac.id"),
            Ok("/finance")
        );
        // Finance mencoba login lewat /admin/masuk -> ditolak
        assert!(resolve_ms_redirect_target("admin", "finance", "fin@upitra.ac.id").is_err());
        // Role lain -> ditolak
        assert!(resolve_ms_redirect_target("finance", "tenant", "kasir@upitra.ac.id").is_err());
    }

    #[tokio::test]
    async fn test_middleware_fails_closed_when_db_unreachable_and_verifies_session_state() {
        use axum::body::Body;
        use axum::http::{header, Request};
        use axum::middleware::from_fn_with_state;
        use axum::routing::get;
        use axum::Router;
        use sqlx::postgres::PgPoolOptions;
        use tower::ServiceExt;

        assert_eq!(SESSION_MAX_AGE_SECONDS, 900);

        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"unit-test-qr-key-32-bytes-min-len".to_vec();
        let qr_key = cfg.qr_key.clone();

        let pool = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(200))
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
            .expect("lazy pool gagal dibuat");
        let state = Arc::new(AppState {
            pool,
            config: cfg,
            rate_limiter_code: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_short_code: crate::rate_limit::RateLimiter::new(10, 60),
            rate_limiter_pair: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_login: crate::rate_limit::RateLimiter::new(5, 60),
        });

        async fn ok_handler() -> StatusCode {
            StatusCode::OK
        }

        let app = Router::new()
            .route(
                "/api/admin/protected",
                get(ok_handler)
                    .route_layer(from_fn_with_state(state.clone(), admin_auth_middleware)),
            )
            .route(
                "/api/finance/protected",
                get(ok_handler)
                    .route_layer(from_fn_with_state(state.clone(), finance_auth_middleware)),
            );

        let admin_sess = AdminSession {
            user_id: 10,
            display_name: "Admin Test".to_string(),
            role: "admin".to_string(),
            session_version: 1,
        };
        let finance_sess = AdminSession {
            user_id: 20,
            display_name: "Finance Test".to_string(),
            role: "finance".to_string(),
            session_version: 1,
        };

        // Unit check aturan status user dari database (aktif, peran, session_version)
        let active_admin = crate::db::AuthUserState {
            id: 10,
            role: "admin".to_string(),
            display_name: "Admin Test".to_string(),
            is_active: true,
            session_version: 1,
        };
        assert!(verify_session_against_db_state(&admin_sess, Some(&active_admin), &["admin"]).is_some());
        let deactivated = crate::db::AuthUserState { is_active: false, ..active_admin.clone() };
        assert!(verify_session_against_db_state(&admin_sess, Some(&deactivated), &["admin"]).is_none());
        let demoted = crate::db::AuthUserState { role: "finance".to_string(), ..active_admin.clone() };
        assert!(verify_session_against_db_state(&admin_sess, Some(&demoted), &["admin", "finance"]).is_none());
        let revoked = crate::db::AuthUserState { session_version: 2, ..active_admin };
        assert!(verify_session_against_db_state(&admin_sess, Some(&revoked), &["admin"]).is_none());

        for (path, cookie_name, sess) in [
            ("/api/admin/protected", ADMIN_COOKIE, &admin_sess),
            ("/api/finance/protected", FINANCE_COOKIE, &finance_sess),
        ] {
            let now = Utc::now().timestamp();
            let valid_tok =
                crypto::encode_admin_session_with_abs(&qr_key, sess, now + 300, now + 3600);
            // Tanpa koneksi DB aktif, middleware harus fail-closed (401) alih-alih menerima cookie
            let res = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header(header::COOKIE, format!("{}={}", cookie_name, valid_tok))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

            let expired_tok =
                crypto::encode_admin_session_with_abs(&qr_key, sess, now - 901, now + 3600);
            let res_exp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header(header::COOKIE, format!("{}={}", cookie_name, expired_tok))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_exp.status(), StatusCode::UNAUTHORIZED);
        }
    }

    #[test]
    fn test_microsoft_email_and_id_token_validation_rules() {
        use base64::Engine as _;

        assert!(is_allowed_portal_ms_email("admin@upitra.ac.id"));
        assert!(!is_allowed_portal_ms_email("mhs@student.upitra.ac.id"));
        assert!(!is_allowed_portal_ms_email("hacker@sub.student.upitra.ac.id"));
        assert!(!is_allowed_portal_ms_email("attacker@gmail.com"));

        let now = 1_750_000_000;
        let make_jwt = |payload: serde_json::Value| -> String {
            let h = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(r#"{"alg":"RS256","typ":"JWT"}"#);
            let p = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(payload.to_string().as_bytes());
            format!("{}.{}.sig", h, p)
        };

        let valid_tok = make_jwt(serde_json::json!({
            "tid": "tenant-upitra-123",
            "aud": "client-upitra-456",
            "iss": "https://login.microsoftonline.com/tenant-upitra-123/v2.0",
            "exp": now + 600,
            "nbf": now - 60,
            "nonce": "nonce-abc",
            "oid": "11111111-2222-3333-4444-555555555555",
            "preferred_username": "admin@upitra.ac.id"
        }));
        let claims = validate_microsoft_id_token_claims(
            &valid_tok,
            "tenant-upitra-123",
            "client-upitra-456",
            "nonce-abc",
            now,
        )
        .expect("token valid");
        assert_eq!(claims.email.as_deref(), Some("admin@upitra.ac.id"));
        assert_eq!(claims.oid.as_deref(), Some("11111111-2222-3333-4444-555555555555"));

        // Salah tenant -> ditolak
        assert!(validate_microsoft_id_token_claims(
            &valid_tok,
            "tenant-lain",
            "client-upitra-456",
            "nonce-abc",
            now,
        )
        .is_err());

        // Salah nonce -> ditolak
        assert!(validate_microsoft_id_token_claims(
            &valid_tok,
            "tenant-upitra-123",
            "client-upitra-456",
            "nonce-lain",
            now,
        )
        .is_err());
    }

    #[tokio::test]
    async fn microsoft_login_is_disabled_without_ms_tenant_id() {
        use sqlx::postgres::PgPoolOptions;

        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.ms_tenant_id = None;
        cfg.ms_client_id = Some("client-id".to_string());
        cfg.ms_client_secret = Some("secret".to_string());
        cfg.ms_redirect_uri = Some("https://voucher.upitra.ac.id/auth/microsoft/callback".to_string());
        assert!(!cfg.is_ms_sso_enabled());

        let state = Arc::new(AppState {
            pool: PgPoolOptions::new()
                .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
                .expect("lazy pool gagal dibuat"),
            config: cfg,
            rate_limiter_code: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_short_code: crate::rate_limit::RateLimiter::new(10, 60),
            rate_limiter_pair: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_login: crate::rate_limit::RateLimiter::new(5, 60),
        });

        let result = handle_microsoft_login(
            State(state),
            CookieJar::new(),
            Query(MicrosoftLoginQuery {
                role: Some("admin".to_string()),
            }),
        )
        .await;

        match result {
            Err((status, _msg)) => assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE),
            Ok(_) => panic!("login Microsoft harus ditolak saat MS_TENANT_ID kosong"),
        }
    }
}
