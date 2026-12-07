use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use sqlx::Row;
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

fn get_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string())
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
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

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
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?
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
    Json(payload): Json<StaffInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = crate::db::create_staff(&state.pool, &payload)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

pub async fn handle_admin_staff_update(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Json(payload): Json<StaffInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::update_staff(&state.pool, id, &payload)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_staff_toggle(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::toggle_staff(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_staff_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::delete_staff(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_staff_resend_voucher(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let msg = crate::issuer::resend_single_voucher(&state.pool, &state.config, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
        })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip = get_ip(&headers);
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
    let tenants = crate::db::list_tenants(&state.pool).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
    })?;

    Ok(Json(serde_json::json!({ "tenants": tenants })))
}

pub async fn handle_admin_tenant_create(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<TenantInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = crate::db::create_tenant(&state.pool, &payload)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

pub async fn handle_admin_tenant_update(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(payload): Json<TenantInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::update_tenant(&state.pool, id, &payload)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    // T-3: Jejak audit saat admin mengubah data rekening / info stan
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip = get_ip(&headers);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_BANK_UPDATE",
        None,
        serde_json::json!({
            "tenant_id": id,
            "name": payload.name,
            "bank_name": payload.bank_name,
            "bank_account": payload.bank_account,
        }),
        Some("Pembaruan data stan atau rekening pencairan dana kasir"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_tenant_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::delete_tenant(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_tenant_issue_code(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let code = crate::db::issue_pairing_code(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    // T-3: Jejak audit saat kode pairing diterbitkan
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip = get_ip(&headers);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "TENANT_PAIRING_CODE_ISSUED",
        None,
        serde_json::json!({ "tenant_id": id }),
        Some("Penerbitan kode aktivasi pairing kasir"),
        Some(&ip),
    )
    .await;

    let formatted = crate::crypto::format_pairing_code(&code);
    Ok(Json(serde_json::json!({ "ok": true, "code": formatted })))
}

pub async fn handle_admin_tenant_revoke(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::revoke_devices(&state.pool, id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    // T-3: Jejak audit saat seluruh perangkat kasir dicabut
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip = get_ip(&headers);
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

// ── Admin Summary & Transactions ──────────────────────────────────

#[derive(Deserialize)]
pub struct DateQuery {
    pub tanggal: Option<String>,
}

pub async fn handle_admin_summary(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DateQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let date_str = query
        .tanggal
        .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());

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
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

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
        SELECT t.name, count(v.id) AS count, COALESCE(sum(v.amount), 0) AS amount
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
                "Name": r.get::<String, _>("name"),
                "Count": r.get::<i64, _>("count"),
                "Amount": r.get::<i64, _>("amount"),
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

    // Hitung total rows untuk pagination
    let count_sql = r#"
        SELECT count(*) AS cnt
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
        WHERE v.status IN ('used', 'void')
          AND v.voucher_date BETWEEN $1::date AND $2::date
          AND ($3::bigint IS NULL OR v.used_by_tenant_id = $3)
          AND ($4::text IS NULL OR $4 = '' OR LOWER(s.unit) LIKE LOWER($4))
    "#;

    let total_rows: i64 = sqlx::query_scalar(count_sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(query.unit.as_deref().map(|u| format!("%{}%", u)))
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);

    let total_pages = ((total_rows as f64) / (per_page as f64)).ceil() as i64;
    let total_pages = total_pages.max(1);

    // Query utama dengan filter lengkap
    let sql = r#"
        SELECT v.id, v.used_at, s.name AS staff, s.unit, COALESCE(t.name, 'Stan Kantin') AS tenant,
               v.amount, (v.status = 'void') AS voided,
               COALESCE((
                   SELECT string_agg(vi.name || ' x' || vi.qty, ', ')
                   FROM voucher_items vi
                   WHERE vi.voucher_id = v.id
               ), '') AS items
        FROM vouchers v
        JOIN staff s ON s.id = v.staff_id
        LEFT JOIN tenants t ON t.id = v.used_by_tenant_id
        WHERE v.status IN ('used', 'void')
          AND v.voucher_date BETWEEN $1::date AND $2::date
          AND ($3::bigint IS NULL OR v.used_by_tenant_id = $3)
          AND ($4::text IS NULL OR $4 = '' OR LOWER(s.unit) LIKE LOWER($4))
        ORDER BY v.used_at DESC, v.id DESC
        LIMIT $5 OFFSET $6
    "#;

    let rows = sqlx::query(sql)
        .bind(&dari)
        .bind(&sampai)
        .bind(query.tenant)
        .bind(query.unit.as_deref().map(|u| format!("%{}%", u)))
        .bind(per_page)
        .bind(offset)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();

    // Konversi ke WIB untuk tampilan
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let txs: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let at_utc_opt: Option<chrono::DateTime<chrono::Utc>> = r.get("used_at");
            let at_iso = if let Some(utc) = at_utc_opt {
                utc.with_timezone(&wib).to_rfc3339()
            } else {
                chrono::Utc::now().with_timezone(&wib).to_rfc3339()
            };
            serde_json::json!({
                "At": at_iso,
                "Staff": r.get::<String, _>("staff"),
                "Unit": r.get::<String, _>("unit"),
                "Tenant": r.get::<String, _>("tenant"),
                "Amount": r.get::<i32, _>("amount"),
                "Voided": r.get::<bool, _>("voided"),
                "Items": r.get::<String, _>("items"),
            })
        })
        .collect();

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
    })))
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
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
            })?;

    // T-3: Jejak audit penerbitan voucher harian oleh Admin IT
    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip = get_ip(&headers);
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

