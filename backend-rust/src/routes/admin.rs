use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::net::SocketAddr;
use std::sync::Arc;

use crate::models::{MenuItemInput, StaffInput, TenantInput};
use crate::AppState;

fn get_admin_user_id(jar: &CookieJar, key: &[u8]) -> Option<i64> {
    let now_unix = chrono::Utc::now().timestamp();
    jar.get("admin_sess")
        .and_then(|c| crate::crypto::decode_admin_session(key, c.value(), now_unix))
        .filter(|s| s.role == "admin")
        .map(|s| s.user_id)
}

fn db_err_internal(
    context: &str,
    e: impl std::fmt::Display,
) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!("{}: {}", context, e);
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "error": "Terjadi kesalahan internal pada server." })),
    )
}

fn db_err_bad_request(
    context: &str,
    e: impl std::fmt::Display,
) -> (StatusCode, Json<serde_json::Value>) {
    tracing::warn!("{}: {}", context, e);
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": "Data yang dikirim tidak valid atau bentrok dengan data yang sudah ada." })),
    )
}

// ── Admin Staff CRUD ──────────────────────────────────────────────

#[derive(Deserialize)]
pub struct StaffQuery {
    pub q: Option<String>,
}

pub async fn handle_admin_staff_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<StaffQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let staff = crate::db::list_staff(&state.pool, query.q.as_deref())
        .await
        .map_err(|e| db_err_internal("Gagal memuat daftar staf", e))?;

    let total = staff.len();
    let total_active = staff.iter().filter(|s| s.is_active).count();

    Ok(Json(serde_json::json!({
        "staff": staff,
        "total": total,
        "totalActive": total_active,
        "q": query.q.unwrap_or_default(),
    })))
}

pub async fn handle_admin_staff_get(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let staff = crate::db::get_staff(&state.pool, id)
        .await
        .map_err(|e| db_err_internal("Gagal memuat detail staf", e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Staf tidak ditemukan" })),
            )
        })?;

    Ok(Json(serde_json::json!({ "staff": staff })))
}

pub async fn handle_admin_staff_create(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<StaffInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = crate::db::create_staff(&state.pool, &payload)
        .await
        .map_err(|e| db_err_bad_request("Gagal menambah staf", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "STAFF_CREATE",
        None,
        serde_json::json!({
            "staff_id": id,
            "name": payload.name.trim(),
            "email": payload.email.trim().to_lowercase(),
            "unit": payload.unit.trim(),
        }),
        Some("Penambahan data staf oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

pub async fn handle_admin_staff_update(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
    Json(payload): Json<StaffInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let before = crate::db::get_staff(&state.pool, id)
        .await
        .map_err(|e| db_err_internal("Gagal memeriksa staf sebelum update", e))?;

    crate::db::update_staff(&state.pool, id, &payload)
        .await
        .map_err(|e| db_err_bad_request("Gagal memperbarui staf", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "STAFF_UPDATE",
        None,
        serde_json::json!({
            "staff_id": id,
            "before": before.as_ref().map(|s| serde_json::json!({
                "name": s.name,
                "email": s.email,
                "unit": s.unit,
                "is_active": s.is_active,
            })),
            "after": {
                "name": payload.name.trim(),
                "email": payload.email.trim().to_lowercase(),
                "unit": payload.unit.trim(),
                "is_active": payload.is_active,
            }
        }),
        Some("Pembaruan data staf oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_staff_toggle(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let new_active = crate::db::toggle_staff(&state.pool, id)
        .await
        .map_err(|e| db_err_bad_request("Gagal mengubah status aktif staf", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "STAFF_TOGGLE",
        None,
        serde_json::json!({
            "staff_id": id,
            "is_active": new_active,
        }),
        Some(if new_active {
            "Staf diaktifkan oleh Admin IT"
        } else {
            "Staf dinonaktifkan oleh Admin IT"
        }),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "isActive": new_active })))
}

pub async fn handle_admin_staff_delete(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::delete_staff(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
        })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "STAFF_DELETE",
        None,
        serde_json::json!({ "staff_id": id }),
        Some("Penghapusan data staf tanpa riwayat voucher oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_staff_resend_voucher(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let msg = crate::issuer::resend_single_voucher(&state.pool, &state.config, id)
        .await
        .map_err(|e| {
            tracing::warn!("Gagal kirim ulang voucher staf id={}: {}", id, e);
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
        })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "VOUCHER_RESENT",
        None,
        serde_json::json!({ "staff_id": id }),
        Some("Pembuatan ulang token dan pengiriman ulang email voucher"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

// ── Admin Tenants CRUD ────────────────────────────────────────────

pub async fn handle_admin_tenants_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let tenants = crate::db::list_tenants(&state.pool)
        .await
        .map_err(|e| db_err_internal("Gagal memuat daftar tenant", e))?;

    Ok(Json(serde_json::json!({ "tenants": tenants })))
}

pub async fn handle_admin_tenant_create(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<TenantInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = crate::db::create_tenant(&state.pool, &payload)
        .await
        .map_err(|e| db_err_bad_request("Gagal menambah stan kantin", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_CREATE",
        None,
        serde_json::json!({
            "tenant_id": id,
            "name": payload.name.trim(),
            "bank_name": payload.bank_name,
            "bank_account": payload.bank_account,
        }),
        Some("Penambahan stan kantin baru oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

pub async fn handle_admin_tenant_update(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
    Json(payload): Json<TenantInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let diff = crate::db::update_tenant_with_diff(&state.pool, id, &payload, user_id)
        .await
        .map_err(|e| db_err_bad_request("Gagal memperbarui data stan kantin", e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Stan kantin tidak ditemukan." })),
            )
        })?;

    // T-3 / A7: Jejak audit sebelum & sesudah perubahan data rekening / info stan
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_BANK_UPDATE",
        None,
        serde_json::json!({
            "tenant_id": id,
            "name": payload.name.trim(),
            "bank_changed": diff.bank_changed,
            "old_bank_name": diff.old_bank_name,
            "old_bank_account": diff.old_bank_account,
            "new_bank_name": diff.new_bank_name,
            "new_bank_account": diff.new_bank_account,
        }),
        Some(if diff.bank_changed {
            "Perubahan rekening bank pencairan stan oleh Admin IT (butuh verifikasi Biro Keuangan)"
        } else {
            "Pembaruan profil stan kantin oleh Admin IT"
        }),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "bankChangePending": diff.bank_changed
    })))
}

pub async fn handle_admin_tenant_delete(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::delete_tenant(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
        })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_DELETE",
        None,
        serde_json::json!({ "tenant_id": id }),
        Some("Penghapusan stan kantin tanpa transaksi oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_tenant_issue_code(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let code = crate::db::issue_pairing_code(&state.pool, id)
        .await
        .map_err(|e| db_err_bad_request("Gagal menerbitkan kode pairing stan", e))?;

    // T-3: Jejak audit saat kode pairing diterbitkan
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_PAIRING_CODE_ISSUED",
        None,
        serde_json::json!({ "tenant_id": id, "ttl_minutes": crate::db::PAIRING_CODE_TTL_MINUTES }),
        Some("Penerbitan kode aktivasi pairing kasir (berlaku 15 menit, sekali pakai)"),
        Some(&ip),
    )
    .await;

    let formatted = crate::crypto::format_pairing_code(&code);
    Ok(Json(serde_json::json!({
        "ok": true,
        "code": formatted,
        "expiresInMinutes": crate::db::PAIRING_CODE_TTL_MINUTES
    })))
}

pub async fn handle_admin_tenant_revoke(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::revoke_devices(&state.pool, id)
        .await
        .map_err(|e| db_err_bad_request("Gagal mencabut perangkat kasir stan", e))?;

    // T-3: Jejak audit saat seluruh perangkat kasir dicabut
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_DEVICES_REVOKED",
        None,
        serde_json::json!({ "tenant_id": id }),
        Some("Pencabutan seluruh perangkat aktif kasir stan"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_tenant_toggle(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let result = crate::db::toggle_tenant(&state.pool, id)
        .await
        .map_err(|e| db_err_internal("Gagal mengubah status stan kantin", e))?;

    let Some((new_active, name)) = result else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Stan kantin tidak ditemukan." })),
        ));
    };

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_TOGGLE",
        None,
        serde_json::json!({
            "tenant_id": id,
            "name": name,
            "is_active": new_active,
        }),
        Some(if new_active {
            "Stan kantin diaktifkan kembali oleh Admin Super IT"
        } else {
            "Stan kantin ditangguhkan (suspend) oleh Admin Super IT"
        }),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "id": id,
        "active": new_active,
        "name": name,
    })))
}

// ── Master Pairing Code Global & Perangkat Master ─────────────────

fn master_pairing_json(status: &crate::db::MasterPairingStatus) -> serde_json::Value {
    let wib = wib_offset();
    let qr_png_base64 =
        crate::mailer::generate_qr_png_base64(&status.qr_payload).unwrap_or_default();
    serde_json::json!({
        "configured": true,
        "code": status.code,
        "formattedCode": status.formatted_code,
        "qrPayload": status.qr_payload,
        "qrPngBase64": qr_png_base64,
        "codeVersion": status.code_version,
        "createdAt": status.created_at.with_timezone(&wib).to_rfc3339(),
        "updatedAt": status.updated_at.with_timezone(&wib).to_rfc3339(),
    })
}

pub async fn handle_admin_master_pairing_get(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let status = crate::db::get_master_pairing(&state.pool, &state.config.qr_key)
        .await
        .map_err(|e| db_err_internal("Gagal membaca Master Pairing Code", e))?;

    match status {
        Some(st) => Ok(Json(master_pairing_json(&st))),
        None => Ok(Json(serde_json::json!({ "configured": false }))),
    }
}

pub async fn handle_admin_master_pairing_generate(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let status = crate::db::generate_master_pairing(&state.pool, &state.config.qr_key, user_id)
        .await
        .map_err(|e| db_err_internal("Gagal membuat ulang Master Pairing Code", e))?;

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MASTER_PAIRING_REGENERATED",
        None,
        serde_json::json!({
            "code_version": status.code_version,
        }),
        Some("Admin Super IT membuat ulang Master Pairing Code global (kode lama otomatis tidak berlaku)"),
        Some(&ip),
    )
    .await;

    Ok(Json(master_pairing_json(&status)))
}

pub async fn handle_admin_master_devices_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let devices = crate::db::list_master_devices(&state.pool)
        .await
        .map_err(|e| db_err_internal("Gagal memuat daftar perangkat kasir Master", e))?;

    Ok(Json(serde_json::json!({ "devices": devices })))
}

pub async fn handle_admin_master_device_revoke(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(device_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let ok = crate::db::revoke_master_device(&state.pool, device_id)
        .await
        .map_err(|e| db_err_internal("Gagal memutus perangkat kasir Master", e))?;

    if !ok {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Perangkat tidak ditemukan." })),
        ));
    }

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MASTER_DEVICE_REVOKED",
        None,
        serde_json::json!({ "device_id": device_id }),
        Some("Admin Super IT memutuskan paksa perangkat kasir Master"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "deviceId": device_id })))
}

pub async fn handle_admin_master_devices_clear_revoked(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let deleted =
        crate::db::delete_revoked_master_devices(&state.pool, user_id, Some(&ip))
            .await
            .map_err(|e| db_err_internal("Gagal membersihkan perangkat kasir revoked", e))?;

    Ok(Json(serde_json::json!({ "ok": true, "deleted": deleted })))
}

// ── Detail Aktivitas Stan Kantin ──────────────────────────────────

#[derive(Deserialize)]
pub struct TenantMonthQuery {
    pub month: Option<String>,
}

#[derive(Deserialize)]
pub struct TenantTransactionQuery {
    pub month: Option<String>,
    pub page: Option<i64>,
    pub q: Option<String>,
}

fn wib_offset() -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(7 * 3600).expect("offset WIB selalu valid")
}

fn resolve_admin_month(
    raw: Option<&str>,
) -> Result<chrono::NaiveDate, (StatusCode, Json<serde_json::Value>)> {
    use chrono::Datelike;
    let today_wib = chrono::Utc::now().with_timezone(&wib_offset()).date_naive();
    let current_month = chrono::NaiveDate::from_ymd_opt(today_wib.year(), today_wib.month(), 1)
        .expect("tanggal awal bulan selalu valid");
    match raw {
        Some(month) => {
            crate::routes::finance::parse_strict_month(month).map_err(|e| e.to_status_and_json())
        }
        None => Ok(current_month),
    }
}

fn month_bounds_wib(
    month_start: chrono::NaiveDate,
) -> (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>, chrono::NaiveDate) {
    use chrono::Datelike;
    let next_month_start = if month_start.month() == 12 {
        chrono::NaiveDate::from_ymd_opt(month_start.year() + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(month_start.year(), month_start.month() + 1, 1)
    }
    .expect("tanggal awal bulan berikutnya selalu valid");
    let wib = wib_offset();
    let start_utc = month_start
        .and_hms_opt(0, 0, 0)
        .expect("jam 00:00:00 selalu valid")
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&chrono::Utc);
    let end_utc = next_month_start
        .and_hms_opt(0, 0, 0)
        .expect("jam 00:00:00 selalu valid")
        .and_local_timezone(wib)
        .unwrap()
        .with_timezone(&chrono::Utc);
    (start_utc, end_utc, next_month_start)
}

