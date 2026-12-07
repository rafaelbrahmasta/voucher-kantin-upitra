use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use time::Duration;

use crate::crypto::{self, AdminSession, AdminSessionDecodeError};
use crate::AppState;
pub const SESSION_MAX_AGE_SECONDS: i64 = 900; // 15 * 60 detik batas tidak aktif
const ABSOLUTE_MAX_SECS: i64 = 8 * 3600;
const OAUTH_STATE_COOKIE: &str = "oauth_state";
const OAUTH_VERIFIER_COOKIE: &str = "pkce_verifier";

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

fn get_client_ip(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

const ADMIN_COOKIE: &str = "admin_sess";
const FINANCE_COOKIE: &str = "finance_sess";
const TENANT_COOKIE: &str = "tenant_sess";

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

    // 1. Cek Admin Sesi
    if let Some(cookie) = jar.get(ADMIN_COOKIE) {
        if let Some(sess) =
            crypto::decode_admin_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if sess.role == "admin" {
                return Json(AuthMeResponse {
                    authenticated: true,
                    role: "admin".to_string(),
                    display_name: Some(sess.display_name),
                    user_id: Some(sess.user_id),
                    tenant_id: None,
                    stall: None,
                });
            }
        }
    }

    // 2. Cek Finance Sesi
    if let Some(cookie) = jar.get(FINANCE_COOKIE) {
        if let Some(sess) =
            crypto::decode_admin_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if sess.role == "finance" {
                return Json(AuthMeResponse {
                    authenticated: true,
                    role: "finance".to_string(),
                    display_name: Some(sess.display_name),
                    user_id: Some(sess.user_id),
                    tenant_id: None,
                    stall: None,
                });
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
    let password = payload.password.as_deref().unwrap_or("").trim();

    let client_ip = get_client_ip(&headers);
    let rate_key = format!("{}:{}", client_ip, identifier);
    if state.rate_limiter_login.is_blocked(&rate_key).await {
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
            state.rate_limiter_login.reset(&rate_key).await;
            u
        }
        Err(err) => {
            state.rate_limiter_login.record_failure(&rate_key).await;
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
            Ok(decoded) if decoded.session.role == "admin" => {
                return Ok(
                    run_with_sliding_session(&state, ADMIN_COOKIE, &decoded, req, next).await,
                );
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
                Ok(decoded) if allowed_roles.contains(&decoded.session.role.as_str()) => {
                    return Ok(
                        run_with_sliding_session(&state, cookie_name, &decoded, req, next).await,
                    );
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

pub async fn handle_auth_logout(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> (CookieJar, Json<serde_json::Value>) {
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

#[derive(Deserialize)]
pub struct MicrosoftLoginQuery {
    pub role: Option<String>,
}

pub async fn handle_microsoft_login(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<MicrosoftLoginQuery>,
    req: axum::extract::Request,
) -> Result<(CookieJar, axum::response::Redirect), (StatusCode, String)> {
    let tenant_id = state.config.ms_tenant_id.as_deref().unwrap_or("common");
    let client_id = state.config.ms_client_id.as_deref().ok_or((
        StatusCode::BAD_REQUEST,
        "MS_CLIENT_ID belum diatur di file konfigurasi .env".to_string(),
    ))?;

    let role = parse_requested_ms_role(query.role.as_deref()).ok_or((
        StatusCode::BAD_REQUEST,
        "Parameter role login Microsoft tidak valid. Gunakan 'admin' atau 'finance'.".to_string(),
    ))?;
    let nonce = crypto::generate_token();
    let state_param = format!("{}:{}", role, nonce);
    let code_verifier = crypto::generate_pkce_verifier();
    let code_challenge = crypto::pkce_s256_challenge(&code_verifier);

    let host = req
        .headers()
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("localhost:8080");
    let proto = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|p| p.to_str().ok())
        .unwrap_or(if host.contains("localhost") {
            "http"
        } else {
            "https"
        });

    let redirect_uri = format!("{}://{}/auth/microsoft/callback", proto, host);

    let mut auth_url = match reqwest::Url::parse(&format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/authorize",
        tenant_id
    )) {
        Ok(u) => u,
        Err(e) => return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    };

    auth_url
        .query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_mode", "query")
        .append_pair("scope", "openid profile email User.Read")
        .append_pair("state", &state_param)
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "S256");

    let secure = crate::cookies::session_cookie_secure(&state.config);
    let state_cookie = make_oauth_state_cookie(state_param, secure);
    let verifier_cookie = make_pkce_verifier_cookie(code_verifier, secure);

    Ok((
        jar.add(state_cookie).add(verifier_cookie),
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
) -> Result<(CookieJar, axum::response::Redirect), (StatusCode, String)> {
    let client_ip = get_client_ip(req.headers());

    if let Some(err) = query.error {
        let desc = query.error_description.unwrap_or_default();
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Microsoft Login dibatalkan atau gagal: {} - {}", err, desc),
        ));
    }

    let code = query.code.ok_or((
        StatusCode::BAD_REQUEST,
        "Parameter authorization code dari Microsoft tidak ditemukan".to_string(),
    ))?;

    // Validasi CSRF state token
    let query_state = query.state.as_deref().unwrap_or("");
    let expected_state = jar
        .get(OAUTH_STATE_COOKIE)
        .map(|c| c.value())
        .unwrap_or("");
    if expected_state.is_empty() || query_state != expected_state {
        return Err((
            StatusCode::BAD_REQUEST,
            "Sesi login Microsoft tidak valid atau CSRF token kedaluwarsa. Silakan ulangi login."
                .to_string(),
        ));
    }

    // PKCE: verifier harus ada dan cocok dengan challenge yang dikirim saat login.
    // Jika hilang, tolak dengan pesan umum (jangan bocorkan detail) + audit.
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
        return Err((
            StatusCode::BAD_REQUEST,
            "Sesi login Microsoft tidak valid atau kedaluwarsa. Silakan ulangi login.".to_string(),
        ));
    }

    let requested_role = parse_ms_state_role(expected_state).ok_or((
        StatusCode::BAD_REQUEST,
        "State peran login Microsoft tidak valid. Silakan ulangi login.".to_string(),
    ))?;

    let tenant_id = state.config.ms_tenant_id.as_deref().unwrap_or("common");
    let client_id = state.config.ms_client_id.as_deref().ok_or((
        StatusCode::BAD_REQUEST,
        "MS_CLIENT_ID belum diatur di file konfigurasi .env".to_string(),
    ))?;
    let client_secret = state.config.ms_client_secret.as_deref().ok_or((
        StatusCode::BAD_REQUEST,
        "MS_CLIENT_SECRET belum diatur di file konfigurasi .env".to_string(),
    ))?;

    let host = req
        .headers()
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("localhost:8080");
    let proto = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|p| p.to_str().ok())
        .unwrap_or(if host.contains("localhost") {
            "http"
        } else {
            "https"
        });
    let redirect_uri = format!("{}://{}/auth/microsoft/callback", proto, host);

    // 1. Dapatkan Access Token OAuth 2.0
    let token_url = format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
        tenant_id
    );
    let client = reqwest::Client::new();
    let token_res = client
        .post(&token_url)
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("code_verifier", code_verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Koneksi token Microsoft gagal: {}", e),
            )
        })?;

    if !token_res.status().is_success() {
        let err_text = token_res.text().await.unwrap_or_default();
        return Err((
            StatusCode::UNAUTHORIZED,
            format!("Otorisasi Microsoft gagal: {}", err_text),
        ));
    }

    let token_json: serde_json::Value = token_res.json().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Parse response token gagal: {}", e),
        )
    })?;

    let access_token = token_json["access_token"].as_str().ok_or((
        StatusCode::UNAUTHORIZED,
        "Access token tidak ditemukan di response Microsoft".to_string(),
    ))?;

    // 2. Ambil profil user dari Microsoft Graph /v1.0/me
    let user_info_res = client
        .get("https://graph.microsoft.com/v1.0/me")
        .header("Authorization", format!("Bearer {}", access_token))
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Gagal membaca profil Microsoft Graph: {}", e),
            )
        })?;

    let user_info: serde_json::Value = user_info_res.json().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Parse JSON profil gagal: {}", e),
        )
    })?;

    let _display_name = user_info["displayName"]
        .as_str()
        .unwrap_or("Staf UPITRA (Microsoft)")
        .to_string();

    // ── VALIDASI KEAMANAN MICROSOFT SSO ──────────────────────────
    // 2a. Validasi email domain — harus upitra.ac.id atau student.upitra.ac.id
    let ms_email = user_info["mail"]
        .as_str()
        .or_else(|| user_info["userPrincipalName"].as_str())
        .unwrap_or("")
        .to_lowercase();

    let allowed_domains = ["upitra.ac.id", "student.upitra.ac.id"];
    let email_ok = allowed_domains
        .iter()
        .any(|d| ms_email.ends_with(&format!("@{}", d)));
    if !email_ok {
        return Err((
            StatusCode::FORBIDDEN,
            format!(
                "Akses ditolak: Akun Microsoft '{}' bukan domain upitra.ac.id. Hanya akun institusi UPITRA yang diizinkan.",
                ms_email
            ),
        ));
    }

    // 2b. Validasi tenant ID — pastikan dari tenant UPITRA
    // id_token adalah JWT: header.payload.signature — decode payload (base64url)
    let claimed_tid = token_json["id_token"].as_str().and_then(|id_tok| {
        let parts: Vec<&str> = id_tok.split('.').collect();
        if parts.len() >= 2 {
            use base64::Engine as _;
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(parts[1])
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["tid"].as_str().map(|s| s.to_string()))
        } else {
            None
        }
    });

    if let Some(ref expected_tid) = state.config.ms_tenant_id {
        match &claimed_tid {
            Some(actual_tid) if actual_tid != expected_tid => {
                return Err((
                    StatusCode::FORBIDDEN,
                    format!(
                        "Akses ditolak: Token dari tenant '{}', bukan tenant UPITRA yang terdaftar.",
                        actual_tid
                    ),
                ));
            }
            None => {
                // Tidak ada id_token — tolak untuk keamanan
                return Err((
                    StatusCode::FORBIDDEN,
                    "Akses ditolak: Tidak dapat memverifikasi tenant Microsoft dari token."
                        .to_string(),
                ));
            }
            _ => {} // tenant cocok, lanjut
        }
    }

    // 3. Cocokkan ke database berdasarkan EMAIL atau username (Hanya admin/finance aktif yang terdaftar)
    let db_user: Option<(i64, String, String)> = sqlx::query_as(
        r#"
        SELECT id, role::text AS role, display_name
        FROM users
        WHERE (
            LOWER(username) = LOWER($1)
            OR LOWER(username) = LOWER(SPLIT_PART($1, '@', 1))
        )
        AND role::text IN ('admin', 'finance')
        AND is_active = true
        ORDER BY
            (LOWER(username) = LOWER($1)) DESC,
            CASE WHEN role::text = $2 THEN 0 ELSE 1 END,
            id ASC
        LIMIT 1
        "#,
    )
    .bind(&ms_email)
    .bind(requested_role)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);

    let (user_id, role, final_display_name) = match db_user {
        Some((id, r, name)) => (id, r, name),
        None => {
            return Err((
                StatusCode::FORBIDDEN,
                format!(
                    "Akses ditolak: Akun Microsoft '{}' tidak terdaftar sebagai staf resmi di sistem voucher. Hubungi Admin IT untuk didaftarkan.",
                    ms_email
                ),
            ));
        }
    };

    let target_page = resolve_ms_redirect_target(requested_role, &role, &ms_email)
        .map_err(|msg| (StatusCode::FORBIDDEN, msg))?;

    // 4. Terbitkan Sesi Cookie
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
        user_id,
        display_name: final_display_name,
        role: role.to_string(),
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
        .add(make_clear_cookie(opposing_cookie, secure, same_site))
        .add(make_clear_oauth_state_cookie(secure))
        .add(make_clear_pkce_verifier_cookie(secure));

    Ok((
        updated_jar,
        axum::response::Redirect::temporary(target_page),
    ))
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
    async fn test_sliding_session_15_min_middleware_admin_and_finance() {
        use axum::body::{to_bytes, Body};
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
        };
        let finance_sess = AdminSession {
            user_id: 20,
            display_name: "Finance Test".to_string(),
            role: "finance".to_string(),
        };

        for (path, cookie_name, sess) in [
            ("/api/admin/protected", ADMIN_COOKIE, &admin_sess),
            ("/api/finance/protected", FINANCE_COOKIE, &finance_sess),
        ] {
            let now = Utc::now().timestamp();
            let old_exp = now + 120;
            let abs_exp = now + 7 * 3600;
            let valid_tok =
                crypto::encode_admin_session_with_abs(&qr_key, sess, old_exp, abs_exp);

            // a) Request dengan cookie valid -> 200 OK + Set-Cookie baru Max-Age=900 & expiry diperbarui
            let res_ok = app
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
            assert_eq!(res_ok.status(), StatusCode::OK, "path {}", path);

            let set_cookie = res_ok
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .find(|s| s.starts_with(&format!("{}=", cookie_name)))
                .expect("Set-Cookie harus dikembalikan saat cookie valid");
            assert!(
                set_cookie.contains(&format!("Max-Age={}", SESSION_MAX_AGE_SECONDS))
                    || set_cookie.contains(&format!("Max-Age={}", SESSION_MAX_AGE_SECONDS - 1)),
                "Max-Age harus diperbarui ~900 detik: {}",
                set_cookie
            );
            let renewed_tok = set_cookie
                .strip_prefix(&format!("{}=", cookie_name))
                .and_then(|s| s.split(';').next())
                .unwrap();
            let decoded_renewed =
                crypto::decode_admin_session_with_meta(&qr_key, renewed_tok, now)
                    .expect("token baru harus valid");
            assert!(
                decoded_renewed.exp_unix >= now + SESSION_MAX_AGE_SECONDS - 2
                    && decoded_renewed.exp_unix > old_exp,
                "expiry baru harus ~15 menit dari sekarang"
            );
            assert_eq!(decoded_renewed.abs_exp_unix, abs_exp);

            // b) Request dengan cookie expired (>15 menit) -> 401 Unauthorized dengan pesan kedaluwarsa
            let expired_tok =
                crypto::encode_admin_session_with_abs(&qr_key, sess, now - 901, abs_exp);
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
            assert!(res_exp.headers().get(header::SET_COOKIE).is_none());
            let body_bytes = to_bytes(res_exp.into_body(), usize::MAX).await.unwrap();
            let err_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
            assert!(
                err_json["error"]
                    .as_str()
                    .unwrap_or("")
                    .contains("kedaluwarsa"),
                "pesan 401 harus menjelaskan sesi kedaluwarsa: {}",
                err_json
            );

            // c) Request tanpa cookie -> 401 Unauthorized
            let res_none = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res_none.status(), StatusCode::UNAUTHORIZED);
            let none_bytes = to_bytes(res_none.into_body(), usize::MAX).await.unwrap();
            let none_json: serde_json::Value = serde_json::from_slice(&none_bytes).unwrap();
            assert!(!none_json["error"].as_str().unwrap_or("").is_empty());
        }
    }
}
