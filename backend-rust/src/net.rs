use axum::extract::{ConnectInfo, Extension};
use axum::http::HeaderMap;
use std::net::{IpAddr, SocketAddr};

/// Ekstraksi IP klien secara terpusat.
/// - Tidak pernah mempercayai `X-Forwarded-For` yang mudah dipalsukan.
/// - Bila `trust_proxy == false` (default aman): selalu pakai alamat socket TCP (`ConnectInfo`).
/// - Bila `trust_proxy == true`: baca `X-Real-IP` yang diisi reverse proxy tepercaya (harus IP valid),
///   jatuh ke alamat socket bila tidak ada/tidak valid.
pub fn extract_client_ip(
    headers: &HeaderMap,
    peer_addr: Option<SocketAddr>,
    trust_proxy: bool,
) -> String {
    if trust_proxy {
        if let Some(real_ip) = headers
            .get("x-real-ip")
            .and_then(|h| h.to_str().ok())
            .and_then(parse_canonical_ip)
        {
            return real_ip;
        }
    }

    if let Some(addr) = peer_addr {
        return addr.ip().to_string();
    }

    "127.0.0.1".to_string()
}

/// Ekstraktor praktis untuk handler Axum menggunakan `Option<Extension<ConnectInfo<SocketAddr>>>`.
/// `Extension` memakai `None` saat test unit `oneshot`, dan berisi IP socket asli saat server dijalankan
/// dengan `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn client_ip_from_ext(
    headers: &HeaderMap,
    connect_info: Option<&Extension<ConnectInfo<SocketAddr>>>,
    trust_proxy: bool,
) -> String {
    extract_client_ip(headers, connect_info.map(|c| c.0 .0), trust_proxy)
}

/// Normalisasi string IP menjadi format kanonik tanpa port (agar cocok dengan `inet` PostgreSQL).
pub fn parse_canonical_ip(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    if let Ok(sock) = trimmed.parse::<SocketAddr>() {
        return Some(sock.ip().to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn spoofed_x_forwarded_for_is_ignored_when_untrusted() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4, 5.6.7.8"));
        headers.insert("x-real-ip", HeaderValue::from_static("9.9.9.9"));

        let peer = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 42000));
        assert_eq!(extract_client_ip(&headers, peer, false), "10.0.0.5");
    }

    #[test]
    fn trusted_proxy_uses_x_real_ip_never_xff() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));
        headers.insert("x-real-ip", HeaderValue::from_static("203.0.113.45"));

        let peer = Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 5000));
        assert_eq!(extract_client_ip(&headers, peer, true), "203.0.113.45");
    }

    #[test]
    fn trusted_proxy_ignores_malformed_x_real_ip_and_falls_back_to_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", HeaderValue::from_static("bukan-ip, 1.1.1.1"));

        let peer = Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 8080));
        assert_eq!(extract_client_ip(&headers, peer, true), "::1");
    }
}