async fn ensure_tenant_exists(pool: &sqlx::PgPool, id: i64) -> Result<crate::models::Tenant, ApiError> {
    crate::db::get_tenant(pool, id)
        .await
        .map_err(|e| db_err_internal("Gagal memuat detail stan kantin", e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Stan kantin tidak ditemukan." })),
            )
        })
}

async fn load_tenant_payouts(
    pool: &sqlx::PgPool,
    tenant_id: i64,
    month_range: Option<(chrono::NaiveDate, chrono::NaiveDate)>,
    status_filter: Option<&str>,
    limit: i64,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let (start, end) = match month_range {
        Some((s, e)) => (Some(s), Some(e)),
        None => (None, None),
    };
    let sql = r#"
        SELECT p.id, p.receipt_no, p.amount, p.adjustment_amount, p.adjustment_note,
               p.status::text AS status, p.created_at, p.confirmed_at,
               p.tenant_confirmed_at, p.dispute_reason, p.cancelled_reason,
               creator.display_name AS created_by_name,
               confirmer.display_name AS confirmed_by_name
        FROM payouts p
        LEFT JOIN users creator ON creator.id = p.created_by
        LEFT JOIN users confirmer ON confirmer.id = p.tenant_confirmed_by
        WHERE p.tenant_id = $1
          AND (
            $2::date IS NULL
            OR EXISTS (
                SELECT 1 FROM settlements s
                WHERE s.payout_id = p.id
                  AND s.business_date >= $2::date
                  AND s.business_date < $3::date
            )
            OR (
                (p.created_at AT TIME ZONE 'Asia/Jakarta')::date >= $2::date
                AND (p.created_at AT TIME ZONE 'Asia/Jakarta')::date < $3::date
            )
          )
          AND ($5::text IS NULL OR p.status::text = $5)
        ORDER BY COALESCE(p.tenant_confirmed_at, p.confirmed_at, p.created_at) DESC, p.id DESC
        LIMIT $4
    "#;
    let rows = sqlx::query(sql)
        .bind(tenant_id)
        .bind(start)
        .bind(end)
        .bind(limit)
        .bind(status_filter)
        .fetch_all(pool)
        .await?;

    let mut payouts = Vec::with_capacity(rows.len());
    let wib = wib_offset();
    for r in rows {
        let payout_id: i64 = r.get("id");
        let date_rows = sqlx::query(
            r#"
            SELECT business_date, voucher_count, total_amount, status::text AS status
            FROM settlements
            WHERE payout_id = $1
            ORDER BY business_date ASC
            "#,
        )
        .bind(payout_id)
        .fetch_all(pool)
        .await?;
        let dates: Vec<serde_json::Value> = date_rows
            .iter()
            .map(|d| {
                let business_date: chrono::NaiveDate = d.get("business_date");
                serde_json::json!({
                    "date": business_date.format("%Y-%m-%d").to_string(),
                    "voucher_count": d.get::<i32, _>("voucher_count"),
                    "total_amount": d.get::<i32, _>("total_amount"),
                    "status": d.get::<String, _>("status"),
                })
            })
            .collect();
        let date_from = dates.first().and_then(|v| v.get("date")).cloned();
        let date_to = dates.last().and_then(|v| v.get("date")).cloned();

        let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
        let confirmed_at: Option<chrono::DateTime<chrono::Utc>> = r.get("confirmed_at");
        let tenant_confirmed_at: Option<chrono::DateTime<chrono::Utc>> = r.get("tenant_confirmed_at");
        let confirmation_time = tenant_confirmed_at.or(confirmed_at);

        payouts.push(serde_json::json!({
            "id": payout_id,
            "receipt_no": r.get::<Option<String>, _>("receipt_no"),
            "amount": r.get::<i32, _>("amount"),
            "adjustment_amount": r.get::<i32, _>("adjustment_amount"),
            "adjustment_note": r.get::<Option<String>, _>("adjustment_note"),
            "status": r.get::<String, _>("status"),
            "created_at": created_at.with_timezone(&wib).to_rfc3339(),
            "confirmed_at": confirmation_time.map(|t| t.with_timezone(&wib).to_rfc3339()),
            "created_by": r.get::<Option<String>, _>("created_by_name"),
            "confirmed_by": r.get::<Option<String>, _>("confirmed_by_name"),
            "officer": r.get::<Option<String>, _>("created_by_name"),
            "dispute_reason": r.get::<Option<String>, _>("dispute_reason"),
            "cancelled_reason": r.get::<Option<String>, _>("cancelled_reason"),
            "dates": dates,
            "date_from": date_from,
            "date_to": date_to,
        }));
    }
    Ok(payouts)
}

/// GET /api/admin/tenants/:id/overview?month=YYYY-MM
pub async fn handle_admin_tenant_overview(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(query): Query<TenantMonthQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use chrono::{Datelike, Weekday};
    use std::collections::{HashMap, HashSet};

    let tenant = ensure_tenant_exists(&state.pool, id).await?;
    let month_start = resolve_admin_month(query.month.as_deref())?;
    let (_, _, next_month_start) = month_bounds_wib(month_start);

    let history = crate::db::get_tenant_monthly_history(&state.pool, id, month_start)
        .await
        .map_err(|e| db_err_internal("Gagal memuat riwayat bulanan stan", e))?;
    let mut history_by_date: HashMap<String, crate::models::HistoryDayGroup> = history
        .days
        .into_iter()
        .map(|d| (d.date.clone(), d))
        .collect();

    let holiday_rows: Vec<chrono::NaiveDate> = sqlx::query_scalar(
        "SELECT date FROM holidays WHERE date >= $1 AND date < $2 ORDER BY date ASC",
    )
    .bind(month_start)
    .bind(next_month_start)
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();
    let holidays: HashSet<chrono::NaiveDate> = holiday_rows.into_iter().collect();

    let settlement_rows = sqlx::query(
        r#"
        SELECT s.business_date,
               s.status::text AS settlement_status,
               p.receipt_no
        FROM settlements s
        LEFT JOIN payouts p ON p.id = s.payout_id
        WHERE s.tenant_id = $1
          AND s.business_date >= $2
          AND s.business_date < $3
        "#,
    )
    .bind(id)
    .bind(month_start)
    .bind(next_month_start)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal memuat status settlement stan", e))?;
    let mut settlement_by_date: HashMap<chrono::NaiveDate, (String, Option<String>)> =
        HashMap::new();
    for r in settlement_rows {
        settlement_by_date.insert(
            r.get("business_date"),
            (r.get("settlement_status"), r.get("receipt_no")),
        );
    }

    let mut daily_log = Vec::new();
    let mut working_days: i64 = 0;
    let mut busiest: Option<(String, i64, i64)> = None;
    let mut day = month_start;
    while day < next_month_start {
        let is_weekend = matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
        if !is_weekend && !holidays.contains(&day) {
            working_days += 1;
            let date_str = day.format("%Y-%m-%d").to_string();
            let group = history_by_date.remove(&date_str);
            let (scan_count, amount, void_count, items) = match group {
                Some(g) => (
                    g.count,
                    g.total,
                    g.void_count,
                    serde_json::to_value(g.items).unwrap_or_else(|_| serde_json::json!([])),
                ),
                None => (0, 0, 0, serde_json::json!([])),
            };
            if scan_count > 0
                && busiest
                    .as_ref()
                    .map_or(true, |(_, best_count, best_amount)| {
                        scan_count > *best_count || (scan_count == *best_count && amount > *best_amount)
                    })
            {
                busiest = Some((date_str.clone(), scan_count, amount));
            }
            let (settlement_status, payout_receipt_no) = settlement_by_date
                .get(&day)
                .cloned()
                .unwrap_or_else(|| ("none".to_string(), None));
            daily_log.push(serde_json::json!({
                "date": date_str,
                "scan_count": scan_count,
                "amount": amount,
                "void_count": void_count,
                "settlement_status": settlement_status,
                "payout_receipt_no": payout_receipt_no,
                "items": items,
            }));
        }
        day += chrono::Duration::days(1);
    }

    let avg_amount_per_workday = if working_days > 0 {
        ((history.total as f64 / working_days as f64) * 100.0).round() / 100.0
    } else {
        0.0
    };
    let avg_scan_per_workday = if working_days > 0 {
        ((history.count as f64 / working_days as f64) * 100.0).round() / 100.0
    } else {
        0.0
    };

    let device_rows = sqlx::query(
        r#"
        SELECT d.id, d.label, d.approved_at, d.last_seen_at, d.revoked_at
        FROM tenant_devices d
        JOIN users u ON u.id = d.user_id
        WHERE u.tenant_id = $1
        ORDER BY (d.revoked_at IS NULL) DESC, d.last_seen_at DESC NULLS LAST, d.id DESC
        LIMIT 20
        "#,
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();
    let devices: Vec<serde_json::Value> = device_rows
        .iter()
        .map(|d| {
            let approved_at: chrono::DateTime<chrono::Utc> = d.get("approved_at");
            let last_seen_at: Option<chrono::DateTime<chrono::Utc>> = d.get("last_seen_at");
            let revoked_at: Option<chrono::DateTime<chrono::Utc>> = d.get("revoked_at");
            serde_json::json!({
                "id": d.get::<i64, _>("id"),
                "label": d.get::<String, _>("label"),
                "approved_at": approved_at.with_timezone(&wib_offset()).to_rfc3339(),
                "last_seen_at": last_seen_at.map(|t| t.with_timezone(&wib_offset()).to_rfc3339()),
                "revoked_at": revoked_at.map(|t| t.with_timezone(&wib_offset()).to_rfc3339()),
            })
        })
        .collect();
    let active_sessions: i64 = sqlx::query_scalar(
        r#"
        SELECT count(*)
        FROM sessions s
        JOIN users u ON u.id = s.user_id
        WHERE u.tenant_id = $1
          AND s.revoked_at IS NULL
          AND s.expires_at > now()
        "#,
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await
    .unwrap_or(0);

    let arrears_rows = crate::routes::finance::load_arrears_rows(
        &state.pool,
        next_month_start,
        Some(id),
    )
    .await
    .map_err(|e| db_err_internal("Gagal memuat tunggakan stan", e))?;
    let arrears: Vec<serde_json::Value> = arrears_rows
        .iter()
        .map(|a| {
            serde_json::json!({
                "date": a.business_date.format("%Y-%m-%d").to_string(),
                "count": a.count,
                "amount": a.amount,
            })
        })
        .collect();
    let arrears_total_amount: i64 = arrears_rows.iter().map(|a| a.amount).sum();
    let arrears_total_count: i64 = arrears_rows.iter().map(|a| a.count).sum();

    let pending_payout = load_tenant_payouts(&state.pool, id, None, Some("pending"), 1)
        .await
        .map_err(|e| db_err_internal("Gagal memuat payout pending stan", e))?
        .into_iter()
        .next();
    let last_payout = load_tenant_payouts(&state.pool, id, None, None, 1)
        .await
        .map_err(|e| db_err_internal("Gagal memuat payout terakhir stan", e))?
        .into_iter()
        .next();

    let busiest_day = busiest.map(|(date, scan_count, amount)| {
        serde_json::json!({
            "date": date,
            "scan_count": scan_count,
            "amount": amount,
        })
    });

    Ok(Json(serde_json::json!({
        "month": month_start.format("%Y-%m").to_string(),
        "tenant": {
            "id": tenant.id,
            "name": tenant.name.clone(),
            "stall": tenant.stall_location.clone().unwrap_or_default(),
            "owner": tenant.owner_name.clone(),
            "bank_name": tenant.bank_name.clone(),
            "bank_account": tenant.bank_account.clone(),
            "active": tenant.is_active,
            "has_device": tenant.has_device,
            "menu_count": tenant.menu_count.unwrap_or(0),
            "bank_change_pending": tenant.bank_change_pending,
            "bank_changed_at": tenant.bank_changed_at.map(|t| t.with_timezone(&wib_offset()).to_rfc3339()),
            "description": tenant.description.clone(),
            "menu_category": tenant.menu_category.clone(),
            "open_hours": tenant.open_hours.clone(),
            "contact_phone": tenant.contact_phone.clone(),
            "has_logo": tenant.has_logo,
            "has_cover": tenant.has_cover,
        },
        "device": {
            "has_device": tenant.has_device,
            "active_sessions": active_sessions,
            "devices": devices,
        },
        "kpi": {
            "scan_count": history.count,
            "total_amount": history.total,
            "void_count": history.void_count,
            "working_days": working_days,
            "avg_amount_per_workday": avg_amount_per_workday,
            "avg_scan_per_workday": avg_scan_per_workday,
            "busiest_day": busiest_day,
        },
        "finance": {
            "arrears": arrears,
            "arrears_total_amount": arrears_total_amount,
            "arrears_total_count": arrears_total_count,
            "pending_payout": pending_payout,
            "last_payout": last_payout,
        },
        "daily_log": daily_log,
    })))
}

/// GET /api/admin/tenants/:id/transactions?month=&page=&q=
pub async fn handle_admin_tenant_transactions(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(query): Query<TenantTransactionQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _tenant = ensure_tenant_exists(&state.pool, id).await?;
    let month_start = resolve_admin_month(query.month.as_deref())?;
    let (start_utc, end_utc, _) = month_bounds_wib(month_start);
    let per_page: i64 = 50;
    let page = query.page.unwrap_or(1).max(1);
    let offset = (page - 1) * per_page;
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s));

    let total_rows: i64 = sqlx::query_scalar(
        r#"
        SELECT count(*)
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        WHERE v.used_by_tenant_id = $1
          AND v.used_at IS NOT NULL
          AND v.used_at >= $2
          AND v.used_at < $3
          AND v.status IN ('used', 'void')
          AND ($4::text IS NULL OR s.name ILIKE $4)
        "#,
    )
    .bind(id)
    .bind(start_utc)
    .bind(end_utc)
    .bind(search.as_deref())
    .fetch_one(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal menghitung riwayat scan stan", e))?;

    let total_pages = ((total_rows as f64) / (per_page as f64)).ceil() as i64;
    let total_pages = total_pages.max(1);

    let rows = sqlx::query(
        r#"
        SELECT v.id, v.used_at, s.name AS staff_name, s.unit, v.amount,
               v.status::text AS status, v.void_reason,
               dev.label AS device_label,
               COALESCE(
                   (SELECT p.receipt_no
                    FROM settlements s1
                    JOIN payouts p ON p.id = s1.payout_id
                    WHERE s1.id = v.settlement_id
                    LIMIT 1),
                   (SELECT p.receipt_no
                    FROM settlements s2
                    JOIN payouts p ON p.id = s2.payout_id
                    WHERE s2.tenant_id = v.used_by_tenant_id
                      AND s2.business_date = v.voucher_date
                    ORDER BY p.id DESC
                    LIMIT 1)
               ) AS receipt_no
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        LEFT JOIN LATERAL (
            SELECT d.label
            FROM tenant_devices d
            WHERE d.user_id = v.scanned_by_user_id
            ORDER BY (d.revoked_at IS NULL) DESC, d.approved_at DESC, d.id DESC
            LIMIT 1
        ) dev ON true
        WHERE v.used_by_tenant_id = $1
          AND v.used_at IS NOT NULL
          AND v.used_at >= $2
          AND v.used_at < $3
          AND v.status IN ('used', 'void')
          AND ($4::text IS NULL OR s.name ILIKE $4)
        ORDER BY v.used_at DESC, v.id DESC
        LIMIT $5 OFFSET $6
        "#,
    )
    .bind(id)
    .bind(start_utc)
    .bind(end_utc)
    .bind(search.as_deref())
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal memuat riwayat scan stan", e))?;

    let wib = wib_offset();
    let transactions: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let used_at: chrono::DateTime<chrono::Utc> = r.get("used_at");
            let status: String = r.get("status");
            let voided = status == "void";
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "used_at": used_at.with_timezone(&wib).to_rfc3339(),
                "time_wib": used_at.with_timezone(&wib).format("%H:%M").to_string(),
                "staff_name": r.get::<String, _>("staff_name"),
                "unit": r.get::<String, _>("unit"),
                "amount": r.get::<i32, _>("amount"),
                "status": if voided { "void" } else { "used" },
                "voided": voided,
                "void_reason": r.get::<Option<String>, _>("void_reason"),
                "device_label": r.get::<Option<String>, _>("device_label"),
                "receipt_no": r.get::<Option<String>, _>("receipt_no"),
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "month": month_start.format("%Y-%m").to_string(),
        "transactions": transactions,
        "total": total_rows,
        "page": page,
        "pages": total_pages,
        "perPage": per_page,
        "q": query.q.unwrap_or_default(),
    })))
}

