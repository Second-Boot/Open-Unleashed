//! Finding a receiver on the local network: mDNS / DNS-SD service `_openunleashed._tcp` with the device name and the
//! protocol version in its TXT record. Behind the [`Discovery`] trait: iOS has to use the system's DNS-SD (raw multicast
//! needs a restricted entitlement there) and Android needs a Java `MulticastLock` around the whole thing, so a
//! platform brings its own implementation (build without the `mdns` feature) and the rest of the code does not change.
//! Typing `host:port` always works without any of this.

use crate::{CancelToken, Result};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

/// The DNS-SD service type.
pub const SERVICE_TYPE: &str = "_openunleashed._tcp.local.";

/// What a receiver announces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// the device's name as the player sees it
    pub name: String,
    pub port: u16,
    pub proto: u16,
}

/// A receiver found on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub addrs: Vec<IpAddr>,
    pub port: u16,
    pub proto: u16,
}

impl Device {
    pub fn socket_addrs(&self) -> Vec<SocketAddr> {
        self.addrs.iter().map(|&a| SocketAddr::new(a, self.port)).collect()
    }
    /// `192.168.1.5:9460` for a list on screen: the likeliest address.
    pub fn display_addr(&self) -> String {
        self.addrs.first().map_or_else(|| "?".into(), |a| SocketAddr::new(*a, self.port).to_string())
    }
}

/// The order a sender tries a device's addresses in: the home network's ranges first ([`addr_rank`]; the interface names of the
/// other side are not known), IPv6 last (the receiver listens on IPv4).
#[cfg(any(feature = "mdns", test))]
fn remote_rank(a: &IpAddr) -> (u8, IpAddr) {
    match a {
        IpAddr::V4(v4) => (addr_rank("", *v4), *a),
        IpAddr::V6(_) => (u8::MAX, *a),
    }
}

/// An address a sender on another machine can use: not loopback, not link-local (IPv6 link-local needs a scope id).
fn usable(a: &IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => !a.is_loopback() && !a.is_link_local() && !a.is_unspecified(),
        IpAddr::V6(a) => !a.is_loopback() && !a.is_unspecified() && (a.segments()[0] & 0xffc0) != 0xfe80,
    }
}

/// Keeps an announcement alive; dropping it withdraws the service.
pub trait Advertisement: Send {}

pub trait Discovery: Send + Sync {
    /// Starts announcing `svc` until the returned guard is dropped.
    fn advertise(&self, svc: &Service) -> Result<Box<dyn Advertisement>>;
    /// Looks for receivers for `window` (or until `cancel`), calling `found` once per new device (also when it
    /// shows up with more addresses later: the callback gets the device again, same name).
    fn browse(&self, window: Duration, cancel: &CancelToken, found: &mut dyn FnMut(Device)) -> Result<()>;
}

/// No discovery: for a platform without one yet, the player types the address.
pub struct NoDiscovery;

struct Nothing;
impl Advertisement for Nothing {}

impl Discovery for NoDiscovery {
    fn advertise(&self, _: &Service) -> Result<Box<dyn Advertisement>> {
        Ok(Box::new(Nothing))
    }
    fn browse(&self, window: Duration, cancel: &CancelToken, _: &mut dyn FnMut(Device)) -> Result<()> {
        let end = Instant::now() + window;
        while Instant::now() < end && !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}

/// The best discovery of this build: mDNS through `mdns-sd` with the `mdns` feature, else none.
pub fn default_discovery() -> Box<dyn Discovery> {
    #[cfg(feature = "mdns")]
    {
        Box::new(MdnsDiscovery)
    }
    #[cfg(not(feature = "mdns"))]
    {
        Box::new(NoDiscovery)
    }
}

/// The addresses to show on the receive screen: every non-loopback, non-link-local IPv4 address with its interface name,
/// the likely home-network ones first ([`sort_addrs`]).
pub fn local_ipv4_addrs() -> Vec<(String, Ipv4Addr)> {
    let mut v: Vec<(String, Ipv4Addr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(a) if usable(&IpAddr::V4(a)) => Some((i.name, a)),
            _ => None,
        })
        .collect();
    sort_addrs(&mut v, default_route_addr());
    v
}

