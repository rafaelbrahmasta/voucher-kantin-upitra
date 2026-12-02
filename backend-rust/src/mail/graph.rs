use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use super::{MailPayload, MailProvider, MailSendError, MailSendOutcome};

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

#[derive(Clone)]
pub struct GraphConfig {
    pub tenant_id: String,
    pub client_id: String,
    pub client_secret: String,
    pub sender_email: String,
    pub sender_name: String,
    pub save_to_sent_items: bool,
    pub token_url_override: Option<String>,
    pub graph_base_url_override: Option<String>,
}

impl fmt::Debug for GraphConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GraphConfig")
            .field("tenant_id", &self.tenant_id)
            .field("client_id", &self.client_id)
            .field("client_secret", &"[REDACTED]")
            .field("sender_email", &self.sender_email)
            .finish()
    }
}

pub struct GraphMailProvider {
    cfg: GraphConfig,
    http: reqwest::Client,
    token_cache: Arc<Mutex<Option<CachedToken>>>,
}

impl fmt::Debug for GraphMailProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GraphMailProvider")
            .field("cfg", &self.cfg)
            .finish()
    }
}

impl GraphMailProvider {
    pub fn new(cfg: GraphConfig) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("Gagal menginisialisasi HTTP client Graph: {}", e))?;

        Ok(Self {
            cfg,
            http,
            token_cache: Arc::new(Mutex::new(None)),
        })
    }

    fn token_url(&self) -> String {
        self.cfg.token_url_override.clone().unwrap_or_else(|| {
            format!(
                "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
                self.cfg.tenant_id
            )
        })
    }

    fn send_mail_url(&self) -> String {
        let base = self
            .cfg
            .graph_base_url_override
            .as_deref()
            .unwrap_or("https://graph.microsoft.com/v1.0")
            .trim_end_matches('/');
        format!("{}/users/{}/sendMail", base, self.cfg.sender_email)
    }

    /// Ambil token dari cache memori atau refresh OAuth2 Client Credentials secara aman untuk akses paralel.
    pub async fn get_access_token(&self, force_refresh: bool) -> Result<String, MailSendError> {
        let mut guard = self.token_cache.lock().await;

        if !force_refresh {
            if let Some(ref cached) = *guard {
                if cached.expires_at > Instant::now() + Duration::from_secs(60) {
                    return Ok(cached.access_token.clone());
                }
            }
        }

        let resp = self
            .http
            .post(self.token_url())
            .form(&[
                ("client_id", self.cfg.client_id.as_str()),
                ("client_secret", self.cfg.client_secret.as_str()),
                ("scope", "https://graph.microsoft.com/.default"),
                ("grant_type", "client_credentials"),
            ])
            .send()
            .await
            .map_err(|e| {
                MailSendError::Transient {
                    message: sanitize_error_text(
                        &format!("Koneksi ke Microsoft OAuth token endpoint gagal: {}", e),
                        &[&self.cfg.client_secret],
                    ),
                    retry_after_secs: None,
                }
            })?;

        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let body_text = resp.text().await.unwrap_or_default();

        if !status.is_success() {
            let safe_msg = extract_sanitized_graph_error(&body_text, &[&self.cfg.client_secret]);
            if status.as_u16() == 429 || status.is_server_error() {
                return Err(MailSendError::Transient {
                    message: format!(
                        "OAuth2 token endpoint sementara gagal (HTTP {}): {}",
                        status.as_u16(),
                        safe_msg
                    ),
                    retry_after_secs: retry_after.as_deref().and_then(parse_retry_after_secs),
                });
            }
            return Err(MailSendError::Permanent(format!(
                "Autentikasi Microsoft OAuth2 gagal (HTTP {}): {}",
                status.as_u16(),
                safe_msg
            )));
        }

        let json: serde_json::Value = serde_json::from_str(&body_text).map_err(|_| {
            MailSendError::Transient {
                message: "Respons JSON token OAuth2 Microsoft tidak valid".to_string(),
                retry_after_secs: None,
            }
        })?;

        let access_token = json["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                MailSendError::Permanent(
                    "access_token tidak ditemukan di respons OAuth2 Microsoft".to_string(),
                )
            })?
            .to_string();

        let expires_in = json["expires_in"].as_u64().unwrap_or(3600).max(30);
        *guard = Some(CachedToken {
            access_token: access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(expires_in),
        });

        Ok(access_token)
    }

    pub fn build_send_mail_body(&self, payload: &MailPayload) -> serde_json::Value {
        let (content_type, content) = if payload.html_body.trim().is_empty() {
            ("Text", payload.text_body.as_str())
        } else {
            ("HTML", payload.html_body.as_str())
        };

        let to_addr = match payload.to_name.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(name) => serde_json::json!({
                "emailAddress": {
                    "name": name,
                    "address": payload.to_email
                }
            }),
            None => serde_json::json!({
                "emailAddress": {
                    "address": payload.to_email
                }
            }),
        };

        let mut message = serde_json::json!({
            "subject": payload.subject,
            "body": {
                "contentType": content_type,
                "content": content
            },
            "toRecipients": [to_addr]
        });

        if let (Some(b64), Some(cid)) = (&payload.inline_png_b64, &payload.inline_cid) {
            if !b64.trim().is_empty() && !cid.trim().is_empty() {
                message["attachments"] = serde_json::json!([
                    {
                        "@odata.type": "#microsoft.graph.fileAttachment",
                        "name": "qr-voucher.png",
                        "contentType": "image/png",
                        "contentBytes": b64,
                        "isInline": true,
                        "contentId": cid
                    }
                ]);
            }
        }

        serde_json::json!({
            "message": message,
            "saveToSentItems": self.cfg.save_to_sent_items
        })
    }

    async fn post_send_mail(
        &self,
        body: &serde_json::Value,
        token: &str,
    ) -> Result<MailSendOutcome, (Option<u16>, MailSendError)> {
        let res = self
            .http
            .post(self.send_mail_url())
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .map_err(|e| {
                (
                    None,
                    MailSendError::Transient {
                        message: sanitize_error_text(
                            &format!("Gagal menghubungi Microsoft Graph sendMail: {}", e),
                            &[&self.cfg.client_secret, token],
                        ),
                        retry_after_secs: None,
                    },
                )
            })?;

        let status = res.status().as_u16();
        let req_id = res
            .headers()
            .get("request-id")
            .or_else(|| res.headers().get("x-ms-request-id"))
            .and_then(|v| v.to_str().ok())
            .map(|s| s.chars().take(120).collect::<String>());
        let retry_after = res
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let text = res.text().await.unwrap_or_default();

        if (200..300).contains(&status) {
            return Ok(MailSendOutcome {
                provider: "graph".to_string(),
                graph_request_id: req_id,
                accepted_note: format!(
                    "Diterima server email Microsoft Graph (HTTP {}) — menunggu pengiriman Microsoft 365.",
                    status
                ),
            });
        }

        let safe_err = extract_sanitized_graph_error(&text, &[&self.cfg.client_secret, token]);
        Err((
            Some(status),
            map_graph_http_error(status, retry_after.as_deref(), &safe_err),
        ))
    }
}