/// GET /api/admin/tenants/:id/payouts?month=YYYY-MM
pub async fn handle_admin_tenant_payouts(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(query): Query<TenantMonthQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _tenant = ensure_tenant_exists(&state.pool, id).await?;
    let month_start = resolve_admin_month(query.month.as_deref())?;
    let (_, _, next_month_start) = month_bounds_wib(month_start);
    let payouts = load_tenant_payouts(
        &state.pool,
        id,
        Some((month_start, next_month_start)),
        None,
        1000,
    )
    .await
    .map_err(|e| db_err_internal("Gagal memuat riwayat pencairan stan", e))?;
    let total = payouts.len();

    Ok(Json(serde_json::json!({
        "month": month_start.format("%Y-%m").to_string(),
        "payouts": payouts,
        "total": total,
    })))
}

// ── Admin Summary & Transactions ──────────────────────────────────

#[derive(Deserialize)]
pub struct DateQuery {
    pub tanggal: Option<String>,
}

pub async fn handle_admin_summary(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let date_str = query
        .tanggal
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| chrono::Utc::now().with_timezone(&wib).format("%Y-%m-%d").to_string());

    let sum_sql = r#"
        SELECT count(*) AS issued,
               count(*) FILTER (WHERE status = 'used') AS used,
               COALESCE(sum(amount) FILTER (WHERE status = 'used'), 0) AS nominal
        FROM vouchers
        WHERE voucher_date = $1::date
    "#;

    let row = sqlx::query(sum_sql)
        .bind(&date_str)
        .fetch_one(&state.pool)
        .await
        .map_err(|e| db_err_internal("Gagal memuat ringkasan harian admin", e))?;

    use sqlx::Row;
    let issued: i64 = row.get("issued");
    let used: i64 = row.get("used");
    let nominal: i64 = row.get("nominal");

    let total_staff_sql = "SELECT count(*) FROM staff";
    let active_staff_sql = "SELECT count(*) FROM staff WHERE is_active";
    let total_tenants_sql = "SELECT count(*) FROM tenants WHERE is_active";

    let total_staff: i64 = sqlx::query_scalar(total_staff_sql)
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);
    let active_staff: i64 = sqlx::query_scalar(active_staff_sql)
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);
    let total_tenants: i64 = sqlx::query_scalar(total_tenants_sql)
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);

    let per_tenant_sql = r#"
        SELECT t.id, t.name, count(v.id) AS count, COALESCE(sum(v.amount), 0) AS amount
        FROM tenants t
        LEFT JOIN vouchers v ON v.used_by_tenant_id = t.id AND v.voucher_date = $1::date AND v.status = 'used'
        WHERE t.is_active
        GROUP BY t.id, t.name
        ORDER BY count(v.id) DESC, t.name ASC
    "#;

    let tenant_rows = sqlx::query(per_tenant_sql)
        .bind(&date_str)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();

    let tenants_usage: Vec<serde_json::Value> = tenant_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "ID": r.get::<i64, _>("id"),
                "Name": r.get::<String, _>("name"),
                "Count": r.get::<i64, _>("count"),
                "Amount": r.get::<i64, _>("amount"),
            })
        })
        .collect();

    let tenant_activity_sql = r#"
        SELECT t.id, t.name,
               count(v.id) FILTER (WHERE v.voucher_date = $1::date) AS today_count,
               COALESCE(sum(v.amount) FILTER (WHERE v.voucher_date = $1::date), 0)::bigint AS today_amount,
               count(v.id) AS month_count,
               COALESCE(sum(v.amount), 0)::bigint AS month_amount
        FROM tenants t
        LEFT JOIN vouchers v
            ON v.used_by_tenant_id = t.id
           AND v.status = 'used'
           AND v.voucher_date >= date_trunc('month', $1::date)::date
           AND v.voucher_date < (date_trunc('month', $1::date) + interval '1 month')::date
        WHERE t.is_active
        GROUP BY t.id, t.name
        ORDER BY today_count DESC, month_count DESC, t.name ASC
    "#;
    let activity_rows = sqlx::query(tenant_activity_sql)
        .bind(&date_str)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();
    let tenant_activity: Vec<serde_json::Value> = activity_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "today_count": r.get::<i64, _>("today_count"),
                "today_amount": r.get::<i64, _>("today_amount"),
                "month_count": r.get::<i64, _>("month_count"),
                "month_amount": r.get::<i64, _>("month_amount"),
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "date": date_str,
        "sum": {
            "Issued": issued,
            "Used": used,
            "Nominal": nominal,
        },
        "unused": issued - used,
        "pct": if issued > 0 { (used as f64 / issued as f64 * 100.0) as i64 } else { 0 },
        "tenantsUsage": tenants_usage,
        "tenantActivity": tenant_activity,
        "recent": [],
        "totalStaff": total_staff,
        "activeStaff": active_staff,
        "totalTenants": total_tenants,
    })))
}

#[derive(Deserialize)]
pub struct TxQuery {
    pub dari: Option<String>,
    pub sampai: Option<String>,
    pub tenant: Option<i64>,
    pub unit: Option<String>,
    pub halaman: Option<i64>,
    pub status: Option<String>,
    pub payout: Option<String>,
    pub q: Option<String>,
}

/// SELECT bersama untuk daftar transaksi. Dipakai juga oleh ekspor finance agar
/// kolom dan filter tidak menyimpang. Tidak pernah mengambil short_code/qr_payload.
pub const TX_SELECT_SQL: &str = r#"
    SELECT v.id, v.used_at, v.voucher_date, v.amount,
           v.status::text AS status, v.void_reason,
           s.name AS staff, s.unit,
           COALESCE(t.name, 'Stan Kantin') AS tenant,
           t.id AS tenant_id,
           dev.label AS device_label,
           pay.status AS payout_status,
           pay.receipt_no,
           COALESCE((
               SELECT string_agg(vi.name || ' x' || vi.qty, ', ')
               FROM voucher_items vi
               WHERE vi.voucher_id = v.id
           ), '') AS items
"#;

/// FROM/WHERE bersama. Parameter: $1 dari, $2 sampai, $3 tenant, $4 unit (pola LIKE),
/// $5 status voucher (used/void), $6 status pencairan (unpaid/pending/paid), $7 cari nama staf.
pub const TX_FROM_WHERE_SQL: &str = r#"
    FROM vouchers v
    JOIN staff s ON s.id = v.staff_id
    LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
    LEFT JOIN LATERAL (
        SELECT p.status::text AS status, p.receipt_no
        FROM settlements s2
        JOIN payouts p ON p.id = s2.payout_id
        WHERE s2.id = v.settlement_id
           OR (s2.tenant_id = v.used_by_tenant_id AND s2.business_date = v.voucher_date)
        ORDER BY (s2.id = v.settlement_id) DESC NULLS LAST, p.id DESC
        LIMIT 1
    ) pay ON true
    LEFT JOIN LATERAL (
        SELECT d.label
        FROM tenant_devices d
        WHERE d.user_id = v.scanned_by_user_id
        ORDER BY (d.revoked_at IS NULL) DESC, d.approved_at DESC, d.id DESC
        LIMIT 1
    ) dev ON true
    WHERE v.status IN ('used', 'void')
      AND COALESCE((v.used_at AT TIME ZONE 'Asia/Jakarta')::date, v.voucher_date)
          BETWEEN $1::date AND $2::date
      AND ($3::bigint IS NULL OR v.used_by_tenant_id = $3)
      AND ($4::text IS NULL OR $4 = '' OR LOWER(s.unit) LIKE LOWER($4))
      AND ($5::text IS NULL OR $5 = '' OR v.status::text = $5)
      AND (
          $6::text IS NULL OR $6 = ''
          OR ($6 = 'paid' AND pay.status IN ('transferred', 'confirmed'))
          OR ($6 = 'pending' AND pay.status = 'pending')
          OR ($6 = 'unpaid' AND (pay.status IS NULL OR pay.status NOT IN ('transferred', 'confirmed', 'pending')))
      )
      AND ($7::text IS NULL OR $7 = '' OR s.name ILIKE $7)
"#;

pub fn tx_payout_state(raw: Option<&str>) -> &'static str {
    match raw {
        Some("transferred") | Some("confirmed") => "paid",
        Some("pending") => "pending",
        _ => "unpaid",
    }
}

