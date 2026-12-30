use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, patch, post};
use axum::{middleware, Json, Router};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use crate::db::EmployeeFilter;
use crate::employee_normalization::is_valid_email;
use crate::models::{EmployeeCreateInput, EmployeePatchInput};
use crate::AppState;

const VALID_KATEGORI: [&str; 3] = ["dosen_tetap", "dosen_tidak_tetap", "tendik"];
const MAX_IMPORT_BYTES: usize = 10 * 1024 * 1024; // 10 MB

fn get_admin_user_id(jar: &CookieJar, key: &[u8]) -> Option<i64> {
    let now_unix = chrono::Utc::now().timestamp();
    jar.get("admin_sess")
        .and_then(|c| crate::crypto::decode_admin_session(key, c.value(), now_unix))
        .map(|s| s.user_id)
}

fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(serde_json::json!({ "error": msg.into() })))
}

fn validate_kategori(k: &str) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if VALID_KATEGORI.contains(&k) {
        Ok(())
    } else {
        Err(api_err(
            StatusCode::BAD_REQUEST,
            "Kategori tidak valid. Pilihan yang diperbolehkan: dosen_tetap, dosen_tidak_tetap, atau tendik.",
        ))
    }
}

fn resolve_category_filter(
    category: Option<&str>,
    kategori: Option<&str>,
) -> Result<Option<Vec<String>>, (StatusCode, Json<serde_json::Value>)> {
    let cat = category.map(str::trim).filter(|s| !s.is_empty());
    if let Some(c) = cat {
        return match c.to_ascii_lowercase().as_str() {
            "dosen" => Ok(Some(vec![
                "dosen_tetap".to_string(),
                "dosen_tidak_tetap".to_string(),
            ])),
            "tendik" | "staf" => Ok(Some(vec!["tendik".to_string()])),
            _ => Err(api_err(
                StatusCode::BAD_REQUEST,
                "Kategori tidak valid. Pilihan yang diperbolehkan: dosen, tendik, atau staf.",
            )),
        };
    }
    let legacy = kategori.map(str::trim).filter(|s| !s.is_empty());
    match legacy {
        Some(k) => {
            validate_kategori(k)?;
            Ok(Some(vec![k.to_string()]))
        }
        None => Ok(None),
    }
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    if let sqlx::Error::Database(db_err) = e {
        return db_err.code().as_deref() == Some("23505");
    }
    false
}

