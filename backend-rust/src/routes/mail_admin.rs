use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{middleware, Json, Router};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use std::net::SocketAddr;
use std::sync::Arc;

use crate::employee_normalization::is_valid_email;
use crate::mail::template::build_test_email_text;
use crate::mail::{build_mail_provider, MailPayload, MailProvider};
use crate::AppState;

const VALID_OUTBOX_STATUSES: [&str; 5] = ["pending", "sending", "sent", "failed", "skipped"];
const MAX_MAIL_TEST_PER_HOUR: i64 = 5;

fn get_admin_session_info(jar: &CookieJar, key: &[u8]) -> Option<(i64, String)> {
    let now_unix = chrono::Utc::now().timestamp();
    jar.get("admin_sess")
        .and_then(|c| crate::crypto::decode_admin_session(key, c.value(), now_unix))
        .map(|s| (s.user_id, s.display_name))
}

fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({ "ok": false, "error": msg.into() })),
    )
}

async fn load_admin_own_email(pool: &sqlx::PgPool, user_id: Option<i64>) -> Option<String> {
    let uid = user_id?;
    let uname: Option<String> =
        sqlx::query_scalar("SELECT username::text FROM users WHERE id = $1")
            .bind(uid)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();

    uname
        .map(|s| s.trim().to_lowercase())
        .filter(|s| is_valid_email(s))
}

// ── GET /api/admin/mail/status ────────────────────────────────────

pub async fn handle_mail_status(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let user_id = get_admin_session_info(&jar, &state.config.qr_key).map(|(id, _)| id);
    let admin_email = load_admin_own_email(&state.pool, user_id).await;

    let counts_24h = crate::db::get_outbox_summary_24h(&state.pool)
        .await
        .map_err(|e| {
            tracing::error!("Gagal memuat ringkasan outbox 24 jam: {}", e);
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memuat status antrean email.",
            )
        })?;

    let error_summary = crate::db::get_outbox_error_summary(&state.pool)
        .await
        .unwrap_or_default();

    let cfg = &state.config;
    let validation_res = cfg.validate_mail_config();
    let configured = if cfg.mail_provider == "graph" {
        cfg.is_graph_configured()
    } else {
        validation_res.is_ok()
    };

    Ok(Json(serde_json::json!({
        "provider": cfg.mail_provider,
        "configured": configured,
        "config_valid": validation_res.is_ok(),
        "config_error": validation_res.err(),
        "config_summary": {
            "sender": cfg.mail_sender,
            "sender_name": cfg.mail_sender_name,
            "tenant_id_configured": cfg.graph_tenant_id.as_deref().is_some_and(|s| !s.is_empty()),
            "client_id_configured": cfg.graph_client_id.as_deref().is_some_and(|s| !s.is_empty()),
            "client_secret_configured": cfg.graph_client_secret.as_deref().is_some_and(|s| !s.is_empty()),
            "rate_per_minute": cfg.mail_rate_per_minute,
            "max_attempts": cfg.mail_max_attempts,
            "retention_days": cfg.mail_outbox_retention_days,
            "auto_issue_enabled": cfg.voucher_auto_issue_enabled,
            "dry_run_log": cfg.mail_dry_run_log,
            "helpdesk_configured": cfg.mail_helpdesk_contact.is_some(),
            "test_allowed_domains": cfg.mail_test_allowed_domains,
        },
        "admin_email": admin_email,
        "status_notice": "Status 'sent' pada Graph/SMTP berarti 'Diterima server email (HTTP 202 Accepted)' untuk diproses, bukan jaminan sudah masuk ke inbox penerima. Bounce atau penolakan dari server tujuan tidak terlihat dari respons 202.",
        "counts_24h": counts_24h,
        "error_summary": error_summary,
    })))
}

// ── POST /api/admin/mail/test ─────────────────────────────────────

#[derive(Deserialize)]
pub struct MailTestRequest {
    pub to_email: Option<String>,
    #[serde(default)]
    pub confirm_manual: bool,
}

