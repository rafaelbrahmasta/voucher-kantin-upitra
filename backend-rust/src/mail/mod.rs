pub mod graph;
pub mod template;

use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::config::{is_local_smtp_host, Config};

pub use graph::{sanitize_error_text, GraphConfig, GraphMailProvider};

#[derive(Clone, Debug)]
pub struct MailPayload {
    pub to_email: String,
    pub to_name: Option<String>,
    pub subject: String,
    pub html_body: String,
    pub text_body: String,
    pub inline_png_b64: Option<String>,
    pub inline_cid: Option<String>,
}

#[derive(Clone, Debug)]
pub struct MailSendOutcome {
    pub provider: String,
    pub graph_request_id: Option<String>,
    pub accepted_note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailSendError {
    /// Gagal permanen (mis. 400, 403, 404, SMTP host non-lokal): tidak diulang otomatis.
    Permanent(String),
    /// Gagal sementara (mis. 429, 5xx, timeout jaringan, 401 setelah retry): dijadwalkan ulang.
    Transient {
        message: String,
        retry_after_secs: Option<u64>,
    },
}

impl MailSendError {
    pub fn message(&self) -> &str {
        match self {
            MailSendError::Permanent(m) => m,
            MailSendError::Transient { message, .. } => message,
        }
    }

    pub fn is_permanent(&self) -> bool {
        matches!(self, MailSendError::Permanent(_))
    }

    pub fn retry_after_secs(&self) -> Option<u64> {
        match self {
            MailSendError::Transient {
                retry_after_secs, ..
            } => *retry_after_secs,
            MailSendError::Permanent(_) => None,
        }
    }
}

pub trait MailProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;

    fn send<'a>(
        &'a self,
        payload: &'a MailPayload,
    ) -> Pin<Box<dyn Future<Output = Result<MailSendOutcome, MailSendError>> + Send + 'a>>;
}

/// Provider default untuk development / dry-run: tidak mengirim email sungguhan ke mana pun.
pub struct DryRunMailProvider {
    pub dry_run_log: bool,
}

impl MailProvider for DryRunMailProvider {
    fn provider_name(&self) -> &'static str {
        "dry_run"
    }

    fn send<'a>(
        &'a self,
        payload: &'a MailPayload,
    ) -> Pin<Box<dyn Future<Output = Result<MailSendOutcome, MailSendError>> + Send + 'a>> {
        Box::pin(async move {
            tracing::info!(
                "✉️ [MAIL DRY-RUN] Disimulasikan terkirim ke {} | Subject: {} (tidak ada email asli dikirim)",
                payload.to_email,
                payload.subject
            );

            if self.dry_run_log && !payload.html_body.trim().is_empty() {
                let preview_dir = std::path::Path::new("target/voucher_previews");
                if std::fs::create_dir_all(preview_dir).is_ok() {
                    let safe_email = payload.to_email.replace('@', "_at_").replace('.', "_");
                    let ts = chrono::Utc::now().timestamp_millis();
                    let file_path = preview_dir.join(format!("dryrun_{}_{}.html", ts, safe_email));
                    let _ = std::fs::write(&file_path, &payload.html_body);
                }
            }

            Ok(MailSendOutcome {
                provider: "dry_run".to_string(),
                graph_request_id: Some(format!(
                    "dry-run-{}",
                    chrono::Utc::now().timestamp_millis()
                )),
                accepted_note: "Simulasi dry-run tercatat (tidak mengirim email sungguhan)"
                    .to_string(),
            })
        })
    }
}

/// Provider SMTP lokal (tanpa TLS) — DIBATASI strictly untuk localhost / 127.0.0.1 / ::1.
pub struct SmtpLocalMailProvider {
    pub host: String,
    pub port: u16,
    pub sender_header: String,
    pub user: Option<String>,
    pub pass: Option<String>,
}

