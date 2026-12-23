use axum::body::Bytes;
use axum::extract::{ConnectInfo, Extension, Multipart, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use axum_extra::extract::cookie::CookieJar;
use chrono::{Datelike, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;

use crate::crypto::{self, TenantSession};
use crate::models::{OrderLineIn, ScanResult, TenantCashierProfileInput, TenantHistoryData, TodayData};
use crate::AppState;
const TENANT_COOKIE: &str = "tenant_sess";
const DEVICE_COOKIE: &str = "device_sess";
const MAX_PROFILE_IMAGE_BYTES: usize = 5 * 1024 * 1024; // 5 MB

#[derive(Serialize)]
pub struct ScanMeResponse {
    pub authenticated: bool,
    pub role: String,
    #[serde(rename = "masterPaired")]
    pub master_paired: bool,
    #[serde(rename = "canSwitchStall")]
    pub can_switch_stall: bool,
    #[serde(rename = "deviceId", skip_serializing_if = "Option::is_none")]
    pub device_id: Option<i64>,
    #[serde(rename = "tenantId", skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<i64>,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall: Option<String>,
    #[serde(rename = "stallLocation", skip_serializing_if = "Option::is_none")]
    pub stall_location: Option<String>,
    #[serde(rename = "isOpen")]
    pub is_open: bool,
    #[serde(rename = "hasLogo")]
    pub has_logo: bool,
    #[serde(rename = "logoUrl", skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
}

async fn extract_valid_master_device(
    state: &AppState,
    jar: &CookieJar,
    now_unix: i64,
) -> Option<crypto::MasterDeviceSession> {
    let cookie = jar.get(DEVICE_COOKIE)?;
    let sess = crypto::decode_master_device_session(&state.config.qr_key, cookie.value(), now_unix)?;
    match crate::db::is_master_device_valid(&state.pool, sess.device_id, sess.version).await {
        Ok(true) => Some(sess),
        _ => None,
    }
}

pub async fn handle_scan_me(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Json<ScanMeResponse> {
    let now_unix = Utc::now().timestamp();
    let master_dev = extract_valid_master_device(&state, &jar, now_unix).await;
    if let Some(ref md) = master_dev {
        crate::db::touch_master_device_last_seen(&state.pool, md.device_id).await;
    }
    let master_paired = master_dev.is_some();

    if let Some(cookie) = jar.get(TENANT_COOKIE) {
        if let Some(sess) =
            crypto::decode_tenant_session_with_device(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(true) = crate::db::is_tenant_and_device_valid(
                &state.pool,
                sess.tenant_id,
                sess.version,
                sess.device_id,
                sess.device_version,
            )
            .await
            {
                if let Ok(Some(tenant)) = crate::db::get_tenant(&state.pool, sess.tenant_id).await {
                    if tenant.is_active {
                        crate::db::touch_tenant_device_last_seen(&state.pool, sess.tenant_id).await;
                        return Json(ScanMeResponse {
                            authenticated: true,
                            role: "tenant".to_string(),
                            master_paired,
                            can_switch_stall: master_paired,
                            device_id: master_dev.as_ref().map(|d| d.device_id).or(sess.device_id),
                            tenant_id: Some(sess.tenant_id),
                            display_name: Some(tenant.name.clone()),
                            stall: Some(tenant.name),
                            stall_location: tenant.stall_location,
                            is_open: tenant.is_open,
                            has_logo: tenant.has_logo,
                            logo_url: if tenant.has_logo {
                                Some(format!("/api/tenants/{}/avatar", tenant.id))
                            } else {
                                None
                            },
                        });
                    }
                }
            }
        }
    }

    Json(ScanMeResponse {
        authenticated: false,
        role: String::new(),
        master_paired,
        can_switch_stall: master_paired,
        device_id: master_dev.map(|d| d.device_id),
        tenant_id: None,
        display_name: None,
        stall: None,
        stall_location: None,
        is_open: false,
        has_logo: false,
        logo_url: None,
    })
}

#[derive(Deserialize)]
pub struct PairRequest {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Serialize)]
pub struct PairResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn device_label_from_headers(headers: &axum::http::HeaderMap, explicit: Option<&str>) -> String {
    if let Some(l) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return l.chars().take(90).collect();
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ua.contains("Android") {
        "Kasir Android".to_string()
    } else if ua.contains("iPhone") || ua.contains("iPad") {
        "Kasir iOS".to_string()
    } else if ua.contains("Windows") {
        "Kasir Windows".to_string()
    } else if ua.contains("Macintosh") {
        "Kasir macOS".to_string()
    } else {
        "Perangkat Kasir".to_string()
    }
}

pub async fn handle_scan_pair(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    Json(payload): Json<PairRequest>,
) -> Result<(CookieJar, Json<PairResponse>), (StatusCode, Json<PairResponse>)> {
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let rate_key = format!("pair:ip:{}", client_ip);
    if state.rate_limiter_pair.is_blocked(&rate_key).await {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(PairResponse {
                ok: false,
                mode: None,
                device_id: None,
                tenant_id: None,
                stall: None,
                error: Some(
                    "Terlalu banyak percobaan kode pairing salah. Silakan tunggu 1 menit."
                        .to_string(),
                ),
            }),
        ));
    }

    let now_unix = Utc::now().timestamp();
    let exp_unix = now_unix + (30 * 24 * 3600); // 30 hari

    // Pairing HANYA diizinkan melalui Master Pairing Code global ATAU kode pairing 10 karakter per stan.
    let raw_code = payload.code.unwrap_or_default().trim().to_string();
    if raw_code.is_empty() {
        state.rate_limiter_pair.record_failure(&rate_key).await;
        return Err((
            StatusCode::BAD_REQUEST,
            Json(PairResponse {
                ok: false,
                mode: None,
                device_id: None,
                tenant_id: None,
                stall: None,
                error: Some("Kode pairing 10 karakter wajib diisi.".to_string()),
            }),
        ));
    }

    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let label = device_label_from_headers(&headers, payload.label.as_deref());

    // 1. Cek Master Pairing Code global terlebih dahulu
    match crate::db::redeem_master_pairing_code(
        &state.pool,
        &raw_code,
        Some(&label),
        Some(&client_ip),
        ua,
    )
    .await
    {
        Ok(Some((device_id, dev_version))) => {
            state.rate_limiter_pair.reset(&rate_key).await;
            let dev_sess = crypto::MasterDeviceSession {
                device_id,
                version: dev_version,
            };
            let dev_tok =
                crypto::encode_master_device_session(&state.config.qr_key, &dev_sess, exp_unix);
            let dev_cookie = crate::cookies::build_device_session_cookie(&state.config, dev_tok);
            let clear_tenant = crate::cookies::clear_tenant_session_cookie(&state.config);

            let _ = crate::db::write_audit_log(
                &state.pool,
                None,
                "MASTER_DEVICE_PAIRED",
                None,
                serde_json::json!({
                    "device_id": device_id,
                    "label": label,
                }),
                Some("Perangkat kasir terhubung memakai Master Pairing Code"),
                Some(&client_ip),
            )
            .await;

            return Ok((
                jar.add(dev_cookie).add(clear_tenant),
                Json(PairResponse {
                    ok: true,
                    mode: Some("master".to_string()),
                    device_id: Some(device_id),
                    tenant_id: None,
                    stall: None,
                    error: None,
                }),
            ));
        }
        Ok(None) => {}
        Err(e) => {
            tracing::error!("Gagal memverifikasi Master Pairing Code: {}", e);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(PairResponse {
                    ok: false,
                    mode: None,
                    device_id: None,
                    tenant_id: None,
                    stall: None,
                    error: Some(
                        "Terjadi kesalahan saat memverifikasi kode pairing perangkat.".to_string(),
                    ),
                }),
            ));
        }
    }

    // 2. Fallback: kode pairing khusus per-stan (sekali pakai, TTL 15 menit)
    match crate::db::redeem_pairing_code(&state.pool, &raw_code).await {
        Ok(crate::db::RedeemPairingResult::Paired {
            tenant_id: t_id,
            session_version: ver,
        }) => {
            state.rate_limiter_pair.reset(&rate_key).await;
            let sess = TenantSession {
                tenant_id: t_id,
                version: ver,
            };
            let token = crypto::encode_tenant_session(&state.config.qr_key, &sess, exp_unix);
            let cookie_builder = crate::cookies::build_tenant_session_cookie(&state.config, token);

            let tenant_name = match crate::db::get_tenant(&state.pool, t_id).await {
                Ok(Some(t)) => t.name,
                _ => "Stan Kantin".to_string(),
            };

            let _ = crate::db::write_audit_log(
                &state.pool,
                None,
                "TENANT_PAIRED",
                None,
                serde_json::json!({ "tenant_id": t_id, "stall": tenant_name }),
                None,
                Some(&client_ip),
            )
            .await;

            Ok((
                jar.add(cookie_builder),
                Json(PairResponse {
                    ok: true,
                    mode: Some("tenant".to_string()),
                    device_id: None,
                    tenant_id: Some(t_id),
                    stall: Some(tenant_name),
                    error: None,
                }),
            ))
        }
        Ok(crate::db::RedeemPairingResult::Expired) => {
            state.rate_limiter_pair.record_failure(&rate_key).await;
            Err((
                StatusCode::BAD_REQUEST,
                Json(PairResponse {
                    ok: false,
                    mode: None,
                    device_id: None,
                    tenant_id: None,
                    stall: None,
                    error: Some(
                        "Kode pairing sudah kedaluwarsa (batas 15 menit). Minta kode baru dari Admin IT."
                            .to_string(),
                    ),
                }),
            ))
        }
        Ok(crate::db::RedeemPairingResult::Invalid) => {
            state.rate_limiter_pair.record_failure(&rate_key).await;
            Err((
                StatusCode::BAD_REQUEST,
                Json(PairResponse {
                    ok: false,
                    mode: None,
                    device_id: None,
                    tenant_id: None,
                    stall: None,
                    error: Some(
                        "Kode pairing tidak valid atau sudah digunakan. Gunakan Master Pairing Code atau minta kode stan dari Admin IT."
                            .to_string(),
                    ),
                }),
            ))
        }
        Err(e) => {
            tracing::error!("Gagal menukar kode pairing: {}", e);
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(PairResponse {
                    ok: false,
                    mode: None,
                    device_id: None,
                    tenant_id: None,
                    stall: None,
                    error: Some("Terjadi kesalahan saat memverifikasi kode pairing.".to_string()),
                }),
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct SelectTenantRequest {
    pub tenant_id: i64,
}

/// POST /api/scan/select-tenant — pilih stan kantin aktif oleh perangkat yang sudah terhubung via Master Pairing.
pub async fn handle_scan_select_tenant(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    Json(payload): Json<SelectTenantRequest>,
) -> Result<(CookieJar, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let Some(dev_sess) = extract_valid_master_device(&state, &jar, now_unix).await else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Perangkat belum terhubung atau koneksi perangkat telah dicabut. Masukkan Master Pairing Code."
            })),
        ));
    };

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let selected = crate::db::select_tenant_for_master_device(
        &state.pool,
        dev_sess.device_id,
        dev_sess.version,
        payload.tenant_id,
        Some(&client_ip),
        ua,
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal memilih stan untuk perangkat master: {}", e);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Gagal memilih stan kantin." })),
        )
    })?;

    let Some((t_id, t_ver, t_name, t_stall)) = selected else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Stan kantin tidak ditemukan atau sedang nonaktif."
            })),
        ));
    };

    let exp_unix = now_unix + (30 * 24 * 3600);
    let token = crypto::encode_tenant_session_with_device(
        &state.config.qr_key,
        t_id,
        t_ver,
        exp_unix,
        Some(dev_sess.device_id),
        Some(dev_sess.version),
    );
    let tenant_cookie = crate::cookies::build_tenant_session_cookie(&state.config, token);

    let _ = crate::db::write_audit_log(
        &state.pool,
        None,
        "KASIR_SELECT_TENANT",
        None,
        serde_json::json!({
            "device_id": dev_sess.device_id,
            "tenant_id": t_id,
            "stall": t_name,
        }),
        Some("Perangkat Master memilih stan kantin aktif"),
        Some(&client_ip),
    )
    .await;

    Ok((
        jar.add(tenant_cookie),
        Json(serde_json::json!({
            "ok": true,
            "tenant_id": t_id,
            "stall": t_name,
            "stallLocation": t_stall,
        })),
    ))
}