pub async fn handle_admin_voucher_preview(
    State(_state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
    let today = chrono::Utc::now().with_timezone(&wib).date_naive();
    let date_str = today.format("%Y-%m-%d").to_string();

    let sample_code = "UP-2026-X89K2P";
    let sample_payload = format!("UPITRA:SAMPLE:{}", today.format("%Y%m%d"));
    let qr_png_base64 = crate::mailer::generate_qr_png_base64(&sample_payload).unwrap_or_default();

    Ok(Json(serde_json::json!({
        "staff_name": "Dr. Ir. Dosen UPITRA, M.Kom",
        "staff_email": "dosen.sample@upitra.ac.id",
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
               v.short_code, v.qr_payload, (v.email_sent_at IS NOT NULL) AS email_sent,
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
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?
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
    let short_code: Option<String> = final_row.get("short_code");
    let qr_payload: Option<String> = final_row.get("qr_payload");
    let used_at: Option<chrono::DateTime<chrono::Utc>> = final_row.get("used_at");
    let tenant_name: Option<String> = final_row.get("tenant_name");

    let short_code_val = short_code.unwrap_or_else(|| "UP-KANTIN".to_string());
    let qr_payload_val = qr_payload.unwrap_or_else(|| format!("UPITRA:VOUCHER:{}", voucher_id));
    let qr_png_base64 = crate::mailer::generate_qr_png_base64(&qr_payload_val).unwrap_or_default();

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
        "short_code": short_code_val,
        "qr_payload": qr_payload_val,
        "qr_png_base64": qr_png_base64,
        "valid_hours": "10.00 – 16.00 WIB",
        "used_at": used_at.map(|t| t.to_rfc3339()),
        "tenant_name": tenant_name,
    })))
}

// ── Admin Tenant Menu Items CRUD ──────────────────────────────────

pub async fn handle_admin_tenant_menu_list(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let items = crate::db::list_menu_items(&state.pool, tenant_id, false)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "items": items })))
}

pub async fn handle_admin_tenant_menu_create(
    State(state): State<Arc<AppState>>,
    Path(tenant_id): Path<i64>,
    Json(payload): Json<MenuItemInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let id = crate::db::create_menu_item(&state.pool, tenant_id, &payload)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

pub async fn handle_admin_tenant_menu_update(
    State(state): State<Arc<AppState>>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    Json(payload): Json<MenuItemInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::update_menu_item(&state.pool, id, tenant_id, &payload)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn handle_admin_tenant_menu_delete(
    State(state): State<Arc<AppState>>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    crate::db::delete_menu_item(&state.pool, id, tenant_id)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
        })?;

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
    let client_ip = get_ip(&headers);

    let err_internal = |e: sqlx::Error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
    };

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