/// This machine's address on the interface of its default route (the one the router gave it). Connecting a UDP socket only
/// picks the route: nothing is sent. The target is a documentation address (192.0.2.0/24, RFC 5737).
fn default_route_addr() -> Option<Ipv4Addr> {
    let s = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(a) if !a.is_unspecified() => Some(a),
        _ => None,
    }
}

/// Is this interface a VPN's tunnel, by its name?
fn is_tunnel(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["utun", "tun", "tap", "wg", "zt", "tailscale"].iter().any(|p| n.starts_with(p)) || n.contains("vpn")
}

/// The default route's address first (unless it is a VPN's tunnel), then by [`addr_rank`].
fn sort_addrs(v: &mut [(String, Ipv4Addr)], default_route: Option<Ipv4Addr>) {
    v.sort_by_cached_key(|(n, a)| (Some(*a) != default_route || is_tunnel(n), addr_rank(n, *a), n.clone(), *a));
}

/// The order of the receive screen's addresses: a computer with Docker, a VM host or a VPN has bridges whose addresses no
/// phone on the Wi-Fi can reach. 0 = 192.168/16 and 1 = 10/8 of a real interface, 2 = any other, 3 = 172.16/12 (Docker's
/// default range), 4 = the 100.64/10 range of Tailscale-like VPNs, 5 = an interface named as a bridge, a virtual or a VPN one
/// (macOS names the bridges of its virtual machines `bridge100` and up, with 192.168.x addresses).
pub fn addr_rank(name: &str, a: Ipv4Addr) -> u8 {
    let n = name.to_ascii_lowercase();
    const VIRTUAL: [&str; 9] = ["docker", "br-", "bridge", "veth", "virbr", "vmnet", "vboxnet", "vethernet", "cni"];
    if is_tunnel(name) || VIRTUAL.iter().any(|p| n.starts_with(p)) || n.contains("virtual") {
        return 5;
    }
    let o = a.octets();
    match o {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        [172, b, ..] if (16..32).contains(&b) => 3,
        [100, b, ..] if (64..128).contains(&b) => 4,
        _ => 2,
    }
}

#[cfg(test)]
mod rank_tests {
    use super::*;

    #[test]
    fn the_home_network_comes_before_bridges_and_vpns() {
        let mut v = vec![
            ("docker0".to_string(), Ipv4Addr::new(172, 17, 0, 1)),
            ("br-1a2b".to_string(), Ipv4Addr::new(172, 20, 0, 1)),
            ("tailscale0".to_string(), Ipv4Addr::new(100, 105, 201, 120)),
            ("eth7".to_string(), Ipv4Addr::new(172, 25, 0, 1)),
            ("wlp2s0".to_string(), Ipv4Addr::new(192, 168, 42, 20)),
            ("enp3s0".to_string(), Ipv4Addr::new(10, 0, 0, 5)),
        ];
        sort_addrs(&mut v, None);
        let names: Vec<&str> = v.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, ["wlp2s0", "enp3s0", "eth7", "br-1a2b", "docker0", "tailscale0"]);
    }

    #[test]
    fn a_devices_home_address_is_tried_before_its_docker_and_vpn_ones() {
        let mut v: Vec<IpAddr> = ["fd00::5", "100.100.1.2", "172.17.0.1", "10.0.0.7", "192.168.1.9"].iter().map(|s| s.parse().unwrap()).collect();
        v.sort_by_key(remote_rank);
        let v: Vec<String> = v.iter().map(|a| a.to_string()).collect();
        assert_eq!(v, ["192.168.1.9", "10.0.0.7", "172.17.0.1", "100.100.1.2", "fd00::5"]);
    }

    /// A Mac with virtual machines and VPNs: their 192.168.x bridges stay behind the Wi-Fi's address.
    #[test]
    fn the_routers_address_comes_before_192_168_bridges() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let list = || vec![("bridge100".to_string(), ip("192.168.139.3")), ("en0".to_string(), ip("192.168.1.20")), ("utun7".to_string(), ip("10.8.0.2"))];
        for route in [None, Some(ip("192.168.1.20")), Some(ip("10.8.0.2"))] {
            let mut v = list();
            sort_addrs(&mut v, route);
            assert_eq!(v[0].0, "en0", "default route {route:?}");
        }
        // a bridge that holds the default route is the home network's own
        let mut v = list();
        sort_addrs(&mut v, Some(ip("192.168.139.3")));
        assert_eq!(v[0].0, "bridge100");
    }
}

