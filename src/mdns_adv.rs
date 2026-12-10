use std::net::Ipv4Addr;

use mdns_sd::{ServiceDaemon, ServiceInfo};

/// Advertise `_neardrop._tcp` so a phone can resolve `<hostname>.local`.
/// The device token is never put in the TXT record.
pub fn advertise(label: &str, ip: Option<Ipv4Addr>, port: u16) -> Result<ServiceDaemon, String> {
    let mdns = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let host = format!("{label}.local.");
    let addrs = ip.map(|ip| ip.to_string()).unwrap_or_default();
    let props = [("version", "1"), ("path", "/")];
    let info = ServiceInfo::new(
        "_neardrop._tcp.local.",
        &format!("NearDrop-{label}"),
        &host,
        &addrs,
        port,
        &props[..],
    )
    .map_err(|e| e.to_string())?
    .enable_addr_auto();
    mdns.register(info).map_err(|e| e.to_string())?;
    tracing::info!(host = %host, port, "mDNS service registered");
    Ok(mdns)
}
