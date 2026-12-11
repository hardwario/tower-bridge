//! DNS-SD over mDNS: the API server announces itself as `_tower-bridge._tcp`,
//! named by the computer's host name, with its version in the TXT record.

use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceInfo};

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