#[cfg(feature = "mdns")]
pub use mdns::MdnsDiscovery;

#[cfg(feature = "mdns")]
mod mdns {
    use super::*;
    use crate::Error;
    use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};

    /// mDNS / DNS-SD in pure Rust (`mdns-sd`). On Android hold a `MulticastLock` while this runs; on iOS use the
    /// system API instead (see the module docs).
    pub struct MdnsDiscovery;

    fn err(e: mdns_sd::Error) -> Error {
        Error::Io(std::io::Error::other(format!("mDNS: {e}")))
    }

    struct Guard {
        daemon: ServiceDaemon,
        fullname: String,
    }
    impl Advertisement for Guard {}
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.daemon.unregister(&self.fullname).map(|r| r.recv_timeout(Duration::from_millis(300)));
            let _ = self.daemon.shutdown().map(|r| r.recv_timeout(Duration::from_millis(300)));
        }
    }

    fn host_label(name: &str) -> String {
        let l: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let l = l.trim_matches('-');
        format!("{}.local.", if l.is_empty() { "ou-device" } else { l })
    }

    impl Discovery for MdnsDiscovery {
        fn advertise(&self, svc: &Service) -> Result<Box<dyn Advertisement>> {
            let daemon = ServiceDaemon::new().map_err(err)?;
            // a loopback address in the record would make a sender on another machine connect to itself
            let _ = daemon.disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6]);
            let props = [("v", svc.proto.to_string()), ("name", svc.name.clone())];
            let info = ServiceInfo::new(SERVICE_TYPE, &svc.name, &host_label(&svc.name), "", svc.port, &props[..]).map_err(err)?.enable_addr_auto();
            let fullname = info.get_fullname().to_string();
            daemon.register(info).map_err(err)?;
            Ok(Box::new(Guard { daemon, fullname }))
        }

        fn browse(&self, window: Duration, cancel: &CancelToken, found: &mut dyn FnMut(Device)) -> Result<()> {
            let daemon = ServiceDaemon::new().map_err(err)?;
            let rx = daemon.browse(SERVICE_TYPE).map_err(err)?;
            let end = Instant::now() + window;
            while Instant::now() < end && !cancel.is_cancelled() {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(ServiceEvent::ServiceResolved(info)) => {
                        let mut addrs: Vec<IpAddr> = info.get_addresses().iter().map(|a| a.to_ip_addr()).filter(usable).collect();
                        addrs.sort_by_key(remote_rank);
                        if addrs.is_empty() {
                            continue;
                        }
                        let name = info.get_property_val_str("name").map(str::to_string).unwrap_or_else(|| info.get_fullname().split('.').next().unwrap_or("?").to_string());
                        let proto = info.get_property_val_str("v").and_then(|v| v.parse().ok()).unwrap_or(0);
                        found(Device { name, addrs, port: info.get_port(), proto });
                    }
                    Ok(_) => {}
                    Err(_) => {}
                }
            }
            let _ = daemon.stop_browse(SERVICE_TYPE);
            let _ = daemon.shutdown().map(|r| r.recv_timeout(Duration::from_millis(300)));
            Ok(())
        }
    }
}
