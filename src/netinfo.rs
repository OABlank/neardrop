use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// True when a TCP peer is on loopback, RFC1918, link-local, CGNAT, or IPv6 ULA.
/// Public Internet addresses are refused so an accidental port-forward is not an open dropbox.
pub fn is_allowed_peer(ip: IpAddr, allow_public: bool) -> bool {
    if allow_public {
        return true;
    }
    match ip {
        IpAddr::V4(v) => {
            v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || is_cgnat(v)
                || v.is_unspecified()
        }
        IpAddr::V6(v) => {
            v.is_loopback()
                || is_ula(v)
                || is_v6_link_local(v)
                || v.is_unspecified()
                || v.to_ipv4_mapped()
                    .is_some_and(|v4| is_allowed_peer(IpAddr::V4(v4), false))
        }
    }
}

fn is_cgnat(v: Ipv4Addr) -> bool {
    let o = v.octets();
    o[0] == 100 && (64..128).contains(&o[1])
}

fn is_ula(v: Ipv6Addr) -> bool {
    (v.segments()[0] & 0xfe00) == 0xfc00
}

fn is_v6_link_local(v: Ipv6Addr) -> bool {
    (v.segments()[0] & 0xffc0) == 0xfe80
}

#[derive(Clone, Debug)]
pub struct LanIp {
    pub ip: Ipv4Addr,
    pub rank: u8,
}

pub fn lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut found = Vec::new();
    if let Ok(list) = local_ip_address::list_afinet_netifas() {
        for (_name, ip) in list {
            if let IpAddr::V4(v4) = ip {
                if usable_v4(v4) {
                    found.push(v4);
                }
            }
        }
    }
    found.sort_by_key(|ip| (rank(*ip), *ip));
    found.dedup();
    found
}

fn usable_v4(v: Ipv4Addr) -> bool {
    !v.is_loopback() && !v.is_unspecified() && !v.is_multicast() && !v.is_broadcast()
}

fn rank(v: Ipv4Addr) -> u8 {
    let o = v.octets();
    if o[0] == 192 && o[1] == 168 {
        0
    } else if o[0] == 10 {
        1
    } else if o[0] == 172 && (16..32).contains(&o[1]) {
        2
    } else if is_cgnat(v) {
        3
    } else if v.is_link_local() {
        5
    } else {
        4
    }
}

pub fn choose_ip(list: &[Ipv4Addr], preferred: Option<&str>) -> Option<Ipv4Addr> {
    if let Some(pref) = preferred {
        if let Ok(ip) = pref.parse::<Ipv4Addr>() {
            if list.contains(&ip) {
                return Some(ip);
            }
        }
    }
    list.first().copied()
}

pub fn primary_ipv4(preferred: Option<&str>) -> Option<Ipv4Addr> {
    choose_ip(&lan_ipv4s(), preferred)
}

pub fn computer_label() -> String {
    let raw = hostname::get()
        .ok()
        .and_then(|s| s.into_string().ok())
        .unwrap_or_else(|| "neardrop".to_string());
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if (c == '-' || c == ' ' || c == '_') && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "neardrop".to_string()
    } else {
        out
    }
}

pub fn pretty_name() -> String {
    hostname::get()
        .ok()
        .and_then(|s| s.into_string().ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NearDrop".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_policy() {
        assert!(is_allowed_peer("127.0.0.1".parse().unwrap(), false));
        assert!(is_allowed_peer("192.168.1.20".parse().unwrap(), false));
        assert!(is_allowed_peer("10.1.2.3".parse().unwrap(), false));
        assert!(is_allowed_peer("172.16.5.5".parse().unwrap(), false));
        assert!(is_allowed_peer("100.64.0.8".parse().unwrap(), false));
        assert!(is_allowed_peer("169.254.1.1".parse().unwrap(), false));
        assert!(!is_allowed_peer("8.8.8.8".parse().unwrap(), false));
        assert!(!is_allowed_peer("1.1.1.1".parse().unwrap(), false));
        assert!(is_allowed_peer("8.8.8.8".parse().unwrap(), true));
        assert!(is_allowed_peer("::1".parse().unwrap(), false));
        assert!(is_allowed_peer("fd00::1".parse().unwrap(), false));
        assert!(!is_allowed_peer(
            "2001:4860:4860::8888".parse().unwrap(),
            false
        ));
    }
}