pub async fn execute_mail_test_with_provider(
    pool: &sqlx::PgPool,
    cfg: &crate::config::Config,
    provider: &dyn MailProvider,
    user_id: Option<i64>,
    admin_display: &str,
    ip: &str,
    payload: &MailTestRequest,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if let Some(uid) = user_id {
        let count_last_hr = crate::db::count_admin_mail_tests_last_hour(pool, uid)
            .await
            .unwrap_or(0);
        if count_last_hr >= MAX_MAIL_TEST_PER_HOUR {
            return Err(api_err(
                StatusCode::TOO_MANY_REQUESTS,
                format!(
                    "Batas pengiriman email uji tercapai (maksimal {} email uji per jam per admin).",
                    MAX_MAIL_TEST_PER_HOUR
                ),
            ));
        }
    }

    let admin_own_email = load_admin_own_email(pool, user_id).await;
    let typed = payload
        .to_email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());

    let (target_email, _is_manual) = match typed {
        None => {
            if let Some(own) = admin_own_email {
                (own, false)
            } else {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Akun admin Anda tidak memiliki alamat email; masukkan alamat tujuan uji dan centang konfirmasi manual.",
                ));
            }
        }
        Some(t) => {
            if !is_valid_email(&t) {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "Format alamat email tujuan tidak valid.",
                ));
            }
            let same_as_own = admin_own_email.as_deref() == Some(t.as_str());
            if same_as_own {
                (t, false)
            } else {
                if !payload.confirm_manual {
                    return Err(api_err(
                        StatusCode::BAD_REQUEST,
                        "Alamat tujuan bukan email akun Anda sendiri. Wajib mencentang konfirmasi sebelum mengirim email uji manual.",
                    ));
                }

                if cfg.mail_test_allowed_domains.is_empty() {
                    return Err(api_err(
                        StatusCode::FORBIDDEN,
                        "MAIL_TEST_ALLOWED_DOMAINS kosong: hanya alamat email admin yang sedang login yang diizinkan untuk email uji.",
                    ));
                }

                let domain = t.split('@').nth(1).unwrap_or("").to_lowercase();
                if !cfg.mail_test_allowed_domains.iter().any(|d| d == &domain) {
                    return Err(api_err(
                        StatusCode::FORBIDDEN,
                        format!(
                            "Domain email tujuan ('{}') tidak diizinkan oleh MAIL_TEST_ALLOWED_DOMAINS.",
                            domain
                        ),
                    ));
                }

                (t, true)
            }
        }
    };

    let mail_payload = MailPayload {
        to_email: target_email.clone(),
        to_name: None,
        subject: "[Uji Sistem] Tes Pengiriman Email Voucher Kantin UPITRA".to_string(),
        html_body: String::new(), // Teks tetap tanpa data voucher
        text_body: build_test_email_text(admin_display, provider.provider_name()),
        inline_png_b64: None,
        inline_cid: None,
    };

    let send_res = provider.send(&mail_payload).await;

    match send_res {
        Ok(outcome) => {
            let _ = crate::db::write_audit_log(
                pool,
                user_id,
                "MAIL_TEST",
                None,
                serde_json::json!({
                    "status": "ok",
                    "provider": outcome.provider,
                    "to_email": target_email,
                    "confirm_manual": payload.confirm_manual,
                    "graph_request_id": outcome.graph_request_id,
                }),
                Some("Pengujian pengiriman email oleh Admin IT"),
                Some(ip),
            )
            .await;

            Ok(Json(serde_json::json!({
                "ok": true,
                "provider": outcome.provider,
                "to_email": target_email,
                "graph_request_id": outcome.graph_request_id,
                "message": outcome.accepted_note,
            })))
        }
        Err(err) => {
            let err_msg = err.message().to_string();
            let _ = crate::db::write_audit_log(
                pool,
                user_id,
                "MAIL_TEST",
                None,
                serde_json::json!({
                    "status": "error",
                    "provider": provider.provider_name(),
                    "to_email": target_email,
                    "error": err_msg,
                }),
                Some("Percobaan pengujian pengiriman email oleh Admin IT (gagal)"),
                Some(ip),
            )
            .await;

            let http_code = if err_msg.contains("403 Forbidden") {
                StatusCode::FORBIDDEN
            } else if err_msg.contains("400 Bad Request") {
                StatusCode::BAD_REQUEST
            } else if err_msg.contains("404 Not Found") {
                StatusCode::NOT_FOUND
            } else if err_msg.contains("429 Too Many Requests") {
                StatusCode::TOO_MANY_REQUESTS
            } else {
                StatusCode::BAD_GATEWAY
            };

            Err(api_err(http_code, err_msg))
        }
    }
}

pub async fn handle_mail_test(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(payload): Json<MailTestRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let sess = get_admin_session_info(&jar, &state.config.qr_key);
    let user_id = sess.as_ref().map(|(id, _)| *id);
    let admin_display = sess.as_ref().map(|(_, d)| d.as_str()).unwrap_or("Admin IT");
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);

    let provider = build_mail_provider(&state.config).map_err(|e| {
        tracing::error!("Konfigurasi mail provider tidak valid: {}", e);
        api_err(
            StatusCode::BAD_REQUEST,
            "Konfigurasi mail provider tidak valid.",
        )
    })?;

    execute_mail_test_with_provider(
        &state.pool,
        &state.config,
        provider.as_ref(),
        user_id,
        admin_display,
        &ip,
        &payload,
    )
    .await
}

