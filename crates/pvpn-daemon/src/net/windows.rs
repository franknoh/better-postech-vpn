//! Windows: Wintun adapter created by OpenConnect, routes in the active
//! (non-persistent) store, and NRPT rules for scoped DNS. All objects are
//! non-persistent or tagged so that they can be removed after a crash.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use ipnet::IpNet;

use super::{AppliedDns, DnsSetup, NetBackend, NetError, UnderlyingNetwork, run, run_with_input};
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
        let name = format!("name={}", cfg.tundev);
        if let Some(ip4) = cfg.ip4 {
            run(
                "netsh",
                &[
                    "interface",
                    "ipv4",
                    "set",
                    "address",
                    &name,
                    "static",
                    &ip4.to_string(),
                    "255.255.255.255",
                ],
            )
            .await?;
        }
        if let Some(mtu) = cfg.mtu {
            let _ = run(
                "netsh",
                &[
                    "interface",
                    "ipv4",
                    "set",
                    "subinterface",
                    &cfg.tundev,
                    &format!("mtu={mtu}"),
                    "store=active",
                ],
            )
            .await;
        }
        if let Some(ip6) = cfg.ip6 {
            let _ = run(
                "netsh",
                &[
                    "interface",
                    "ipv6",
                    "add",
                    "address",
                    &cfg.tundev,
                    &ip6.to_string(),
                    "store=active",
                ],
            )
            .await;
        }
        Ok(())
    }

    async fn add_routes(&self, cfg: &TunnelConfig, nets: &[IpNet]) -> Result<(), NetError> {
        if nets.is_empty() {
            return Ok(());
        }
        let mut s = String::new();
        for n in nets {
            s.push_str(&format!(
                "New-NetRoute -DestinationPrefix {} -InterfaceAlias {} -PolicyStore ActiveStore -RouteMetric 1 -ErrorAction SilentlyContinue | Out-Null\n",
                ps_quote(&n.to_string()),
                ps_quote(&cfg.tundev)
            ));
        }
        powershell(&s).await.map(|_| ())
    }

    async fn remove_routes(&self, interface: &str, nets: &[IpNet]) -> Result<(), NetError> {
        if nets.is_empty() {
            return Ok(());
        }
        let mut s = String::new();
        for n in nets {
            s.push_str(&format!(
                "Remove-NetRoute -DestinationPrefix {} -InterfaceAlias {} -Confirm:$false -ErrorAction SilentlyContinue\n",
                ps_quote(&n.to_string()),
                ps_quote(interface)
            ));
        }
        powershell(&s).await.map(|_| ())
    }

    async fn add_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        // Routes to the loopback pseudo-interface drop traffic of that family.
        let mut s = String::new();
        for n in nets {
            s.push_str(&format!(
                "New-NetRoute -DestinationPrefix {} -InterfaceIndex 1 -PolicyStore ActiveStore -RouteMetric 1 -ErrorAction SilentlyContinue | Out-Null\n",
                ps_quote(&n.to_string())
            ));
        }
        if s.is_empty() {
            return Ok(());
        }
        powershell(&s).await.map(|_| ())
    }

    async fn remove_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        let mut s = String::new();
        for n in nets {
            s.push_str(&format!(
                "Remove-NetRoute -DestinationPrefix {} -InterfaceIndex 1 -Confirm:$false -ErrorAction SilentlyContinue\n",
                ps_quote(&n.to_string())
            ));
        }
        if s.is_empty() {
            return Ok(());
        }
        powershell(&s).await.map(|_| ())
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
        let _ = powershell("Clear-DnsClientCache").await;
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
        let exclude = tunnel_interface
            .map(ps_quote)
            .unwrap_or_else(|| "''".into());
        let script = format!(
            "Get-DnsClientServerAddress | Where-Object {{ $_.InterfaceAlias -ne {exclude} }} | ForEach-Object {{ $_.ServerAddresses }}"
        );
        let dns_servers = powershell(&script)
            .await
            .map(|out| {
                out.lines()
                    .filter_map(|l| l.trim().parse::<IpAddr>().ok())
                    .filter(|ip| {
                        !ip.is_loopback()
                            && !matches!(ip, IpAddr::V6(v6) if v6.segments()[0] == 0xfec0)
                    })
                    .map(|ip| SocketAddr::new(ip, 53))
                    .collect()
            })
            .unwrap_or_default();
        UnderlyingNetwork {
            local_networks,
            dns_servers,
        }
    }

    async fn interface_counters(&self, interface: &str) -> Option<(u64, u64)> {
        // Asked by alias directly: sysinfo skips adapters without a MAC
        // address, which includes the Wintun tunnel.
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            ConvertInterfaceAliasToLuid, GetIfEntry2, MIB_IF_ROW2,
        };
        let alias: Vec<u16> = interface.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: plain-data structs; `alias` is NUL-terminated and outlives
        // the call; `row` is a valid out-parameter.
        unsafe {
            let mut row: MIB_IF_ROW2 = std::mem::zeroed();
            if ConvertInterfaceAliasToLuid(alias.as_ptr(), &mut row.InterfaceLuid) != 0 {
                return None;
            }
            if GetIfEntry2(&mut row) != 0 {
                return None;
            }
            Some((row.InOctets, row.OutOctets))
        }
    }

    async fn route_interface(&self, dest: std::net::IpAddr) -> Option<String> {
        // sysinfo names adapters by their friendly name (InterfaceAlias).
        let script = format!(
            "(Find-NetRoute -RemoteIPAddress '{dest}' | Select-Object -First 1).InterfaceAlias"
        );
        let out = run(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )
        .await
        .ok()?;
        Some(out.trim().to_string()).filter(|s| !s.is_empty())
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