pub async fn handle_transactions(
    State(state): State<Arc<AppState>>,
    Query(query): Query<TxQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sqlx::Row;

    // Default tanggal: hari ini (WIB)
    let today = chrono::Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(7 * 3600).unwrap())
        .format("%Y-%m-%d")
        .to_string();
    let dari = query
        .dari
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| today.clone());
    let sampai = query
        .sampai
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| today.clone());

    // Pagination
    let per_page: i64 = 50;
    let page = query.halaman.unwrap_or(1).max(1);
    let offset = (page - 1) * per_page;

    let unit_pat = query
        .unit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|u| format!("%{}%", u));
    let status = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let payout = query
        .payout
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s));

    let count_sql = format!("SELECT count(*) AS cnt {}", TX_FROM_WHERE_SQL);
    let total_rows: i64 = sqlx::query_scalar(&count_sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(unit_pat.as_deref())
        .bind(status.as_deref())
        .bind(payout.as_deref())
        .bind(search.as_deref())
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);

    let total_pages = ((total_rows as f64) / (per_page as f64)).ceil() as i64;
    let total_pages = total_pages.max(1);

    let sql = format!(
        "{} {} ORDER BY COALESCE(v.used_at, v.created_at) DESC, v.id DESC LIMIT $8 OFFSET $9",
        TX_SELECT_SQL, TX_FROM_WHERE_SQL
    );
    let rows = sqlx::query(&sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(unit_pat.as_deref())
        .bind(status.as_deref())
        .bind(payout.as_deref())
        .bind(search.as_deref())
        .bind(per_page)
        .bind(offset)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();

    // Konversi ke WIB untuk tampilan (batas tengah malam mengikuti Asia/Jakarta)
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let txs: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let at_utc_opt: Option<chrono::DateTime<chrono::Utc>> = r.get("used_at");
            let voucher_date: chrono::NaiveDate = r.get("voucher_date");
            let at_wib = at_utc_opt.map(|utc| utc.with_timezone(&wib));
            let at_iso = at_wib
                .map(|t| t.to_rfc3339())
                .unwrap_or_else(|| {
                    voucher_date
                        .and_hms_opt(0, 0, 0)
                        .expect("tengah malam selalu valid")
                        .and_local_timezone(wib)
                        .unwrap()
                        .to_rfc3339()
                });
            let date_wib = at_wib
                .map(|t| t.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| voucher_date.format("%Y-%m-%d").to_string());
            let time_wib = at_wib
                .map(|t| t.format("%H:%M").to_string())
                .unwrap_or_else(|| "-".to_string());
            let status_raw: String = r.get("status");
            let voided = status_raw == "void";
            let items: String = r.get("items");
            let items_out = if items.trim().is_empty() {
                "-".to_string()
            } else {
                items
            };
            let payout_raw: Option<String> = r.get("payout_status");
            let payout_state = tx_payout_state(payout_raw.as_deref());
            serde_json::json!({
                "ID": r.get::<i64, _>("id"),
                "At": at_iso,
                "Staff": r.get::<String, _>("staff"),
                "Unit": r.get::<String, _>("unit"),
                "Tenant": r.get::<String, _>("tenant"),
                "Amount": r.get::<i32, _>("amount"),
                "Voided": voided,
                "Items": items_out,
                // Field tambahan (field lama tetap dipertahankan).
                "TenantId": r.get::<Option<i64>, _>("tenant_id"),
                "DateWib": date_wib,
                "TimeWib": time_wib,
                "Status": status_raw,
                "VoidReason": r.get::<Option<String>, _>("void_reason"),
                "Device": r.get::<Option<String>, _>("device_label"),
                "PayoutStatus": payout_state,
                "ReceiptNo": r.get::<Option<String>, _>("receipt_no"),
            })
        })
        .collect();

    // Ringkasan seluruh hasil filter (bukan hanya halaman aktif).
    let summary_sql = format!(
        "SELECT count(*) AS total,
                COALESCE(sum(v.amount) FILTER (WHERE v.status = 'used'), 0)::bigint AS total_amount,
                count(*) FILTER (WHERE v.status = 'void') AS void_count
         {}",
        TX_FROM_WHERE_SQL
    );
    let summary_row = sqlx::query(&summary_sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(unit_pat.as_deref())
        .bind(status.as_deref())
        .bind(payout.as_deref())
        .bind(search.as_deref())
        .fetch_one(&state.pool)
        .await
        .ok();

    let per_tenant_sql = format!(
        "SELECT COALESCE(t.id, 0) AS tenant_id,
                COALESCE(t.name, 'Stan Kantin') AS tenant_name,
                count(*) FILTER (WHERE v.status = 'used') AS used_count,
                COALESCE(sum(v.amount) FILTER (WHERE v.status = 'used'), 0)::bigint AS used_amount,
                count(*) FILTER (WHERE v.status = 'void') AS void_count
         {} GROUP BY t.id, t.name
         ORDER BY used_count DESC, tenant_name ASC",
        TX_FROM_WHERE_SQL
    );
    let per_tenant_rows = sqlx::query(&per_tenant_sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(unit_pat.as_deref())
        .bind(status.as_deref())
        .bind(payout.as_deref())
        .bind(search.as_deref())
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();
    let per_tenant: Vec<serde_json::Value> = per_tenant_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("tenant_id"),
                "name": r.get::<String, _>("tenant_name"),
                "count": r.get::<i64, _>("used_count"),
                "amount": r.get::<i64, _>("used_amount"),
                "voidCount": r.get::<i64, _>("void_count"),
            })
        })
        .collect();

    let summary = match summary_row {
        Some(r) => serde_json::json!({
            "total": r.get::<i64, _>("total"),
            "totalAmount": r.get::<i64, _>("total_amount"),
            "voidCount": r.get::<i64, _>("void_count"),
            "perTenant": per_tenant,
        }),
        None => serde_json::json!({
            "total": total_rows,
            "totalAmount": 0,
            "voidCount": 0,
            "perTenant": per_tenant,
        }),
    };

    // Ambil daftar unit untuk filter dropdown
    let unit_rows = sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT unit FROM staff WHERE unit IS NOT NULL AND unit != '' ORDER BY unit ASC",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    let tenants = crate::db::list_tenants(&state.pool)
        .await
        .unwrap_or_default();
    let tenant_options: Vec<serde_json::Value> = tenants
        .into_iter()
        .map(|t| serde_json::json!({ "ID": t.id, "Name": t.name }))
        .collect();

    Ok(Json(serde_json::json!({
        "transactions": txs,
        "total": total_rows,
        "page": page,
        "pages": total_pages,
        "perPage": per_page,
        "dari": dari,
        "sampai": sampai,
        "units": unit_rows,
        "tenants": tenant_options,
        "summary": summary,
    })))
}

// ── Riwayat Voucher (Admin IT) ────────────────────────────────────

#[derive(Deserialize)]
pub struct VoucherListQuery {
    pub status: Option<String>,
    pub q: Option<String>,
    pub tanggal: Option<String>,
    pub limit: Option<i64>,
    pub page: Option<i64>,
}

/// GET /api/admin/vouchers
/// Daftar voucher terbit beserta nama staf penerima.
pub async fn handle_admin_vouchers_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<VoucherListQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let per_page = query.limit.unwrap_or(100).clamp(1, 500);
    let page = query.page.unwrap_or(1).max(1);
    let offset = (page - 1) * per_page;

    let status = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s));
    let tanggal = query
        .tanggal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let rows = sqlx::query(
        r#"
        SELECT v.id, s.name AS staff_name, v.amount, v.status::text AS status,
               v.created_at, v.voucher_date, v.used_at, v.valid_from, v.valid_until,
               v.email_sent_at, v.void_reason
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        WHERE ($1::text IS NULL OR v.status::text = $1)
          AND ($2::text IS NULL OR s.name ILIKE $2)
          AND ($3::date IS NULL OR v.voucher_date = $3::date)
        ORDER BY v.created_at DESC, v.id DESC
        LIMIT $4 OFFSET $5
        "#,
    )
    .bind(status.as_deref())
    .bind(search.as_deref())
    .bind(tanggal.as_deref())
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal memuat riwayat voucher", e))?;

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let vouchers: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
            let used_at: Option<chrono::DateTime<chrono::Utc>> = r.get("used_at");
            let valid_from: chrono::DateTime<chrono::Utc> = r.get("valid_from");
            let valid_until: chrono::DateTime<chrono::Utc> = r.get("valid_until");
            let email_sent_at: Option<chrono::DateTime<chrono::Utc>> = r.get("email_sent_at");
            let void_reason: Option<String> = r.get("void_reason");
            let voucher_date: chrono::NaiveDate = r.get("voucher_date");
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "staff_name": r.get::<String, _>("staff_name"),
                "amount": r.get::<i32, _>("amount"),
                "status": r.get::<String, _>("status"),
                "created_at": created_at.with_timezone(&wib).to_rfc3339(),
                "voucher_date": voucher_date.format("%Y-%m-%d").to_string(),
                "used_at": used_at.map(|t| t.with_timezone(&wib).to_rfc3339()),
                "valid_from": valid_from.with_timezone(&wib).to_rfc3339(),
                "valid_until": valid_until.with_timezone(&wib).to_rfc3339(),
                "email_sent_at": email_sent_at.map(|t| t.with_timezone(&wib).to_rfc3339()),
                "void_reason": void_reason,
            })
        })
        .collect();

    Ok(Json(serde_json::json!(vouchers)))
}

// Void Voucher oleh Admin IT

const VOID_CUTOFF_HOUR: u32 = 16;
const VOID_CUTOFF_MINUTE: u32 = 5;
const VOID_REASON_MIN_CHARS: usize = 5;
const VOID_REASON_MAX_CHARS: usize = 500;

#[derive(Deserialize)]
pub struct VoidVoucherRequest {
    #[serde(default)]
    pub reason: String,
}

type ApiError = (StatusCode, Json<serde_json::Value>);

fn void_api_err(status: StatusCode, msg: impl Into<String>) -> ApiError {
    (status, Json(serde_json::json!({ "error": msg.into() })))
}

fn validate_void_reason(raw_reason: &str) -> Result<String, ApiError> {
    let reason = raw_reason.trim().to_string();
    let count = reason.chars().count();
    if count < VOID_REASON_MIN_CHARS {
        return Err(void_api_err(
            StatusCode::BAD_REQUEST,
            format!(
                "Alasan void wajib diisi minimal {} karakter (setelah trim).",
                VOID_REASON_MIN_CHARS
            ),
        ));
    }
    if count > VOID_REASON_MAX_CHARS {
        return Err(void_api_err(
            StatusCode::BAD_REQUEST,
            format!(
                "Alasan void maksimal {} karakter.",
                VOID_REASON_MAX_CHARS
            ),
        ));
    }
    Ok(reason)
}

/// Inti void voucher: semua pemeriksaan dan penulisan dalam satu transaksi.
/// `now_wib` diterima sebagai parameter agar batas waktu dapat diuji secara deterministik.
pub async fn void_voucher_at(
    pool: &sqlx::PgPool,
    voucher_id: i64,
    admin_user_id: i64,
    ip: Option<&str>,
    raw_reason: &str,
    now_wib: chrono::DateTime<chrono::FixedOffset>,
) -> Result<serde_json::Value, ApiError> {
    let reason = validate_void_reason(raw_reason)?;

    let internal = |e: sqlx::Error| db_err_internal("Gagal memproses void voucher", e);
    let mut tx = pool.begin().await.map_err(internal)?;

    let row = sqlx::query(
        r#"
        SELECT v.id, v.status::text AS status, v.voucher_date, v.settlement_id
        FROM vouchers v
        WHERE v.id = $1
        FOR UPDATE OF v
        "#,
    )
    .bind(voucher_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;

    let Some(row) = row else {
        return Err((StatusCode::NOT_FOUND, Json(serde_json::json!({
            "error": "Voucher tidak ditemukan."
        }))));
    };

    let status: String = row.get("status");
    if status != "used" {
        return Err(void_api_err(
            StatusCode::CONFLICT,
            format!(
                "Voucher tidak dapat di-void karena statusnya '{}' (harus 'used'/terpakai).",
                status
            ),
        ));
    }

    let voucher_date: chrono::NaiveDate = row.get("voucher_date");
    let today_wib = now_wib.date_naive();
    if voucher_date != today_wib {
        return Err(void_api_err(
            StatusCode::CONFLICT,
            format!(
                "Voucher tidak dapat di-void karena tanggal voucher ({}) bukan hari ini WIB ({}).",
                voucher_date, today_wib
            ),
        ));
    }

    let cutoff = chrono::NaiveTime::from_hms_opt(VOID_CUTOFF_HOUR, VOID_CUTOFF_MINUTE, 0)
        .expect("jam cutoff valid");
    if now_wib.time() >= cutoff {
        return Err(void_api_err(
            StatusCode::CONFLICT,
            format!(
                "Voucher tidak dapat di-void setelah pukul {:02}:{:02} WIB.",
                VOID_CUTOFF_HOUR, VOID_CUTOFF_MINUTE
            ),
        ));
    }

    let settlement_id: Option<i64> = row.get("settlement_id");
    let has_payout = match settlement_id {
        Some(sid) => sqlx::query_scalar::<_, Option<i64>>(
            "SELECT payout_id FROM settlements WHERE id = $1 FOR UPDATE",
        )
        .bind(sid)
        .fetch_optional(&mut *tx)
        .await
        .map_err(internal)?
        .flatten()
        .is_some(),
        None => false,
    };
    if has_payout {
        return Err(void_api_err(
            StatusCode::CONFLICT,
            "Voucher tidak dapat di-void karena sudah tertaut ke settlement yang memiliki payout (dana sudah diklaim).",
        ));
    }

    sqlx::query(
        "UPDATE vouchers SET status = 'void'::voucher_status, void_reason = $2 WHERE id = $1",
    )
    .bind(voucher_id)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(admin_user_id),
        "VOUCHER_VOID",
        Some(voucher_id),
        serde_json::json!({
            "voucher_id": voucher_id,
            "reason": reason,
            "voucher_date": voucher_date.to_string(),
        }),
        Some(&reason),
        ip,
    )
    .await
    .map_err(internal)?;

    tx.commit().await.map_err(internal)?;

    Ok(serde_json::json!({
        "ok": true,
        "voucherId": voucher_id,
        "reason": reason,
    }))
}