fn verify_audit_row_chain(
    expected_prev_hash: &[u8],
    prev_hash: &[u8],
    action: &str,
    user_id: Option<i64>,
    created_at: chrono::DateTime<chrono::Utc>,
    detail: &serde_json::Value,
    row_hash: &[u8],
) -> bool {
    if prev_hash != expected_prev_hash {
        return false;
    }
    let expected_row_hash =
        crate::db::compute_audit_row_hash(prev_hash, action, user_id, created_at, detail);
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

    let err_internal = |e: sqlx::Error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
    };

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
            created_at,
            &detail,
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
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
    async fn test_adjust_endpoint_rejects_finance_role_and_invalid_body_with_401_400() {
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
        let admin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 1,
                display_name: "Admin IT".to_string(),
                role: "admin".to_string(),
            },
            now + 900,
            now + 3600,
        );
        let finance_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 2,
                display_name: "Finance Staff".to_string(),
                role: "finance".to_string(),
            },
            now + 900,
            now + 3600,
        );

        // 1. User role finance (pakai finance_sess atau admin_sess) ditolak -> 401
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

        // 2. adjustment_amount = 0 -> 400
        let res_zero = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/admin/payouts/1/adjust")
                    .header(header::COOKIE, format!("admin_sess={}", admin_tok))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"adjustment_amount":0,"adjustment_note":"Nol"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res_zero.status(), StatusCode::BAD_REQUEST);
        let zero_bytes = to_bytes(res_zero.into_body(), usize::MAX).await.unwrap();
        let zero_json: serde_json::Value = serde_json::from_slice(&zero_bytes).unwrap();
        assert!(!zero_json["error"].as_str().unwrap_or("").is_empty());

        // 3. adjustment_note kosong -> 400
        for body_str in [
            r#"{"adjustment_amount":-5000,"adjustment_note":""}"#,
            r#"{"adjustment_amount":5000,"adjustment_note":"   "}"#,
            r#"{"adjustment_amount":5000}"#,
        ] {
            let res_note = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/admin/payouts/1/adjust")
                        .header(header::COOKIE, format!("admin_sess={}", admin_tok))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(body_str))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res_note.status(), StatusCode::BAD_REQUEST);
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
            .with_state(state);

        let now = chrono::Utc::now().timestamp();
        let admin_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 1,
                display_name: "Admin Audit Unit".to_string(),
                role: "admin".to_string(),
            },
            now + 900,
            now + 3600,
        );
        let finance_tok = crate::crypto::encode_admin_session_with_abs(
            &qr_key,
            &crate::crypto::AdminSession {
                user_id: 2,
                display_name: "Finance Unit".to_string(),
                role: "finance".to_string(),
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
            let res_bad = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::GET)
                        .uri(uri)
                        .header(header::COOKIE, format!("admin_sess={}", admin_tok))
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
        let hash1 =
            crate::db::compute_audit_row_hash(&genesis, "LOGIN_SUCCESS", Some(5), ts1, &detail1);

        assert!(verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            ts1,
            &detail1,
            &hash1
        ));

        let mut tampered_hash = hash1.clone();
        tampered_hash[0] ^= 0xff;
        assert!(!verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            ts1,
            &detail1,
            &tampered_hash
        ));

        let tampered_detail = serde_json::json!({ "amount": 999999, "note": "row1" });
        assert!(!verify_audit_row_chain(
            &genesis,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            ts1,
            &tampered_detail,
            &hash1
        ));

        let wrong_prev = vec![1u8; 32];
        assert!(!verify_audit_row_chain(
            &wrong_prev,
            &genesis,
            "LOGIN_SUCCESS",
            Some(5),
            ts1,
            &detail1,
            &hash1
        ));

        assert_eq!(bytes_to_hex_lower(&[0x0a, 0xff, 0x10]), "0aff10");
    }
}
