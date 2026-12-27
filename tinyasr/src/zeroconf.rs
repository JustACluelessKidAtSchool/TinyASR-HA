//! Optional mDNS / Zeroconf advertisement for `_wyoming._tcp.local.`.

use std::collections::HashMap;

use mdns_sd::{ServiceDaemon, ServiceInfo};
use tracing::{info, warn};

const SERVICE_TYPE: &str = "_wyoming._tcp.local.";

/// Active mDNS advertisement guard; unregisters cleanly on drop.
pub struct ZeroconfGuard {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Drop for ZeroconfGuard {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

/// Start advertising the Wyoming ASR service over mDNS. Returns `None` if mDNS is unavailable
/// (for example in restricted container networks); Supervisor discovery remains unaffected.
#[must_use]
pub fn start_advertisement(port: u16) -> Option<ZeroconfGuard> {
    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(err) => {
            warn!(error = %err, "failed to start mDNS daemon; continuing without Zeroconf");
            return None;
        }
    };

    let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "tinyasr".to_owned());
    let clean_host = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>();
    let instance_name = if clean_host.is_empty() {
        "tinyasr".to_owned()
    } else {
        format!("tinyasr-{clean_host}")
    };
    let host_fqdn = format!("{instance_name}.local.");

    let mut properties = HashMap::new();
    properties.insert("name".to_owned(), "tinyasr".to_owned());
    properties.insert("version".to_owned(), env!("CARGO_PKG_VERSION").to_owned());

    let info = match ServiceInfo::new(
        SERVICE_TYPE,
        &instance_name,
        &host_fqdn,
        "",
        port,
        properties,
    )
    .map(ServiceInfo::enable_addr_auto)
    {
        Ok(i) => i,
        Err(err) => {
            warn!(error = %err, "failed to build mDNS service info; continuing without Zeroconf");
            let _ = daemon.shutdown();
            return None;
        }
    };

    let fullname = info.get_fullname().to_owned();
    if let Err(err) = daemon.register(info) {
        warn!(error = %err, "failed to register mDNS service; continuing without Zeroconf");
        let _ = daemon.shutdown();
        return None;
    }

    info!(service = %fullname, port, "advertising Wyoming service via Zeroconf");
    Some(ZeroconfGuard { daemon, fullname })
}