#[derive(Serialize)]
pub struct TenantOption {
    pub id: i64,
    pub name: String,
    pub stall: String,
    pub owner: String,
    pub menu_category: String,
    pub has_logo: bool,
}

/// Endpoint daftar stan untuk kasir TIDAK terbuka ke publik (A1).
/// Mengembalikan 401 kecuali pemanggil membawa sesi `device_sess` (Master Pairing),
/// `tenant_sess` (stan miliknya sendiri), atau `admin_sess` yang valid.
pub async fn handle_scan_tenants(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();

    // Cek sesi admin aktif di DB
    if let Some(cookie) = jar.get("admin_sess") {
        if let Some(sess) =
            crypto::decode_admin_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(Some(u)) = crate::db::get_auth_user_state(&state.pool, sess.user_id).await {
                if u.is_active && u.role == "admin" && u.session_version == sess.session_version {
                    let tenants = crate::db::list_tenants(&state.pool)
                        .await
                        .unwrap_or_default();
                    let options: Vec<TenantOption> = tenants
                        .into_iter()
                        .filter(|t| t.is_active)
                        .map(|t| TenantOption {
                            id: t.id,
                            name: t.name,
                            stall: t.stall_location.unwrap_or_default(),
                            owner: t.owner_name,
                            menu_category: t.menu_category,
                            has_logo: t.has_logo,
                        })
                        .collect();
                    return Ok(Json(serde_json::json!({ "tenants": options, "masterPaired": false })));
                }
            }
        }
    }

    // Cek sesi Master Device -> kembalikan semua stan aktif agar kasir bisa memilih/berpindah stan
    if let Some(dev) = extract_valid_master_device(&state, &jar, now_unix).await {
        crate::db::touch_master_device_last_seen(&state.pool, dev.device_id).await;
        let tenants = crate::db::list_tenants(&state.pool)
            .await
            .unwrap_or_default();
        let options: Vec<TenantOption> = tenants
            .into_iter()
            .filter(|t| t.is_active)
            .map(|t| TenantOption {
                id: t.id,
                name: t.name,
                stall: t.stall_location.unwrap_or_default(),
                owner: t.owner_name,
                menu_category: t.menu_category,
                has_logo: t.has_logo,
            })
            .collect();
        return Ok(Json(serde_json::json!({
            "tenants": options,
            "masterPaired": true,
            "deviceId": dev.device_id,
        })));
    }

    // Cek sesi kasir per-stan aktif -> hanya kembalikan data minimal miliknya sendiri
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id > 0 {
        if let Ok(Some(t)) = crate::db::get_tenant(&state.pool, tenant_id).await {
            if t.is_active {
                let own = vec![TenantOption {
                    id: t.id,
                    name: t.name,
                    stall: t.stall_location.unwrap_or_default(),
                    owner: t.owner_name,
                    menu_category: t.menu_category,
                    has_logo: t.has_logo,
                }];
                return Ok(Json(serde_json::json!({ "tenants": own, "masterPaired": false })));
            }
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({
            "error": "Akses ditolak: Daftar stan tidak tersedia untuk publik. Gunakan kode pairing dari Admin IT."
        })),
    ))
}

