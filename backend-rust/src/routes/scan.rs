use axum::extract::{ConnectInfo, Extension, Query, State};
use axum::http::StatusCode;
use axum::Json;
use axum_extra::extract::cookie::CookieJar;
use chrono::{Datelike, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;

use crate::crypto::{self, TenantSession};
use crate::models::{OrderLineIn, ScanResult, TenantHistoryData, TodayData};
use crate::AppState;
const TENANT_COOKIE: &str = "tenant_sess";

#[derive(Serialize)]
pub struct ScanMeResponse {
    pub authenticated: bool,
    pub role: String,
    #[serde(rename = "tenantId", skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<i64>,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall: Option<String>,
    #[serde(rename = "stallLocation", skip_serializing_if = "Option::is_none")]
    pub stall_location: Option<String>,
}

pub async fn handle_scan_me(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Json<ScanMeResponse> {
    let now_unix = Utc::now().timestamp();

    if let Some(cookie) = jar.get(TENANT_COOKIE) {
        if let Some(sess) =
            crypto::decode_tenant_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(true) =
                crate::db::is_session_valid(&state.pool, sess.tenant_id, sess.version).await
            {
                if let Ok(Some(tenant)) = crate::db::get_tenant(&state.pool, sess.tenant_id).await {
                    return Json(ScanMeResponse {
                        authenticated: true,
                        role: "tenant".to_string(),
                        tenant_id: Some(sess.tenant_id),
                        display_name: Some(tenant.name.clone()),
                        stall: Some(tenant.name),
                        stall_location: tenant.stall_location,
                    });
                }
            }
        }
    }

    Json(ScanMeResponse {
        authenticated: false,
        role: String::new(),
        tenant_id: None,
        display_name: None,
        stall: None,
        stall_location: None,
    })
}

#[derive(Deserialize)]
pub struct PairRequest {
    #[serde(default)]
    pub code: Option<String>,
}

#[derive(Serialize)]
pub struct PairResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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

    // Pairing HANYA diizinkan melalui kode pairing 10 karakter sekali pakai yang masih berlaku.
    let raw_code = payload.code.unwrap_or_default().trim().to_string();
    if raw_code.is_empty() {
        state.rate_limiter_pair.record_failure(&rate_key).await;
        return Err((
            StatusCode::BAD_REQUEST,
            Json(PairResponse {
                ok: false,
                tenant_id: None,
                stall: None,
                error: Some("Kode pairing 10 karakter wajib diisi.".to_string()),
            }),
        ));
    }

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
                    tenant_id: None,
                    stall: None,
                    error: Some(
                        "Kode pairing tidak valid atau sudah digunakan. Minta kode baru dari Admin IT."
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
                    tenant_id: None,
                    stall: None,
                    error: Some("Terjadi kesalahan saat memverifikasi kode pairing.".to_string()),
                }),
            ))
        }
    }
}

#[derive(Serialize)]
pub struct TenantOption {
    pub id: i64,
    pub name: String,
    pub stall: String,
}

/// Endpoint daftar stan untuk kasir TIDAK lagi terbuka ke publik (A1).
/// Mengembalikan 401 kecuali pemanggil membawa sesi `tenant_sess` atau `admin_sess` yang valid.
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
                        })
                        .collect();
                    return Ok(Json(serde_json::json!({ "tenants": options })));
                }
            }
        }
    }

    // Cek sesi kasir aktif -> hanya kembalikan data minimal miliknya sendiri
    let tenant_id = extract_tenant_id(&state, &jar, now_unix).await;
    if tenant_id > 0 {
        if let Ok(Some(t)) = crate::db::get_tenant(&state.pool, tenant_id).await {
            if t.is_active {
                let own = vec![TenantOption {
                    id: t.id,
                    name: t.name,
                    stall: t.stall_location.unwrap_or_default(),
                }];
                return Ok(Json(serde_json::json!({ "tenants": own })));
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

/// Logout kasir — putus sesi di server (naikkan session_version) dan hapus cookie tenant_sess
/// Frontend memanggil POST /keluar atau POST /api/scan/logout
pub async fn handle_scan_logout(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> (CookieJar, Json<serde_json::Value>) {
    let now_unix = Utc::now().timestamp();
    if let Some(cookie) = jar.get(TENANT_COOKIE) {
        if let Some(sess) =
            crypto::decode_tenant_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            let _ = crate::db::revoke_tenant_session(&state.pool, sess.tenant_id).await;
        }
    }
    let clear = crate::cookies::clear_tenant_session_cookie(&state.config);
    (jar.add(clear), Json(serde_json::json!({ "ok": true })))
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
    crate::db::scan_by_token_hash(&state.pool, &token_hash, tenant_id, user_id, items).await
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
    crate::db::scan_by_short_code(&state.pool, &code_hash, today, tenant_id, user_id, items).await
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
            crypto::decode_tenant_session(&state.config.qr_key, cookie.value(), now_unix)
        {
            if let Ok(true) =
                crate::db::is_session_valid(&state.pool, sess.tenant_id, sess.version).await
            {
                return sess.tenant_id;
            }
        }
    }
    0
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
            Json(PairRequest { code: None }),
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
}
