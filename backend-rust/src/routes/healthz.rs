use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Duration;

use crate::AppState;

const HEALTHZ_DB_TIMEOUT: Duration = Duration::from_secs(3);
const HEALTHZ_GENERIC_ERROR: &str = "Layanan sedang tidak tersedia.";

/// Cek konektivitas PostgreSQL memakai query `SELECT 1`.
pub async fn check_healthz(pool: &PgPool) -> (StatusCode, Value) {
    let check = tokio::time::timeout(
        HEALTHZ_DB_TIMEOUT,
        sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool),
    )
    .await;

    match check {
        Ok(Ok(_)) => (
            StatusCode::OK,
            json!({
                "status": "ok",
                "database": "connected",
                "timestamp": Utc::now().to_rfc3339(),
            }),
        ),
        Ok(Err(e)) => {
            tracing::warn!("Healthz database check gagal: {}", e);
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({
                    "status": "error",
                    "database": "disconnected",
                    "error": HEALTHZ_GENERIC_ERROR,
                }),
            )
        }
        Err(_) => {
            tracing::warn!("Healthz database check timeout ({:?})", HEALTHZ_DB_TIMEOUT);
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({
                    "status": "error",
                    "database": "disconnected",
                    "error": HEALTHZ_GENERIC_ERROR,
                }),
            )
        }
    }
}

/// Endpoint GET /healthz (publik, tanpa autentikasi) untuk memeriksa kesehatan server & database.
pub async fn handle_healthz(State(state): State<Arc<AppState>>) -> (StatusCode, Json<Value>) {
    let (status, mut body) = check_healthz(&state.pool).await;
    if let Some(obj) = body.as_object_mut() {
        obj.insert("demo_mode".to_string(), json!(state.config.demo_mode));
    }
    (status, Json(body))
}

/// Endpoint GET /api/config (publik, tanpa data sensitif) untuk meneruskan status Mode Demo ke frontend.
pub async fn handle_public_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "demoMode": state.config.demo_mode,
        "payoutCutoffWib": if state.config.demo_mode { Value::Null } else { json!("16:00") },
        "voucherValidHours": if state.config.demo_mode { "00:00 – 23:59 WIB" } else { "10:00 – 16:00 WIB" },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::rate_limit::RateLimiter;
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use axum::routing::get;
    use axum::Router;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    fn dummy_test_config() -> Config {
        Config {
            env: "dev".to_string(),
            addr: ":8080".to_string(),
            database_url: "postgres://postgres:postgres@127.0.0.1:1/dummy".to_string(),
            qr_key: b"dummy-qr-key-32-bytes-minimum-len".to_vec(),
            short_key: b"dummy-short-key-32-bytes-min-len!".to_vec(),
            dev_tenant_id: 1,
            dev_user_id: 1,
            cookie_samesite: "lax".to_string(),
            cookie_secure: false,
            tenant_cookie_cross_site: false,
            trust_proxy: false,
            allow_password_login: true,
            voucher_auto_issue_enabled: false,
            demo_mode: false,
            simpeg_base_url: "http://127.0.0.1:5000".to_string(),
            simpeg_api_key: String::new(),
            simpeg_enabled: false,
            simpeg_fail_open: true,
            simpeg_timeout_secs: 10,
            simpeg_retry_count: 1,
            mail_provider: "dry_run".to_string(),
            mail_sender: None,
            mail_sender_name: "Voucher Kantin".to_string(),
            graph_tenant_id: None,
            graph_client_id: None,
            graph_client_secret: None,
            mail_rate_per_minute: 20,
            mail_max_attempts: 5,
            mail_dry_run_log: false,
            mail_helpdesk_contact: None,
            mail_test_allowed_domains: vec![],
            mail_outbox_retention_days: 30,
            mail_save_to_sent_items: false,
            smtp_host: None,
            smtp_port: 1025,
            smtp_user: None,
            smtp_pass: None,
            ms_tenant_id: None,
            ms_client_id: None,
            ms_client_secret: None,
            ms_redirect_uri: None,
            ms_mail_from: None,
        }
    }

    #[tokio::test]
    async fn healthz_returns_503_when_database_pool_is_closed() {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
            .expect("lazy pool gagal dibuat");
        pool.close().await;

        let state = Arc::new(AppState {
            pool,
            config: dummy_test_config(),
            rate_limiter_code: RateLimiter::new(8, 60),
            rate_limiter_short_code: RateLimiter::new(10, 60),
            rate_limiter_pair: RateLimiter::new(8, 60),
            rate_limiter_login: RateLimiter::new(5, 60),
        });

        let app = Router::new()
            .route("/healthz", get(handle_healthz))
            .with_state(state);

        let res = app
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .expect("request gagal dibuat"),
            )
            .await
            .expect("oneshot gagal");

        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes = to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("body gagal dibaca");
        let body: Value = serde_json::from_slice(&bytes).expect("respons bukan JSON valid");
        assert_eq!(body["status"], "error");
        assert_eq!(body["database"], "disconnected");
        assert!(
            !body["error"].as_str().unwrap_or("").is_empty(),
            "field error harus terisi saat database terputus"
        );
    }
}
