//! Which addresses the server may call for a visitor. Without this, a custom provider could point
//! the server at machines only it can reach.
use std::net::IpAddr;

pub fn public(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_multicast()
                || a.is_broadcast()
                || a.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] >= 240)
        }
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4() {
                return public(&IpAddr::V4(v4));
            }
            let s = a.segments();
            // 64:ff9b::/96 and 2002::/16 carry an IPv4 address inside.
            !(a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || s[0] & 0xfe00 == 0xfc00
                || s[0] & 0xffc0 == 0xfe80
                || (s[0] == 0x64 && s[1] == 0xff9b)
                || s[0] == 0x2002)
        }
    }
}

/// The host of an https address, or why the address is refused.
pub fn host(url: &str) -> Result<String, String> {
    let rest = url.strip_prefix("https://").ok_or("The base URL must start with https://.")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.contains('@') {
        return Err("The base URL must not contain a user name.".into());
    }
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty()
        || name == "localhost"
        || name.ends_with(".localhost")
        || name.ends_with(".internal")
        || name.ends_with(".local")
    {
        return Err("This address is not on the public internet. Add it under Local AI instead.".into());
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_pass() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "64:ff9b::7f00:1",
        ] {
            assert!(!public(&ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "104.18.7.192", "2606:4700::1111"] {
            assert!(public(&ip.parse().unwrap()), "{ip}");
        }
    }
    #[test]
    fn hosts_are_read_the_way_a_browser_reads_them() {
        assert_eq!(host("https://API.Example.com:443/v1").unwrap(), "api.example.com");
        assert_eq!(host("https://[2606:4700::1111]/v1").unwrap(), "2606:4700::1111");
        for bad in ["http://a.b", "https://a@127.0.0.1/", "https://localhost/v1", "https://", "https://x.internal"] {
            assert!(host(bad).is_err(), "{bad}");
        }
    }
}