pub async fn handle_admin_voucher_void(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(voucher_id): Path<i64>,
    Json(payload): Json<VoidVoucherRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let Some(admin_user_id) = get_admin_user_id(&jar, &state.config.qr_key) else {
        return Err(void_api_err(
            StatusCode::UNAUTHORIZED,
            "Akses ditolak: hanya Admin Super IT yang dapat melakukan void voucher.",
        ));
    };

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let now_wib = crate::close_day::wib_now();

    let result = void_voucher_at(
        &state.pool,
        voucher_id,
        admin_user_id,
        Some(&ip),
        &payload.reason,
        now_wib,
    )
    .await?;

    Ok(Json(result))
}

// ── Trigger Job Penerbitan Voucher (Admin IT) ─────────────────────

#[derive(Deserialize)]
pub struct IssueVoucherQuery {
    pub date: Option<String>,
    pub force: Option<bool>,
    pub resend: Option<bool>,
}

pub async fn handle_admin_issue_vouchers(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<Option<IssueVoucherQuery>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let target_date = payload
        .as_ref()
        .and_then(|p| p.date.as_deref())
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let force = payload.as_ref().and_then(|p| p.force).unwrap_or(false);
    let resend = payload.as_ref().and_then(|p| p.resend).unwrap_or(false);

    let summary =
        crate::issuer::run_issue_vouchers(&state.pool, &state.config, target_date, force, resend)
            .await
            .map_err(|e| db_err_internal("Gagal menerbitkan voucher harian", e))?;

    // T-3: Jejak audit penerbitan voucher harian oleh Admin IT
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "VOUCHERS_ISSUED",
        None,
        serde_json::json!({
            "target_date": target_date.map(|d| d.to_string()),
            "force": force,
            "resend": resend,
            "issued": summary.issued_count,
            "skipped": summary.skipped_count,
            "failed": summary.failed_count,
            "total": summary.total_staff,
        }),
        Some("Penerbitan voucher harian dosen & staf"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::to_value(summary).unwrap()))
}

#[derive(Deserialize)]
pub struct IssueSingleVoucherRequest {
    #[serde(alias = "staffId")]
    pub staff_id: i64,
    pub date: Option<String>,
}

/// POST /api/admin/vouchers/issue
/// Menerbitkan voucher untuk satu staf dan mengembalikan kode pendek + payload QR dalam bentuk PLAINTEXT
/// agar bisa langsung ditampilkan pada modal UI admin.
pub async fn handle_admin_issue_single_voucher(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<IssueSingleVoucherRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let target_date = match payload
        .date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(
            chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": "Format tanggal tidak valid. Gunakan YYYY-MM-DD."
                    })),
                )
            })?,
        ),
        None => None,
    };

    let outcome =
        crate::issuer::issue_single_voucher(&state.pool, &state.config, payload.staff_id, target_date)
            .await
            .map_err(|e| {
                tracing::warn!(
                    "Gagal menerbitkan voucher untuk staff_id={}: {}",
                    payload.staff_id,
                    e
                );
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": e })),
                )
            })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "VOUCHER_ISSUED_SINGLE",
        Some(outcome.voucher_id),
        serde_json::json!({
            "staff_id": payload.staff_id,
            "voucher_id": outcome.voucher_id,
            "date": target_date.map(|d| d.to_string()),
            "email_queued": outcome.queued_ok,
        }),
        Some("Penerbitan voucher untuk satu staf oleh Admin IT"),
        Some(&ip),
    )
    .await;

    // Kirim email voucher segera (tanpa menunggu siklus worker 2 detik).
    // Kegagalan SMTP tidak boleh menggagalkan penerbitan voucher.
    let mut email_sent = 0usize;
    let mut email_failed = 0usize;
    match crate::mail::build_mail_provider(&state.config) {
        Ok(provider) => {
            match crate::mail_worker::flush_pending_outbox(&state.pool, provider.as_ref()).await {
                Ok(stats) => {
                    email_sent = stats.sent;
                    email_failed = stats.failed;
                    if stats.failed > 0 {
                        tracing::warn!(
                            "Flush email setelah terbit voucher: {} terkirim, {} gagal",
                            stats.sent,
                            stats.failed
                        );
                    }
                }
                Err(e) => tracing::error!("Flush email setelah terbit voucher gagal: {}", e),
            }
        }
        Err(e) => tracing::error!("Provider email tidak valid saat flush otomatis: {}", e),
    }

    Ok(Json(serde_json::json!({
        "success": true,
        "voucher_id": outcome.voucher_id,
        "short_code_plaintext": outcome.short_code,
        "qr_payload_plaintext": outcome.qr_payload,
        "staff_id": payload.staff_id,
        "email_queued": outcome.queued_ok,
        "email_sent": email_sent,
        "email_failed": email_failed,
    })))
}

pub async fn handle_admin_voucher_preview(
    State(_state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today = chrono::Utc::now().with_timezone(&wib).date_naive();
    let date_str = today.format("%Y-%m-%d").to_string();

    // A6: Pratinjau desain untuk Admin IT HANYA memakai data pratinjau palsu (tidak pernah membaca DB voucher asli).
    let sample_code = "UP-PREVIEW-0000";
    let sample_payload = format!("UPITRA:PREVIEW:TIDAK-BERLAKU:{}", today.format("%Y%m%d"));
    let qr_png_base64 = crate::mailer::generate_qr_png_base64(&sample_payload).unwrap_or_default();

    Ok(Json(serde_json::json!({
        "is_sample": true,
        "sample_notice": "Pratinjau desain voucher (bukan voucher aktif staf). Kode voucher asli hanya dikirim ke email masing-masing penerima.",
        "staff_name": "Nama Dosen / Staf UPITRA",
        "staff_email": "nama.staf@upitra.ac.id",
        "unit": "Fakultas Teknologi Informasi",
        "date_str": date_str,
        "amount": 5000,
        "short_code": sample_code,
        "qr_payload": sample_payload,
        "qr_png_base64": qr_png_base64,
        "valid_hours": "10.00 – 16.00 WIB",
        "auto_schedule": "Setiap Hari Kerja Pukul 10:00 WIB"
    })))
}

/// A6: Admin hanya boleh melihat status voucher staf (terbit, terkirim, terpakai, jam, kantin),
/// TIDAK PERNAH boleh membaca short_code, qr_payload, maupun gambar QR asli staf.
pub async fn handle_admin_staff_get_voucher(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today = chrono::Utc::now().with_timezone(&wib).date_naive();
    let today_str = today.format("%Y-%m-%d").to_string();

    let sql = r#"
        SELECT s.id AS staff_id, s.name AS staff_name, s.email AS staff_email, s.unit, s.is_active,
               v.id AS voucher_id, v.amount, v.status::text AS voucher_status,
               (v.email_sent_at IS NOT NULL) AS email_sent,
               v.used_at, t.name AS tenant_name
        FROM staff s
        LEFT JOIN vouchers v ON v.staff_id = s.id AND v.voucher_date = $2
        LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
        WHERE s.id = $1
    "#;

    let row = sqlx::query(sql)
        .bind(id)
        .bind(today)
        .fetch_optional(&state.pool)
        .await
        .map_err(|e| db_err_internal("Gagal memuat status voucher staf", e))?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Staf tidak ditemukan" })),
            )
        })?;

    let is_active: bool = row.get("is_active");
    let voucher_id_opt: Option<i64> = row.get("voucher_id");

    let final_row = match voucher_id_opt {
        Some(_) => row,
        None if !is_active => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(
                    serde_json::json!({ "error": "Voucher hari ini belum diterbitkan (staf nonaktif)" }),
                ),
            ));
        }
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(
                    serde_json::json!({ "error": "Voucher hari ini belum diterbitkan untuk staf ini" }),
                ),
            ));
        }
    };

    let voucher_id: Option<i64> = final_row.get("voucher_id");
    let voucher_id = voucher_id.ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(
                serde_json::json!({ "error": "Voucher hari ini belum diterbitkan untuk staf ini" }),
            ),
        )
    })?;

    let staff_name: String = final_row.get("staff_name");
    let staff_email: String = final_row.get("staff_email");
    let unit: String = final_row.get("unit");
    let amount: i32 = final_row.get("amount");
    let status: String = final_row.get("voucher_status");
    let email_sent: bool = final_row.get("email_sent");
    let used_at: Option<chrono::DateTime<chrono::Utc>> = final_row.get("used_at");
    let tenant_name: Option<String> = final_row.get("tenant_name");

    Ok(Json(serde_json::json!({
        "staff_id": id,
        "staff_name": staff_name,
        "staff_email": staff_email,
        "unit": unit,
        "voucher_id": voucher_id,
        "date_str": today_str,
        "amount": amount,
        "status": status,
        "email_sent": email_sent,
        "valid_hours": "10.00 – 16.00 WIB",
        "used_at": used_at.map(|t| t.to_rfc3339()),
        "tenant_name": tenant_name,
        "code_hidden": true,
    })))
}

// ── Admin Tenant Menu Items CRUD ──────────────────────────────────

pub async fn handle_admin_tenant_menu_list(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let items = crate::db::list_menu_items(&state.pool, tenant_id, false)
        .await
        .map_err(|e| db_err_internal("Gagal memuat daftar menu stan", e))?;

    Ok(Json(serde_json::json!({ "items": items })))
}

pub async fn handle_admin_tenant_menu_create(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(tenant_id): Path<i64>,
    Json(payload): Json<MenuItemInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = crate::db::create_menu_item(&state.pool, tenant_id, &payload)
        .await
        .map_err(|e| db_err_bad_request("Gagal menambah item menu stan", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MENU_CREATE",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "menu_item_id": id,
            "name": payload.name.trim(),
            "price": payload.price,
        }),
        Some("Penambahan menu stan oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

pub async fn handle_admin_tenant_menu_update(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    Json(payload): Json<MenuItemInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::update_menu_item(&state.pool, id, tenant_id, &payload)
        .await
        .map_err(|e| db_err_bad_request("Gagal memperbarui item menu stan", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MENU_UPDATE",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "menu_item_id": id,
            "name": payload.name.trim(),
            "price": payload.price,
            "available": payload.available,
        }),
        Some("Pembaruan menu stan oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_tenant_menu_delete(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::delete_menu_item(&state.pool, id, tenant_id)
        .await
        .map_err(|e| db_err_bad_request("Gagal menghapus item menu stan", e))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MENU_DELETE",
        None,
        serde_json::json!({
            "tenant_id": tenant_id,
            "menu_item_id": id,
        }),
        Some("Penghapusan menu stan oleh Admin IT"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

// ── Admin Payout Adjustment (Koreksi Setelah Pencairan) ───────────

const MAX_ADJUSTMENT_NOTE_CHARS: usize = 500;

#[derive(Deserialize)]
pub struct AdminPayoutAdjustRequest {
    pub adjustment_amount: i32,
    #[serde(default)]
    pub adjustment_note: String,
}

fn validate_payout_adjust_input(
    adjustment_amount: i32,
    raw_note: &str,
) -> Result<(i32, String), (StatusCode, Json<serde_json::Value>)> {
    if adjustment_amount == 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "adjustment_amount wajib diisi dan tidak boleh bernilai 0."
            })),
        ));
    }

    let note = raw_note.trim().to_string();
    if note.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "adjustment_note wajib diisi."
            })),
        ));
    }
    if note.chars().count() > MAX_ADJUSTMENT_NOTE_CHARS {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "adjustment_note maksimal 500 karakter."
            })),
        ));
    }

    Ok((adjustment_amount, note))
}

#[cfg(test)]
fn accumulate_adjustment_note(existing: Option<&str>, new_note: &str) -> String {
    match existing {
        Some(prev) if !prev.is_empty() => format!("{}; {}", prev, new_note),
        _ => new_note.to_string(),
    }
}