/// Helper terpusat untuk membaca unggahan `.xlsx` atau `.csv` beserta field opsional `confirm`.
async fn extract_spreadsheet_upload(
    mut multipart: Multipart,
    prefix: &str,
) -> Result<(PathBuf, String, bool), (StatusCode, Json<serde_json::Value>)> {
    let mut uploaded_bytes: Option<Vec<u8>> = None;
    let mut original_filename = String::from("upload.xlsx");
    let mut confirm_field = false;

    while let Some(field) = multipart.next_field().await.map_err(|_| {
        api_err(
            StatusCode::BAD_REQUEST,
            "Permintaan upload multipart tidak valid atau ukuran file melebihi batas (maks 10 MB).",
        )
    })? {
        let name = field.name().unwrap_or("").to_string();
        if name == "confirm" {
            if let Ok(txt) = field.text().await {
                let low = txt.trim().to_lowercase();
                if low == "true" || low == "1" || low == "yes" {
                    confirm_field = true;
                }
            }
            continue;
        }
        if name == "file" || uploaded_bytes.is_none() {
            if let Some(fname) = field.file_name() {
                original_filename = fname.to_string();
            }
            let bytes = field.bytes().await.map_err(|_| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    "Gagal membaca isi file yang diunggah (maksimal 10 MB).",
                )
            })?;
            if bytes.len() > MAX_IMPORT_BYTES {
                return Err(api_err(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Ukuran file terlalu besar. Maksimal 10 MB.",
                ));
            }
            uploaded_bytes = Some(bytes.to_vec());
        }
    }

    let bytes = uploaded_bytes.ok_or_else(|| {
        api_err(
            StatusCode::BAD_REQUEST,
            "File Excel (.xlsx) atau CSV (.csv) wajib dilampirkan pada field 'file'.",
        )
    })?;

    let lower_name = original_filename.to_lowercase();
    let ext = if lower_name.ends_with(".xlsx") {
        // Validasi magic bytes ZIP/XLSX ("PK")
        if bytes.len() < 4 || &bytes[..2] != b"PK" {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "File yang diunggah bukan berkas Excel (.xlsx) yang valid.",
            ));
        }
        "xlsx"
    } else if lower_name.ends_with(".csv") {
        if bytes.is_empty() || std::str::from_utf8(&bytes).is_err() {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "Berkas CSV harus ber-encoding UTF-8 yang valid dan tidak kosong.",
            ));
        }
        "csv"
    } else {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Format file tidak didukung. Harap unggah file Excel (.xlsx) atau CSV (.csv).",
        ));
    };

    let tmp_name = format!(
        "{}_{}_{}.{}",
        prefix,
        chrono::Utc::now().timestamp_millis(),
        rand::random::<u32>(),
        ext
    );
    let tmp_path = std::env::temp_dir().join(tmp_name);

    if let Err(e) = std::fs::write(&tmp_path, &bytes) {
        tracing::error!("Gagal menulis file sementara upload: {}", e);
        return Err(api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Gagal memproses berkas unggahan di server.",
        ));
    }

    Ok((tmp_path, original_filename, confirm_field))
}

// ── GET /api/employees ────────────────────────────────────────────

#[derive(Deserialize)]
pub struct EmployeesListQuery {
    pub q: Option<String>,
    pub kategori: Option<String>,
    pub category: Option<String>,
    pub active_only: Option<bool>,
    pub fakultas: Option<String>,
    pub prodi: Option<String>,
    pub unit_kerja: Option<String>,
    pub jabatan_fungsional: Option<String>,
    pub is_active: Option<bool>,
    pub perlu_tinjauan: Option<bool>,
    pub nidn_pinjam: Option<bool>,
    pub has_email: Option<bool>,
    pub sort_by: Option<String>,
    pub sort_dir: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

pub async fn handle_employees_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<EmployeesListQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if let Some(ref k) = query.kategori {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            validate_kategori(trimmed)?;
        }
    }

    let category_filter = resolve_category_filter(query.category.as_deref(), query.kategori.as_deref())?;
    let effective_is_active = query
        .is_active
        .or(if query.active_only.unwrap_or(true) {
            Some(true)
        } else {
            None
        });

    let page = query.page.unwrap_or(1).max(1);
    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    let filter = EmployeeFilter {
        q: query.q,
        kategori_any: category_filter,
        fakultas: query.fakultas,
        prodi: query.prodi,
        unit_kerja: query.unit_kerja,
        jabatan_fungsional: query.jabatan_fungsional,
        is_active: effective_is_active,
        perlu_tinjauan: query.perlu_tinjauan,
        nidn_pinjam: query.nidn_pinjam,
        has_email: query.has_email,
        sort_by: query.sort_by,
        sort_dir: query.sort_dir,
        page,
        limit,
    };

    let (employees, total, fak_facets, prodi_facets) =
        crate::db::list_employees(&state.pool, &filter)
            .await
            .map_err(|e| {
                tracing::error!("Gagal mengambil daftar pegawai: {}", e);
                api_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Gagal memuat data pegawai. Silakan coba lagi.",
                )
            })?;

    let total_pages = if total == 0 {
        1
    } else {
        (total + limit - 1) / limit
    };

    Ok(Json(serde_json::json!({
        "employees": employees,
        "total": total,
        "page": page,
        "limit": limit,
        "totalPages": total_pages,
        "facets": {
            "fakultas": fak_facets,
            "prodi": prodi_facets,
        }
    })))
}

