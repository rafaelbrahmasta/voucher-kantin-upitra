//! Proteksi CSRF berbasis pemeriksaan `Origin`/`Referer` untuk metode yang
//! mengubah state (POST, PUT, PATCH, DELETE).
//!
//! Alasan tidak memakai double-submit token / `X-CSRF-Token`:
//! - Sesi sudah memakai cookie `HttpOnly` + `SameSite` (Lax/Strict), sehingga
//!   request lintas situs tidak membawa cookie sesi pada umumnya.
//! - Pemeriksaan Origin/Referer terhadap whitelist CORS yang sama menutup
//!   celah request lintas origin yang tetap mengirim cookie (mis. SameSite=None
//!   untuk tenant di domain terpisah).
//! - Menambah token khusus akan menambah kompleksitas dan titik gagal di
//!   frontend tanpa manfaat berarti untuk aplikasi ini.
//!
//! Pengecualian terdokumentasi:
//! - GET/HEAD/OPTIONS tidak mengubah state.
//! - Endpoint awal tanpa sesi cookie (`POST /api/auth/login` untuk login awal
//!   admin/finance, dan `POST /api/scan/pair` untuk pairing kasir) boleh tanpa
//!   Origin/Referer karena tidak bisa dibedakan dari klien non-browser. Namun
//!   bila Origin/Referer ADA, tetap wajib lolos whitelist/same-origin.