/// POST /api/admin/payouts/:id/adjust — koreksi setelah pencairan oleh Admin Super IT.
pub async fn handle_admin_payout_adjust(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(payout_id): Path<i64>,
    Json(payload): Json<AdminPayoutAdjustRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let Some(admin_user_id) = get_admin_user_id(&jar, &state.config.qr_key) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Akses ditolak: Hanya Admin Super IT dengan sesi admin_sess sah yang dapat mencatat koreksi pencairan."
            })),
        ));
    };

    let (delta, note) =
        validate_payout_adjust_input(payload.adjustment_amount, &payload.adjustment_note)?;
    let client_ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let err_internal = |e: sqlx::Error| db_err_internal("Gagal memproses adjustment payout", e);

    let mut tx = state.pool.begin().await.map_err(err_internal)?;

    let existing = sqlx::query(
        r#"
        SELECT id, tenant_id, adjustment_amount,
               status::text AS status,
               COALESCE(receipt_no, '') AS receipt_no
        FROM payouts
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(payout_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(err_internal)?;

    let Some(row) = existing else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Payout tidak ditemukan." })),
        ));
    };

    let status: String = row.get("status");
    ensure_payout_adjustable_status(&status)?;

    let current_adjustment: i32 = row.get("adjustment_amount");
    if current_adjustment.checked_add(delta).is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Akumulasi adjustment_amount melebihi batas rentang bilangan bulat."
            })),
        ));
    }

    let tenant_id: i64 = row.get("tenant_id");
    let receipt_no: String = row.get("receipt_no");

    let updated = sqlx::query(
        r#"
        UPDATE payouts
        SET adjustment_amount = adjustment_amount + $2,
            adjustment_note = CASE
                WHEN adjustment_note IS NULL OR adjustment_note = '' THEN $3
                ELSE adjustment_note || '; ' || $3
            END
        WHERE id = $1 AND status IN ('confirmed', 'transferred')
        RETURNING adjustment_amount, COALESCE(adjustment_note, '') AS adjustment_note
        "#,
    )
    .bind(payout_id)
    .bind(delta)
    .bind(&note)
    .fetch_optional(&mut *tx)
    .await
    .map_err(err_internal)?;

    let Some(upd_row) = updated else {
        return Err(payout_adjust_status_conflict_error(&status));
    };

    let new_total_adjustment: i32 = upd_row.get("adjustment_amount");
    let accumulated_note: String = upd_row.get("adjustment_note");

    crate::db::write_audit_log_tx(
        &mut tx,
        Some(admin_user_id),
        "PAYOUT_ADJUST",
        None,
        serde_json::json!({
            "payout_id": payout_id,
            "tenant_id": tenant_id,
            "receipt_no": receipt_no,
            "adjustment_amount_delta": delta,
            "adjustment_note": note,
            "new_total_adjustment": new_total_adjustment,
        }),
        Some(&note),
        Some(&client_ip),
    )
    .await
    .map_err(err_internal)?;

    tx.commit().await.map_err(err_internal)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "payoutId": payout_id,
        "adjustmentAmount": new_total_adjustment,
        "adjustmentAmountDelta": delta,
        "adjustmentNote": accumulated_note,
    })))
}

fn payout_adjust_status_conflict_error(status: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({
            "error": format!(
                "Koreksi hanya dapat dilakukan pada payout yang sudah dikonfirmasi/dicairkan (status saat ini: {}).",
                status
            )
        })),
    )
}

fn ensure_payout_adjustable_status(
    status: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if status != "confirmed" && status != "transferred" {
        return Err(payout_adjust_status_conflict_error(status));
    }
    Ok(())
}

// ── Admin Audit Log + Verifikasi Rantai Hash ──────────────────────

const MAX_AUDIT_LIMIT: i64 = 100;

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub page: Option<String>,
    pub limit: Option<String>,
    pub action: Option<String>,
    pub user_id: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ValidatedAuditQuery {
    page: i64,
    limit: i64,
    offset: i64,
    action: Option<String>,
    user_id: Option<i64>,
    from: Option<chrono::NaiveDate>,
    to: Option<chrono::NaiveDate>,
}

#[derive(Debug, Serialize)]
pub struct AuditLogItem {
    pub id: i64,
    pub created_at: String,
    pub user_id: Option<i64>,
    pub display_name: Option<String>,
    pub action: String,
    pub voucher_id: Option<i64>,
    pub detail: serde_json::Value,
    pub reason: Option<String>,
    pub ip: Option<String>,
    pub prev_hash: String,
    pub row_hash: String,
    pub chain_valid: bool,
}

#[derive(Debug, Serialize)]
pub struct AuditLogResponse {
    pub items: Vec<AuditLogItem>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
    pub chain_status: String,
}

fn bad_request_json(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": msg })),
    )
}

fn validate_audit_query(
    query: &AuditQuery,
) -> Result<ValidatedAuditQuery, (StatusCode, Json<serde_json::Value>)> {
    let page = match query.page.as_deref() {
        Some(raw) => raw
            .trim()
            .parse::<i64>()
            .map_err(|_| bad_request_json("Parameter 'page' harus berupa bilangan bulat."))?,
        None => 1,
    };
    if page < 1 {
        return Err(bad_request_json("Parameter 'page' minimal bernilai 1."));
    }

    let limit = match query.limit.as_deref() {
        Some(raw) => raw
            .trim()
            .parse::<i64>()
            .map_err(|_| bad_request_json("Parameter 'limit' harus berupa bilangan bulat."))?,
        None => 50,
    };
    if !(1..=MAX_AUDIT_LIMIT).contains(&limit) {
        return Err(bad_request_json(
            "Parameter 'limit' harus berada di antara 1 sampai 100.",
        ));
    }

    let offset = (page - 1)
        .checked_mul(limit)
        .ok_or_else(|| bad_request_json("Nilai parameter 'page' melebihi batas."))?;

    let action = query
        .action
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let user_id = match query
        .user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(
            raw.parse::<i64>()
                .map_err(|_| bad_request_json("Parameter 'user_id' harus berupa bilangan bulat."))?,
        ),
        None => None,
    };

    let from = match query.from.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => Some(
            crate::routes::finance::parse_strict_date(raw)
                .map_err(|e| e.to_status_and_json())?,
        ),
        None => None,
    };

    let to = match query.to.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => Some(
            crate::routes::finance::parse_strict_date(raw)
                .map_err(|e| e.to_status_and_json())?,
        ),
        None => None,
    };

    if let (Some(f), Some(t)) = (from, to) {
        if f > t {
            return Err(bad_request_json(
                "Tanggal 'from' tidak boleh lebih besar dari tanggal 'to'.",
            ));
        }
    }

    Ok(ValidatedAuditQuery {
        page,
        limit,
        offset,
        action,
        user_id,
        from,
        to,
    })
}

fn bytes_to_hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn verify_audit_row_chain(
    expected_prev_hash: &[u8],
    prev_hash: &[u8],
    action: &str,
    user_id: Option<i64>,
    voucher_id: Option<i64>,
    created_at: chrono::DateTime<chrono::Utc>,
    detail: &serde_json::Value,
    reason: Option<&str>,
    ip: Option<&str>,
    row_hash: &[u8],
) -> bool {
    if prev_hash != expected_prev_hash {
        return false;
    }
    let expected_row_hash = crate::db::compute_audit_row_hash(
        prev_hash,
        action,
        user_id,
        voucher_id,
        created_at,
        detail,
        reason,
        ip,
    );
    row_hash == expected_row_hash.as_slice()
}

/// GET /api/admin/audit?page=1&limit=50 — daftar log audit disertai verifikasi rantai hash.
pub async fn handle_admin_audit(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Query(query): Query<AuditQuery>,
) -> Result<Json<AuditLogResponse>, (StatusCode, Json<serde_json::Value>)> {
    let admin_user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let validated = validate_audit_query(&query)?;

    let err_internal = |e: sqlx::Error| db_err_internal("Gagal membaca log audit", e);

    let total: i64 = sqlx::query_scalar(
        r#"
        SELECT count(*)
        FROM audit_log a
        WHERE ($1::text IS NULL OR a.action = $1)
          AND ($2::bigint IS NULL OR a.user_id = $2)
          AND ($3::date IS NULL OR (a.created_at AT TIME ZONE 'Asia/Jakarta')::date >= $3)
          AND ($4::date IS NULL OR (a.created_at AT TIME ZONE 'Asia/Jakarta')::date <= $4)
        "#,
    )
    .bind(validated.action.as_deref())
    .bind(validated.user_id)
    .bind(validated.from)
    .bind(validated.to)
    .fetch_one(&state.pool)
    .await
    .map_err(err_internal)?;

    let rows = sqlx::query(
        r#"
        WITH page_rows AS (
            SELECT a.id,
                   a.created_at,
                   a.user_id,
                   a.action,
                   a.voucher_id,
                   a.detail,
                   a.reason,
                   host(a.ip) AS ip_str,
                   a.prev_hash,
                   a.row_hash
            FROM audit_log a
            WHERE ($1::text IS NULL OR a.action = $1)
              AND ($2::bigint IS NULL OR a.user_id = $2)
              AND ($3::date IS NULL OR (a.created_at AT TIME ZONE 'Asia/Jakarta')::date >= $3)
              AND ($4::date IS NULL OR (a.created_at AT TIME ZONE 'Asia/Jakarta')::date <= $4)
            ORDER BY a.id ASC
            LIMIT $5 OFFSET $6
        )
        SELECT p.id,
               p.created_at,
               p.user_id,
               u.display_name,
               p.action,
               p.voucher_id,
               p.detail,
               p.reason,
               p.ip_str,
               p.prev_hash,
               p.row_hash,
               (
                   SELECT ap.row_hash
                   FROM audit_log ap
                   WHERE ap.id < p.id
                   ORDER BY ap.id DESC
                   LIMIT 1
               ) AS expected_prev_hash
        FROM page_rows p
        LEFT JOIN users u ON u.id = p.user_id
        ORDER BY p.id ASC
        "#,
    )
    .bind(validated.action.as_deref())
    .bind(validated.user_id)
    .bind(validated.from)
    .bind(validated.to)
    .bind(validated.limit)
    .bind(validated.offset)
    .fetch_all(&state.pool)
    .await
    .map_err(err_internal)?;

    let mut all_valid = true;
    let mut items = Vec::with_capacity(rows.len());

    for r in rows {
        let id: i64 = r.get("id");
        let created_at: chrono::DateTime<chrono::Utc> = r.get("created_at");
        let user_id: Option<i64> = r.get("user_id");
        let display_name: Option<String> = r.get("display_name");
        let action: String = r.get("action");
        let voucher_id: Option<i64> = r.get("voucher_id");
        let detail: serde_json::Value = r.get("detail");
        let reason: Option<String> = r.get("reason");
        let ip: Option<String> = r.get("ip_str");
        let prev_hash: Vec<u8> = r.get("prev_hash");
        let row_hash: Vec<u8> = r.get("row_hash");
        let expected_prev_hash: Vec<u8> = r
            .get::<Option<Vec<u8>>, _>("expected_prev_hash")
            .unwrap_or_else(|| vec![0u8; 32]);

        let chain_valid = verify_audit_row_chain(
            &expected_prev_hash,
            &prev_hash,
            &action,
            user_id,
            voucher_id,
            created_at,
            &detail,
            reason.as_deref(),
            ip.as_deref(),
            &row_hash,
        );
        if !chain_valid {
            all_valid = false;
        }

        items.push(AuditLogItem {
            id,
            created_at: created_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            user_id,
            display_name,
            action,
            voucher_id,
            detail,
            reason,
            ip,
            prev_hash: bytes_to_hex_lower(&prev_hash),
            row_hash: bytes_to_hex_lower(&row_hash),
            chain_valid,
        });
    }

    let chain_status = if all_valid {
        "valid".to_string()
    } else {
        "broken".to_string()
    };

    tracing::info!(
        admin_user_id = ?admin_user_id,
        page = validated.page,
        limit = validated.limit,
        total = total,
        returned = items.len(),
        chain_status = %chain_status,
        "Admin mengakses log audit"
    );

    Ok(Json(AuditLogResponse {
        items,
        total,
        page: validated.page,
        limit: validated.limit,
        chain_status,
    }))
}

// ── Dashboard Stats Real (Bagian 1) ───────────────────────────────

fn calc_percent_change(current: i64, previous: i64) -> Option<f64> {
    if previous <= 0 {
        return None;
    }
    let pct = ((current - previous) as f64 / previous as f64) * 100.0;
    Some((pct * 10.0).round() / 10.0)
}

fn id_weekday_short(wd: chrono::Weekday) -> &'static str {
    use chrono::Weekday::*;
    match wd {
        Mon => "Sen",
        Tue => "Sel",
        Wed => "Rab",
        Thu => "Kam",
        Fri => "Jum",
        Sat => "Sab",
        Sun => "Min",
    }
}

fn id_month_short(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "Mei",
        6 => "Jun",
        7 => "Jul",
        8 => "Agu",
        9 => "Sep",
        10 => "Okt",
        11 => "Nov",
        12 => "Des",
        _ => "",
    }
}

/// GET /api/admin/pending-count — ringkasan notifikasi & riwayat untuk Admin IT.
pub async fn handle_admin_pending_count(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (tenants_with_pending_bank, new_master_devices, new_tenants_today, items) =
        crate::db::get_admin_notifications(&state.pool)
            .await
            .map_err(|e| db_err_internal("Gagal memuat notifikasi admin", e))?;

    Ok(Json(serde_json::json!({
        "tenants_with_pending_bank": tenants_with_pending_bank,
        "new_master_devices": new_master_devices,
        "new_tenants_today": new_tenants_today,
        "items": items,
    })))
}