#[derive(Deserialize)]
struct LogoutScopePayload {
    #[serde(default)]
    scope: Option<String>,
}

/// Logout kasir — jika `scope == "stall"` hanya keluar dari stan aktif (perangkat Master tetap terpairing);
/// selain itu putus penuh sesi perangkat & stan di server serta hapus cookie.
pub async fn handle_scan_logout(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> (CookieJar, Json<serde_json::Value>) {
    let now_unix = Utc::now().timestamp();
    let parsed_scope = serde_json::from_slice::<LogoutScopePayload>(&body)
        .ok()
        .and_then(|p| p.scope);
    let stall_only = parsed_scope.as_deref() == Some("stall");

    if let Some(cookie) = jar.get(TENANT_COOKIE) {
        if let Some(sess) =
            crypto::decode_tenant_session_with_device(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Some(did) = sess.device_id {
                if stall_only {
                    let _ = crate::db::unbind_master_device_tenant(&state.pool, did).await;
                }
            }
            if !stall_only {
                let _ = crate::db::revoke_tenant_session(&state.pool, sess.tenant_id).await;
            }
        }
    }

    let mut out_jar = jar.add(crate::cookies::clear_tenant_session_cookie(&state.config));

    if !stall_only {
        if let Some(dev) = extract_valid_master_device(&state, &out_jar, now_unix).await {
            let _ = crate::db::revoke_master_device(&state.pool, dev.device_id).await;
        }
        out_jar = out_jar.add(crate::cookies::clear_device_session_cookie(&state.config));
    }

    (out_jar, Json(serde_json::json!({ "ok": true })))
}

// ── Scan QR Endpoint ──────────────────────────────────────────────

fn invalid_scan_result(message: impl Into<String>) -> ScanResult {
    ScanResult {
        result: "invalid".to_string(),
        success: false,
        staff: None,
        unit: None,
        amount: None,
        at: None,
        used_at: None,
        tenant: None,
        message: Some(message.into()),
        order: None,
        today_count: None,
    }
}

fn is_plaintext_token(input: &str) -> bool {
    input.len() == 22
        && input
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

enum ScanInput {
    Token(String),
    ShortCode(String),
}

fn parse_scan_input(qr_key: &[u8], raw: &str) -> Result<ScanInput, &'static str> {
    if raw.is_empty() {
        return Err("Input QR/token/kode voucher wajib diisi");
    }
    match crypto::parse_qr_payload(qr_key, raw) {
        Ok(token) => Ok(ScanInput::Token(token)),
        Err(err) => {
            if is_plaintext_token(raw) {
                Ok(ScanInput::Token(raw.to_string()))
            } else if let Some(normalized) = crypto::normalize_short_code(raw) {
                Ok(ScanInput::ShortCode(normalized))
            } else {
                Err(err)
            }
        }
    }
}

fn parse_code_input(qr_key: &[u8], raw: &str) -> Result<ScanInput, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Kode voucher wajib diisi");
    }
    match crypto::normalize_short_code(trimmed) {
        Some(normalized) => Ok(ScanInput::ShortCode(normalized)),
        None => match crypto::parse_qr_payload(qr_key, trimmed) {
            Ok(token) => Ok(ScanInput::Token(token)),
            Err(_) if is_plaintext_token(trimmed) => Ok(ScanInput::Token(trimmed.to_string())),
            Err(_) => Err("Format kode voucher tidak valid"),
        },
    }
}

