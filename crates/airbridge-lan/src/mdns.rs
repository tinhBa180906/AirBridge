//! Active LAN IPv4 selection (filtering out virtual adapters) and mDNS `_airbridge._tcp.local.` advertising.

use std::net::{IpAddr, Ipv4Addr};

use mdns_sd::{ServiceDaemon, ServiceInfo};

use airbridge_core::domain::error::{CoreError, CoreResult};

/// mDNS service type advertised by AirBridge.
pub const MDNS_SERVICE_TYPE: &str = "_airbridge._tcp.local.";

/// mDNS hostname advertised by AirBridge.
pub const MDNS_HOST_NAME: &str = "airbridge.local.";

const VIRTUAL_ADAPTER_KEYWORDS: [&str; 13] = [
    "wsl",
    "vethernet",
    "hyper-v",
    "docker",
    "tailscale",
    "zerotier",
    "vmware",
    "virtualbox",
    "vbox",
    "wireguard",
    "tun",
    "tap",
    "loopback",
];

fn is_virtual_interface(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIRTUAL_ADAPTER_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn interface_priority(name: &str, ip: Ipv4Addr) -> u8 {
    let lower = name.to_ascii_lowercase();
    let is_lan_name = lower.contains("wi-fi")
        || lower.contains("wifi")
        || lower.contains("wlan")
        || lower.contains("ethernet");
    let octets = ip.octets();
    let subnet_rank = match octets {
        [192, 168, _, _] => 3,
        [10, _, _, _] => 2,
        [172, b, _, _] if (16..=31).contains(&b) => 1,
        _ => 0,
    };
    if is_lan_name {
        10 + subnet_rank
    } else {
        subnet_rank
    }
}

/// Pure helper selecting the best private RFC 1918 LAN IPv4 from interface `(name, IpAddr)` pairs.
#[must_use]
pub fn select_best_ipv4_from_interfaces(interfaces: &[(String, IpAddr)]) -> Option<Ipv4Addr> {
    let mut candidates: Vec<(u8, Ipv4Addr)> = Vec::new();

    for (name, addr) in interfaces {
        let IpAddr::V4(v4) = addr else {
            continue;
        };
        if v4.is_loopback() || v4.is_link_local() || v4.is_multicast() || !v4.is_private() {
            continue;
        }
        if is_virtual_interface(name) {
            continue;
        }
        candidates.push((interface_priority(name, *v4), *v4));
    }

    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    candidates.first().map(|(_, ip)| *ip)
}

/// Inspects local network interfaces and selects the primary private LAN IPv4 address.
pub fn select_primary_lan_ipv4() -> CoreResult<Ipv4Addr> {
    let ifas = local_ip_address::list_afinet_netifas().map_err(|e| {
        CoreError::Transport(format!("failed to enumerate network interfaces: {e}"))
    })?;
    select_best_ipv4_from_interfaces(&ifas).ok_or_else(|| {
        CoreError::Transport("no active private LAN IPv4 interface found".to_string())
    })
}

/// Advertises `_airbridge._tcp.local.` via `mdns-sd`.
pub struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsAdvertiser {
    /// Registers and starts advertising AirBridge on the local LAN.
    pub fn start(instance_name: &str, ipv4: Ipv4Addr, port: u16) -> CoreResult<Self> {
        let daemon = ServiceDaemon::new()
            .map_err(|e| CoreError::Transport(format!("failed to start mDNS daemon: {e}")))?;

        let properties = [
            ("version", env!("CARGO_PKG_VERSION")),
            ("name", instance_name),
        ];
        let service_info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            instance_name,
            MDNS_HOST_NAME,
            IpAddr::V4(ipv4),
            port,
            &properties[..],
        )
        .map_err(|e| CoreError::Transport(format!("failed to build mDNS ServiceInfo: {e}")))?;

        let fullname = service_info.get_fullname().to_string();
        daemon
            .register(service_info)
            .map_err(|e| CoreError::Transport(format!("failed to register mDNS service: {e}")))?;

        Ok(Self { daemon, fullname })
    }

    /// Unregisters the service and shuts down the mDNS daemon cleanly.
    pub fn shutdown(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}