impl MailProvider for GraphMailProvider {
    fn provider_name(&self) -> &'static str {
        "graph"
    }

    fn send<'a>(
        &'a self,
        payload: &'a MailPayload,
    ) -> Pin<Box<dyn Future<Output = Result<MailSendOutcome, MailSendError>> + Send + 'a>> {
        Box::pin(async move {
            let body = self.build_send_mail_body(payload);
            let token = self.get_access_token(false).await?;

            match self.post_send_mail(&body, &token).await {
                Ok(out) => Ok(out),
                Err((Some(401), _)) => {
                    // 401 -> token kedaluwarsa/dicabut, refresh token sekali lalu coba ulang satu kali
                    let fresh_token = self.get_access_token(true).await?;
                    self.post_send_mail(&body, &fresh_token)
                        .await
                        .map_err(|(_, err)| err)
                }
                Err((_, err)) => Err(err),
            }
        })
    }
}

pub fn parse_retry_after_secs(raw: &str) -> Option<u64> {
    raw.trim()
        .parse::<u64>()
        .ok()
        .map(|s| s.clamp(1, 3600))
}

pub fn sanitize_error_text(raw: &str, secrets: &[&str]) -> String {
    let mut clean = raw.replace(['\r', '\n'], " ");
    for sec in secrets {
        let t = sec.trim();
        if !t.is_empty() && clean.contains(t) {
            clean = clean.replace(t, "[REDACTED]");
        }
    }
    // Redaksi jika ada pola Bearer xxx atau access_token
    if let Some(pos) = clean.to_lowercase().find("bearer ") {
        let end = clean[pos + 7..]
            .find(char::is_whitespace)
            .map(|o| pos + 7 + o)
            .unwrap_or(clean.len());
        clean.replace_range(pos + 7..end, "[REDACTED]");
    }
    clean.chars().take(400).collect()
}