async fn resolve_cashier_user_id(
    state: &AppState,
    tenant_id: i64,
) -> Result<i64, (StatusCode, Json<ScanResult>)> {
    match crate::db::get_tenant_user_id(&state.pool, tenant_id).await {
        Ok(Some(uid)) => Ok(uid),
        Ok(None) => {
            tracing::error!("Tenant id={} tidak memiliki operator kasir aktif", tenant_id);
            Err((
                StatusCode::FORBIDDEN,
                Json(invalid_scan_result(
                    "Akun operator kasir stan ini belum tersedia atau tidak aktif.",
                )),
            ))
        }
        Err(err) => {
            tracing::error!("Gagal mencari operator kasir tenant_id={}: {}", tenant_id, err);
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(invalid_scan_result("Gagal memverifikasi akun kasir.")),
            ))
        }
    }
}
async fn run_token_scan(
    state: &Arc<AppState>,
    tenant_id: i64,
    user_id: i64,
    token: &str,
    items: Option<&[OrderLineIn]>,
) -> Result<ScanResult, sqlx::Error> {
    let token_hash = crypto::hash_token(token);
    crate::db::scan_by_token_hash_with_mode(
        &state.pool,
        &token_hash,
        tenant_id,
        user_id,
        items,
        state.config.demo_mode,
    )
    .await
}

async fn run_short_code_scan(
    state: &Arc<AppState>,
    tenant_id: i64,
    user_id: i64,
    normalized_code: &str,
    items: Option<&[OrderLineIn]>,
) -> Result<ScanResult, sqlx::Error> {
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today = Utc::now().with_timezone(&wib).date_naive();
    let date_str = today.format("%Y-%m-%d").to_string();
    let code_hash = crypto::short_code_hash(&state.config.short_key, &date_str, normalized_code);
    crate::db::scan_by_short_code_with_mode(
        &state.pool,
        &code_hash,
        today,
        tenant_id,
        user_id,
        items,
        state.config.demo_mode,
    )
    .await
}

async fn finish_scan(
    rate_limiter: &crate::rate_limit::RateLimiter,
    rate_keys: &[String],
    res: Result<ScanResult, sqlx::Error>,
) -> Result<Json<ScanResult>, (StatusCode, Json<ScanResult>)> {
    match res {
        Ok(r) => {
            if r.result == "ok" {
                rate_limiter.reset_keys(rate_keys).await;
            } else if r.result == "invalid" {
                rate_limiter.record_failure_keys(rate_keys).await;
            }
            Ok(Json(r))
        }
        Err(err) => {
            tracing::error!("Scan error: {:?}", err);
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(invalid_scan_result("Gagal memproses voucher di database")),
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct ScanPayloadRequest {
    #[serde(default, alias = "token", alias = "short_code", alias = "code", alias = "payload")]
    pub qr: String,
    #[serde(default)]
    pub items: Option<Vec<OrderLineIn>>,
}

#[allow(clippy::result_large_err)]
pub async fn handle_scan_qr(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    Json(payload): Json<ScanPayloadRequest>,
) -> Result<Json<ScanResult>, (StatusCode, Json<ScanResult>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(invalid_scan_result(
                "Kasir belum terhubung ke stan kantin. Silakan hubungkan lewat kode pairing terlebih dahulu.",
            )),
        ));
    }

    if let Ok(Some(tenant)) = crate::db::get_tenant(&state.pool, tenant_id).await {
        if !tenant.is_open {
            return Ok(Json(invalid_scan_result(
                "Stan sedang ditutup. Buka kembali stan untuk memindai voucher.",
            )));
        }
    }

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let rate_keys = vec![
        format!("qr:ip:{}", client_ip),
        format!("qr:tenant:{}", tenant_id),
    ];
    if state.rate_limiter_code.is_any_blocked(&rate_keys).await {
        return Ok(Json(invalid_scan_result(
            "Terlalu banyak percobaan scan salah. Silakan tunggu 1 menit.",
        )));
    }

    let parsed = match parse_scan_input(&state.config.qr_key, payload.qr.trim()) {
        Ok(p) => p,
        Err(msg) => {
            state.rate_limiter_code.record_failure_keys(&rate_keys).await;
            return Ok(Json(invalid_scan_result(msg)));
        }
    };
    let user_id = match resolve_cashier_user_id(&state, tenant_id).await {
        Ok(uid) => uid,
        Err(err) => return Err(err),
    };
    let res = match parsed {
        ScanInput::Token(token) => {
            run_token_scan(&state, tenant_id, user_id, &token, payload.items.as_deref()).await
        }
        ScanInput::ShortCode(code) => {
            run_short_code_scan(&state, tenant_id, user_id, &code, payload.items.as_deref()).await
        }
    };
    finish_scan(&state.rate_limiter_code, &rate_keys, res).await
}

// ── Scan Short Code Endpoint ──────────────────────────────────────

#[derive(Deserialize)]
pub struct ScanCodeRequest {
    #[serde(default, alias = "short_code", alias = "qr", alias = "token", alias = "payload")]
    pub code: String,
    #[serde(default)]
    pub items: Option<Vec<OrderLineIn>>,
}

