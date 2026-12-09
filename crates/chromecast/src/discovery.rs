// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: descubrimiento mDNS de dispositivos Google Cast (_googlecast._tcp).

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::error::{CastError, CastResult};

pub const GOOGLE_CAST_SERVICE_TYPE: &str = "_googlecast._tcp.local.";
pub const DEFAULT_CAST_PORT: u16 = 8009;

/// Dispositivo Google Cast / Android TV descubierto en la red local.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct CastDevice {
    pub id: String,
    pub name: String,
    pub model: String,
    pub host: IpAddr,
    pub port: u16,
}

impl CastDevice {
    pub fn socket_addr(&self) -> std::net::SocketAddr {
        std::net::SocketAddr::new(self.host, self.port)
    }
}

/// Descubre dispositivos Google Cast en la red local durante `timeout`.
pub fn discover_devices(timeout: Duration) -> CastResult<Vec<CastDevice>> {
    let daemon = ServiceDaemon::new().map_err(|err| CastError::Discovery(err.to_string()))?;
    let receiver = daemon
        .browse(GOOGLE_CAST_SERVICE_TYPE)
        .map_err(|err| CastError::Discovery(err.to_string()))?;

    let deadline = Instant::now() + timeout;
    let mut devices: BTreeMap<String, CastDevice> = BTreeMap::new();

    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        match receiver.recv_timeout(remaining) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                if let Some(device) = device_from_service_info(&info) {
                    devices.insert(device.id.clone(), device);
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }

    let _ = daemon.stop_browse(GOOGLE_CAST_SERVICE_TYPE);
    let _ = daemon.shutdown();

    let mut list: Vec<CastDevice> = devices.into_values().collect();
    list.sort_by_key(|a| a.name.to_lowercase());
    Ok(list)
}

fn device_from_service_info(info: &ServiceInfo) -> Option<CastDevice> {
    // Preferimos IPv4 para compatibilidad directa con la red local y el servidor HTTP.
    let host = pick_preferred_addr(info.get_addresses().iter().copied())?;
    let port = info.get_port();
    let props = info.get_properties();

    let friendly_name = props
        .get_property_val_str("fn")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            info.get_fullname()
                .split('.')
                .next()
                .unwrap_or("Chromecast")
                .to_owned()
        });

    let model = props
        .get_property_val_str("md")
        .unwrap_or("Google Cast")
        .to_owned();

    let id = props
        .get_property_val_str("id")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{host}:{port}"));

    Some(CastDevice {
        id,
        name: friendly_name,
        model,
        host,
        port,
    })
}

pub(crate) fn pick_preferred_addr(addrs: impl IntoIterator<Item = IpAddr>) -> Option<IpAddr> {
    let mut fallback_v6: Option<IpAddr> = None;
    for addr in addrs {
        match addr {
            IpAddr::V4(v4) if !v4.is_loopback() && v4 != Ipv4Addr::UNSPECIFIED => {
                return Some(IpAddr::V4(v4));
            }
            IpAddr::V6(v6) if !v6.is_loopback() && fallback_v6.is_none() => {
                fallback_v6 = Some(IpAddr::V6(v6));
            }
            _ => {}
        }
    }
    fallback_v6
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv6Addr;

    #[test]
    fn prefers_non_loopback_ipv4() {
        let addrs = [
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6("fe80::1".parse().expect("valid ipv6")),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)),
        ];
        assert_eq!(
            pick_preferred_addr(addrs),
            Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)))
        );
    }
}
