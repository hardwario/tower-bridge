//! DNS-SD over mDNS: the API server announces itself as `_tower-bridge._tcp`,
//! named by the computer's host name, with its version in the TXT record,
//! and the app looks for such servers.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo, instance_name_unescaped};
use serde::Serialize;

const SERVICE_TYPE: &str = "_tower-bridge._tcp.local.";

/// Announces the API server for as long as it lives.
pub struct Announcer {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Announcer {
    pub fn new(port: u16, version: &str) -> Result<Self, mdns_sd::Error> {
        let name = host_name();
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &name,
            &format!("{name}.local."),
            "",
            port,
            [("version", version)].as_slice(),
        )?
        .enable_addr_auto();
        let fullname = info.get_fullname().to_owned();
        let daemon = ServiceDaemon::new()?;
        if let Err(e) = daemon.register(info) {
            let _ = daemon.shutdown();
            return Err(e);
        }
        Ok(Self { daemon, fullname })
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        // Waiting for the goodbye packet lets other computers drop the entry at once.
        if let Ok(done) = self.daemon.unregister(&self.fullname) {
            let _ = done.recv_timeout(Duration::from_secs(1));
        }
        let _ = self.daemon.shutdown();
    }
}

fn host_name() -> String {
    let name = hostname::get().ok().and_then(|h| h.into_string().ok());
    // macOS may report "name.local", which would become "name.local.local.".
    match name.as_deref().map(|n| n.trim_end_matches(".local")) {
        Some(n) if !n.is_empty() => n.to_owned(),
        _ => "tower-bridge".to_owned(),
    }
}

/// An API server announced on the network.
#[derive(Debug, Serialize)]
pub struct FoundBridge {
    pub name: String,
    /// IPv4 address and port, as the remote bridge setting takes it.
    pub address: String,
    pub version: String,
}

/// Listen for announced API servers for `wait`; sorted by name.
pub fn browse(wait: Duration) -> Result<Vec<FoundBridge>, String> {
    let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let events = match daemon.browse(SERVICE_TYPE) {
        Ok(events) => events,
        Err(e) => {
            let _ = daemon.shutdown();
            return Err(e.to_string());
        }
    };
    let end = Instant::now() + wait;
    let mut found = BTreeMap::new();
    while let Ok(event) = events.recv_deadline(end) {
        let ServiceEvent::ServiceResolved(service) = event else {
            continue;
        };
        let ip = service
            .get_addresses()
            .iter()
            .filter_map(|ip| match ip.to_ip_addr() {
                IpAddr::V4(ip) if !ip.is_link_local() => Some(ip),
                _ => None,
            })
            .min();
        if let Some(ip) = ip {
            let name = instance_name_unescaped(&service.fullname);
            let bridge = FoundBridge {
                name: name.clone(),
                address: format!("{ip}:{}", service.port),
                version: service
                    .get_property_val_str("version")
                    .unwrap_or_default()
                    .to_owned(),
            };
            found.insert(name, bridge);
        }
    }
    let _ = daemon.shutdown();
    Ok(found.into_values().collect())
}