#[allow(clippy::result_large_err)]
pub async fn handle_scan_code(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    Json(payload): Json<ScanCodeRequest>,
) -> Result<Json<ScanResult>, (StatusCode, Json<ScanResult>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(invalid_scan_result(
                "Kasir belum terhubung ke stan kantin. Silakan hubungkan lewat kode pairing terlebih dahulu.",
            )),
        ));
    }

    if let Ok(Some(tenant)) = crate::db::get_tenant(&state.pool, tenant_id).await {
        if !tenant.is_open {
            return Ok(Json(invalid_scan_result(
                "Stan sedang ditutup. Buka kembali stan untuk memindai voucher.",
            )));
        }
    }

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let rate_keys = vec![
        format!("code:ip:{}", client_ip),
        format!("code:tenant:{}", tenant_id),
    ];
    if state.rate_limiter_short_code.is_any_blocked(&rate_keys).await {
        return Ok(Json(invalid_scan_result(
            "Terlalu banyak percobaan memasukkan kode salah. Silakan tunggu 1 menit.",
        )));
    }

    let parsed = match parse_code_input(&state.config.qr_key, &payload.code) {
        Ok(p) => p,
        Err(msg) => {
            state
                .rate_limiter_short_code
                .record_failure_keys(&rate_keys)
                .await;
            return Ok(Json(invalid_scan_result(msg)));
        }
    };
    let user_id = match resolve_cashier_user_id(&state, tenant_id).await {
        Ok(uid) => uid,
        Err(err) => return Err(err),
    };
    let res = match parsed {
        ScanInput::ShortCode(code) => {
            run_short_code_scan(&state, tenant_id, user_id, &code, payload.items.as_deref()).await
        }
        ScanInput::Token(token) => {
            run_token_scan(&state, tenant_id, user_id, &token, payload.items.as_deref()).await
        }
    };
    finish_scan(&state.rate_limiter_short_code, &rate_keys, res).await
}

// ── Ringkasan Hari Ini & Menu ─────────────────────────────────────

pub async fn handle_today(State(state): State<Arc<AppState>>, jar: CookieJar) -> Json<TodayData> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Json(TodayData {
            count: 0,
            total: 0,
            recent: vec![],
        });
    }

    let stats = crate::db::get_tenant_today_stats(&state.pool, tenant_id)
        .await
        .unwrap_or(TodayData {
            count: 0,
            total: 0,
            recent: vec![],
        });
    Json(stats)
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    pub month: Option<String>,
}

/// Validasi parameter `month` (`YYYY-MM`) untuk riwayat kasir:
/// default bulan berjalan dalam WIB, menolak format tidak valid, bulan masa depan,
/// atau lebih dari 12 bulan ke belakang dengan HTTP 400.
pub fn resolve_history_month(
    raw: Option<&str>,
    today_wib: NaiveDate,
) -> Result<NaiveDate, (StatusCode, Json<serde_json::Value>)> {
    let current_month = NaiveDate::from_ymd_opt(today_wib.year(), today_wib.month(), 1)
        .expect("tanggal awal bulan selalu valid");

    let target_month = match raw {
        Some(m) => crate::routes::finance::parse_strict_month(m)
            .map_err(|e| e.to_status_and_json())?,
        None => current_month,
    };

    let months_back = (current_month.year() - target_month.year()) * 12
        + (current_month.month() as i32 - target_month.month() as i32);

    if months_back < 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Bulan tidak boleh di masa depan."
            })),
        ));
    }
    if months_back > 12 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Riwayat kasir hanya tersedia maksimal 12 bulan ke belakang."
            })),
        ));
    }

    Ok(target_month)
}

/// GET /api/history?month=YYYY-MM — riwayat scan voucher bulanan khusus stan sesi kasir aktif.
pub async fn handle_history(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<TenantHistoryData>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Sesi kasir tidak sah atau kedaluwarsa. Silakan hubungkan perangkat kembali."
            })),
        ));
    }

    let wib = FixedOffset::east_opt(7 * 3600).expect("offset WIB selalu valid");
    let today_wib = Utc::now().with_timezone(&wib).date_naive();
    let month_start = resolve_history_month(query.month.as_deref(), today_wib)?;

    let history = crate::db::get_tenant_monthly_history(&state.pool, tenant_id, month_start)
        .await
        .map_err(|e| {
            tracing::error!("Gagal memuat riwayat bulanan stan {}: {}", tenant_id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": "Gagal memuat riwayat transaksi bulanan dari database."
                })),
            )
        })?;

    Ok(Json(history))
}

pub async fn handle_menu(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Json<serde_json::Value> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Json(serde_json::json!({ "items": [] }));
    }

    let items = crate::db::list_menu_items(&state.pool, tenant_id, true)
        .await
        .unwrap_or_default();
    Json(serde_json::json!({ "items": items }))
}

async fn extract_tenant_id(state: &AppState, jar: &CookieJar, now_unix: i64) -> i64 {
    if let Some(cookie) = jar.get(TENANT_COOKIE) {
        if let Some(sess) =
            crypto::decode_tenant_session_with_device(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(true) = crate::db::is_tenant_and_device_valid(
                &state.pool,
                sess.tenant_id,
                sess.version,
                sess.device_id,
                sess.device_version,
            )
            .await
            {
                if let Some(did) = sess.device_id {
                    crate::db::touch_master_device_last_seen(&state.pool, did).await;
                }
                crate::db::touch_tenant_device_last_seen(&state.pool, sess.tenant_id).await;
                return sess.tenant_id;
            }
        }
    }
    0
}

// ── Simulasi Voucher Demo (KHUSUS DEMO_MODE=true & APP_ENV=dev) ───

/// POST /api/scan/demo-voucher
/// Menerbitkan/mengambil contoh voucher demo fresh yang ditandatangani HMAC-SHA256 sah
/// agar kasir dapat mengetes simulasi scan demo atau ketik kode manual.
pub async fn handle_scan_demo_voucher(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if !state.config.demo_mode || state.config.env != "dev" {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Endpoint simulasi demo hanya aktif saat DEMO_MODE=true." })),
        ));
    }

    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah." })),
        ));
    }

    let (outcome, staff_name, unit, amount) =
        crate::issuer::issue_demo_voucher_for_scan(&state.pool, &state.config)
            .await
            .map_err(|e| {
                tracing::error!("Gagal menyiapkan voucher simulasi demo: {}", e);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "Gagal membuat voucher simulasi demo." })),
                )
            })?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "voucherId": outcome.voucher_id,
        "qr_payload": outcome.qr_payload,
        "short_code": outcome.short_code,
        "staff_name": staff_name,
        "unit": unit,
        "amount": amount,
    })))
}