// ── GET /api/employees/filters ────────────────────────────────────

pub async fn handle_employees_filters(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let filters = crate::db::get_employee_filters(&state.pool)
        .await
        .map_err(|e| {
            tracing::error!("Gagal memuat daftar filter pegawai: {}", e);
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memuat opsi filter pegawai.",
            )
        })?;

    Ok(Json(filters))
}

// ── GET /api/employees/summary ────────────────────────────────────

pub async fn handle_employees_summary(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let summary = crate::db::get_employees_summary(&state.pool)
        .await
        .map_err(|e| {
            tracing::error!("Gagal memuat ringkasan pegawai: {}", e);
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memuat ringkasan data pegawai.",
            )
        })?;

    Ok(Json(summary))
}

// ── POST /api/employees ───────────────────────────────────────────

pub async fn handle_employees_create(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<EmployeeCreateInput>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let nama_trimmed = payload.nama_lengkap.trim();
    if nama_trimmed.is_empty() || nama_trimmed.len() > 200 {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Nama lengkap wajib diisi (maksimal 200 karakter).",
        ));
    }

    validate_kategori(payload.kategori.trim())?;

    if let Some(ref em) = payload.email {
        let e = em.trim();
        if !e.is_empty() && !is_valid_email(e) {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "Format email tidak valid.",
            ));
        }
    }

    let emp = crate::db::create_employee(&state.pool, &payload)
        .await
        .map_err(|e| {
            if is_unique_violation(&e) {
                api_err(
                    StatusCode::CONFLICT,
                    "Pegawai dengan NIDN atau identitas tersebut sudah terdaftar.",
                )
            } else {
                tracing::error!("Gagal menambah pegawai: {}", e);
                api_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Gagal menyimpan data pegawai baru.",
                )
            }
        })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "EMPLOYEE_CREATED",
        None,
        serde_json::json!({
            "employee_id": emp.id,
            "source_key": emp.source_key,
            "nama_lengkap": emp.nama_lengkap,
            "kategori": emp.kategori,
            "unit_kerja": emp.unit_kerja,
            "fakultas": emp.fakultas,
            "prodi": emp.prodi,
            "is_active": emp.is_active,
        }),
        Some("Penambahan data pegawai baru oleh Admin"),
        Some(&ip),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "ok": true, "employee": emp })),
    ))
}

// ── PATCH /api/employees/:id ──────────────────────────────────────

pub async fn handle_employees_patch(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
    Json(payload): Json<EmployeePatchInput>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let has_change = payload.is_active.is_some()
        || payload.kategori.is_some()
        || payload.nidn_pinjam.is_some()
        || payload.perlu_tinjauan.is_some()
        || payload.catatan_status.is_some()
        || payload.nama_lengkap.is_some()
        || payload.unit_kerja.is_some()
        || payload.fakultas.is_some()
        || payload.prodi.is_some()
        || payload.jabatan_fungsional.is_some()
        || payload.jabatan_struktural.is_some()
        || payload.nidn.is_some()
        || payload.email.is_some();

    if !has_change {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Tidak ada perubahan data yang dikirim.",
        ));
    }

    if let Some(ref k) = payload.kategori {
        validate_kategori(k.trim())?;
    }

    if let Some(ref n) = payload.nama_lengkap {
        let t = n.trim();
        if t.is_empty() || t.len() > 200 {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "Nama lengkap tidak boleh kosong dan maksimal 200 karakter.",
            ));
        }
    }

    if let Some(ref em) = payload.email {
        let e = em.trim();
        if !e.is_empty() && !is_valid_email(e) {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "Format email tidak valid.",
            ));
        }
    }

    let res = crate::db::patch_employee(&state.pool, id, &payload)
        .await
        .map_err(|e| {
            if is_unique_violation(&e) {
                api_err(
                    StatusCode::CONFLICT,
                    "Data bentrok dengan pegawai lain yang sudah terdaftar.",
                )
            } else {
                tracing::error!("Gagal memperbarui pegawai id={}: {}", id, e);
                api_err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Gagal memperbarui data pegawai.",
                )
            }
        })?;

    let (before, after) =
        res.ok_or_else(|| api_err(StatusCode::NOT_FOUND, "Data pegawai tidak ditemukan."))?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let reason = payload
        .reason
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Pembaruan status atau data pegawai oleh Admin");

    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "EMPLOYEE_UPDATED",
        None,
        serde_json::json!({
            "employee_id": id,
            "nama_lengkap": after.nama_lengkap,
            "before": {
                "is_active": before.is_active,
                "kategori": before.kategori,
                "nidn_pinjam": before.nidn_pinjam,
                "perlu_tinjauan": before.perlu_tinjauan,
                "catatan_status": before.catatan_status,
            },
            "after": {
                "is_active": after.is_active,
                "kategori": after.kategori,
                "nidn_pinjam": after.nidn_pinjam,
                "perlu_tinjauan": after.perlu_tinjauan,
                "catatan_status": after.catatan_status,
            }
        }),
        Some(reason),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "employee": after
    })))
}

