use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

const DEFAULT_SIMPEG_TIMEOUT_SECS: u64 = 10;
const DEFAULT_SIMPEG_CONNECT_TIMEOUT_SECS: u64 = 5;
const DEFAULT_SIMPEG_RETRY_COUNT: u32 = 1;
const RETRY_DELAY_MS: u64 = 300;
const VOUCHER_HARIAN_PATH: &str = "/api/integration/canteen/voucher-harian?only_eligible=true";
const VOUCHER_HARIAN_ALL_PATH: &str = "/api/integration/canteen/voucher-harian";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct SimpegVoucherHarianResponse {
    pub success: bool,
    pub data: Option<SimpegVoucherHarianData>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct SimpegVoucherHarianData {
    #[serde(default)]
    pub tanggal: String,
    #[serde(default)]
    pub synced_at: Option<String>,
    pub config: SimpegVoucherConfig,
    pub summary: SimpegVoucherSummary,
    #[serde(default)]
    pub items: Vec<SimpegVoucherItem>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct SimpegVoucherConfig {
    pub aktif: bool,
    #[serde(default)]
    pub jam_batas_masuk: Option<String>,
    #[serde(default)]
    pub nominal_per_hari: i32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct SimpegVoucherSummary {
    #[serde(default)]
    pub total_pegawai: usize,
    #[serde(default)]
    pub eligible_voucher: usize,
    #[serde(default)]
    pub terlambat: usize,
    #[serde(default)]
    pub belum_hadir_atau_izin: usize,
    #[serde(default)]
    pub total_nominal_eligible: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct SimpegVoucherItem {
    pub karyawan_id: i64,
    pub nama_lengkap: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub nidn: Option<String>,
    #[serde(default)]
    pub nik: Option<String>,
    #[serde(default)]
    pub tipe_karyawan: Option<String>,
    #[serde(default)]
    pub status_keaktifan: Option<String>,
    #[serde(default)]
    pub jam_masuk: Option<String>,
    #[serde(default)]
    pub status_presensi: Option<String>,
    #[serde(default)]
    pub keterlambatan_menit: Option<i32>,
    #[serde(default)]
    pub dapat_voucher: bool,
    #[serde(default)]
    pub nominal_voucher: i32,
    #[serde(default)]
    pub alasan: Option<String>,
}

pub struct SimpegClient {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    timeout_secs: u64,
    retry_count: u32,
}

impl SimpegClient {
    pub fn new(base_url: &str, api_key: &str) -> Result<Self, String> {
        Self::with_options(
            base_url,
            api_key,
            DEFAULT_SIMPEG_TIMEOUT_SECS,
            DEFAULT_SIMPEG_RETRY_COUNT,
        )
    }

    pub fn from_config(cfg: &crate::config::Config) -> Result<Self, String> {
        Self::with_options(
            &cfg.simpeg_base_url,
            &cfg.simpeg_api_key,
            cfg.simpeg_timeout_secs,
            cfg.simpeg_retry_count,
        )
    }

    pub fn with_options(
        base_url: &str,
        api_key: &str,
        timeout_secs: u64,
        retry_count: u32,
    ) -> Result<Self, String> {
        let base_url = base_url.trim().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err("SIMPEG_BASE_URL belum diatur".to_string());
        }

        let parsed = reqwest::Url::parse(&base_url)
            .map_err(|e| format!("SIMPEG_BASE_URL tidak valid: {}", e))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("SIMPEG_BASE_URL harus memakai skema http atau https".to_string());
        }

        let api_key = api_key.trim().to_string();
        if api_key.is_empty() {
            return Err("SIMPEG_API_KEY belum diatur".to_string());
        }

        let timeout_secs = timeout_secs.clamp(1, 120);
        let connect_timeout_secs = timeout_secs.min(DEFAULT_SIMPEG_CONNECT_TIMEOUT_SECS);
        let retry_count = retry_count.min(5);

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .connect_timeout(Duration::from_secs(connect_timeout_secs))
            .build()
            .map_err(|e| format!("Gagal membuat HTTP client SIMPEG: {}", e))?;

        Ok(Self {
            http,
            base_url,
            api_key,
            timeout_secs,
            retry_count,
        })
    }

    async fn get_body_with_retry(&self, path: &str) -> Result<String, String> {
        let url = format!("{}{}", self.base_url, path);
        let max_attempts = self.retry_count.saturating_add(1);
        let mut last_err = String::new();

        for attempt in 1..=max_attempts {
            let send_res = self
                .http
                .get(&url)
                .header("X-API-Key", &self.api_key)
                .send()
                .await;

            let response = match send_res {
                Ok(resp) => resp,
                Err(e) => {
                    let msg = if e.is_timeout() {
                        format!(
                            "Timeout menghubungi SIMPEG setelah {} detik",
                            self.timeout_secs
                        )
                    } else if e.is_connect() {
                        format!("Tidak dapat terhubung ke server SIMPEG ({}): {}", url, e)
                    } else {
                        format!("Gagal menghubungi SIMPEG: {}", e)
                    };
                    last_err = msg;
                    if attempt < max_attempts {
                        tracing::warn!(
                            "SIMPEG request gagal (percobaan {}/{}): {}. Mencoba ulang...",
                            attempt,
                            max_attempts,
                            last_err
                        );
                        tokio::time::sleep(Duration::from_millis(RETRY_DELAY_MS)).await;
                        continue;
                    }
                    return Err(last_err);
                }
            };

            let status = response.status();
            let body = response
                .text()
                .await
                .map_err(|e| format!("Gagal membaca respons SIMPEG: {}", e))?;

            if status.is_success() {
                return Ok(body);
            }

            let detail = extract_http_error_detail(&body);
            let msg = match status.as_u16() {
                401 | 403 => format!(
                    "Autentikasi SIMPEG ditolak (HTTP {}): periksa SIMPEG_API_KEY{}",
                    status.as_u16(),
                    detail
                ),
                404 => format!(
                    "Endpoint SIMPEG tidak ditemukan (HTTP 404) di {}{}",
                    url, detail
                ),
                code if status.is_server_error() => {
                    format!("Server SIMPEG mengalami error (HTTP {}){}", code, detail)
                }
                code => format!("SIMPEG membalas HTTP {}{}", code, detail),
            };

            last_err = msg;
            if status.is_server_error() && attempt < max_attempts {
                tracing::warn!(
                    "SIMPEG HTTP 5xx (percobaan {}/{}): {}. Mencoba ulang...",
                    attempt,
                    max_attempts,
                    last_err
                );
                tokio::time::sleep(Duration::from_millis(RETRY_DELAY_MS)).await;
                continue;
            }
            return Err(last_err);
        }

        Err(last_err)
    }

    pub async fn get_voucher_harian(&self) -> Result<SimpegVoucherHarianData, String> {
        let body = self.get_body_with_retry(VOUCHER_HARIAN_PATH).await?;
        parse_voucher_harian(&body)
    }

    /// Mengambil seluruh daftar pegawai hari ini dari SIMPEG (termasuk yang skipped/terlambat)
    /// agar `--simpeg-preview` dapat menampilkan siapa yang eligible dan siapa yang di-skip beserta alasannya.
    pub async fn get_voucher_harian_all(&self) -> Result<SimpegVoucherHarianData, String> {
        let body = self.get_body_with_retry(VOUCHER_HARIAN_ALL_PATH).await?;
        parse_voucher_harian(&body)
    }

    pub async fn ping(&self) -> Result<Value, String> {
        let body = self.get_body_with_retry(VOUCHER_HARIAN_PATH).await?;
        serde_json::from_str::<Value>(&body)
            .map_err(|e| format!("Respons ping SIMPEG bukan JSON valid: {}", e))
    }
}

fn truncate_body(body: &str, max_chars: usize) -> String {
    let trimmed = body.trim();
    let mut output: String = trimmed.chars().take(max_chars).collect();
    if trimmed.chars().count() > max_chars {
        output.push_str("...");
    }
    output
}

fn extract_http_error_detail(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        for key in ["error", "message", "detail"] {
            if let Some(msg) = val.get(key).and_then(|v| v.as_str()).map(str::trim) {
                if !msg.is_empty() {
                    return format!(" - {}", truncate_body(msg, 200));
                }
            }
        }
    }
    format!(" - {}", truncate_body(trimmed, 200))
}

pub fn parse_voucher_harian(body: &str) -> Result<SimpegVoucherHarianData, String> {
    let parsed: SimpegVoucherHarianResponse = serde_json::from_str(body)
        .map_err(|e| format!("Respons SIMPEG bukan format voucher-harian yang valid: {}", e))?;

    if !parsed.success {
        let msg = parsed
            .error
            .or(parsed.message)
            .unwrap_or_else(|| "SIMPEG mengembalikan success=false".to_string());
        return Err(format!("API SIMPEG gagal: {}", msg));
    }

    parsed
        .data
        .ok_or_else(|| "Respons SIMPEG tidak memiliki field 'data'".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parses_verified_simpeg_voucher_harian_payload() {
        let body = r#"{
            "success": true,
            "data": {
                "tanggal": "2026-12-11",
                "synced_at": "2026-12-11T08:26:23.335423100+00:00",
                "config": {
                    "aktif": true,
                    "jam_batas_masuk": "08:00:00",
                    "nominal_per_hari": 5000
                },
                "summary": {
                    "total_pegawai": 64,
                    "eligible_voucher": 1,
                    "terlambat": 1,
                    "belum_hadir_atau_izin": 62,
                    "total_nominal_eligible": 5000
                },
                "items": [
                    {
                        "karyawan_id": 1,
                        "nama_lengkap": "Endang Anggiratih, S.T., M.Cs",
                        "email": "endang.anggiratih@upitra.ac.id",
                        "nidn": "0608048602",
                        "nik": "202208020063",
                        "tipe_karyawan": "DOSEN",
                        "status_keaktifan": "AKTIF",
                        "jam_masuk": "09:27:52.749195",
                        "status_presensi": "TERLAMBAT",
                        "keterlambatan_menit": 87,
                        "dapat_voucher": false,
                        "nominal_voucher": 0,
                        "alasan": "Terlambat (+87 menit lewat 08:00 WIB)"
                    },
                    {
                        "karyawan_id": 2,
                        "nama_lengkap": "Siti Aminah",
                        "email": null,
                        "nidn": null,
                        "nik": null,
                        "tipe_karyawan": "TENDIK",
                        "status_keaktifan": "AKTIF",
                        "jam_masuk": null,
                        "status_presensi": "BELUM_HADIR",
                        "keterlambatan_menit": null,
                        "dapat_voucher": false,
                        "nominal_voucher": 0,
                        "alasan": "Belum absen masuk"
                    }
                ]
            }
        }"#;

        let data = parse_voucher_harian(body).expect("Payload SIMPEG asli harus ter-parse");
        assert_eq!(data.tanggal, "2026-12-11");
        assert!(data.config.aktif);
        assert_eq!(data.config.nominal_per_hari, 5000);
        assert_eq!(data.summary.total_pegawai, 64);
        assert_eq!(data.items.len(), 2);

        let first = &data.items[0];
        assert_eq!(first.nik.as_deref(), Some("202208020063"));
        assert!(!first.dapat_voucher);
        assert_eq!(
            first.alasan.as_deref(),
            Some("Terlambat (+87 menit lewat 08:00 WIB)")
        );

        let second = &data.items[1];
        assert!(second.nik.is_none());
        assert!(second.nidn.is_none());
        assert!(second.jam_masuk.is_none());
        assert!(second.email.is_none());
    }

    #[test]
    fn rejects_invalid_or_unsuccessful_payload() {
        assert!(parse_voucher_harian("bukan json").is_err());
        assert!(
            parse_voucher_harian(r#"{"success": false, "error": "API key salah"}"#)
                .unwrap_err()
                .contains("API key salah")
        );
        assert!(parse_voucher_harian(r#"{"success": true, "data": null}"#).is_err());
    }

    #[test]
    fn client_rejects_empty_api_key_and_invalid_url() {
        assert!(SimpegClient::new("http://127.0.0.1:5000", "").is_err());
        assert!(SimpegClient::new("ftp://127.0.0.1:5000", "key").is_err());
    }

    #[tokio::test]
    async fn client_sends_api_key_retries_once_on_500_and_supports_ping() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("gagal bind mock server");
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();

        let server = tokio::spawn(async move {
            // 1) 500 Internal Server Error -> memicu retry 1x
            // 2) 200 OK untuk retry get_voucher_harian
            // 3) 200 OK untuk ping()
            for step in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                hits_srv.fetch_add(1, Ordering::SeqCst);

                let mut buf = [0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    req.starts_with("GET /api/integration/canteen/voucher-harian?only_eligible=true "),
                    "Path harus sesuai endpoint baru, didapat: {}",
                    req
                );
                assert!(
                    req.to_ascii_lowercase()
                        .contains("x-api-key: simpeg-canteen-upitra-2026"),
                    "Header X-API-Key harus terkirim"
                );

                let (status_line, json) = if step == 0 {
                    ("HTTP/1.1 500 Internal Server Error", r#"{"error":"temporary error"}"#)
                } else {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{
                            "success": true,
                            "data": {
                                "tanggal": "2026-12-11",
                                "synced_at": "2026-12-11T08:26:23+00:00",
                                "config": {"aktif": true, "jam_batas_masuk": "08:00:00", "nominal_per_hari": 5000},
                                "summary": {"total_pegawai": 1, "eligible_voucher": 1, "terlambat": 0, "belum_hadir_atau_izin": 0, "total_nominal_eligible": 5000},
                                "items": [{
                                    "karyawan_id": 10,
                                    "nama_lengkap": "Budi Santoso",
                                    "email": "budi@upitra.ac.id",
                                    "nidn": null,
                                    "nik": "198001012005011001",
                                    "tipe_karyawan": "TENDIK",
                                    "status_keaktifan": "AKTIF",
                                    "jam_masuk": "07:45:00",
                                    "status_presensi": "HADIR",
                                    "keterlambatan_menit": 0,
                                    "dapat_voucher": true,
                                    "nominal_voucher": 5000,
                                    "alasan": "Hadir tepat waktu"
                                }]
                            }
                        }"#,
                    )
                };

                let resp = format!(
                    "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json.len(),
                    json
                );
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let client = SimpegClient::with_options(
            &format!("http://{}", addr),
            "simpeg-canteen-upitra-2026",
            10,
            1,
        )
        .expect("client harus valid");

        let data = client
            .get_voucher_harian()
            .await
            .expect("retry 1x harus berhasil");
        assert_eq!(data.items.len(), 1);
        assert!(data.items[0].dapat_voucher);
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        let ping_json = client.ping().await.expect("ping harus berhasil");
        assert_eq!(ping_json["success"], true);
        assert_eq!(hits.load(Ordering::SeqCst), 3);

        server.await.unwrap();
    }

    #[tokio::test]
    async fn client_does_not_retry_on_401_and_returns_clear_error() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("gagal bind mock server");
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let body = r#"{"error":"Invalid X-API-Key"}"#;
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let client = SimpegClient::with_options(&format!("http://{}", addr), "wrong-key", 10, 1)
            .expect("client harus valid");
        let err = client.get_voucher_harian().await.unwrap_err();
        assert!(err.contains("HTTP 401"));
        assert!(err.contains("Invalid X-API-Key"));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        server.await.unwrap();
    }

    #[tokio::test]
    async fn client_get_voucher_harian_all_fetches_eligible_and_skipped_items() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("gagal bind mock server");
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(
                req.starts_with("GET /api/integration/canteen/voucher-harian "),
                "Preview path tidak boleh menyertakan ?only_eligible=true: {}",
                req
            );
            let body = r#"{
                "success": true,
                "data": {
                    "config": { "aktif": true, "nominal_per_hari": 5000, "jam_batas_masuk": "08:00:00" },
                    "summary": { "total_pegawai": 2, "eligible_voucher": 1, "terlambat": 1, "belum_hadir_atau_izin": 0 },
                    "items": [
                        {
                            "karyawan_id": 1, "nama_lengkap": "Dosen Tepat", "email": "dosen@upitra.ac.id",
                            "nik": "202208020063", "dapat_voucher": true, "nominal_voucher": 5000,
                            "status_presensi": "HADIR", "alasan": "Hadir tepat waktu"
                        },
                        {
                            "karyawan_id": 2, "nama_lengkap": "Tendik Telat", "email": "tendik@upitra.ac.id",
                            "nik": "198001012005011001", "dapat_voucher": false, "nominal_voucher": 0,
                            "status_presensi": "TERLAMBAT", "alasan": "Terlambat"
                        }
                    ]
                }
            }"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let client = SimpegClient::with_options(
            &format!("http://{}", addr),
            "simpeg-canteen-upitra-2026",
            10,
            0,
        )
        .unwrap();
        let data = client.get_voucher_harian_all().await.unwrap();
        assert_eq!(data.items.len(), 2);
        assert!(data.items[0].dapat_voucher);
        assert!(!data.items[1].dapat_voucher);
        assert_eq!(data.items[1].alasan.as_deref(), Some("Terlambat"));

        server.await.unwrap();
    }
}