// ── Profil & Media Stan Kantin (Kasir) ────────────────────────────

fn tenant_profile_json(t: &crate::models::Tenant) -> serde_json::Value {
    serde_json::json!({
        "id": t.id,
        "name": t.name,
        "stall": t.stall_location.clone().unwrap_or_default(),
        "owner": t.owner_name,
        "description": t.description,
        "menuCategory": t.menu_category,
        "openHours": if t.open_hours.trim().is_empty() { "10:00 – 16:00 WIB".to_string() } else { t.open_hours.clone() },
        "contactPhone": t.contact_phone,
        "bankName": t.bank_name.clone().unwrap_or_default(),
        "bankAccount": t.bank_account.clone().unwrap_or_default(),
        "bankChangePending": t.bank_change_pending,
        "bankChangedAt": t.bank_changed_at.map(|d| d.to_rfc3339()),
        "active": t.is_active,
        "isOpen": t.is_open,
        "hasDevice": t.has_device,
        "hasLogo": t.has_logo,
        "hasCover": t.has_cover,
        "logoUrl": if t.has_logo { Some(format!("/api/tenants/{}/avatar", t.id)) } else { None },
        "coverUrl": if t.has_cover { Some(format!("/api/tenants/{}/cover", t.id)) } else { None },
    })
}

/// GET /api/scan/profile — lihat profil stan aktif kasir.
pub async fn handle_scan_profile_get(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }

    let tenant = crate::db::get_tenant(&state.pool, tenant_id)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Gagal memuat profil stan." })),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Stan kantin tidak ditemukan." })),
            )
        })?;

    Ok(Json(serde_json::json!({ "profile": tenant_profile_json(&tenant) })))
}

/// PUT /api/scan/profile — ubah profil stan & rekening (rekening berubah menandai perlu verifikasi Keuangan).
pub async fn handle_scan_profile_update(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    Json(payload): Json<TenantCashierProfileInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }

    let name = payload.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama stan wajib diisi (1–100 karakter)." })),
        ));
    }
    if payload.owner.as_deref().unwrap_or("").trim().chars().count() > 100 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama pemilik terlalu panjang (maksimal 100 karakter)." })),
        ));
    }
    if payload.description.chars().count() > 500
        || payload.menu_category.chars().count() > 80
        || payload.open_hours.chars().count() > 60
        || payload.contact_phone.chars().count() > 40
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Panjang teks profil melebihi batas karakter." })),
        ));
    }
    if payload.bank_name.as_deref().unwrap_or("").chars().count() > 50
        || payload.bank_account.as_deref().unwrap_or("").chars().count() > 30
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama bank/e-wallet atau nomor rekening terlalu panjang." })),
        ));
    }

    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let result = crate::db::update_tenant_profile_and_bank_by_cashier(
        &state.pool,
        tenant_id,
        &payload,
        Some(&client_ip),
    )
    .await
    .map_err(|e| {
        tracing::warn!("Gagal menyimpan profil stan {}: {}", tenant_id, e);
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Gagal memperbarui profil stan (nama mungkin sudah digunakan stan lain)."
            })),
        )
    })?;

    let Some((updated, diff)) = result else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Stan tidak ditemukan." })),
        ));
    };

    Ok(Json(serde_json::json!({
        "ok": true,
        "bankChangePending": diff.bank_changed || updated.bank_change_pending,
        "profile": tenant_profile_json(&updated),
    })))
}

#[derive(Deserialize)]
pub struct TenantOpenStatusInput {
    #[serde(rename = "isOpen", alias = "is_open")]
    pub is_open: bool,
}

/// PUT /api/scan/profile/open — buka/tutup stan sementara (menonaktifkan pemindaian saat tutup).
pub async fn handle_scan_profile_open(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    Json(payload): Json<TenantOpenStatusInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }

    let actor_user_id = crate::db::get_tenant_user_id(&state.pool, tenant_id)
        .await
        .ok()
        .flatten();
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let updated = crate::db::set_tenant_open_status(
        &state.pool,
        tenant_id,
        payload.is_open,
        actor_user_id,
        Some(&client_ip),
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal mengubah status buka/tutup stan {}: {}", tenant_id, e);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Gagal menyimpan status operasi stan." })),
        )
    })?;

    let Some(is_open) = updated else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Stan kantin tidak ditemukan." })),
        ));
    };

    Ok(Json(serde_json::json!({
        "ok": true,
        "isOpen": is_open,
    })))
}

#[derive(Deserialize)]
pub struct PayoutHistoryQuery {
    pub mode: Option<String>,
    pub date: Option<String>,
    pub month: Option<String>,
}

/// GET /api/payout/history?mode=today|date|month — log pencairan stan untuk kasir.
pub async fn handle_payout_history(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<PayoutHistoryQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }

    let wib = FixedOffset::east_opt(7 * 3600).expect("offset WIB selalu valid");
    let today = Utc::now().with_timezone(&wib).date_naive();
    let mode = query.mode.as_deref().unwrap_or("today");

    let (from_date, to_date) = match mode {
        "today" => (today, today),
        "date" => {
            let parsed = query
                .date
                .as_deref()
                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                .unwrap_or(today);
            (parsed, parsed)
        }
        "month" => {
            let month_start = match query.month.as_deref() {
                Some(raw) => crate::routes::finance::parse_strict_month(raw)
                    .map_err(|e| e.to_status_and_json())?,
                None => NaiveDate::from_ymd_opt(today.year(), today.month(), 1)
                    .expect("tanggal awal bulan selalu valid"),
            };
            let next_month = if month_start.month() == 12 {
                NaiveDate::from_ymd_opt(month_start.year() + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(month_start.year(), month_start.month() + 1, 1)
            }
            .expect("tanggal bulan berikutnya selalu valid");
            let month_end = next_month.pred_opt().expect("tanggal akhir bulan selalu valid");
            (month_start, month_end)
        }
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "Parameter mode harus 'today', 'date', atau 'month'."
                })),
            ));
        }
    };

    let items = crate::db::get_tenant_payout_history(
        &state.pool,
        tenant_id,
        Some(from_date),
        Some(to_date),
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal memuat log pencairan stan {}: {}", tenant_id, e);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Gagal memuat log pencairan." })),
        )
    })?;

    Ok(Json(serde_json::json!({
        "mode": mode,
        "from": from_date.format("%Y-%m-%d").to_string(),
        "to": to_date.format("%Y-%m-%d").to_string(),
        "items": items,
    })))
}

