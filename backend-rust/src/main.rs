use axum::routing::{delete, get, post, put};
use axum::{middleware, Router};
use std::path::Path;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use axum::http::StatusCode;
use axum::http::header;
use axum::response::Response;
use tokio::fs;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use voucher_kantin_backend::config;
use voucher_kantin_backend::csrf;
use voucher_kantin_backend::db;
use voucher_kantin_backend::mail;
use voucher_kantin_backend::mail_worker;
use voucher_kantin_backend::rate_limit::RateLimiter;
use voucher_kantin_backend::routes;
use voucher_kantin_backend::AppState;

fn mask_db_url(url: &str) -> String {
    if let Some(start) = url.find("://") {
        let rest = &url[start + 3..];
        if let Some(at) = rest.find('@') {
            let auth = &rest[..at];
            if let Some(colon) = auth.find(':') {
                let user = &auth[..colon];
                return format!("{}://{}:***@{}", &url[..start], user, &rest[at + 1..]);
            }
        }
    }
    url.to_string()
}

// Cache-Control untuk /assets ditentukan dari status: hanya respons sukses
// (2xx) dan 304 Not Modified yang boleh immutable; error (404/403/5xx) no-store
// agar browser tidak menyimpan respons gagal selama setahun.
fn assets_cache_control<B>(res: &axum::http::Response<B>) -> Option<header::HeaderValue> {
    let status = res.status();
    if status.is_success() || status == StatusCode::NOT_MODIFIED {
        Some(header::HeaderValue::from_static(
            "public, max-age=31536000, immutable",
        ))
    } else {
        Some(header::HeaderValue::from_static("no-store"))
    }
}

async fn serve_file_with_fallback(
    primary_path: &str,
    fallback_path: Option<&str>,
    content_type: &'static str,
) -> Result<Response, StatusCode> {
    if let Ok(content) = fs::read_to_string(primary_path).await {
        return Ok(Response::builder()
            .header(header::CONTENT_TYPE, content_type)
            .body(axum::body::Body::from(content))
            .unwrap());
    }
    if let Some(fb) = fallback_path {
        if let Ok(content) = fs::read_to_string(fb).await {
            return Ok(Response::builder()
                .header(header::CONTENT_TYPE, content_type)
                .body(axum::body::Body::from(content))
                .unwrap());
        }
    }
    Err(StatusCode::NOT_FOUND)
}

// Router berkas statis frontend (hanya): /assets, /sw.js, /scan (scan.html), dan fallback SPA.
// Kompresi gzip dan header Cache-Control dipasang pada layanan ini saja —
// /api, /auth, dan respons PDF kuitansi tidak dikompresi oleh layer ini.
pub fn static_files_router(dist_path: &str) -> Router<()> {
    let index_file = format!("{}/index.html", dist_path);
    let scan_file = format!("{}/scan.html", dist_path);
    let sw_path = format!("{}/sw.js", dist_path);

    // /assets — aset berhash dari Vite: cache agresif (immutable) + gzip.
    let assets = Router::new()
        .nest_service("/assets", ServeDir::new(format!("{}/assets", dist_path)))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            assets_cache_control,
        ))
        .layer(CompressionLayer::new());

    // /sw.js — service worker TIDAK boleh disimpan-cache browser (no-cache)
    // agar pembaruan segera diterima setelah deploy; respons juga dikompresi gzip.
    let sw_js = Router::new()
        .route(
            "/sw.js",
            get(move || async move {
                serve_file_with_fallback(&sw_path, None, "application/javascript; charset=utf-8")
                    .await
            }),
        )
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-cache"),
        ))
        .layer(CompressionLayer::new());

    // Entrypoint mandiri khusus /scan -> scan.html (no-cache + gzip), fallback ke index.html bila scan.html belum ada.
    let scan_handler = {
        let scan_file = scan_file.clone();
        let fallback_file = index_file.clone();
        move || {
            let scan_file = scan_file.clone();
            let fallback_file = fallback_file.clone();
            async move {
                serve_file_with_fallback(
                    &scan_file,
                    Some(&fallback_file),
                    "text/html; charset=utf-8",
                )
                .await
            }
        }
    };
    let scan_entry = Router::new()
        .route("/scan", get(scan_handler.clone()))
        .route("/scan/", get(scan_handler.clone()))
        .route("/scan.html", get(scan_handler))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-cache"),
        ))
        .layer(CompressionLayer::new());

    // Fallback SPA — index.html untuk semua rute UI (termasuk berkas akar
    // seperti favicon/logo yang langsung disajikan ServeDir). Seluruh respons
    // dari layanan ini no-cache agar index.html (SPA) tidak pernah basi;
    // pilihan sengaja karena ServeDir + fallback adalah satu layanan tower,
    // sehingga header berlaku seragam ke berkas akar yang disajikan langsung.
    // Berkas akar berukuran kecil dan murah divalidasi ulang; ikon aplikasi
    // yang diimpor via Vite terdaftar di /assets dengan nama berhash dan
    // mendapat cache immutable di atas.
    let spa = Router::new()
        .fallback_service(ServeDir::new(dist_path).fallback(ServeFile::new(&index_file)))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-cache"),
        ))
        .layer(CompressionLayer::new());

    assets.merge(sw_js).merge(scan_entry).merge(spa)
}

