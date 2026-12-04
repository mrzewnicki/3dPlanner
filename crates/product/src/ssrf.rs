//! SSRF protections: scheme allowlist, private/link-local/metadata IP blocks.

use crate::error::ProductError;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use url::Url;

pub const MAX_REDIRECTS: usize = 5;

/// Parse and validate a user-supplied product URL before any network I/O.
pub fn parse_public_url(raw: &str) -> Result<Url, ProductError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProductError::InvalidUrl("empty".into()));
    }
    let url = Url::parse(trimmed).map_err(|e| ProductError::InvalidUrl(e.to_string()))?;
    validate_url(&url)?;
    Ok(url)
}

pub fn validate_url(url: &Url) -> Result<(), ProductError> {
    match url.scheme() {
        "https" | "http" => {}
        other => {
            return Err(ProductError::Blocked(format!(
                "scheme `{other}` not allowed (https preferred)"
            )));
        }
    }

    if url.username() != "" || url.password().is_some() {
        return Err(ProductError::Blocked(
            "URLs with embedded credentials are not allowed".into(),
        ));
    }

    let host = url
        .host_str()
        .ok_or_else(|| ProductError::InvalidUrl("missing host".into()))?;

    let lower = host.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower == "metadata.google.internal"
    {
        return Err(ProductError::Blocked(format!("host `{host}` blocked")));
    }

    // Literal IP in host
    if let Ok(ip) = host.parse::<IpAddr>() {
        ensure_public_ip(ip)?;
    }

    Ok(())
}

pub fn ensure_public_ip(ip: IpAddr) -> Result<(), ProductError> {
    if is_blocked_ip(ip) {
        return Err(ProductError::Blocked(format!(
            "IP {ip} is not publicly routable"
        )));
    }
    Ok(())
}

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => is_blocked_v6(v6),
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        // CGNAT
        || matches!(ip.octets(), [100, 64..=127, ..])
        // Metadata / link-local cloud
        || ip.octets() == [169, 254, 169, 254]
        || matches!(ip.octets(), [169, 254, ..])
        // Benchmarking / documentation
        || matches!(ip.octets(), [198, 18..=19, ..])
        || matches!(ip.octets(), [198, 51, 100, _])
        || matches!(ip.octets(), [203, 0, 113, _])
        || matches!(ip.octets(), [0, ..])
}

fn is_blocked_v6(ip: Ipv6Addr) -> bool {
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        // IPv4-mapped
        || ip.to_ipv4_mapped().is_some_and(is_blocked_v4)
}

/// Resolve host and ensure every address is public (DNS rebinding guard).
pub async fn resolve_and_validate_host(url: &Url) -> Result<(), ProductError> {
    validate_url(url)?;
    let host = url
        .host_str()
        .ok_or_else(|| ProductError::InvalidUrl("missing host".into()))?;

    if host.parse::<IpAddr>().is_ok() {
        return Ok(());
    }

    let port = url.port_or_known_default().unwrap_or(443);
    let mut addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| ProductError::Fetch(format!("DNS lookup failed for {host}: {e}")))?;

    let mut any = false;
    while let Some(addr) = addrs.next() {
        any = true;
        ensure_public_ip(addr.ip())?;
    }
    if !any {
        return Err(ProductError::Fetch(format!("no addresses for host {host}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_localhost_and_metadata() {
        assert!(parse_public_url("http://127.0.0.1/x").is_err());
        assert!(parse_public_url("http://localhost/x").is_err());
        assert!(parse_public_url("http://169.254.169.254/latest").is_err());
        assert!(parse_public_url("http://10.0.0.5/").is_err());
        assert!(parse_public_url("ftp://example.com/").is_err());
    }

    #[test]
    fn allows_https_public_host() {
        let u = parse_public_url("https://example.com/product/1").unwrap();
        assert_eq!(u.scheme(), "https");
    }
}