use axum::{
    extract::Request,
    http::{header, HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::sync::OnceLock;

const DEFAULT_ALLOWED_ORIGINS: &[&str] = &[
    "http://localhost:3000",
    "http://localhost:8080",
    "http://127.0.0.1:8080",
    "http://127.0.0.1:3000",
];

fn build_allowed_origins() -> Vec<String> {
    let mut origins: Vec<String> = DEFAULT_ALLOWED_ORIGINS
        .iter()
        .map(|s| s.to_string())
        .collect();

    if let Some(extra) = crate::config::get_allowed_origins() {
        for raw in extra.split(',') {
            let origin = raw.trim().trim_end_matches('/').to_ascii_lowercase();
            if !origin.is_empty() && !origins.iter().any(|o| o == &origin) {
                origins.push(origin);
            }
        }
    }

    origins
}

/// Daftar origin yang diizinkan — satu sumber kebenaran yang dipakai bersama
/// oleh `CorsLayer` di `main.rs` dan middleware CSRF ini.
pub fn allowed_origins() -> &'static [String] {
    static CACHE: OnceLock<Vec<String>> = OnceLock::new();
    CACHE.get_or_init(build_allowed_origins)
}

fn normalize_origin(value: &str) -> String {
    value.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn url_origin(url: &reqwest::Url) -> String {
    let mut origin = format!("{}://{}", url.scheme(), url.host_str().unwrap_or(""));
    if let Some(port) = url.port() {
        origin.push(':');
        origin.push_str(&port.to_string());
    }
    origin
}

fn url_matches_host(url: &reqwest::Url, host_header: &str) -> bool {
    let Some(url_host) = url.host_str() else {
        return false;
    };
    let host_header = host_header.trim();
    if host_header.is_empty() {
        return false;
    }
    let Ok(host_url) = reqwest::Url::parse(&format!("{}://{}", url.scheme(), host_header)) else {
        return false;
    };
    host_url
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case(url_host))
        && host_url.port_or_known_default() == url.port_or_known_default()
}

/// `candidate` boleh berupa header Origin (tanpa path) atau Referer (dengan path).
/// Lolos bila origin-nya ada di whitelist atau sama dengan Host permintaan
/// (termasuk port).
pub fn is_allowed_origin(
    candidate: &str,
    host_header: Option<&str>,
    allowed: &[String],
) -> bool {
    let candidate = candidate.trim();
    if candidate.is_empty() || candidate.eq_ignore_ascii_case("null") {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(candidate) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }

    let origin = url_origin(&url);
    if allowed
        .iter()
        .any(|allowed_origin| normalize_origin(allowed_origin) == origin)
    {
        return true;
    }

    host_header.is_some_and(|host| url_matches_host(&url, host))
}

fn request_path(req: &Request) -> String {
    req.extensions()
        .get::<axum::extract::OriginalUri>()
        .map(|uri| uri.0.path().to_string())
        .unwrap_or_else(|| req.uri().path().to_string())
}

fn is_sessionless_endpoint(method: &Method, path: &str) -> bool {
    if method != Method::POST {
        return false;
    }
    matches!(
        path.trim_end_matches('/'),
        "/api/auth/login" | "/api/scan/pair"
    )
}

fn header_str(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn forbidden(message: &'static str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "error": message })),
    )
        .into_response()
}

pub async fn csrf_middleware(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    if !matches!(
        method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        return next.run(req).await;
    }

    let path = request_path(&req);
    let sessionless = is_sessionless_endpoint(&method, &path);
    let origin = header_str(req.headers(), header::ORIGIN).map(str::to_string);
    let referer = header_str(req.headers(), header::REFERER).map(str::to_string);
    let host = header_str(req.headers(), header::HOST).map(str::to_string);

    let candidate = match origin.as_deref().or(referer.as_deref()) {
        Some(value) => value,
        None => {
            if sessionless {
                return next.run(req).await;
            }
            return forbidden("Permintaan ditolak: header Origin/Referer tidak ditemukan.");
        }
    };

    if is_allowed_origin(candidate, host.as_deref(), allowed_origins()) {
        next.run(req).await
    } else {
        forbidden("Permintaan ditolak: Origin/Referer tidak diizinkan.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::Request as HttpRequest,
        routing::{get, post},
        Router,
    };
    use tower::ServiceExt;

    fn app() -> Router {
        Router::new()
            .route("/api/admin/staff", post(|| async { "ok" }))
            .route("/api/auth/login", post(|| async { "ok" }))
            .route("/api/scan/pair", post(|| async { "ok" }))
            .route("/api/admin/summary", get(|| async { "ok" }))
            .route_layer(axum::middleware::from_fn(csrf_middleware))
    }

    async fn send(method: &str, uri: &str, headers: &[(&str, &str)]) -> StatusCode {
        let mut builder = HttpRequest::builder().method(method).uri(uri);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let req = builder.body(Body::empty()).unwrap();
        app().oneshot(req).await.unwrap().status()
    }

    #[tokio::test]
    async fn foreign_origin_is_rejected() {
        let status = send(
            "POST",
            "/api/admin/staff",
            &[("host", "localhost:8080"), ("origin", "https://evil.example")],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn allowed_origin_passes() {
        let status = send(
            "POST",
            "/api/admin/staff",
            &[("host", "localhost:8080"), ("origin", "http://localhost:3000")],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn same_origin_as_host_passes_including_port() {
        let status = send(
            "POST",
            "/api/admin/staff",
            &[
                ("host", "kampus.example:8080"),
                ("origin", "http://kampus.example:8080"),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let wrong_port = send(
            "POST",
            "/api/admin/staff",
            &[
                ("host", "kampus.example:8080"),
                ("origin", "http://kampus.example:9090"),
            ],
        )
        .await;
        assert_eq!(wrong_port, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn missing_origin_and_referer_is_rejected_on_protected_endpoint() {
        let status = send("POST", "/api/admin/staff", &[("host", "localhost:8080")]).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn get_is_not_affected() {
        let status = send("GET", "/api/admin/summary", &[]).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn sessionless_endpoint_allows_missing_origin_but_rejects_foreign_origin() {
        let no_headers = send("POST", "/api/auth/login", &[("host", "localhost:8080")]).await;
        assert_eq!(no_headers, StatusCode::OK);

        let foreign = send(
            "POST",
            "/api/auth/login",
            &[("host", "localhost:8080"), ("origin", "https://evil.example")],
        )
        .await;
        assert_eq!(foreign, StatusCode::FORBIDDEN);

        let pairing = send("POST", "/api/scan/pair", &[("host", "localhost:8080")]).await;
        assert_eq!(pairing, StatusCode::OK);
    }

    #[tokio::test]
    async fn referer_is_checked_when_origin_absent() {
        let allowed = send(
            "POST",
            "/api/admin/staff",
            &[
                ("host", "localhost:8080"),
                ("referer", "http://localhost:3000/admin/staff"),
            ],
        )
        .await;
        assert_eq!(allowed, StatusCode::OK);

        let foreign = send(
            "POST",
            "/api/admin/staff",
            &[
                ("host", "localhost:8080"),
                ("referer", "https://evil.example/page"),
            ],
        )
        .await;
        assert_eq!(foreign, StatusCode::FORBIDDEN);
    }

    #[test]
    fn allowed_origins_contains_localhost_defaults() {
        let origins = allowed_origins();
        assert!(origins.iter().any(|o| o == "http://localhost:3000"));
        assert!(origins.iter().any(|o| o == "http://127.0.0.1:8080"));
    }
}