/// Membentuk `Router` aplikasi lengkap beserta middleware keamanan, CORS, CSRF, dan berkas statis.
pub fn build_app(state: Arc<AppState>) -> Router {
    // CORS: Whitelist eksplisit — TIDAK mirror_request + allow_credentials.
    // Sumber daftar origin yang sama juga dipakai middleware CSRF (csrf::allowed_origins).
    let allowed_origins: Vec<axum::http::HeaderValue> = csrf::allowed_origins()
        .iter()
        .filter_map(|origin| origin.parse().ok())
        .collect();

    let cors = CorsLayer::new()
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::PUT,
            axum::http::Method::PATCH,
            axum::http::Method::DELETE,
            axum::http::Method::OPTIONS,
        ])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
            axum::http::header::ACCEPT,
            axum::http::HeaderName::from_static("x-requested-with"),
        ])
        .allow_credentials(true)
        .allow_origin(tower_http::cors::AllowOrigin::list(allowed_origins));

    // Cari letak frontend/dist
    let dist_path = if Path::new("frontend/dist/index.html").exists() {
        "frontend/dist"
    } else if Path::new("../frontend/dist/index.html").exists() {
        "../frontend/dist"
    } else {
        "frontend/dist"
    };

    // ── Rute Terproteksi: Admin Super IT ──────────────────────────────
    let admin_routes = Router::new()
        .route("/summary", get(routes::admin::handle_admin_summary))
        .route(
            "/pending-count",
            get(routes::admin::handle_admin_pending_count),
        )
        .route(
            "/notifications/ack",
            post(routes::admin::handle_admin_notifications_ack),
        )
        .route(
            "/dashboard/stats",
            get(routes::admin::handle_admin_dashboard_stats),
        )
        .route(
            "/accounts",
            get(routes::admin::handle_admin_accounts_list)
                .post(routes::admin::handle_admin_account_create),
        )
        .route(
            "/accounts/:id",
            axum::routing::put(routes::admin::handle_admin_account_update)
                .delete(routes::admin::handle_admin_account_delete),
        )
        .route(
            "/stans",
            get(routes::admin::handle_admin_tenants_list)
                .post(routes::admin::handle_admin_tenant_create),
        )
        .route(
            "/stans/:id",
            axum::routing::put(routes::admin::handle_admin_tenant_update)
                .delete(routes::admin::handle_admin_tenant_delete),
        )
        .route(
            "/stans/:id/toggle",
            post(routes::admin::handle_admin_tenant_toggle),
        )
        .route(
            "/stans/:id/code",
            post(routes::admin::handle_admin_tenant_issue_code),
        )
        .route(
            "/stans/:id/revoke",
            post(routes::admin::handle_admin_tenant_revoke),
        )
        .route(
            "/staff",
            get(routes::admin::handle_admin_staff_list)
                .post(routes::admin::handle_admin_staff_create),
        )
        .route(
            "/staff/:id",
            get(routes::admin::handle_admin_staff_get)
                .put(routes::admin::handle_admin_staff_update)
                .delete(routes::admin::handle_admin_staff_delete),
        )
        .route(
            "/staff/:id/toggle",
            post(routes::admin::handle_admin_staff_toggle),
        )
        .route(
            "/staff/:id/resend-voucher",
            post(routes::admin::handle_admin_staff_resend_voucher),
        )
        .route(
            "/staff/:id/voucher",
            get(routes::admin::handle_admin_staff_get_voucher),
        )
        .route(
            "/tenants",
            get(routes::admin::handle_admin_tenants_list)
                .post(routes::admin::handle_admin_tenant_create),
        )
        .route(
            "/tenants/devices/revoked",
            delete(routes::admin::handle_admin_master_devices_clear_revoked),
        )
        .route(
            "/tenants/:id",
            put(routes::admin::handle_admin_tenant_update)
                .delete(routes::admin::handle_admin_tenant_delete),
        )
        .route(
            "/tenants/:id/toggle",
            post(routes::admin::handle_admin_tenant_toggle),
        )
        .route(
            "/tenants/:id/code",
            post(routes::admin::handle_admin_tenant_issue_code),
        )
        .route(
            "/tenants/:id/revoke",
            post(routes::admin::handle_admin_tenant_revoke),
        )
        .route(
            "/master-pairing",
            get(routes::admin::handle_admin_master_pairing_get)
                .post(routes::admin::handle_admin_master_pairing_generate),
        )
        .route(
            "/master-devices",
            get(routes::admin::handle_admin_master_devices_list),
        )
        .route(
            "/master-devices/:id/revoke",
            post(routes::admin::handle_admin_master_device_revoke),
        )
        .route(
            "/tenants/:id/overview",
            get(routes::admin::handle_admin_tenant_overview),
        )
        .route(
            "/tenants/:id/transactions",
            get(routes::admin::handle_admin_tenant_transactions),
        )
        .route(
            "/tenants/:id/payouts",
            get(routes::admin::handle_admin_tenant_payouts),
        )
        .route(
            "/tenants/:id/menu",
            get(routes::admin::handle_admin_tenant_menu_list)
                .post(routes::admin::handle_admin_tenant_menu_create),
        )
        .route(
            "/tenants/:id/menu/:menu_id",
            put(routes::admin::handle_admin_tenant_menu_update)
                .delete(routes::admin::handle_admin_tenant_menu_delete),
        )
        .route("/transactions", get(routes::admin::handle_transactions))
        .route("/vouchers", get(routes::admin::handle_admin_vouchers_list))
        .route(
            "/issue-vouchers",
            post(routes::admin::handle_admin_issue_vouchers),
        )
        .route(
            "/vouchers/:id/void",
            post(routes::admin::handle_admin_voucher_void),
        )
        .route(
            "/vouchers/:id/reveal-qr",
            post(routes::admin::handle_admin_voucher_reveal_qr),
        )
        .route(
            "/vouchers/issue",
            post(routes::admin::handle_admin_issue_single_voucher),
        )
        .route(
            "/voucher-preview",
            get(routes::admin::handle_admin_voucher_preview),
        )
        .route(
            "/payouts/:id/adjust",
            post(routes::admin::handle_admin_payout_adjust),
        )
        .route("/audit", get(routes::admin::handle_admin_audit))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            routes::auth::admin_auth_middleware,
        ));

    // ── Rute Terproteksi: Pegawai & Mail Outbox (Admin Super IT Only) ─
    let employee_routes = routes::employees::employee_router(state.clone());
    let mail_admin_routes = routes::mail_admin::mail_admin_router(state.clone());

    // ── Rute Terproteksi: Biro Keuangan ───────────────────────────────
    let finance_routes = Router::new()
        .route("/summary", get(routes::finance::handle_finance_summary))
        .route(
            "/pending-count",
            get(routes::finance::handle_finance_pending_count),
        )
        .route(
            "/dashboard/stats",
            get(routes::finance::handle_finance_dashboard_stats),
        )
        .route("/payouts", get(routes::finance::handle_finance_payouts))
        .route(
            "/payouts/claim",
            post(routes::finance::handle_finance_payout_claim),
        )
        .route(
            "/payouts/:id/cancel",
            post(routes::finance::handle_finance_payout_cancel),
        )
        .route(
            "/payouts/:id/approve-manual",
            post(routes::finance::handle_finance_payout_approve_manual),
        )
        .route(
            "/payouts/:id/reset-timer",
            post(routes::finance::handle_finance_payout_reset_timer),
        )
        .route(
            "/payouts/:id/receipt.pdf",
            get(routes::finance::handle_finance_payout_receipt_pdf),
        )
        .route(
            "/cash-report.pdf",
            get(routes::finance::handle_finance_cash_report_pdf),
        )
        .route(
            "/monthly.xlsx",
            get(routes::finance::handle_finance_monthly_xlsx),
        )
        .route("/transactions", get(routes::admin::handle_transactions))
        .route("/export", get(routes::finance::handle_finance_export))
        .route(
            "/tenants/:id/detail",
            get(routes::finance::handle_finance_tenant_detail),
        )
        .route(
            "/tenant-breakdown",
            get(routes::finance::handle_finance_tenant_breakdown),
        )
        .route("/ledger", get(routes::finance::handle_finance_ledger))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            routes::auth::finance_auth_middleware,
        ));

    // Rute khusus Biro Keuangan: HANYA role 'finance' (Admin IT ditolak 403).
    // Mencakup manajemen akun Finance serta verifikasi/penolakan perubahan rekening stan.
    // Menggunakan path penuh + merge agar `/api/finance/accounts` (tanpa trailing slash) selalu cocok.
    let finance_accounts_routes = Router::new()
        .route(
            "/api/finance/accounts",
            get(routes::finance::handle_finance_accounts_list)
                .post(routes::finance::handle_finance_account_create),
        )
        .route(
            "/api/finance/accounts/:id",
            axum::routing::put(routes::finance::handle_finance_account_update)
                .delete(routes::finance::handle_finance_account_delete),
        )
        .route(
            "/api/finance/tenants/:id/verify-bank",
            post(routes::finance::handle_finance_verify_bank),
        )
        .route(
            "/api/finance/tenants/:id/reject-bank",
            post(routes::finance::handle_finance_reject_bank),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            routes::auth::strict_finance_auth_middleware,
        ));

    let sso_enabled = state.config.is_ms_sso_enabled();
    let disabled_sso = || async {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            axum::Json(serde_json::json!({
                "error": "Login Microsoft SSO dinonaktifkan karena konfigurasi Entra ID (MS_TENANT_ID / CLIENT / REDIRECT_URI) belum lengkap."
            })),
        )
    };

    // Seluruh rute API (termasuk auth, employees, payout, scan) melewati
    // middleware CSRF. Layer ini berada di luar route_layer autentikasi,
    // sehingga pemeriksaan Origin/Referer berjalan SEBELUM cek sesi.
    // Layanan file statis sengaja TIDAK memakai layer ini.
    let mut api_routes = Router::new()
        // Auth API publik
        .route("/api/auth/me", get(routes::auth::handle_auth_me))
        .route("/api/auth/login", post(routes::auth::handle_auth_login))
        .route("/api/auth/logout", post(routes::auth::handle_auth_logout));

    if sso_enabled {
        api_routes = api_routes
            .route(
                "/api/auth/microsoft",
                get(routes::auth::handle_microsoft_login),
            )
            .route(
                "/api/auth/microsoft/callback",
                get(routes::auth::handle_microsoft_callback),
            );
    } else {
        api_routes = api_routes
            .route("/api/auth/microsoft", get(disabled_sso))
            .route("/api/auth/microsoft/callback", get(disabled_sso));
    }

    let api_routes = api_routes
        // Scan / Kasir API
        .route("/api/scan/me", get(routes::scan::handle_scan_me))
        .route(
            "/api/scan/pending-count",
            get(routes::scan::handle_scan_pending_count),
        )
        .route(
            "/api/scan/pending-count/ack-bank-reject",
            post(routes::scan::handle_scan_ack_bank_reject),
        )
        .route(
            "/api/scan/notifications/ack",
            post(routes::scan::handle_scan_notifications_ack),
        )
        .route("/api/scan/pair", post(routes::scan::handle_scan_pair))
        .route(
            "/api/scan/select-tenant",
            post(routes::scan::handle_scan_select_tenant),
        )
        .route("/api/scan/tenants", get(routes::scan::handle_scan_tenants))
        .route("/api/scan", post(routes::scan::handle_scan_qr))
        .route("/api/scan/code", post(routes::scan::handle_scan_code))
        .route(
            "/api/scan/demo-voucher",
            post(routes::scan::handle_scan_demo_voucher),
        )
        .route(
            "/api/scan/profile",
            get(routes::scan::handle_scan_profile_get)
                .put(routes::scan::handle_scan_profile_update),
        )
        .route(
            "/api/scan/profile/image",
            post(routes::scan::handle_scan_profile_image_upload)
                .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024)),
        )
        .route(
            "/api/scan/profile/open",
            axum::routing::put(routes::scan::handle_scan_profile_open),
        )
        .route("/api/today", get(routes::scan::handle_today))
        .route("/api/history", get(routes::scan::handle_history))
        .route("/api/menu", get(routes::scan::handle_menu))
        // Logout kasir — hapus cookie tenant_sess & putus sesi di server
        .route("/keluar", post(routes::scan::handle_scan_logout))
        .route("/api/scan/logout", post(routes::scan::handle_scan_logout))
        // Payout tenant (proteksi sesi tenant di dalam handler)
        .route(
            "/api/payout/pending",
            get(routes::finance::handle_payout_pending),
        )
        .route(
            "/api/payout/history",
            get(routes::scan::handle_payout_history),
        )
        .route(
            "/api/payout/:id/confirm",
            post(routes::finance::handle_payout_confirm),
        )
        .route(
            "/api/payout/:id/dispute",
            post(routes::finance::handle_payout_dispute),
        )
        // Pasang router admin, employees, dan finance yang terproteksi middleware
        .nest("/api/admin", admin_routes)
        .merge(employee_routes)
        .merge(mail_admin_routes)
        .merge(finance_accounts_routes)
        .nest("/api/finance", finance_routes)
        .route_layer(middleware::from_fn(csrf::csrf_middleware));

    let mut app_base = Router::new()
        // Health check & konfigurasi publik (tanpa CSRF & tanpa autentikasi)
        .route("/healthz", get(routes::healthz::handle_healthz))
        .route("/api/config", get(routes::healthz::handle_public_config))
        .route(
            "/api/tenants/:id/avatar",
            get(routes::scan::handle_tenant_avatar),
        )
        .route(
            "/api/tenants/:id/cover",
            get(routes::scan::handle_tenant_cover),
        );

    if sso_enabled {
        app_base = app_base
            .route("/auth/microsoft", get(routes::auth::handle_microsoft_login))
            .route(
                "/auth/microsoft/callback",
                get(routes::auth::handle_microsoft_callback),
            );
    } else {
        app_base = app_base
            .route("/auth/microsoft", get(disabled_sso))
            .route("/auth/microsoft/callback", get(disabled_sso));
    }

    app_base
        .merge(api_routes)
        // File statis frontend (kompresi gzip + Cache-Control hanya di sini;
        // /api, /auth, dan PDF kuitansi tidak melalui layanan ini)
        .merge(static_files_router(dist_path).with_state(()))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            header::HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            header::HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::HeaderName::from_static("referrer-policy"),
            header::HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::HeaderName::from_static("content-security-policy"),
            header::HeaderValue::from_static(
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; worker-src 'self'; media-src 'self' blob:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'",
            ),
        ))
        .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,voucher_kantin_backend=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let cfg = config::Config::from_env().map_err(|e| format!("Konfigurasi gagal: {}", e))?;

    if cfg.env != "dev" && !cfg.cookie_secure {
        tracing::warn!(
            "⚠️ COOKIE_SECURE=false di APP_ENV={}: cookie sesi dikirim TANPA atribut Secure. \
             Ini kurang aman dan hanya boleh dipakai untuk pilot http://IP-KAMPUS di jaringan kampus tertutup.",
            cfg.env
        );
    }
    if let Some(issue) = cfg.ms_sso_config_issue() {
        tracing::warn!(
            "⚠️ Login Microsoft SSO DINONAKTIFKAN ({}). Rute /auth/microsoft dan /api/auth/microsoft* mengembalikan 503.",
            issue
        );
    }
    if cfg.trust_proxy {
        tracing::warn!(
            "🛡️ TRUST_PROXY=true: IP klien dibaca dari header X-Real-IP reverse proxy tepercaya (X-Forwarded-For diabaikan)."
        );
    } else {
        tracing::info!(
            "🛡️ TRUST_PROXY=false: IP klien dibaca langsung dari alamat socket TCP (X-Forwarded-For diabaikan)."
        );
    }
    if !cfg.allow_password_login {
        tracing::info!(
            "🔒 Login kata sandi dinonaktifkan (ALLOW_PASSWORD_LOGIN=false). Gunakan Microsoft SSO."
        );
    } else if cfg.env != "dev" {
        tracing::warn!(
            "⚠️ ALLOW_PASSWORD_LOGIN masih aktif di non-dev. TODO: matikan sebelum pilot produksi \
             setelah izin Admin IT dan MFA Microsoft siap."
        );
    }

    tracing::info!(
        "Menghubungkan ke database PostgreSQL: {}",
        mask_db_url(&cfg.database_url)
    );

    let pool = db::create_pool(&cfg.database_url)
        .await
        .map_err(|e| format!("Gagal menghubungkan ke database PostgreSQL: {}", e))?;

    tracing::info!("Koneksi database PostgreSQL & verifikasi skema migrasi berhasil.");

    if cfg.demo_mode && cfg.env == "dev" {
        match voucher_kantin_backend::demo_seed::ensure_demo_seed(&pool, &cfg).await {
            Ok(()) => tracing::info!(
                "🧪 DEMO_MODE aktif: cut-off 16:00 WIB & batas jam scan di-bypass; data simulasi siap."
            ),
            Err(e) => tracing::warn!("⚠️ Gagal menyiapkan seed demo: {}", e),
        }
    }

    let mail_provider = mail::build_mail_provider(&cfg)
        .map_err(|e| format!("Inisialisasi provider email gagal: {}", e))?;
    tracing::info!(
        "📧 MailProvider aktif: {} | VOUCHER_AUTO_ISSUE_ENABLED={} | rate={}/menit",
        mail_provider.provider_name(),
        cfg.voucher_auto_issue_enabled,
        cfg.mail_rate_per_minute
    );
    if mail_provider.provider_name() == "dry_run" && cfg.env != "dev" {
        tracing::warn!(
            "⚠️ MODE EMAIL MOCK AKTIF di luar dev (APP_ENV={}): email TIDAK benar-benar dikirim. Lengkapi GRAPH_CLIENT_ID/GRAPH_TENANT_ID/GRAPH_CLIENT_SECRET/MAIL_SENDER dan set MAIL_PROVIDER=graph untuk pengiriman nyata.",
            cfg.env
        );
    }

    // Worker pengirim antrean email_outbox (FOR UPDATE SKIP LOCKED + rate limit + retensi body)
    mail_worker::spawn_mail_worker(pool.clone(), cfg.clone(), mail_provider);

    // Background job: periksa dan ubah status voucher yang lewat jam berlaku (16:00 WIB) menjadi expired setiap 60 detik
    let expire_pool = pool.clone();
    let expire_demo_mode = cfg.demo_mode;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            if let Ok(count) =
                db::auto_expire_vouchers_with_mode(&expire_pool, expire_demo_mode).await
            {
                if count > 0 {
                    tracing::info!("Auto-expired {} voucher(s) melewati jam berlaku", count);
                }
            }
        }
    });

    // Background job: Penjadwal penerbitan voucher otomatis harian (hari kerja 09:55 - 16:00 WIB)
    // Aman: tidak berjalan jika VOUCHER_AUTO_ISSUE_ENABLED=false, hanya memilih staff auto_issue=true,
    // dan otomatis mengejar voucher yang terlewat bila server baru menyala / auto_issue diaktifkan di tengah hari kerja.
    let auto_issue_pool = pool.clone();
    let auto_issue_cfg = cfg.clone();
    tokio::spawn(async move {
        if !auto_issue_cfg.voucher_auto_issue_enabled {
            tracing::info!("⏸️ [AUTO-SCHEDULER] Nonaktif (VOUCHER_AUTO_ISSUE_ENABLED=false). Gunakan tombol terbitkan manual atau aktifkan env bila sudah siap.");
            return;
        }

        let wib = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
        let mut last_holiday_logged: Option<chrono::NaiveDate> = None;
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));

        loop {
            interval.tick().await;

            let now_wib = chrono::Utc::now().with_timezone(&wib);
            let today = now_wib.date_naive();

            if voucher_kantin_backend::issuer::is_auto_issue_window_wib(now_wib) {
                let holiday: Option<String> =
                    sqlx::query_scalar("SELECT description FROM holidays WHERE date = $1")
                        .bind(today)
                        .fetch_optional(&auto_issue_pool)
                        .await
                        .ok()
                        .flatten();

                if let Some(desc) = holiday {
                    if last_holiday_logged != Some(today) {
                        tracing::info!(
                            "ℹ️ [AUTO-SCHEDULER] Hari libur ({}) — penerbitan otomatis dilewati.",
                            desc
                        );
                        last_holiday_logged = Some(today);
                    }
                    continue;
                }

                let has_missed_auto_staff: bool = sqlx::query_scalar(
                    r#"
                    SELECT EXISTS (
                        SELECT 1 FROM staff s
                        WHERE s.is_active = true
                          AND s.auto_issue = true
                          AND NOT EXISTS (
                              SELECT 1 FROM vouchers v
                              WHERE v.staff_id = s.id AND v.voucher_date = $1
                          )
                    )
                    "#,
                )
                .bind(today)
                .fetch_one(&auto_issue_pool)
                .await
                .unwrap_or(false);

                if has_missed_auto_staff {
                    tracing::info!(
                        "⏰ [AUTO-SCHEDULER] Memproses penerbitan/susulan voucher auto_issue=true untuk tanggal {}",
                        today
                    );
                    match voucher_kantin_backend::issuer::run_auto_issue_vouchers(
                        &auto_issue_pool,
                        &auto_issue_cfg,
                        Some(today),
                    )
                    .await
                    {
                        Ok(summary) => {
                            tracing::info!(
                                "✅ [AUTO-SCHEDULER] Selesai ({}): {} masuk outbox, {} dilewati, {} gagal (target: {} staf)",
                                today,
                                summary.issued_count,
                                summary.skipped_count,
                                summary.failed_count,
                                summary.total_staff
                            );
                        }
                        Err(e) => {
                            tracing::warn!("⚠️ [AUTO-SCHEDULER] Gagal/dilewati: {}", e);
                        }
                    }
                }
            }
        }
    });

    let state = Arc::new(AppState {
        pool,
        config: cfg.clone(),
        rate_limiter_code: RateLimiter::new(8, 60), // Maksimal 8 percobaan scan QR salah per menit
        rate_limiter_short_code: RateLimiter::new(10, 60), // Maksimal 10 percobaan kode pendek salah per menit
        rate_limiter_pair: RateLimiter::new(8, 60), // Maksimal 8 percobaan pairing salah per menit
        rate_limiter_login: RateLimiter::new(5, 60), // Maksimal 5 percobaan login salah per menit
    });

    let app = build_app(state);

    let bind_addr = if cfg.addr.starts_with(':') {
        format!("0.0.0.0{}", cfg.addr)
    } else {
        cfg.addr.clone()
    };

    tracing::info!(
        "Server Rust berjalan di http://{} (mode: {})",
        bind_addr,
        cfg.env
    );

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt;

    async fn body_to_vec(res: Response) -> Vec<u8> {
        to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("gagal membaca body respons")
            .to_vec()
    }

    #[tokio::test]
    async fn static_files_gzip_cache_control_dan_api_tidak_terkompresi() {
        let dir = std::env::temp_dir().join(format!(
            "vk-static-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("waktu sistem gagal dibaca")
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("assets")).expect("gagal membuat direktori aset uji");
        let index_content = "<html>index palsu</html>";
        let sw_content = "console.log('sw dummy payload ').repeat(100);";
        let asset_content = "console.log('app-abc123 dummy payload ');\n".repeat(500);
        std::fs::write(dir.join("index.html"), index_content).expect("gagal menulis index.html");
        std::fs::write(dir.join("sw.js"), sw_content).expect("gagal menulis sw.js");
        std::fs::write(dir.join("assets").join("app-abc123.js"), &asset_content)
            .expect("gagal menulis aset palsu");

        let router = static_files_router(dir.to_str().expect("path direktori tidak valid"));

        // 1) Aset berhash dengan Accept-Encoding: gzip -> dikompresi + immutable.
        let req = Request::builder()
            .uri("/assets/app-abc123.js")
            .header("accept-encoding", "gzip")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan aset");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("content-encoding")
                .and_then(|v| v.to_str().ok()),
            Some("gzip")
        );
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
        let body = body_to_vec(res).await;
        assert!(!body.is_empty());
        assert!(
            body.len() < asset_content.len(),
            "body gzip harus lebih kecil dari isi asli"
        );

        // 2) Tanpa Accept-Encoding -> isi mentah, tanpa content-encoding.
        let req = Request::builder()
            .uri("/assets/app-abc123.js")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan aset");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get("content-encoding"), None);
        assert_eq!(body_to_vec(res).await, asset_content.as_bytes());

        // 3) /sw.js -> no-cache (dikomenpresi diperbolehkan).
        let req = Request::builder()
            .uri("/sw.js")
            .header("accept-encoding", "gzip")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan sw.js");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );

        // 4) Fallback SPA (mis. /scan) -> index.html, no-cache.
        let req = Request::builder()
            .uri("/scan")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan fallback");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );
        assert_eq!(body_to_vec(res).await, index_content.as_bytes());

        // 5) /api/... tidak dikompresi oleh layer statis (di produksi rute API
        // terdaftar sebelum layanan statis; di sini uji langsung layer statis).
        let req = Request::builder()
            .uri("/api/scan/me")
            .header("accept-encoding", "gzip")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan api");
        assert_eq!(res.headers().get("content-encoding"), None);
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn static_files_cache_control_hanya_untuk_respons_valid() {
        let dir = std::env::temp_dir().join(format!(
            "vk-static-cache-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("waktu sistem gagal dibaca")
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("assets")).expect("gagal membuat direktori aset uji");
        let asset_content = "console.log('app-abc123 dummy payload ');\n".repeat(500);
        std::fs::write(dir.join("assets").join("app-abc123.js"), &asset_content)
            .expect("gagal menulis aset palsu");

        let router = static_files_router(dir.to_str().expect("path direktori tidak valid"));

        // 1) Aset tidak ada -> 404 dan no-store (bukan immutable).
        let req = Request::builder()
            .uri("/assets/tidak-ada.js")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan aset tidak ada");
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let cache_control = res
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .expect("respons 404 harus memiliki cache-control");
        assert_eq!(cache_control, "no-store");
        assert!(!cache_control.contains("immutable"));

        // 2) Aset ada -> 200 + immutable; simpan Last-Modified untuk validasi.
        let req = Request::builder()
            .uri("/assets/app-abc123.js")
            .body(Body::empty())
            .expect("gagal membangun permintaan");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan aset");
        assert_eq!(res.status(), StatusCode::OK);
        let cache_control = res
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .expect("respons 200 harus memiliki cache-control");
        assert!(cache_control.contains("immutable"));
        let last_modified = res
            .headers()
            .get(header::LAST_MODIFIED)
            .cloned()
            .expect("respons aset harus memiliki last-modified");

        // 3) If-Modified-Since sama dengan Last-Modified -> 304 + immutable.
        let req = Request::builder()
            .uri("/assets/app-abc123.js")
            .header(header::IF_MODIFIED_SINCE, last_modified)
            .body(Body::empty())
            .expect("gagal membangun permintaan bersyarat");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan bersyarat");
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
        let cache_control = res
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .expect("respons 304 harus memiliki cache-control");
        assert!(
            cache_control.contains("immutable"),
            "304 harus tetap immutable agar aset tidak dibuang saat validasi ulang"
        );
        assert!(!cache_control.contains("no-store"));

        // 4) Respons terkompresi /assets harus menyertakan Vary: accept-encoding.
        let req = Request::builder()
            .uri("/assets/app-abc123.js")
            .header("accept-encoding", "gzip")
            .body(Body::empty())
            .expect("gagal membangun permintaan terkompresi");
        let res = router
            .clone()
            .oneshot(req)
            .await
            .expect("gagal melayani permintaan terkompresi");
        assert_eq!(
            res.headers()
                .get("content-encoding")
                .and_then(|v| v.to_str().ok()),
            Some("gzip")
        );
        let vary = res
            .headers()
            .get("vary")
            .and_then(|v| v.to_str().ok())
            .expect("respons terkompresi harus memiliki Vary");
        assert!(
            vary.to_ascii_lowercase().contains("accept-encoding"),
            "Vary harus berisi accept-encoding, ditemukan: {vary}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn scan_route_melayani_scan_html_dan_fallback_tetap_index_html() {
        let dir = std::env::temp_dir().join(format!(
            "vk-scan-entry-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("waktu sistem gagal dibaca")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("gagal membuat direktori uji");
        let index_content = "<html>index spa</html>";
        let scan_content = "<html>scan standalone</html>";
        std::fs::write(dir.join("index.html"), index_content).expect("gagal menulis index.html");
        std::fs::write(dir.join("scan.html"), scan_content).expect("gagal menulis scan.html");

        let router = static_files_router(dir.to_str().expect("path direktori tidak valid"));

        for uri in ["/scan", "/scan/", "/scan.html"] {
            let req = Request::builder()
                .uri(uri)
                .body(Body::empty())
                .expect("gagal membangun permintaan");
            let res = router.clone().oneshot(req).await.expect("gagal melayani scan");
            assert_eq!(res.status(), StatusCode::OK, "uri {uri}");
            assert_eq!(
                res.headers()
                    .get("cache-control")
                    .and_then(|v| v.to_str().ok()),
                Some("no-cache")
            );
            assert_eq!(body_to_vec(res).await, scan_content.as_bytes());
        }

        for spa_uri in ["/scan/masuk", "/admin", "/finance"] {
            let req = Request::builder()
                .uri(spa_uri)
                .body(Body::empty())
                .expect("gagal membangun permintaan");
            let res = router.clone().oneshot(req).await.expect("gagal melayani spa");
            assert_eq!(res.status(), StatusCode::OK, "uri {spa_uri}");
            assert_eq!(body_to_vec(res).await, index_content.as_bytes());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn dummy_test_state(sso_enabled: bool) -> Arc<AppState> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:1/dummy")
            .expect("lazy pool gagal dibuat");
        let cfg = config::Config {
            env: "dev".to_string(),
            addr: "127.0.0.1:8080".to_string(),
            database_url: "postgres://postgres:postgres@127.0.0.1:1/dummy".to_string(),
            qr_key: b"smoke-test-qr-key-32-bytes-len!!".to_vec(),
            short_key: b"smoke-test-short-key-32-bytes!!".to_vec(),
            dev_tenant_id: 1,
            dev_user_id: 1,
            cookie_samesite: "strict".to_string(),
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
            mail_sender_name: "Voucher Kantin UPITRA".to_string(),
            graph_tenant_id: None,
            graph_client_id: None,
            graph_client_secret: None,
            mail_rate_per_minute: 20,
            mail_max_attempts: 5,
            mail_dry_run_log: true,
            mail_helpdesk_contact: None,
            mail_test_allowed_domains: vec![],
            mail_outbox_retention_days: 30,
            mail_save_to_sent_items: false,
            smtp_host: Some("localhost".to_string()),
            smtp_port: 1025,
            smtp_user: None,
            smtp_pass: None,
            ms_tenant_id: if sso_enabled {
                Some("tenant-upitra-test".to_string())
            } else {
                None
            },
            ms_client_id: if sso_enabled {
                Some("client-upitra-test".to_string())
            } else {
                None
            },
            ms_client_secret: if sso_enabled {
                Some("secret-upitra-test".to_string())
            } else {
                None
            },
            ms_redirect_uri: if sso_enabled {
                Some("http://localhost:8080/auth/microsoft/callback".to_string())
            } else {
                None
            },
            ms_mail_from: None,
        };
        Arc::new(AppState {
            pool,
            config: cfg,
            rate_limiter_code: RateLimiter::new(8, 60),
            rate_limiter_short_code: RateLimiter::new(10, 60),
            rate_limiter_pair: RateLimiter::new(8, 60),
            rate_limiter_login: RateLimiter::new(5, 60),
        })
    }

    #[tokio::test]
    async fn build_app_smoke_tidak_panik_dan_void_terlindungi_admin() {
        // Akan panik jika ada pasangan method+path tumpang tindih di router mana pun.
        let app_no_sso = build_app(dummy_test_state(false));
        let app_sso = build_app(dummy_test_state(true));
        let _ = app_sso;

        // Pastikan POST /api/admin/vouchers/:id/void terdaftar dan dilindungi admin_auth_middleware.
        let res_no_auth = app_no_sso
            .clone()
            .oneshot(
                Request::builder()
                    .method(axum::http::Method::POST)
                    .uri("/api/admin/vouchers/1/void")
                    .header(header::ORIGIN, "http://localhost:8080")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"reason":"Uji proteksi route void"}"#))
                    .expect("gagal membangun permintaan void tanpa auth"),
            )
            .await
            .expect("gagal memanggil route void");
        assert_eq!(res_no_auth.status(), StatusCode::UNAUTHORIZED);

        // Pastikan role finance juga ditolak oleh admin_auth_middleware pada route void.
        let now = chrono::Utc::now().timestamp();
        let finance_tok = voucher_kantin_backend::crypto::encode_admin_session_with_abs(
            b"smoke-test-qr-key-32-bytes-len!!",
            &voucher_kantin_backend::crypto::AdminSession {
                user_id: 99,
                display_name: "Finance Smoke".to_string(),
                role: "finance".to_string(),
                session_version: 1,
            },
            now + 900,
            now + 3600,
        );
        let res_finance = app_no_sso
            .clone()
            .oneshot(
                Request::builder()
                    .method(axum::http::Method::POST)
                    .uri("/api/admin/vouchers/1/void")
                    .header(header::ORIGIN, "http://localhost:8080")
                    .header(header::COOKIE, format!("admin_sess={finance_tok}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"reason":"Uji proteksi role finance"}"#))
                    .expect("gagal membangun permintaan void finance"),
            )
            .await
            .expect("gagal memanggil route void sebagai finance");
        assert_eq!(res_finance.status(), StatusCode::UNAUTHORIZED);

        // Pastikan POST /api/admin/issue-vouchers (terbit massal) terdaftar & terlindungi (bukan 405).
        let res_bulk_issue_no_auth = app_no_sso
            .clone()
            .oneshot(
                Request::builder()
                    .method(axum::http::Method::POST)
                    .uri("/api/admin/issue-vouchers")
                    .header(header::ORIGIN, "http://localhost:8080")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"date":"2026-12-17","force":false}"#))
                    .expect("gagal membangun permintaan issue-vouchers tanpa auth"),
            )
            .await
            .expect("gagal memanggil route issue-vouchers");
        assert_eq!(res_bulk_issue_no_auth.status(), StatusCode::UNAUTHORIZED);

        // Pastikan POST /api/admin/vouchers/issue juga terdaftar & terlindungi.
        let res_issue_no_auth = app_no_sso
            .clone()
            .oneshot(
                Request::builder()
                    .method(axum::http::Method::POST)
                    .uri("/api/admin/vouchers/issue")
                    .header(header::ORIGIN, "http://localhost:8080")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"staff_id":1}"#))
                    .expect("gagal membangun permintaan issue tanpa auth"),
            )
            .await
            .expect("gagal memanggil route issue");
        assert_eq!(res_issue_no_auth.status(), StatusCode::UNAUTHORIZED);

        // Pastikan GET /api/history terdaftar & mengembalikan 401 tanpa sesi kasir.
        let res_history_no_auth = app_no_sso
            .oneshot(
                Request::builder()
                    .method(axum::http::Method::GET)
                    .uri("/api/history")
                    .body(Body::empty())
                    .expect("gagal membangun permintaan history tanpa auth"),
            )
            .await
            .expect("gagal memanggil route history");
        assert_eq!(res_history_no_auth.status(), StatusCode::UNAUTHORIZED);
    }
}