fn extract_sanitized_graph_error(body: &str, secrets: &[&str]) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        let code = v["error"]["code"]
            .as_str()
            .or_else(|| v["error"].as_str())
            .unwrap_or("");
        let msg = v["error"]["message"]
            .as_str()
            .or_else(|| v["error_description"].as_str())
            .unwrap_or("");
        let combined = match (code.is_empty(), msg.is_empty()) {
            (false, false) => format!("{}: {}", code, msg),
            (false, true) => code.to_string(),
            (true, false) => msg.to_string(),
            (true, true) => body.to_string(),
        };
        return sanitize_error_text(&combined, secrets);
    }
    sanitize_error_text(body, secrets)
}

pub fn map_graph_http_error(
    status: u16,
    retry_after_header: Option<&str>,
    safe_body_detail: &str,
) -> MailSendError {
    let detail_suffix = if safe_body_detail.trim().is_empty() {
        String::new()
    } else {
        format!(" ({})", safe_body_detail.trim())
    };
    let retry_secs = retry_after_header.and_then(parse_retry_after_secs);

    match status {
        401 => MailSendError::Transient {
            message: format!(
                "401 Unauthorized: Token Microsoft ditolak atau kedaluwarsa saat retry{}",
                detail_suffix
            ),
            retry_after_secs: retry_secs,
        },
        403 => MailSendError::Permanent(format!(
            "403 Forbidden: Aplikasi belum diberi izin Mail.Send / belum dibatasi ke mailbox ini{}",
            detail_suffix
        )),
        404 => MailSendError::Permanent(format!(
            "404 Not Found: Mailbox pengirim tidak ditemukan di Microsoft 365{}",
            detail_suffix
        )),
        400 => MailSendError::Permanent(format!(
            "400 Bad Request: Alamat penerima atau payload email tidak valid{}",
            detail_suffix
        )),
        429 => MailSendError::Transient {
            message: format!(
                "429 Too Many Requests: Rate limit Microsoft Graph tercapai{}",
                detail_suffix
            ),
            retry_after_secs: retry_secs.or(Some(60)),
        },
        s if s >= 500 => MailSendError::Transient {
            message: format!(
                "HTTP {}: Gangguan sementara pada server Microsoft Graph{}",
                s, detail_suffix
            ),
            retry_after_secs: retry_secs,
        },
        s => MailSendError::Permanent(format!(
            "HTTP {}: Penolakan permanen oleh Microsoft Graph{}",
            s, detail_suffix
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State as AxumState;
    use axum::http::{HeaderMap as AxHeaderMap, StatusCode as AxStatus};
    use axum::routing::post as ax_post;
    use axum::{Json as AxJson, Router as AxRouter};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn test_graph_build_send_mail_body_structure() {
        let provider = GraphMailProvider::new(GraphConfig {
            tenant_id: "tid".into(),
            client_id: "cid".into(),
            client_secret: "sec".into(),
            sender_email: "voucher@upitra.ac.id".into(),
            sender_name: "Voucher UPITRA".into(),
            save_to_sent_items: false,
            token_url_override: None,
            graph_base_url_override: None,
        })
        .unwrap();

        let payload = MailPayload {
            to_email: "dosen@upitra.ac.id".into(),
            to_name: Some("Budi".into()),
            subject: "Subjek Tes".into(),
            html_body: "<p>QR <img src=\"cid:voucher-qr\"></p>".into(),
            text_body: "Text".into(),
            inline_png_b64: Some("AAAA".into()),
            inline_cid: Some("voucher-qr".into()),
        };

        let body = provider.build_send_mail_body(&payload);
        assert_eq!(body["saveToSentItems"], serde_json::json!(false));
        assert_eq!(body["message"]["subject"], "Subjek Tes");
        assert_eq!(body["message"]["body"]["contentType"], "HTML");
        assert_eq!(
            body["message"]["toRecipients"][0]["emailAddress"]["address"],
            "dosen@upitra.ac.id"
        );
        assert_eq!(body["message"]["attachments"][0]["isInline"], true);
        assert_eq!(body["message"]["attachments"][0]["contentId"], "voucher-qr");
    }

    #[test]
    fn test_graph_error_mapping_and_secret_sanitization() {
        let e403 = map_graph_http_error(403, None, "ErrorAccessDenied");
        assert!(e403.is_permanent());
        assert!(e403.message().contains("Mail.Send"));

        let e404 = map_graph_http_error(404, None, "ErrorInvalidUser");
        assert!(e404.is_permanent());
        assert!(e404.message().contains("404"));

        let e400 = map_graph_http_error(400, None, "ErrorInvalidRecipients");
        assert!(e400.is_permanent());

        let e429 = map_graph_http_error(429, Some("42"), "TooManyRequests");
        assert!(!e429.is_permanent());
        assert_eq!(e429.retry_after_secs(), Some(42));

        let e503 = map_graph_http_error(503, Some("15"), "ServiceUnavailable");
        assert!(!e503.is_permanent());
        assert_eq!(e503.retry_after_secs(), Some(15));

        let sanitized = sanitize_error_text(
            "Error using secret=my-top-secret-999 Bearer eyJhbGciOiJIUzI1NiJ9.payload",
            &["my-top-secret-999"],
        );
        assert!(!sanitized.contains("my-top-secret-999"));
        assert!(!sanitized.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(sanitized.contains("[REDACTED]"));
    }

    #[tokio::test]
    async fn test_graph_mock_server_caches_token_and_handles_401_refresh() {
        #[derive(Clone)]
        struct MockState {
            token_hits: Arc<AtomicUsize>,
            mail_hits: Arc<AtomicUsize>,
            fail_first_with_401: bool,
        }

        async fn mock_token(AxumState(st): AxumState<MockState>) -> AxJson<serde_json::Value> {
            let n = st.token_hits.fetch_add(1, Ordering::SeqCst) + 1;
            AxJson(serde_json::json!({
                "token_type": "Bearer",
                "expires_in": 3600,
                "access_token": format!("mock-tok-{}", n),
            }))
        }

        async fn mock_send_mail(
            AxumState(st): AxumState<MockState>,
            headers: AxHeaderMap,
        ) -> (AxStatus, AxHeaderMap, String) {
            let hit = st.mail_hits.fetch_add(1, Ordering::SeqCst) + 1;
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if st.fail_first_with_401 && hit == 1 && auth == "Bearer mock-tok-1" {
                return (
                    AxStatus::UNAUTHORIZED,
                    AxHeaderMap::new(),
                    r#"{"error":{"code":"InvalidAuthenticationToken"}}"#.to_string(),
                );
            }
            let mut h = AxHeaderMap::new();
            h.insert("request-id", "req-mock-202-ok".parse().unwrap());
            (AxStatus::ACCEPTED, h, String::new())
        }

        let state = MockState {
            token_hits: Arc::new(AtomicUsize::new(0)),
            mail_hits: Arc::new(AtomicUsize::new(0)),
            fail_first_with_401: true,
        };

        let app = AxRouter::new()
            .route("/token", ax_post(mock_token))
            .route("/v1.0/users/voucher@upitra.ac.id/sendMail", ax_post(mock_send_mail))
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let provider = GraphMailProvider::new(GraphConfig {
            tenant_id: "t".into(),
            client_id: "c".into(),
            client_secret: "secret-abc".into(),
            sender_email: "voucher@upitra.ac.id".into(),
            sender_name: "Voucher UPITRA".into(),
            save_to_sent_items: false,
            token_url_override: Some(format!("http://{}/token", addr)),
            graph_base_url_override: Some(format!("http://{}/v1.0", addr)),
        })
        .unwrap();

        let p = MailPayload {
            to_email: "dosen@upitra.ac.id".into(),
            to_name: Some("Dosen".into()),
            subject: "Tes".into(),
            html_body: "".into(),
            text_body: "Tes body".into(),
            inline_png_b64: None,
            inline_cid: None,
        };

        // Kirim 1: kena 401 -> refresh ke tok-2 -> 202 Accepted
        let res1 = provider.send(&p).await.expect("harus sukses setelah 401 refresh");
        assert_eq!(res1.graph_request_id.as_deref(), Some("req-mock-202-ok"));
        assert_eq!(state.token_hits.load(Ordering::SeqCst), 2);
        assert_eq!(state.mail_hits.load(Ordering::SeqCst), 2);

        // Kirim 2: memakai cache tok-2 TANPA memanggil /token lagi
        let res2 = provider.send(&p).await.expect("harus memakai cache token");
        assert_eq!(res2.graph_request_id.as_deref(), Some("req-mock-202-ok"));
        assert_eq!(state.token_hits.load(Ordering::SeqCst), 2);
        assert_eq!(state.mail_hits.load(Ordering::SeqCst), 3);

        // Kirim 3 & 4 bersamaan: tetap aman & hanya memakai cache tok-2
        let (r3, r4) = tokio::join!(provider.send(&p), provider.send(&p));
        assert!(r3.is_ok() && r4.is_ok());
        assert_eq!(state.token_hits.load(Ordering::SeqCst), 2);
        assert_eq!(state.mail_hits.load(Ordering::SeqCst), 5);

        // Kirim paralel saat cache kosong pada provider baru: hanya 1 panggilan /token
        let fresh_provider = GraphMailProvider::new(GraphConfig {
            tenant_id: "t".into(),
            client_id: "c".into(),
            client_secret: "secret-abc".into(),
            sender_email: "voucher@upitra.ac.id".into(),
            sender_name: "Voucher UPITRA".into(),
            save_to_sent_items: false,
            token_url_override: Some(format!("http://{}/token", addr)),
            graph_base_url_override: Some(format!("http://{}/v1.0", addr)),
        })
        .unwrap();
        let before_tokens = state.token_hits.load(Ordering::SeqCst);
        let (c1, c2, c3) = tokio::join!(
            fresh_provider.send(&p),
            fresh_provider.send(&p),
            fresh_provider.send(&p)
        );
        assert!(c1.is_ok() && c2.is_ok() && c3.is_ok());
        assert_eq!(
            state.token_hits.load(Ordering::SeqCst),
            before_tokens + 1,
            "Akses paralel harus melakukan tepat 1 fetch token lalu sharing cache"
        );

        srv.abort();
    }
}