impl MailProvider for SmtpLocalMailProvider {
    fn provider_name(&self) -> &'static str {
        "smtp"
    }

    fn send<'a>(
        &'a self,
        payload: &'a MailPayload,
    ) -> Pin<Box<dyn Future<Output = Result<MailSendOutcome, MailSendError>> + Send + 'a>> {
        Box::pin(async move {
            if !is_local_smtp_host(&self.host) {
                return Err(MailSendError::Permanent(format!(
                    "KEAMANAN SMTP: Driver smtp tanpa TLS hanya diizinkan untuk host lokal (localhost / 127.0.0.1), ditolak untuk host '{}'.",
                    self.host
                )));
            }

            let target = format!("{}:{}", self.host, self.port);
            let mut stream =
                TcpStream::connect(&target)
                    .await
                    .map_err(|e| MailSendError::Transient {
                        message: format!("Gagal terhubung ke SMTP lokal {}: {}", target, e),
                        retry_after_secs: None,
                    })?;

            let mut buf = [0u8; 1024];
            let n = stream
                .read(&mut buf)
                .await
                .map_err(|e| MailSendError::Transient {
                    message: format!("Gagal membaca banner SMTP lokal: {}", e),
                    retry_after_secs: None,
                })?;
            let banner = String::from_utf8_lossy(&buf[..n]);
            if banner.starts_with('4') {
                return Err(MailSendError::Transient {
                    message: format!("SMTP sementara menolak: {}", banner.trim()),
                    retry_after_secs: None,
                });
            }
            if banner.starts_with('5') {
                return Err(MailSendError::Permanent(format!(
                    "SMTP menolak koneksi: {}",
                    banner.trim()
                )));
            }

            async fn send_cmd(stream: &mut TcpStream, cmd: &str) -> Result<String, MailSendError> {
                stream
                    .write_all(cmd.as_bytes())
                    .await
                    .map_err(|e| MailSendError::Transient {
                        message: e.to_string(),
                        retry_after_secs: None,
                    })?;
                let mut b = [0u8; 1024];
                let n = stream
                    .read(&mut b)
                    .await
                    .map_err(|e| MailSendError::Transient {
                        message: e.to_string(),
                        retry_after_secs: None,
                    })?;
                let res = String::from_utf8_lossy(&b[..n]).to_string();
                if res.starts_with('4') {
                    return Err(MailSendError::Transient {
                        message: format!("SMTP sementara error: {}", res.trim()),
                        retry_after_secs: None,
                    });
                }
                if res.starts_with('5') {
                    return Err(MailSendError::Permanent(format!(
                        "SMTP permanen error: {}",
                        res.trim()
                    )));
                }
                Ok(res)
            }

            send_cmd(&mut stream, "HELO localhost\r\n").await?;

            if let (Some(ref u), Some(ref p)) = (&self.user, &self.pass) {
                if !u.is_empty() && !p.is_empty() {
                    send_cmd(&mut stream, "AUTH LOGIN\r\n").await?;
                    send_cmd(
                        &mut stream,
                        &format!("{}\r\n", B64_STD.encode(u.as_bytes())),
                    )
                    .await?;
                    send_cmd(
                        &mut stream,
                        &format!("{}\r\n", B64_STD.encode(p.as_bytes())),
                    )
                    .await?;
                }
            }

            send_cmd(
                &mut stream,
                &format!("MAIL FROM:<{}>\r\n", self.sender_header),
            )
            .await?;
            send_cmd(&mut stream, &format!("RCPT TO:<{}>\r\n", payload.to_email)).await?;
            send_cmd(&mut stream, "DATA\r\n").await?;

            let raw_email =
                if let (Some(b64), Some(cid)) = (&payload.inline_png_b64, &payload.inline_cid) {
                    let boundary = "----=_Part_UPITRA_VOUCHER_2026";
                    format!(
                        "From: {from}\r\n\
                     To: <{to}>\r\n\
                     Subject: {subj}\r\n\
                     MIME-Version: 1.0\r\n\
                     Content-Type: multipart/related; boundary=\"{b}\"\r\n\
                     \r\n\
                     --{b}\r\n\
                     Content-Type: text/html; charset=UTF-8\r\n\
                     Content-Transfer-Encoding: 8bit\r\n\
                     \r\n\
                     {html}\r\n\
                     \r\n\
                     --{b}\r\n\
                     Content-Type: image/png; name=\"qr-voucher.png\"\r\n\
                     Content-Transfer-Encoding: base64\r\n\
                     Content-ID: <{cid}>\r\n\
                     Content-Disposition: inline; filename=\"qr-voucher.png\"\r\n\
                     \r\n\
                     {png}\r\n\
                     \r\n\
                     --{b}--\r\n\
                     .\r\n",
                        from = self.sender_header,
                        to = payload.to_email,
                        subj = payload.subject,
                        b = boundary,
                        html = payload.html_body,
                        cid = cid,
                        png = b64,
                    )
                } else {
                    format!(
                        "From: {from}\r\n\
                     To: <{to}>\r\n\
                     Subject: {subj}\r\n\
                     MIME-Version: 1.0\r\n\
                     Content-Type: text/plain; charset=UTF-8\r\n\
                     \r\n\
                     {txt}\r\n\
                     .\r\n",
                        from = self.sender_header,
                        to = payload.to_email,
                        subj = payload.subject,
                        txt = payload.text_body,
                    )
                };

            stream
                .write_all(raw_email.as_bytes())
                .await
                .map_err(|e| MailSendError::Transient {
                    message: e.to_string(),
                    retry_after_secs: None,
                })?;
            let n = stream
                .read(&mut buf)
                .await
                .map_err(|e| MailSendError::Transient {
                    message: e.to_string(),
                    retry_after_secs: None,
                })?;
            let data_res = String::from_utf8_lossy(&buf[..n]);
            if data_res.starts_with('4') {
                return Err(MailSendError::Transient {
                    message: format!("SMTP DATA sementara gagal: {}", data_res.trim()),
                    retry_after_secs: None,
                });
            }
            if data_res.starts_with('5') {
                return Err(MailSendError::Permanent(format!(
                    "SMTP DATA ditolak: {}",
                    data_res.trim()
                )));
            }
            let _ = send_cmd(&mut stream, "QUIT\r\n").await;

            Ok(MailSendOutcome {
                provider: "smtp".to_string(),
                graph_request_id: None,
                accepted_note: "Diterima server SMTP lokal (Mailpit)".to_string(),
            })
        })
    }
}

