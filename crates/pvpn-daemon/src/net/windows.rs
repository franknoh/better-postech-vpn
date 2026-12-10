//! Windows: Wintun adapter created by OpenConnect, routes in the active
//! (non-persistent) store, and NRPT rules for scoped DNS. All objects are
//! non-persistent or tagged so that they can be removed after a crash.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use ipnet::IpNet;

use super::{
    AppliedDns, DnsSetup, NetBackend, NetError, UnderlyingNetwork, iphlp, run, run_with_input,
};
use crate::hook::TunnelConfig;

const NRPT_COMMENT: &str = "better-postech-vpn";
/// Windows routes all of 127.0.0.0/8 to loopback; NRPT requires port 53.
pub const DNS_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 80, 86, 53)), 53);

#[derive(Debug, Default)]
pub struct WindowsBackend;

/// Inputs are validated domains, addresses and adapter names; quote anyway.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

async fn powershell(script: &str) -> Result<String, NetError> {
    let script = format!("$ErrorActionPreference = 'Stop'\n{script}");
    run_with_input(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "-",
        ],
        Some(&script),
    )
    .await
}

impl NetBackend for WindowsBackend {
    fn name(&self) -> &'static str {
        "windows-netroute-nrpt"
    }

    fn requested_interface(&self) -> Option<String> {
        Some("Better VPN".to_string())
    }

    fn dns_listen_addr(&self) -> SocketAddr {
        DNS_LISTEN
    }

    async fn configure_interface(&self, cfg: &TunnelConfig) -> Result<(), NetError> {
        let luid = iphlp::luid(&cfg.tundev)
            .ok_or_else(|| NetError::Other(format!("adapter '{}' not found", cfg.tundev)))?;
        if let Some(ip4) = cfg.ip4 {
            let net = IpNet::new(IpAddr::V4(ip4), 32).expect("valid prefix");
            iphlp::set_address(luid, net)?;
        }
        if let Some(mtu) = cfg.mtu
            && let Err(e) = iphlp::set_mtu(luid, false, mtu)
        {
            tracing::warn!("{e}");
        }
        if let Some(ip6) = cfg.ip6 {
            if let Err(e) = iphlp::set_address(luid, IpNet::V6(ip6)) {
                tracing::warn!("{e}");
            }
            if let Some(mtu) = cfg.mtu {
                let _ = iphlp::set_mtu(luid, true, mtu);
            }
        }
        Ok(())
    }

    async fn add_routes(&self, cfg: &TunnelConfig, nets: &[IpNet]) -> Result<(), NetError> {
        if nets.is_empty() {
            return Ok(());
        }
        let luid = iphlp::luid(&cfg.tundev)
            .ok_or_else(|| NetError::Other(format!("adapter '{}' not found", cfg.tundev)))?;
        for n in nets {
            if let Err(e) = iphlp::add_route(iphlp::Iface::Luid(luid), *n) {
                tracing::warn!("{e}");
            }
        }
        Ok(())
    }

    async fn remove_routes(&self, interface: &str, nets: &[IpNet]) -> Result<(), NetError> {
        // A removed adapter takes its routes with it.
        let Some(luid) = iphlp::luid(interface) else {
            return Ok(());
        };
        for n in nets {
            if let Err(e) = iphlp::delete_route(iphlp::Iface::Luid(luid), *n) {
                tracing::warn!("{e}");
            }
        }
        Ok(())
    }

    async fn add_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        // Routes to the loopback pseudo-interface drop traffic of that family.
        for n in nets {
            if let Err(e) = iphlp::add_route(iphlp::Iface::Index(1), *n) {
                tracing::warn!("{e}");
            }
        }
        Ok(())
    }

    async fn remove_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        for n in nets {
            if let Err(e) = iphlp::delete_route(iphlp::Iface::Index(1), *n) {
                tracing::warn!("{e}");
            }
        }
        Ok(())
    }

    async fn apply_dns(
        &self,
        cfg: &TunnelConfig,
        setup: &DnsSetup,
    ) -> Result<AppliedDns, NetError> {
        let mut s = String::new();
        match setup {
            DnsSetup::Split { proxy, domains } => {
                for d in domains {
                    for ns in [format!(".{d}"), d.clone()] {
                        s.push_str(&format!(
                            "Add-DnsClientNrptRule -Namespace {} -NameServers {} -Comment {}\n",
                            ps_quote(&ns),
                            ps_quote(&proxy.ip().to_string()),
                            ps_quote(NRPT_COMMENT)
                        ));
                    }
                }
            }
            DnsSetup::Full { servers, .. } => {
                let list = servers
                    .iter()
                    .map(|s| ps_quote(&s.to_string()))
                    .collect::<Vec<_>>()
                    .join(",");
                s.push_str(&format!(
                    "Add-DnsClientNrptRule -Namespace '.' -NameServers {list} -Comment {}\n",
                    ps_quote(NRPT_COMMENT)
                ));
                s.push_str(&format!(
                    "Set-DnsClientServerAddress -InterfaceAlias {} -ServerAddresses {list}\n",
                    ps_quote(&cfg.tundev)
                ));
            }
        }
        s.push_str("Clear-DnsClientCache\n");
        powershell(&s).await?;
        Ok(AppliedDns::Nrpt {
            comment: NRPT_COMMENT.to_string(),
        })
    }

    async fn restore_dns(&self, applied: &AppliedDns) -> Result<(), NetError> {
        if let AppliedDns::Nrpt { comment } = applied {
            powershell(&format!(
                "Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq {} }} | ForEach-Object {{ Remove-DnsClientNrptRule -Name $_.Name -Force }}\nClear-DnsClientCache\n",
                ps_quote(comment)
            ))
            .await?;
        }
        Ok(())
    }

    async fn flush_dns_cache(&self) {
        let _ = run("ipconfig", &["/flushdns"]).await;
    }

    async fn underlying(&self, tunnel_interface: Option<&str>) -> UnderlyingNetwork {
        let mut local_networks = Vec::new();
        if let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() {
            for (name, data) in &networks {
                let Some(name) = name.to_str() else { continue };
                if Some(name) == tunnel_interface {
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
        let mut dns_servers: Vec<SocketAddr> = Vec::new();
        for ip in iphlp::dns_servers(tunnel_interface) {
            let sa = SocketAddr::new(ip, 53);
            if !ip.is_loopback()
                && !matches!(ip, IpAddr::V6(v6) if v6.segments()[0] == 0xfec0)
                && !dns_servers.contains(&sa)
            {
                dns_servers.push(sa);
            }
        }
        UnderlyingNetwork {
            local_networks,
            dns_servers,
        }
    }

    async fn interface_counters(&self, interface: &str) -> Option<(u64, u64)> {
        // By alias directly: sysinfo skips adapters without a MAC address,
        // which includes the Wintun tunnel.
        iphlp::counters(iphlp::luid(interface)?)
    }

    async fn route_interface(&self, dest: std::net::IpAddr) -> Option<String> {
        iphlp::best_route_alias(dest)
    }

    async fn cleanup_stale(&self, interface: Option<&str>, routes: &[IpNet], blocked: &[IpNet]) {
        if let Some(i) = interface {
            let _ = self.remove_routes(i, routes).await;
        }
        let _ = self.remove_blocked(blocked).await;
        let _ = self
            .restore_dns(&AppliedDns::Nrpt {
                comment: NRPT_COMMENT.to_string(),
            })
            .await;
    }
}
