//! macOS: ifconfig/route for the utun interface, /etc/resolver files for
//! scoped DNS and the SystemConfiguration dynamic store (via scutil) for
//! full-tunnel DNS.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;

use ipnet::IpNet;

use super::{AppliedDns, DnsSetup, NetBackend, NetError, UnderlyingNetwork, run, run_with_input};
use crate::hook::TunnelConfig;

const RESOLVER_DIR: &str = "/etc/resolver";
const MARKER: &str = "# Managed by Better POSTECH VPN while connected; removed on disconnect.";
/// 127.0.0.1 is the only loopback address configured by default on macOS;
/// /etc/resolver supports a custom port, so port 53 is not required.
pub const DNS_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 53535);

#[derive(Debug, Default)]
pub struct MacBackend;

fn route_args<'a>(op: &'a str, net: &'a str, v6: bool) -> Vec<&'a str> {
    let mut a = vec!["-n", op];
    if v6 {
        a.push("-inet6");
    }
    a.push("-net");
    a.push(net);
    a
}

async fn primary_service() -> Option<String> {
    let out = run_with_input("scutil", &[], Some("show State:/Network/Global/IPv4\n"))
        .await
        .ok()?;
    out.lines().find_map(|l| {
        l.trim()
            .strip_prefix("PrimaryService : ")
            .map(str::to_string)
    })
}