pub fn build_mail_provider(cfg: &Config) -> Result<Arc<dyn MailProvider>, String> {
    if cfg.is_mock_mail_mode() {
        return Ok(Arc::new(DryRunMailProvider {
            dry_run_log: cfg.mail_dry_run_log,
        }));
    }

    cfg.validate_mail_config()?;

    match cfg.mail_provider.as_str() {
        "dry_run" => Ok(Arc::new(DryRunMailProvider {
            dry_run_log: cfg.mail_dry_run_log,
        })),
        "graph" => {
            let graph_cfg = GraphConfig {
                tenant_id: cfg.graph_tenant_id.clone().unwrap_or_default(),
                client_id: cfg.graph_client_id.clone().unwrap_or_default(),
                client_secret: cfg.graph_client_secret.clone().unwrap_or_default(),
                sender_email: cfg.mail_sender.clone().unwrap_or_default(),
                sender_name: cfg.mail_sender_name.clone(),
                save_to_sent_items: cfg.mail_save_to_sent_items,
                token_url_override: None,
                graph_base_url_override: None,
            };
            let provider = GraphMailProvider::new(graph_cfg)?;
            Ok(Arc::new(provider))
        }
        "smtp" => Ok(Arc::new(SmtpLocalMailProvider {
            host: cfg
                .smtp_host
                .clone()
                .unwrap_or_else(|| "localhost".to_string()),
            port: cfg.smtp_port,
            sender_header: cfg
                .mail_sender
                .clone()
                .unwrap_or_else(|| "voucher@upitra.local".to_string()),
            user: cfg.smtp_user.clone(),
            pass: cfg.smtp_pass.clone(),
        })),
        other => Err(format!("MAIL_PROVIDER '{}' tidak valid", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_dry_run_provider_never_errors_and_masks_note() {
        let prov = DryRunMailProvider { dry_run_log: false };
        let payload = MailPayload {
            to_email: "dosen@upitra.ac.id".into(),
            to_name: Some("Dosen".into()),
            subject: "Tes Dry Run".into(),
            html_body: "<p>Test</p>".into(),
            text_body: "Test".into(),
            inline_png_b64: None,
            inline_cid: None,
        };
        let out = prov.send(&payload).await.expect("dry_run selalu sukses");
        assert_eq!(out.provider, "dry_run");
        assert!(out.graph_request_id.unwrap().starts_with("dry-run-"));
    }

    #[tokio::test]
    async fn test_smtp_provider_blocks_non_localhost_at_runtime() {
        let prov = SmtpLocalMailProvider {
            host: "smtp.gmail.com".into(),
            port: 587,
            sender_header: "voucher@upitra.ac.id".into(),
            user: None,
            pass: None,
        };
        let payload = MailPayload {
            to_email: "dosen@upitra.ac.id".into(),
            to_name: None,
            subject: "Tes".into(),
            html_body: "".into(),
            text_body: "Tes".into(),
            inline_png_b64: None,
            inline_cid: None,
        };
        let err = prov.send(&payload).await.unwrap_err();
        assert!(err.is_permanent());
        assert!(err.message().contains("host lokal"));
    }

    #[tokio::test]
    async fn test_smtp_provider_sends_message_to_local_server() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind smtp");
        let addr = listener.local_addr().expect("alamat smtp");

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.expect("terima koneksi");
            let (read_half, mut write_half) = sock.into_split();
            let mut reader = BufReader::new(read_half);
            write_half
                .write_all(b"220 mailpit ESMTP\r\n")
                .await
                .expect("banner");

            let mut captured = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.expect("baca perintah") == 0 {
                    break;
                }
                let upper = line.trim_end().to_ascii_uppercase();
                if upper.starts_with("HELO") || upper.starts_with("EHLO") {
                    write_half.write_all(b"250 mailpit\r\n").await.expect("helo");
                } else if upper.starts_with("MAIL FROM") || upper.starts_with("RCPT TO") {
                    write_half.write_all(b"250 OK\r\n").await.expect("rcpt");
                } else if upper.starts_with("DATA") {
                    write_half
                        .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                        .await
                        .expect("data");
                    loop {
                        let mut data_line = String::new();
                        if reader.read_line(&mut data_line).await.expect("baca body") == 0 {
                            break;
                        }
                        if data_line == ".\r\n" {
                            break;
                        }
                        captured.push_str(&data_line);
                    }
                    write_half.write_all(b"250 Queued\r\n").await.expect("queued");
                } else if upper.starts_with("QUIT") {
                    write_half.write_all(b"221 Bye\r\n").await.expect("quit");
                    break;
                } else {
                    write_half.write_all(b"250 OK\r\n").await.expect("ok");
                }
            }
            captured
        });

        let prov = SmtpLocalMailProvider {
            host: addr.ip().to_string(),
            port: addr.port(),
            sender_header: "voucher@upitra.local".into(),
            user: None,
            pass: None,
        };
        let payload = MailPayload {
            to_email: "dosen@upitra.ac.id".into(),
            to_name: None,
            subject: "Tes SMTP Lokal".into(),
            html_body: "<p>Halo Mailpit</p>".into(),
            text_body: "Halo Mailpit".into(),
            inline_png_b64: None,
            inline_cid: None,
        };

        let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), prov.send(&payload))
            .await
            .expect("SMTP tidak boleh menggantung")
            .expect("pengiriman SMTP harus sukses");
        assert_eq!(outcome.provider, "smtp");

        let captured = server.await.expect("server SMTP tiruan gagal");
        assert!(captured.contains("Subject: Tes SMTP Lokal"), "{captured}");
        assert!(captured.contains("To: <dosen@upitra.ac.id>"), "{captured}");
        assert!(captured.contains("Halo Mailpit"), "{captured}");
    }
}