#[derive(Deserialize)]
pub struct NotificationAckRequest {
    #[serde(rename = "notifType", alias = "notif_type")]
    pub notif_type: String,
    #[serde(rename = "refId", alias = "ref_id", default)]
    pub ref_id: String,
}

/// POST /api/admin/notifications/ack — tandai notifikasi Admin IT sudah dibaca (tanpa menghapus riwayat).
pub async fn handle_admin_notifications_ack(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<NotificationAckRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let notif_type = payload.notif_type.trim();
    if !matches!(notif_type, "new_device" | "pending_bank" | "new_tenant") {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Tipe notifikasi tidak valid." })),
        ));
    }
    let ref_id = payload.ref_id.trim();
    if ref_id.is_empty() || ref_id.len() > 128 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "refId notifikasi tidak valid." })),
        ));
    }
    crate::db::ack_notification(&state.pool, "admin_it", notif_type, ref_id)
        .await
        .map_err(|e| db_err_internal("Gagal menandai notifikasi admin", e))?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

/// GET /api/admin/dashboard/stats?tanggal=YYYY-MM-DD
/// Mengembalikan statistik & seri grafik REAL dari database PostgreSQL (WIB).
pub async fn handle_admin_dashboard_stats(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use chrono::Datelike;

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today_wib = chrono::Utc::now().with_timezone(&wib).date_naive();
    let target_date = match query
        .tanggal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => crate::routes::finance::parse_strict_date(raw).map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Format tanggal harus YYYY-MM-DD." })),
            )
        })?,
        None => today_wib,
    };

    // Cari hari kerja sebelumnya (lewati Sabtu/Minggu dan tabel holidays)
    let start_60 = target_date - chrono::Duration::days(59);
    let holidays: Vec<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT date FROM holidays WHERE date >= $1 AND date <= $2")
            .bind(start_60)
            .bind(target_date)
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default();

    let mut prev_workday = target_date - chrono::Duration::days(1);
    for _ in 0..14 {
        let is_weekend = matches!(
            prev_workday.weekday(),
            chrono::Weekday::Sat | chrono::Weekday::Sun
        );
        if !is_weekend && !holidays.contains(&prev_workday) {
            break;
        }
        prev_workday -= chrono::Duration::days(1);
    }

    // Ringkasan tanggal terpilih & hari kerja sebelumnya
    let day_stats = sqlx::query(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE voucher_date = $1) AS issued_today,
            COUNT(*) FILTER (WHERE voucher_date = $1 AND status = 'used') AS used_today,
            COALESCE(SUM(amount) FILTER (WHERE voucher_date = $1 AND status = 'used'), 0)::bigint AS nominal_today,
            COUNT(*) FILTER (WHERE voucher_date = $2) AS issued_prev,
            COUNT(*) FILTER (WHERE voucher_date = $2 AND status = 'used') AS used_prev
        FROM vouchers
        WHERE voucher_date IN ($1, $2)
        "#,
    )
    .bind(target_date)
    .bind(prev_workday)
    .fetch_one(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal memuat statistik harian dashboard", e))?;

    let issued_today: i64 = day_stats.get("issued_today");
    let used_today: i64 = day_stats.get("used_today");
    let nominal_today: i64 = day_stats.get("nominal_today");
    let issued_prev: i64 = day_stats.get("issued_prev");
    let used_prev: i64 = day_stats.get("used_prev");
    let unused_today = (issued_today - used_today).max(0);
    let unused_prev = (issued_prev - used_prev).max(0);
    let used_pct = if issued_today > 0 {
        ((used_today as f64 / issued_today as f64) * 100.0).round() as i64
    } else {
        0
    };

    let total_tenants: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tenants WHERE is_active = true")
            .fetch_one(&state.pool)
            .await
            .unwrap_or(0);

    // Agregasi harian 60 hari terakhir (30 hari ini + 30 hari sebelumnya)
    let daily_rows = sqlx::query(
        r#"
        SELECT
            voucher_date,
            COUNT(*)::bigint AS issued,
            COUNT(*) FILTER (WHERE status = 'used')::bigint AS used
        FROM vouchers
        WHERE voucher_date >= $1 AND voucher_date <= $2
        GROUP BY voucher_date
        ORDER BY voucher_date ASC
        "#,
    )
    .bind(start_60)
    .bind(target_date)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal memuat tren 30 hari voucher", e))?;

    let mut daily_map: std::collections::HashMap<chrono::NaiveDate, (i64, i64)> =
        std::collections::HashMap::new();
    for r in &daily_rows {
        let d: chrono::NaiveDate = r.get("voucher_date");
        daily_map.insert(d, (r.get::<i64, _>("issued"), r.get::<i64, _>("used")));
    }

    let start_30 = target_date - chrono::Duration::days(29);
    let mut trend_30d = Vec::with_capacity(30);
    let mut issued_30d_total: i64 = 0;
    let mut used_30d_total: i64 = 0;
    let mut used_prev_30d_total: i64 = 0;

    for offset in 0..30 {
        let d = start_30 + chrono::Duration::days(offset);
        let d_prev = d - chrono::Duration::days(30);
        let (issued_d, used_d) = daily_map.get(&d).copied().unwrap_or((0, 0));
        let (_, used_p) = daily_map.get(&d_prev).copied().unwrap_or((0, 0));
        issued_30d_total += issued_d;
        used_30d_total += used_d;
        used_prev_30d_total += used_p;

        trend_30d.push(serde_json::json!({
            "date": d.format("%Y-%m-%d").to_string(),
            "label": format!("{} {}", d.day(), id_month_short(d.month())),
            "issued": issued_d,
            "used": used_d,
            "current": used_d,
            "previous": used_p,
        }));
    }

    // Top 5 hari paling ramai dalam 30 hari terakhir (label hari nyata Senin-Minggu + tanggal)
    let mut busiest_candidates: Vec<(chrono::NaiveDate, i64, i64)> = (0..30)
        .map(|offset| {
            let d = start_30 + chrono::Duration::days(offset);
            let (issued_d, used_d) = daily_map.get(&d).copied().unwrap_or((0, 0));
            (d, used_d, issued_d)
        })
        .filter(|(_, used_d, issued_d)| *used_d > 0 || *issued_d > 0)
        .collect();
    busiest_candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)).then_with(|| b.0.cmp(&a.0)));
    busiest_candidates.truncate(5);
    // Urutkan kronologis naik agar grafik batang mudah dibaca kiri-ke-kanan
    busiest_candidates.sort_by_key(|x| x.0);

    let busiest_days: Vec<serde_json::Value> = busiest_candidates
        .into_iter()
        .map(|(d, used_d, issued_d)| {
            serde_json::json!({
                "date": d.format("%Y-%m-%d").to_string(),
                "label": format!("{} {}", id_weekday_short(d.weekday()), d.day()),
                "value": if used_d > 0 { used_d } else { issued_d },
                "used": used_d,
                "issued": issued_d,
            })
        })
        .collect();

    // Stan teratas berdasarkan jumlah scan dalam 30 hari terakhir (beserta hari ini)
    let top_tenant_rows = sqlx::query(
        r#"
        SELECT
            t.id,
            t.name,
            COALESCE(t.stall_location, '') AS stall_location,
            COUNT(v.id) FILTER (WHERE v.voucher_date = $1)::bigint AS today_count,
            COALESCE(SUM(v.amount) FILTER (WHERE v.voucher_date = $1), 0)::bigint AS today_amount,
            COUNT(v.id)::bigint AS period_count,
            COALESCE(SUM(v.amount), 0)::bigint AS period_amount,
            (
                EXISTS (SELECT 1 FROM tenant_devices td JOIN users u ON u.id = td.user_id WHERE u.tenant_id = t.id AND td.revoked_at IS NULL)
                OR EXISTS (SELECT 1 FROM master_devices md WHERE md.current_tenant_id = t.id AND md.revoked_at IS NULL)
                OR EXISTS (SELECT 1 FROM sessions s JOIN users u ON u.id = s.user_id WHERE u.tenant_id = t.id AND s.revoked_at IS NULL AND s.expires_at > now())
            ) AS has_device
        FROM tenants t
        LEFT JOIN vouchers v
            ON v.used_by_tenant_id = t.id
           AND v.status = 'used'
           AND v.voucher_date >= $2
           AND v.voucher_date <= $1
        WHERE t.is_active = true
        GROUP BY t.id, t.name, t.stall_location
        ORDER BY period_count DESC, today_count DESC, t.name ASC
        "#,
    )
    .bind(target_date)
    .bind(start_30)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| db_err_internal("Gagal memuat stan teratas dashboard", e))?;

    let top_tenants: Vec<serde_json::Value> = top_tenant_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "stall": r.get::<String, _>("stall_location"),
                "today_count": r.get::<i64, _>("today_count"),
                "today_amount": r.get::<i64, _>("today_amount"),
                "period_count": r.get::<i64, _>("period_count"),
                "period_amount": r.get::<i64, _>("period_amount"),
                "has_device": r.get::<bool, _>("has_device"),
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "date": target_date.format("%Y-%m-%d").to_string(),
        "prevWorkday": prev_workday.format("%Y-%m-%d").to_string(),
        "issuedToday": issued_today,
        "usedToday": used_today,
        "unusedToday": unused_today,
        "usedPct": used_pct,
        "nominalToday": nominal_today,
        "totalTenants": total_tenants,
        "issued30dTotal": issued_30d_total,
        "redemption30dTotal": used_30d_total,
        "deltas": {
            "issued": calc_percent_change(issued_today, issued_prev),
            "used": calc_percent_change(used_today, used_prev),
            "unused": calc_percent_change(unused_today, unused_prev),
            "redemption30d": calc_percent_change(used_30d_total, used_prev_30d_total),
        },
        "trend30d": trend_30d,
        "busiestDays": busiest_days,
        "topTenants": top_tenants,
    })))
}

// ── Reveal / Regenerasi QR Voucher Terbit (Bagian 2) ──────────────

/// POST /api/admin/vouchers/:id/reveal-qr
/// Regenerasi token & kode manual baru tanpa menyimpan plaintext/cipher di DB,
/// membatalkan outbox lama yang belum terkirim, memasukkan email baru ke outbox,
/// dan mengembalikan payload QR baru sekali ke Admin IT.
pub async fn handle_admin_voucher_reveal_qr(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(voucher_id): Path<i64>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let Some(admin_user_id) = get_admin_user_id(&jar, &state.config.qr_key) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Akses ditolak: hanya Admin Super IT yang dapat melihat/merotasi QR voucher."
            })),
        ));
    };

    let (outcome, meta) =
        crate::issuer::reveal_and_regenerate_voucher_by_id(&state.pool, &state.config, voucher_id)
            .await
            .map_err(|(code, msg)| {
                let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                (st, Json(serde_json::json!({ "error": msg })))
            })?;

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    // JANGAN pernah menyimpan short_code atau qr_payload plaintext ke audit_log!
    let _ = crate::db::write_audit_log(
        &state.pool,
        Some(admin_user_id),
        "VOUCHER_QR_REVEALED",
        Some(voucher_id),
        serde_json::json!({
            "voucher_id": voucher_id,
            "staff_id": meta.staff_id,
            "voucher_date": meta.voucher_date.format("%Y-%m-%d").to_string(),
            "email_queued": outcome.queued_ok,
        }),
        Some("Admin IT menampilkan ulang QR dengan merotasi token & kode baru dan mengirim ulang email"),
        Some(&ip),
    )
    .await;

    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let valid_hours = format!(
        "{} – {} WIB",
        meta.valid_from.with_timezone(&wib).format("%H:%M"),
        meta.valid_until.with_timezone(&wib).format("%H:%M")
    );

    Ok(Json(serde_json::json!({
        "ok": true,
        "voucherId": voucher_id,
        "staffName": meta.staff_name,
        "staffEmail": meta.staff_email,
        "unit": meta.unit,
        "voucherDate": meta.voucher_date.format("%Y-%m-%d").to_string(),
        "amount": meta.amount,
        "status": "issued",
        "validHours": valid_hours,
        "shortCode": outcome.short_code,
        "qrPayload": outcome.qr_payload,
        "emailQueued": outcome.queued_ok,
        "message": if outcome.queued_ok {
            "Token & QR baru dibuat. QR lama tidak berlaku dan email baru telah dimasukkan ke antrean pengiriman."
        } else {
            "Token & QR baru dibuat. QR lama tidak berlaku (email penerima belum valid/kosong)."
        },
    })))
}

// ── Manajemen Akun Admin IT & Finance (Bagian 5) ──────────────────

#[derive(Deserialize)]
pub struct AdminAccountCreateRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub role: String,
    #[serde(default = "default_true_account")]
    pub is_active: bool,
}

fn default_true_account() -> bool {
    true
}

#[derive(Deserialize)]
pub struct AdminAccountUpdateRequest {
    pub display_name: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

fn validate_portal_username(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.len() < 3 || trimmed.len() > 64 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Username harus 3–64 karakter." })),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' || c == '@')
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Username hanya boleh berisi huruf, angka, titik, garis bawah, strip, atau '@'."
            })),
        ));
    }
    Ok(trimmed)
}