/// GET /api/scan/pending-count — ringkasan notifikasi payout & rekening ditolak untuk kasir.
pub async fn handle_scan_pending_count(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }

    let (payouts_awaiting_confirm, bank_change_rejected, items) =
        crate::db::get_tenant_notifications(&state.pool, tenant_id)
            .await
            .map_err(|e| {
                tracing::error!("Gagal memuat notifikasi kasir {}: {}", tenant_id, e);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "Gagal memuat notifikasi." })),
                )
            })?;

    Ok(Json(serde_json::json!({
        "payouts_awaiting_confirm": payouts_awaiting_confirm,
        "bank_change_rejected": bank_change_rejected,
        "items": items,
    })))
}

#[derive(Deserialize)]
pub struct ScanNotificationAckRequest {
    #[serde(rename = "notifType", alias = "notif_type")]
    pub notif_type: String,
    #[serde(rename = "refId", alias = "ref_id", default)]
    pub ref_id: String,
}

/// POST /api/scan/notifications/ack — tandai notifikasi kasir sudah dibaca (tanpa menghapus riwayat).
pub async fn handle_scan_notifications_ack(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Json(payload): Json<ScanNotificationAckRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }
    let notif_type = payload.notif_type.trim();
    let ref_id = payload.ref_id.trim();
    if ref_id.is_empty() || ref_id.len() > 128 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "refId notifikasi tidak valid." })),
        ));
    }

    match notif_type {
        "payout_pending" => {
            let payout_id: i64 = ref_id.parse().map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "ID payout tidak valid." })),
                )
            })?;
            let owns: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM payouts WHERE id = $1 AND tenant_id = $2)",
            )
            .bind(payout_id)
            .bind(tenant_id)
            .fetch_one(&state.pool)
            .await
            .map_err(|e| {
                tracing::error!("Gagal verifikasi kepemilikan payout {} tenant {}: {}", payout_id, tenant_id, e);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "Gagal memperbarui notifikasi." })),
                )
            })?;
            if !owns {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "Notifikasi bukan milik stan ini." })),
                ));
            }
        }
        "bank_rejected" => {
            let expected_exact = tenant_id.to_string();
            let expected_prefix = format!("{}:", tenant_id);
            if ref_id != expected_exact && !ref_id.starts_with(&expected_prefix) {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "Notifikasi bukan milik stan ini." })),
                ));
            }
        }
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Tipe notifikasi tidak valid." })),
            ));
        }
    }

    crate::db::ack_notification(&state.pool, "kasir", notif_type, ref_id)
        .await
        .map_err(|e| {
            tracing::error!("Gagal menandai notifikasi kasir {}: {}", tenant_id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Gagal memperbarui notifikasi." })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/scan/pending-count/ack-bank-reject — tandai notifikasi rekening ditolak sudah dibaca kasir.
pub async fn handle_scan_ack_bank_reject(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }
    let ok = crate::db::ack_tenant_bank_rejection(&state.pool, tenant_id)
        .await
        .map_err(|e| {
            tracing::error!("Gagal menandai notifikasi rekening kasir {}: {}", tenant_id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Gagal memperbarui notifikasi." })),
            )
        })?;
    Ok(Json(serde_json::json!({ "ok": true, "acknowledged": ok })))
}

fn detect_image_mime_by_magic_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// POST /api/scan/profile/image — unggah logo atau foto sampul stan (PNG/JPG/WebP, maks 5 MB).
pub async fn handle_scan_profile_image_upload(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let now_unix = Utc::now().timestamp();
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id <= 0 {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi kasir tidak sah atau kedaluwarsa." })),
        ));
    }

    let mut kind = String::new();
    let mut bytes_opt: Option<Vec<u8>> = None;

    while let Some(field) = multipart.next_field().await.map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Permintaan upload gambar tidak valid." })),
        )
    })? {
        let name = field.name().unwrap_or("").to_string();
        if name == "kind" {
            if let Ok(txt) = field.text().await {
                kind = txt.trim().to_ascii_lowercase();
            }
        } else if name == "file" {
            let data = field.bytes().await.map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Gagal membaca isi berkas gambar." })),
                )
            })?;
            if data.len() > MAX_PROFILE_IMAGE_BYTES {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(serde_json::json!({
                        "error": "Ukuran file terlalu besar. Maksimal 5 MB."
                    })),
                ));
            }
            bytes_opt = Some(data.to_vec());
        }
    }

    if kind != "logo" && kind != "cover" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Field 'kind' wajib bernilai 'logo' atau 'cover'." })),
        ));
    }

    let data = bytes_opt.ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Berkas gambar wajib dilampirkan pada field 'file'." })),
        )
    })?;

    if data.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Berkas gambar tidak boleh kosong." })),
        ));
    }

    let mime = detect_image_mime_by_magic_bytes(&data).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Format gambar tidak didukung. Unggah gambar PNG, JPG/JPEG, atau WebP."
            })),
        )
    })?;

    let ok = crate::db::update_tenant_media(&state.pool, tenant_id, &kind, &data, mime)
        .await
        .map_err(|e| {
            tracing::error!("Gagal menyimpan media profil stan {}: {}", tenant_id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Gagal menyimpan gambar ke database." })),
            )
        })?;

    if !ok {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Stan tidak ditemukan." })),
        ));
    }

    let url = if kind == "logo" {
        format!("/api/tenants/{}/avatar", tenant_id)
    } else {
        format!("/api/tenants/{}/cover", tenant_id)
    };

    Ok(Json(serde_json::json!({
        "ok": true,
        "kind": kind,
        "url": url,
        "sizeBytes": data.len(),
    })))
}

