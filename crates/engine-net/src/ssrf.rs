//! Zero-dependency SSRF / Private-Network IP guard inspired by Obscura's `obscura-ssrf`.
//! Blocks loopback, RFC1918 private ranges, link-local / cloud metadata (`169.254.169.254`),
//! CGNAT (`100.64.0.0/10`), and IPv4-in-IPv6 tunnel encodings (mapped, compatible, NAT64, 6to4, Teredo).

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use url::Url;

/// Returns `true` when `ip` points to loopback, LAN/private, link-local, metadata, or reserved space.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || o[0] == 0
                // 100.64.0.0/10 CGNAT / RFC6598 (e.g. cloud metadata 100.100.100.200)
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                // 198.18.0.0/15 benchmarking / RFC2544
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                // 192.88.99.0/24 6to4 relay anycast
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                // 192.0.0.0/24 special-purpose (keep PCP anycast .9 / .10)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0 && o[3] != 9 && o[3] != 10)
                // 240.0.0.0/4 reserved
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
            {
                return true;
            }
            if let Some(v4) = v6.to_ipv4_mapped().or_else(|| v6.to_ipv4()) {
                return is_forbidden_ip(IpAddr::V4(v4));
            }
            let s = v6.segments();
            // NAT64 well-known prefix 64:ff9b::/96 (RFC 6052)
            if s[0] == 0x64
                && s[1] == 0xff9b
                && s[2] == 0
                && s[3] == 0
                && s[4] == 0
                && s[5] == 0
            {
                return is_forbidden_ip(IpAddr::V4(Ipv4Addr::new(
                    (s[6] >> 8) as u8,
                    s[6] as u8,
                    (s[7] >> 8) as u8,
                    s[7] as u8,
                )));
            }
            // 6to4 2002::/16
            if s[0] == 0x2002 {
                return is_forbidden_ip(IpAddr::V4(Ipv4Addr::new(
                    (s[1] >> 8) as u8,
                    s[1] as u8,
                    (s[2] >> 8) as u8,
                    s[2] as u8,
                )));
            }
            // Teredo 2001:0::/32
            if s[0] == 0x2001 && s[1] == 0 {
                let server = Ipv4Addr::new(
                    (s[2] >> 8) as u8,
                    s[2] as u8,
                    (s[3] >> 8) as u8,
                    s[3] as u8,
                );
                let client = Ipv4Addr::new(
                    !(s[6] >> 8) as u8,
                    !s[6] as u8,
                    !(s[7] >> 8) as u8,
                    !s[7] as u8,
                );
                return is_forbidden_ip(IpAddr::V4(server)) || is_forbidden_ip(IpAddr::V4(client));
            }
            // Discard-only, local-use NAT64, documentation prefixes
            (s[0] == 0x100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
                || (s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1)
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x3fff && (s[1] & 0xf000) == 0)
        }
    }
}

/// Validates a URL against private/internal/metadata targets at both literal-host and DNS-resolution time.
pub fn validate_public_url(url: &Url) -> Result<(), String> {
    let Some(host) = url.host_str() else {
        return Err("URL missing host".to_string());
    };
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
        return Err(format!("Private network blocked: '{host}' is a local hostname"));
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(format!("Private network blocked: {ip}"));
        }
        return Ok(());
    }
    let port = url.port_or_known_default().unwrap_or(80);
    if let Ok(addrs) = (host, port).to_socket_addrs() {
        for sa in addrs {
            if is_forbidden_ip(sa.ip()) {
                return Err(format!(
                    "Private network blocked: '{host}' resolves to forbidden address {}",
                    sa.ip()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_metadata_and_ipv6_mapped_ips() {
        assert!(is_forbidden_ip("127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_ip("192.168.1.1".parse().unwrap()));
        assert!(is_forbidden_ip("10.0.0.5".parse().unwrap()));
        assert!(is_forbidden_ip("100.100.100.200".parse().unwrap()));
        assert!(is_forbidden_ip("::1".parse().unwrap()));
        assert!(is_forbidden_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("::ffff:169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_ip("64:ff9b::127.0.0.1".parse().unwrap()));
        assert!(!is_forbidden_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_forbidden_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_forbidden_ip("93.184.216.34".parse().unwrap()));
    }

    #[test]
    fn blocks_localhost_urls() {
        let u = Url::parse("http://localhost:8080/admin").unwrap();
        assert!(validate_public_url(&u).is_err());
        let meta = Url::parse("http://169.254.169.254/latest/meta-data/").unwrap();
        assert!(validate_public_url(&meta).is_err());
    }
}