pub async fn handle_admin_accounts_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let accounts = crate::db::list_portal_accounts(&state.pool, &["admin", "finance"])
        .await
        .map_err(|e| db_err_internal("Gagal memuat daftar akun portal", e))?;
    Ok(Json(serde_json::json!({ "accounts": accounts })))
}

pub async fn handle_admin_account_create(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<AdminAccountCreateRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let Some(actor_id) = get_admin_user_id(&jar, &state.config.qr_key) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi Admin IT tidak sah." })),
        ));
    };

    let role = payload.role.trim();
    if role == "finance" {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Admin IT tidak memiliki izin untuk membuat akun dengan role 'finance'."
            })),
        ));
    }
    if role != "admin" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Role harus 'admin'." })),
        ));
    }
    let username = validate_portal_username(&payload.username)?;
    let display_name = payload.display_name.trim();
    if display_name.is_empty() || display_name.chars().count() > 150 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama tampilan wajib diisi (maks 150 karakter)." })),
        ));
    }
    if payload.password.chars().count() < 8 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Password minimal 8 karakter." })),
        ));
    }

    let password_hash = crate::crypto::hash_password(&payload.password).map_err(|e| {
        tracing::error!("Gagal hash password akun baru: {}", e);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Gagal memproses kata sandi." })),
        )
    })?;

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let account = crate::db::create_portal_account(
        &state.pool,
        role,
        &username,
        display_name,
        &password_hash,
        payload.is_active,
        actor_id,
        Some(&ip),
    )
    .await
    .map_err(|(code, msg)| {
        let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (st, Json(serde_json::json!({ "error": msg })))
    })?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "ok": true, "account": account })),
    ))
}

pub async fn handle_admin_account_update(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
    Json(payload): Json<AdminAccountUpdateRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let Some(actor_id) = get_admin_user_id(&jar, &state.config.qr_key) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi Admin IT tidak sah." })),
        ));
    };

    let display_name = payload.display_name.trim();
    if display_name.is_empty() || display_name.chars().count() > 150 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nama tampilan wajib diisi (maks 150 karakter)." })),
        ));
    }
    let role_opt = match payload.role.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some("admin") => Some("admin"),
        Some("finance") => {
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "Admin IT tidak memiliki izin untuk menetapkan role 'finance'."
                })),
            ));
        }
        Some(_) => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Role harus 'admin'." })),
            ));
        }
        None => None,
    };
    let pw_hash = match payload.password.as_deref().filter(|s| !s.is_empty()) {
        Some(pw) if pw.chars().count() < 8 => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Password baru minimal 8 karakter." })),
            ));
        }
        Some(pw) => Some(crate::crypto::hash_password(pw).map_err(|e| {
            tracing::error!("Gagal hash password reset akun id={}: {}", id, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Gagal memproses kata sandi." })),
            )
        })?),
        None => None,
    };

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let account = crate::db::update_portal_account(
        &state.pool,
        id,
        &["admin"],
        display_name,
        role_opt,
        pw_hash.as_deref(),
        payload.is_active,
        actor_id,
        Some(&ip),
    )
    .await
    .map_err(|(code, msg)| {
        let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (st, Json(serde_json::json!({ "error": msg })))
    })?;

    Ok(Json(serde_json::json!({ "ok": true, "account": account })))
}

pub async fn handle_admin_account_delete(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let Some(actor_id) = get_admin_user_id(&jar, &state.config.qr_key) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Sesi Admin IT tidak sah." })),
        ));
    };

    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let account = crate::db::deactivate_portal_account(
        &state.pool,
        id,
        &["admin"],
        actor_id,
        Some(&ip),
    )
    .await
    .map_err(|(code, msg)| {
        let st = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (st, Json(serde_json::json!({ "error": msg })))
    })?;

    Ok(Json(serde_json::json!({ "ok": true, "account": account })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Method, Request};
    use axum::middleware::from_fn_with_state;
    use axum::routing::post;
    use axum::Router;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    #[test]
    fn test_validate_payout_adjust_input_and_note_accumulation() {
        // adjustment_amount == 0 ditolak
        assert!(validate_payout_adjust_input(0, "Alasan valid").is_err());

        // adjustment_note kosong / whitespace / >500 karakter ditolak
        assert!(validate_payout_adjust_input(5000, "").is_err());
        assert!(validate_payout_adjust_input(-5000, "   \n\t ").is_err());
        let too_long = "a".repeat(MAX_ADJUSTMENT_NOTE_CHARS + 1);
        assert!(validate_payout_adjust_input(5000, &too_long).is_err());

        // Positif & negatif valid diterima beserta trim catatan
        assert_eq!(
            validate_payout_adjust_input(5000, "  Kekurangan bayar  ").unwrap(),
            (5000, "Kekurangan bayar".to_string())
        );
        assert_eq!(
            validate_payout_adjust_input(-5000, "Koreksi scan ganda").unwrap(),
            (-5000, "Koreksi scan ganda".to_string())
        );

        // Akumulasi catatan dengan separator '; '
        let first = accumulate_adjustment_note(None, "Koreksi 1");
        assert_eq!(first, "Koreksi 1");
        let second = accumulate_adjustment_note(Some(&first), "Koreksi 2");
        assert_eq!(second, "Koreksi 1; Koreksi 2");
        assert_eq!(accumulate_adjustment_note(Some(""), "Awal"), "Awal");
    }

    #[tokio::test]
    async fn test_adjust_endpoint_rejects_finance_role_with_401() {
        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"admin-adjust-unit-test-key-32by!".to_vec();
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

        let admin_routes = Router::new()
            .route("/payouts/:id/adjust", post(handle_admin_payout_adjust))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::routes::auth::admin_auth_middleware,
            ));
        let app = Router::new()
            .nest("/api/admin", admin_routes)
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let finance_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 2,
                display_name: "Finance Staff".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now + 900,
            now + 3600,
        );

        // A2: sesi diverifikasi ke database (fail-closed) dan peran finance ditolak -> 401.
        // Validasi body (amount/note) diuji murni di `test_validate_payout_adjust_input_and_note_accumulation`.
        for cookie_hdr in [
            format!("finance_sess={}", finance_tok),
            format!("admin_sess={}", finance_tok),
        ] {
            let res_fin = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/admin/payouts/1/adjust")
                        .header(header::COOKIE, cookie_hdr)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(
                            r#"{"adjustment_amount":-5000,"adjustment_note":"Tes"}"#,
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_fin.status(), StatusCode::UNAUTHORIZED);
        }

        // 4. Validasi status payout: 'confirmed' & 'transferred' diperbolehkan; 'pending' & 'cancelled' ditolak -> 409
        assert!(ensure_payout_adjustable_status("confirmed").is_ok());
        assert!(ensure_payout_adjustable_status("transferred").is_ok());

        for disallowed in ["pending", "cancelled"] {
            let (code, Json(payload)) = ensure_payout_adjustable_status(disallowed)
                .expect_err("status non-confirmed/transferred wajib ditolak");
            assert_eq!(code, StatusCode::CONFLICT);
            let msg = payload["error"].as_str().unwrap_or("");
            assert!(
                msg.contains("Koreksi hanya dapat dilakukan pada payout yang sudah dikonfirmasi/dicairkan")
                    && msg.contains(disallowed),
                "pesan 409 tidak sesuai untuk status {}: {}",
                disallowed,
                msg
            );
        }
    }

    #[tokio::test]
    async fn test_admin_audit_pagination_validation() {
        use axum::routing::get;

        let default_q = AuditQuery {
            page: None,
            limit: None,
            action: None,
            user_id: None,
            from: None,
            to: None,
        };
        let parsed = validate_audit_query(&default_q).unwrap();
        assert_eq!(parsed.page, 1);
        assert_eq!(parsed.limit, 50);
        assert_eq!(parsed.offset, 0);

        for (page, limit, user_id) in [
            (Some("0"), None, None),
            (Some("-3"), None, None),
            (Some("abc"), None, None),
            (Some(""), None, None),
            (None, Some("0"), None),
            (None, Some("-1"), None),
            (None, Some("101"), None),
            (None, Some("xyz"), None),
            (None, Some(""), None),
            (None, None, Some("abc")),
            (Some("9223372036854775807"), Some("2"), None),
        ] {
            let q = AuditQuery {
                page: page.map(str::to_string),
                limit: limit.map(str::to_string),
                action: None,
                user_id: user_id.map(str::to_string),
                from: None,
                to: None,
            };
            let (status, _) = validate_audit_query(&q).expect_err("query invalid wajib 400");
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }

        let mut cfg = crate::config::test_config_for_env("dev");
        cfg.qr_key = b"admin-audit-unit-test-key-32byte".to_vec();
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

        let admin_routes = Router::new()
            .route("/audit", get(handle_admin_audit))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::routes::auth::admin_auth_middleware,
            ));
        let app = Router::new()
            .nest("/api/admin", admin_routes)
            .with_state(state.clone());
        // Validasi query diuji tanpa middleware (middleware memerlukan DB nyata pada A2).
        let open_app = Router::new()
            .nest(
                "/api/admin",
                Router::new().route("/audit", get(handle_admin_audit)),
            )
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let finance_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 2,
                display_name: "Finance Unit".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now + 900,
            now + 3600,
        );

        let res_no_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/admin/audit")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_no_auth.status(), StatusCode::UNAUTHORIZED);

        let res_fin = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/admin/audit")
                    .header(header::COOKIE, format!("admin_sess={}", finance_tok))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_fin.status(), StatusCode::UNAUTHORIZED);

        for uri in [
            "/api/admin/audit?page=0",
            "/api/admin/audit?limit=101",
            "/api/admin/audit?limit=0",
            "/api/admin/audit?page=abc",
            "/api/admin/audit?limit=xyz",
            "/api/admin/audit?user_id=notanint",
        ] {
            let res_bad = open_app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::GET)
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST, "URI {}", uri);
        }
    }

    #[test]
    fn test_admin_audit_date_filter_validation() {
        let valid_q = AuditQuery {
            page: Some("2".to_string()),
            limit: Some("25".to_string()),
            action: Some("  PAYOUT_CONFIRM  ".to_string()),
            user_id: Some("5".to_string()),
            from: Some("2026-10-01".to_string()),
            to: Some("2026-10-31".to_string()),
        };
        let validated = validate_audit_query(&valid_q).unwrap();
        assert_eq!(validated.page, 2);
        assert_eq!(validated.limit, 25);
        assert_eq!(validated.offset, 25);
        assert_eq!(validated.action.as_deref(), Some("PAYOUT_CONFIRM"));
        assert_eq!(validated.user_id, Some(5));
        assert_eq!(
            validated.from,
            chrono::NaiveDate::from_ymd_opt(2026, 10, 1)
        );
        assert_eq!(validated.to, chrono::NaiveDate::from_ymd_opt(2026, 10, 31));

        for (from, to) in [
            (Some("26-10-2026"), None),
            (Some("2026/10/26"), None),
            (None, Some("2026-13-01")),
            (None, Some("invalid")),
            (Some("2026-10-28"), Some("2026-10-26")),
        ] {
            let bad_q = AuditQuery {
                page: None,
                limit: None,
                action: None,
                user_id: None,
                from: from.map(str::to_string),
                to: to.map(str::to_string),
            };
            let (status, _) = validate_audit_query(&bad_q).expect_err("tanggal invalid wajib 400");
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
    }

    #[test]
    fn test_admin_audit_chain_verification_logic() {
        let genesis = vec![0u8; 32];
        let ts1 = chrono::Utc::now();
        let detail1 = serde_json::json!({ "amount": 5000, "note": "row1" });
        let hash1 = crate::db::compute_audit_row_hash(
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            Some(42),
            ts1,
            &detail1,
            Some("alasan valid"),
            Some("127.0.0.1"),
        );

        assert!(verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            Some(42),
            ts1,
            &detail1,
            Some("alasan valid"),
            Some("127.0.0.1"),
            &hash1
        ));

        let mut tampered_hash = hash1.clone();
        tampered_hash[0] ^= 0xff;
        assert!(!verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            Some(42),
            ts1,
            &detail1,
            Some("alasan valid"),
            Some("127.0.0.1"),
            &tampered_hash
        ));

        let tampered_detail = serde_json::json!({ "amount": 999999, "note": "row1" });
        assert!(!verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            Some(42),
            ts1,
            &tampered_detail,
            Some("alasan valid"),
            Some("127.0.0.1"),
            &hash1
        ));

        // Mengubah reason atau ip atau voucher_id harus ikut mematahkan validitas baris
        assert!(!verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            Some(42),
            ts1,
            &detail1,
            Some("alasan dipalsukan"),
            Some("127.0.0.1"),
            &hash1
        ));

        let wrong_prev = vec![1u8; 32];
        assert!(!verify_audit_row_chain(
            &wrong_prev,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            Some(42),
            ts1,
            &detail1,
            Some("alasan valid"),
            Some("127.0.0.1"),
            &hash1
        ));

        assert_eq!(bytes_to_hex_lower(&[0x0a, 0xff, 0x10]), "0aff10");
    }
}