// ── GET /api/admin/mail/outbox ────────────────────────────────────

#[derive(Deserialize)]
pub struct OutboxQuery {
    pub status: Option<String>,
    pub q: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

pub async fn handle_mail_outbox_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<OutboxQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if let Some(ref st) = query.status {
        let low = st.trim().to_lowercase();
        if !low.is_empty() && !VALID_OUTBOX_STATUSES.contains(&low.as_str()) {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "Status outbox tidak valid. Pilihan: pending, sending, sent, failed, skipped.",
            ));
        }
    }

    let page = query.page.unwrap_or(1).max(1);
    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    let (items, total) = crate::db::list_email_outbox(
        &state.pool,
        query.status.as_deref(),
        query.q.as_deref(),
        page,
        limit,
    )
    .await
    .map_err(|e| {
        tracing::error!("Gagal memuat daftar email_outbox: {}", e);
        api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Gagal memuat daftar antrean email.",
        )
    })?;

    let error_summary = crate::db::get_outbox_error_summary(&state.pool)
        .await
        .unwrap_or_default();

    let total_pages = if total == 0 {
        1
    } else {
        (total + limit - 1) / limit
    };

    Ok(Json(serde_json::json!({
        "items": items,
        "total": total,
        "page": page,
        "limit": limit,
        "totalPages": total_pages,
        "error_summary": error_summary,
    })))
}

// ── POST /api/admin/mail/outbox/:id/retry ─────────────────────────

pub async fn handle_mail_outbox_retry(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let updated = crate::db::retry_failed_outbox_item(&state.pool, id)
        .await
        .map_err(|e| {
            tracing::error!("Gagal retry email outbox id={}: {}", id, e);
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memproses ulang antrean email.",
            )
        })?
        .ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "Item outbox tidak ditemukan atau statusnya bukan 'failed'.",
            )
        })?;

    let user_id = get_admin_session_info(&jar, &state.config.qr_key).map(|(uid, _)| uid);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MAIL_OUTBOX_RETRY",
        updated.voucher_id,
        serde_json::json!({
            "outbox_id": id,
            "to_email": updated.to_email,
        }),
        Some("Admin mengirim ulang email outbox berstatus failed"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "item": updated,
        "message": "Item dimasukkan kembali ke antrean pengiriman.",
    })))
}

// ── POST /api/admin/email/flush ───────────────────────────────────
/// Kirim semua email_outbox berstatus 'pending' sekarang juga (demo/manual).
pub async fn handle_email_flush(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    headers: HeaderMap,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let provider = crate::mail::build_mail_provider(&state.config).map_err(|e| {
        tracing::error!("Konfigurasi mail provider tidak valid saat flush: {}", e);
        api_err(
            StatusCode::BAD_REQUEST,
            "Konfigurasi mail provider tidak valid.",
        )
    })?;

    let stats = crate::mail_worker::flush_pending_outbox(&state.pool, provider.as_ref())
        .await
        .map_err(|e| {
            tracing::error!("Flush email outbox gagal: {}", e);
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memproses antrean email.",
            )
        })?;

    let user_id = get_admin_session_info(&jar, &state.config.qr_key).map(|(id, _)| id);
    let ip =
        crate::net::client_ip_from_ext(&headers, connect_info.as_ref(), state.config.trust_proxy);
    let _ = crate::db::write_audit_log(
        &state.pool,
        user_id,
        "MAIL_OUTBOX_FLUSH",
        None,
        serde_json::json!({
            "provider": provider.provider_name(),
            "claimed": stats.claimed,
            "sent": stats.sent,
            "failed": stats.failed,
            "recovered_stale": stats.recovered_stale,
        }),
        Some("Admin memicu pengiriman manual antrean email outbox"),
        Some(&ip),
    )
    .await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "provider": provider.provider_name(),
        "claimed": stats.claimed,
        "sent": stats.sent,
        "failed": stats.failed,
        "recovered_stale": stats.recovered_stale,
        "message": format!("{} email terkirim, {} gagal.", stats.sent, stats.failed),
    })))
}

pub fn mail_admin_router(state: Arc<AppState>) -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/mail/status", get(handle_mail_status))
        .route("/api/admin/mail/test", post(handle_mail_test))
        .route("/api/admin/mail/outbox", get(handle_mail_outbox_list))
        .route(
            "/api/admin/mail/outbox/:id/retry",
            post(handle_mail_outbox_retry),
        )
        .route("/api/admin/email/flush", post(handle_email_flush))
        .route_layer(middleware::from_fn_with_state(
            state,
            crate::routes::auth::admin_auth_middleware,
        ))
}