// ── POST /api/employees/import/preview ────────────────────────────

pub async fn handle_employees_import_preview(
    State(state): State<Arc<AppState>>,
    multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (tmp_path, original_filename, _) =
        extract_spreadsheet_upload(multipart, "vk_preview").await?;

    let preview_res = crate::employee_importer::preview_import(&state.pool, &tmp_path).await;
    let _ = std::fs::remove_file(&tmp_path);

    let preview = preview_res.map_err(|e| {
        tracing::error!("Gagal preview import file: {}", e);
        if e.starts_with("Gagal membuka file Excel") || e.starts_with("Gagal membaca file CSV") {
            api_err(
                StatusCode::BAD_REQUEST,
                "Berkas tidak dapat dibaca atau formatnya rusak.",
            )
        } else {
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Terjadi kesalahan saat memvalidasi pratinjau data import.",
            )
        }
    })?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "filename": original_filename,
        "preview": preview,
    })))
}

// ── POST /api/employees/import ────────────────────────────────────

#[derive(Deserialize)]
pub struct ImportConfirmQuery {
    pub confirm: Option<bool>,
}

pub async fn handle_employees_import(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Query(query): Query<ImportConfirmQuery>,
    multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (tmp_path, original_filename, confirm_field) =
        extract_spreadsheet_upload(multipart, "vk_import").await?;

    let confirmed = query.confirm.unwrap_or(false) || confirm_field;
    if !confirmed {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Harap lakukan preview terlebih dahulu dan kirim konfirmasi (confirm=true) untuk menyimpan data.",
        ));
    }

    let import_res = crate::employee_importer::import_from_excel(&state.pool, &tmp_path).await;
    let _ = std::fs::remove_file(&tmp_path);

    let report = import_res.map_err(|e| {
        tracing::error!("Gagal import file dari API: {}", e);
        if e.starts_with("Gagal membuka file Excel") || e.starts_with("Gagal membaca file CSV") {
            api_err(
                StatusCode::BAD_REQUEST,
                "Berkas tidak dapat dibaca atau rusak.",
            )
        } else {
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Terjadi kesalahan saat mengimpor data pegawai ke database.",
            )
        }
    })?;

    if report.imported == 0 && !report.rejected_rows.is_empty() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            &report.rejected_rows[0].reason,
        ));
    }

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "EMPLOYEE_IMPORTED",
        None,
        serde_json::json!({
            "filename": original_filename,
            "total_read": report.total_read,
            "imported": report.imported,
            "merged_count": report.merged_count,
            "skipped": report.skipped,
        }),
        Some("Import data pegawai via file Excel/CSV setelah preview & konfirmasi"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "report": report,
    })))
}

// ── POST /api/employees/emails/import ─────────────────────────────