impl NetBackend for MacBackend {
    fn name(&self) -> &'static str {
        "macos-route-resolver"
    }

    fn requested_interface(&self) -> Option<String> {
        None
    }

    fn dns_listen_addr(&self) -> SocketAddr {
        DNS_LISTEN
    }

    async fn configure_interface(&self, cfg: &TunnelConfig) -> Result<(), NetError> {
        let dev = cfg.tundev.as_str();
        let mtu = cfg.mtu.unwrap_or(1300).to_string();
        if let Some(ip4) = cfg.ip4 {
            let ip = ip4.to_string();
            run(
                "ifconfig",
                &[
                    dev,
                    "inet",
                    &ip,
                    &ip,
                    "netmask",
                    "255.255.255.255",
                    "mtu",
                    &mtu,
                    "up",
                ],
            )
            .await?;
        } else {
            run("ifconfig", &[dev, "mtu", &mtu, "up"]).await?;
        }
        if let Some(ip6) = cfg.ip6 {
            run("ifconfig", &[dev, "inet6", &ip6.to_string()]).await?;
        }
        Ok(())
    }

    async fn add_routes(&self, cfg: &TunnelConfig, nets: &[IpNet]) -> Result<(), NetError> {
        for n in nets {
            let s = n.to_string();
            let mut args = route_args("add", &s, matches!(n, IpNet::V6(_)));
            args.extend(["-interface", cfg.tundev.as_str()]);
            if let Err(e) = run("route", &args).await {
                // "File exists": already present, which is fine.
                if !e.to_string().contains("exists") {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    async fn remove_routes(&self, interface: &str, nets: &[IpNet]) -> Result<(), NetError> {
        for n in nets {
            let s = n.to_string();
            let mut args = route_args("delete", &s, matches!(n, IpNet::V6(_)));
            args.extend(["-interface", interface]);
            let _ = run("route", &args).await;
        }
        Ok(())
    }

    async fn add_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        for n in nets {
            let s = n.to_string();
            let v6 = matches!(n, IpNet::V6(_));
            let mut args = route_args("add", &s, v6);
            args.extend([if v6 { "::1" } else { "127.0.0.1" }, "-blackhole"]);
            let _ = run("route", &args).await;
        }
        Ok(())
    }

    async fn remove_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        for n in nets {
            let s = n.to_string();
            let v6 = matches!(n, IpNet::V6(_));
            let mut args = route_args("delete", &s, v6);
            args.push(if v6 { "::1" } else { "127.0.0.1" });
            let _ = run("route", &args).await;
        }
        Ok(())
    }

    async fn apply_dns(
        &self,
        _cfg: &TunnelConfig,
        setup: &DnsSetup,
    ) -> Result<AppliedDns, NetError> {
        match setup {
            DnsSetup::Split { proxy, domains } => {
                std::fs::create_dir_all(RESOLVER_DIR)?;
                let mut paths = Vec::new();
                for d in domains {
                    let path = format!("{RESOLVER_DIR}/{d}");
                    if Path::new(&path).exists()
                        && !std::fs::read_to_string(&path)
                            .unwrap_or_default()
                            .starts_with(MARKER)
                    {
                        tracing::warn!(%path, "resolver file owned by another program; leaving it untouched");
                        continue;
                    }
                    std::fs::write(
                        &path,
                        format!(
                            "{MARKER}\nnameserver {}\nport {}\n",
                            proxy.ip(),
                            proxy.port()
                        ),
                    )?;
                    paths.push(path);
                }
                self.flush_dns_cache().await;
                Ok(AppliedDns::ResolverFiles { paths })
            }
            DnsSetup::Full { servers, search } => {
                let service = primary_service()
                    .await
                    .ok_or_else(|| NetError::Other("no primary network service".into()))?;
                let key = format!("State:/Network/Service/{service}/DNS");
                let original = run_with_input("scutil", &[], Some(&format!("show {key}\n")))
                    .await
                    .ok()
                    .filter(|o| !o.contains("No such key"));
                let servers: Vec<String> = servers.iter().map(ToString::to_string).collect();
                let mut script = format!("d.init\nd.add ServerAddresses * {}\n", servers.join(" "));
                if !search.is_empty() {
                    script.push_str(&format!("d.add SearchDomains * {}\n", search.join(" ")));
                }
                script.push_str(&format!("set {key}\n"));
                run_with_input("scutil", &[], Some(&script)).await?;
                self.flush_dns_cache().await;
                Ok(AppliedDns::Scutil { service, original })
            }
        }
    }

    async fn restore_dns(&self, applied: &AppliedDns) -> Result<(), NetError> {
        match applied {
            AppliedDns::ResolverFiles { paths } => {
                for p in paths {
                    if std::fs::read_to_string(p)
                        .unwrap_or_default()
                        .starts_with(MARKER)
                    {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            AppliedDns::Scutil { service, original } => {
                let key = format!("State:/Network/Service/{service}/DNS");
                let script = match original.as_deref().and_then(parse_scutil_servers) {
                    Some(servers) if !servers.is_empty() => format!(
                        "d.init\nd.add ServerAddresses * {}\nset {key}\n",
                        servers.join(" ")
                    ),
                    _ => format!("remove {key}\n"),
                };
                run_with_input("scutil", &[], Some(&script)).await?;
            }
            _ => {}
        }
        self.flush_dns_cache().await;
        Ok(())
    }

    async fn flush_dns_cache(&self) {
        let _ = run("dscacheutil", &["-flushcache"]).await;
        let _ = run("killall", &["-HUP", "mDNSResponder"]).await;
    }

    async fn underlying(&self, tunnel_interface: Option<&str>) -> UnderlyingNetwork {
        let mut local_networks = Vec::new();
        if let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() {
            for (name, data) in &networks {
                let Some(name) = name.to_str() else { continue };
                if name == "lo0" || Some(name) == tunnel_interface || name.starts_with("utun") {
                    continue;
                }
                for n in data.ip_networks() {
                    if n.addr.is_loopback()
                        || matches!(n.addr, IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80)
                    {
                        continue;
                    }
                    if let Ok(net) = IpNet::new(n.addr, n.prefix) {
                        local_networks.push(net.trunc());
                    }
                }
            }
        }
        local_networks.sort();
        local_networks.dedup();
        let mut dns_servers = Vec::new();
        if let Ok(out) = run("scutil", &["--dns"]).await {
            // The first resolver block is the default resolver.
            for line in out.split("resolver #2").next().unwrap_or_default().lines() {
                if let Some(v) = line.trim().strip_prefix("nameserver[") {
                    if let Some(ip) = v
                        .split(':')
                        .nth(1)
                        .map(str::trim)
                        .and_then(|s| s.parse::<IpAddr>().ok())
                    {
                        if !ip.is_loopback() {
                            dns_servers.push(SocketAddr::new(ip, 53));
                        }
                    }
                }
            }
        }
        UnderlyingNetwork {
            local_networks,
            dns_servers,
        }
    }

    async fn interface_counters(&self, interface: &str) -> Option<(u64, u64)> {
        let networks = sysinfo::Networks::new_with_refreshed_list().ok()?;
        networks
            .iter()
            .find(|(n, _)| n.to_str() == Some(interface))
            .map(|(_, d)| (d.total_received(), d.total_transmitted()))
    }

    async fn route_interface(&self, dest: std::net::IpAddr) -> Option<String> {
        let out = run("route", &["-n", "get", &dest.to_string()]).await.ok()?;
        out.lines().find_map(|l| {
            l.trim()
                .strip_prefix("interface:")
                .map(|i| i.trim().to_string())
        })
    }

    async fn cleanup_stale(&self, interface: Option<&str>, routes: &[IpNet], blocked: &[IpNet]) {
        if let Some(dev) = interface {
            let _ = self.remove_routes(dev, routes).await;
        }
        let _ = self.remove_blocked(blocked).await;
        if let Ok(entries) = std::fs::read_dir(RESOLVER_DIR) {
            for e in entries.flatten() {
                if std::fs::read_to_string(e.path())
                    .unwrap_or_default()
                    .starts_with(MARKER)
                {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

fn parse_scutil_servers(text: &str) -> Option<Vec<String>> {
    let start = text.find("ServerAddresses")?;
    let block = &text[start..];
    let end = block.find('}')?;
    Some(
        block[..end]
            .lines()
            .filter_map(|l| l.split(" : ").nth(1).map(|s| s.trim().to_string()))
            .collect(),
    )
}