async fn serve_tenant_media_inner(
    state: Arc<AppState>,
    tenant_id: i64,
    kind: &str,
) -> axum::response::Response {
    match crate::db::get_tenant_media(&state.pool, tenant_id, kind).await {
        Ok(Some((bytes, mime))) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache".to_string()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn handle_tenant_avatar(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<i64>,
) -> axum::response::Response {
    serve_tenant_media_inner(state, tenant_id, "logo").await
}

pub async fn handle_tenant_cover(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<i64>,
) -> axum::response::Response {
    serve_tenant_media_inner(state, tenant_id, "cover").await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;
    use std::sync::Arc;

    fn test_state() -> Arc<AppState> {
        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"unit-test-scan-key-32-bytes-min-len".to_vec();
        Arc::new(AppState {
            pool: PgPoolOptions::new()
                .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
                .expect("lazy pool gagal dibuat"),
            config: cfg,
            rate_limiter_code: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_short_code: crate::rate_limit::RateLimiter::new(10, 60),
            rate_limiter_pair: crate::rate_limit::RateLimiter::new(8, 60),
            rate_limiter_login: crate::rate_limit::RateLimiter::new(5, 60),
        })
    }

    #[tokio::test]
    async fn pairing_without_code_is_rejected_before_touching_database() {
        let result = handle_scan_pair(
            State(test_state()),
            axum::http::HeaderMap::new(),
            None,
            CookieJar::new(),
            Json(PairRequest {
                code: None,
                label: None,
            }),
        )
        .await;

        match result {
            Err((status, Json(body))) => {
                assert_eq!(status, StatusCode::BAD_REQUEST);
                assert!(!body.ok);
                assert!(body.tenant_id.is_none());
            }
            Ok(_) => panic!("pairing tanpa kode harus ditolak"),
        }
    }

    #[tokio::test]
    async fn pairing_with_blank_code_is_rejected_before_touching_database() {
        let result = handle_scan_pair(
            State(test_state()),
            axum::http::HeaderMap::new(),
            None,
            CookieJar::new(),
            Json(PairRequest {
                code: Some("   ".to_string()),
                label: None,
            }),
        )
        .await;

        match result {
            Err((status, Json(body))) => {
                assert_eq!(status, StatusCode::BAD_REQUEST);
                assert!(!body.ok);
            }
            Ok(_) => panic!("pairing dengan kode kosong harus ditolak"),
        }
    }

    #[test]
    fn scan_qr_payload_dan_token_plaintext_menghasilkan_hash_yang_sama() {
        let key = b"unit-test-scan-key-32-bytes-min-len";
        let token = crypto::generate_token();
        let qr_payload = crypto::create_qr_payload(key, &token);

        let from_qr = match parse_scan_input(key, &qr_payload).expect("QR valid harus bisa diparse") {
            ScanInput::Token(t) => t,
            ScanInput::ShortCode(_) => panic!("QR harus terdeteksi sebagai token"),
        };
        let from_plain = match parse_scan_input(key, &token).expect("token plaintext harus diterima") {
            ScanInput::Token(t) => t,
            ScanInput::ShortCode(_) => panic!("token harus terdeteksi sebagai token"),
        };

        assert_eq!(from_qr, token);
        assert_eq!(from_plain, token);
        assert_eq!(crypto::hash_token(&from_qr), crypto::hash_token(&from_plain));
    }

    #[test]
    fn scan_short_code_plaintext_memakai_hash_yang_sama_dengan_penerbitan() {
        let key = b"unit-test-short-key-32-bytes-min-len";
        let short_code = crypto::generate_short_code();
        let raw_code = short_code.replace(['-', ' '], "");
        let date = "2026-12-15";
        let issuer_hash = crypto::short_code_hash(key, date, &raw_code);

        let normalized = match parse_scan_input(b"qr-key", &short_code)
            .expect("kode pendek plaintext harus diterima")
        {
            ScanInput::ShortCode(c) => c,
            ScanInput::Token(_) => panic!("kode pendek harus terdeteksi sebagai short code"),
        };

        assert_eq!(issuer_hash, crypto::short_code_hash(key, date, &normalized));
    }

    #[test]
    fn resolve_history_month_validation_and_12_month_limit() {
        let today_wib = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();

        assert_eq!(
            resolve_history_month(None, today_wib).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
        );
        assert_eq!(
            resolve_history_month(Some("2026-01"), today_wib).unwrap(),
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()
        );
        assert_eq!(
            resolve_history_month(Some("2025-12"), today_wib).unwrap(),
            NaiveDate::from_ymd_opt(2025, 12, 1).unwrap()
        );

        for invalid in [
            "",
            "2026-1",
            "2026-00",
            "2026-13",
            "26-12",
            "2026/12",
            "2026-12-17",
            "2027-01", // masa depan
            "2025-11", // 13 bulan ke belakang (> 12 bulan)
            "abc",
        ] {
            let (status, _) = resolve_history_month(Some(invalid), today_wib)
                .expect_err(&format!("bulan '{}' wajib ditolak", invalid));
            assert_eq!(status, StatusCode::BAD_REQUEST, "bulan '{}'", invalid);
        }
    }

    #[tokio::test]
    async fn history_endpoint_without_session_returns_401() {
        let res = handle_history(
            State(test_state()),
            CookieJar::new(),
            Query(HistoryQuery {
                month: Some("2026-12".to_string()),
            }),
        )
        .await;

        match res {
            Err((status, _)) => assert_eq!(status, StatusCode::UNAUTHORIZED),
            Ok(_) => panic!("GET /api/history tanpa sesi wajib mengembalikan 401"),
        }
    }

    #[test]
    fn image_magic_bytes_validation_accepts_only_png_jpg_webp() {
        assert_eq!(
            detect_image_mime_by_magic_bytes(b"\x89PNG\r\n\x1a\nxxxx"),
            Some("image/png")
        );
        assert_eq!(
            detect_image_mime_by_magic_bytes(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(
            detect_image_mime_by_magic_bytes(b"RIFF1234WEBPVP8 "),
            Some("image/webp")
        );
        assert_eq!(detect_image_mime_by_magic_bytes(b"<svg onload=alert(1)>"), None);
        assert_eq!(detect_image_mime_by_magic_bytes(b"MZexecutable"), None);
    }
}