pub async fn handle_employees_emails_import(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (tmp_path, original_filename, _) =
        extract_spreadsheet_upload(multipart, "vk_emails").await?;

    let email_res = crate::employee_importer::import_emails_from_file(&state.pool, &tmp_path).await;
    let _ = std::fs::remove_file(&tmp_path);

    let report = email_res.map_err(|e| {
        if e.contains("Header wajib")
            || e.contains("Kolom ")
            || e.starts_with("Gagal membuka")
            || e.starts_with("Gagal membaca file CSV")
            || e.contains("tidak memiliki sheet")
        {
            api_err(StatusCode::BAD_REQUEST, e)
        } else {
            tracing::error!("Gagal import email pegawai: {}", e);
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Terjadi kesalahan saat memperbarui email pegawai.",
            )
        }
    })?;

    let user_id = get_admin_user_id(&jar, &state.config.qr_key);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "EMPLOYEE_EMAILS_IMPORTED",
        None,
        serde_json::json!({
            "filename": original_filename,
            "total_rows": report.total_rows,
            "updated_count": report.updated_count,
            "error_count": report.error_count,
            "ambiguous_count": report.ambiguous_count,
            "duplicate_count": report.duplicate_count,
        }),
        Some("Import pembaruan email pegawai dari Excel/CSV"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "report": report,
    })))
}

// ── GET /api/employees/template ───────────────────────────────────

pub async fn handle_employees_template(
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let bytes = crate::employee_importer::build_tendik_template_bytes().map_err(|e| {
        tracing::error!("Gagal membuat template_tendik.xlsx: {}", e);
        api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Gagal membuat berkas template Excel.",
        )
    })?;

    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"template_tendik.xlsx\"",
            ),
        ],
        bytes,
    ))
}

pub fn employee_router(state: Arc<AppState>) -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/employees",
            get(handle_employees_list).post(handle_employees_create),
        )
        .route("/api/employees/filters", get(handle_employees_filters))
        .route("/api/employees/summary", get(handle_employees_summary))
        .route("/api/employees/template", get(handle_employees_template))
        .route(
            "/api/employees/import/preview",
            post(handle_employees_import_preview).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route(
            "/api/employees/import",
            post(handle_employees_import).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route(
            "/api/employees/emails/import",
            post(handle_employees_emails_import).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route("/api/employees/:id", patch(handle_employees_patch))
        .route_layer(middleware::from_fn_with_state(
            state,
            crate::routes::auth::admin_auth_middleware,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_kategori_enum() {
        assert!(validate_kategori("dosen_tetap").is_ok());
        assert!(validate_kategori("dosen_tidak_tetap").is_ok());
        assert!(validate_kategori("tendik").is_ok());
        let err = validate_kategori("honorer").unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert!(err.1 .0["error"]
            .as_str()
            .unwrap()
            .contains("Kategori tidak valid"));
    }

    #[tokio::test]
    async fn test_template_tendik_bytes_valid_xlsx() {
        use calamine::{open_workbook, Reader, Xlsx};

        let resp = handle_employees_template().await.unwrap().into_response();
        assert_eq!(resp.status(), StatusCode::OK);
        let ct = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(ct.contains("spreadsheetml"));

        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let tmp = std::env::temp_dir().join("vk_test_route_template.xlsx");
        std::fs::write(&tmp, &bytes).unwrap();

        let mut wb: Xlsx<_> = open_workbook(&tmp).expect("buka template");
        let sheets = wb.sheet_names().to_vec();
        assert_eq!(
            sheets,
            vec!["Data Tendik".to_string(), "Contoh".to_string()]
        );
        let data_sheet = wb.worksheet_range("Data Tendik").unwrap();
        assert_eq!(
            data_sheet.rows().count(),
            1,
            "Sheet Data Tendik hanya boleh berisi 1 baris header"
        );

        let (records, _) = crate::employee_importer::read_excel(&tmp).expect("read_excel template");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(
            records.len(),
            0,
            "Sheet Contoh tidak boleh terbaca oleh importer"
        );
    }
}
