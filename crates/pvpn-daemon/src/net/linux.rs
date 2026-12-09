//! Linux: iproute2 for interface and routes, systemd-resolved (or
//! /etc/resolv.conf as a fallback) for DNS.
//!
//! All routes are tagged with a private routing protocol number so they can
//! be found and flushed after a crash without any bookkeeping.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;

use ipnet::IpNet;

use super::{
    AppliedDns, DnsSetup, NetBackend, NetError, UnderlyingNetwork, parse_resolv_conf, run,
    run_with_input,
};
use crate::hook::TunnelConfig;

/// Routing protocol id used to tag our routes (`ip route ... proto 213`).
pub const ROUTE_PROTO: &str = "213";
const DROPIN_DIR: &str = "/run/systemd/resolved.conf.d";
const DROPIN_FILE: &str = "/run/systemd/resolved.conf.d/90-better-postech-vpn.conf";
const RESOLV_CONF: &str = "/etc/resolv.conf";

/// The resolver configuration file. Tests point this at a private file.
fn resolv_conf() -> std::path::PathBuf {
    std::env::var_os("PVPN_RESOLV_CONF")
        .map(Into::into)
        .unwrap_or_else(|| RESOLV_CONF.into())
}
const MARKER: &str = "# Managed by Better POSTECH VPN while connected; restored on disconnect.";
pub const DNS_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 80, 86, 53)), 53);

#[derive(Debug, Default)]
pub struct LinuxBackend;

fn resolved_active() -> bool {
    if !Path::new("/run/systemd/resolve").is_dir() {
        return false;
    }
    let path = resolv_conf();
    let target = std::fs::read_link(&path)
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    target.contains("systemd/resolve")
        || std::fs::read_to_string(&path)
            .map(|t| t.contains("127.0.0.53"))
            .unwrap_or(false)
}

async fn ip_batch(lines: &[String]) -> Result<(), NetError> {
    if lines.is_empty() {
        return Ok(());
    }
    let input = lines.join("\n") + "\n";
    run_with_input("ip", &["-force", "-batch", "-"], Some(&input))
        .await
        .map(|_| ())
}

async fn reload_resolved() {
    if run("systemctl", &["reload-or-restart", "systemd-resolved"])
        .await
        .is_err()
    {
        let _ = run("systemctl", &["restart", "systemd-resolved"]).await;
    }
}

impl NetBackend for LinuxBackend {
    fn name(&self) -> &'static str {
        "linux-iproute2"
    }

    fn requested_interface(&self) -> Option<String> {
        Some("pvpn0".to_string())
    }

    fn dns_listen_addr(&self) -> SocketAddr {
        DNS_LISTEN
    }

    async fn configure_interface(&self, cfg: &TunnelConfig) -> Result<(), NetError> {
        let dev = cfg.tundev.as_str();
        let mtu = cfg.mtu.unwrap_or(1300).to_string();
        run("ip", &["link", "set", "dev", dev, "up", "mtu", &mtu]).await?;
        if let Some(ip4) = cfg.ip4 {
            run(
                "ip",
                &["-4", "addr", "replace", &format!("{ip4}/32"), "dev", dev],
            )
            .await?;
        }
        if let Some(ip6) = cfg.ip6 {
            // Keep the kernel from autoconfiguring extra addresses on the tunnel.
            let _ = std::fs::write(format!("/proc/sys/net/ipv6/conf/{dev}/autoconf"), "0");
            run(
                "ip",
                &["-6", "addr", "replace", &ip6.to_string(), "dev", dev],
            )
            .await?;
        }
        Ok(())
    }

    async fn add_routes(&self, cfg: &TunnelConfig, nets: &[IpNet]) -> Result<(), NetError> {
        let lines: Vec<String> = nets
            .iter()
            .map(|n| format!("route replace {n} dev {} proto {ROUTE_PROTO}", cfg.tundev))
            .collect();
        ip_batch(&lines).await
    }

    async fn remove_routes(&self, interface: &str, nets: &[IpNet]) -> Result<(), NetError> {
        let lines: Vec<String> = nets
            .iter()
            .map(|n| format!("route del {n} dev {interface} proto {ROUTE_PROTO}"))
            .collect();
        ip_batch(&lines).await
    }

    async fn add_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        let lines: Vec<String> = nets
            .iter()
            .map(|n| format!("route replace unreachable {n} proto {ROUTE_PROTO}"))
            .collect();
        ip_batch(&lines).await
    }

    async fn remove_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        let lines: Vec<String> = nets
            .iter()
            .map(|n| format!("route del unreachable {n} proto {ROUTE_PROTO}"))
            .collect();
        ip_batch(&lines).await
    }

    async fn apply_dns(
        &self,
        cfg: &TunnelConfig,
        setup: &DnsSetup,
    ) -> Result<AppliedDns, NetError> {
        if resolved_active() {
            match setup {
                DnsSetup::Split { proxy, domains } => {
                    std::fs::create_dir_all(DROPIN_DIR)?;
                    let routing: Vec<String> = domains.iter().map(|d| format!("~{d}")).collect();
                    let server = if proxy.port() == 53 {
                        proxy.ip().to_string()
                    } else {
                        proxy.to_string()
                    };
                    let text = format!(
                        "{MARKER}\n[Resolve]\nDNS={server}\nDomains={}\n",
                        routing.join(" ")
                    );
                    std::fs::write(DROPIN_FILE, text)?;
                    reload_resolved().await;
                    Ok(AppliedDns::ResolvedDropIn {
                        path: DROPIN_FILE.to_string(),
                    })
                }
                DnsSetup::Full { servers, search } => {
                    let dev = cfg.tundev.as_str();
                    let servers: Vec<String> = servers.iter().map(ToString::to_string).collect();
                    let mut args = vec!["dns", dev];
                    args.extend(servers.iter().map(String::as_str));
                    run("resolvectl", &args).await?;
                    let mut domains = vec!["~.".to_string()];
                    domains.extend(search.iter().cloned());
                    let mut args = vec!["domain", dev];
                    args.extend(domains.iter().map(String::as_str));
                    run("resolvectl", &args).await?;
                    let _ = run("resolvectl", &["default-route", dev, "yes"]).await;
                    Ok(AppliedDns::ResolvedLink {
                        interface: dev.to_string(),
                    })
                }
            }
        } else {
            let path = resolv_conf();
            let symlink = std::fs::read_link(&path)
                .ok()
                .map(|p| p.display().to_string());
            let original = std::fs::read_to_string(&path).unwrap_or_default();
            let original = if original.starts_with(MARKER) {
                // A previous run did not restore; never back up our own file.
                return Err(NetError::Other(
                    "resolv.conf is still managed by a previous session".into(),
                ));
            } else {
                original
            };
            let servers: Vec<String> = match setup {
                DnsSetup::Split { proxy, .. } => vec![proxy.ip().to_string()],
                DnsSetup::Full { servers, .. } => servers.iter().map(ToString::to_string).collect(),
            };
            let mut text = format!("{MARKER}\n");
            for s in servers {
                text.push_str(&format!("nameserver {s}\n"));
            }
            for line in original
                .lines()
                .filter(|l| l.starts_with("search") || l.starts_with("options"))
            {
                text.push_str(line);
                text.push('\n');
            }
            // Replace the file itself (a symlink's target is left untouched)
            // via a temporary file and an atomic rename.
            let tmp = path.with_extension("pvpn-tmp");
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, &path)?;
            Ok(AppliedDns::ResolvConf { original, symlink })
        }
    }

    async fn restore_dns(&self, applied: &AppliedDns) -> Result<(), NetError> {
        match applied {
            AppliedDns::ResolvedDropIn { path } if Path::new(path).exists() => {
                std::fs::remove_file(path)?;
                reload_resolved().await;
            }
            AppliedDns::ResolvedLink { interface } => {
                let _ = run("resolvectl", &["revert", interface]).await;
            }
            AppliedDns::ResolvConf { original, symlink } => {
                let path = resolv_conf();
                let is_ours = std::fs::symlink_metadata(&path)
                    .map(|m| m.file_type().is_file())
                    .unwrap_or(false)
                    && std::fs::read_to_string(&path)
                        .map(|c| c.starts_with(MARKER))
                        .unwrap_or(false);
                let missing = std::fs::symlink_metadata(&path).is_err();
                // Leave the file alone if another program has replaced ours.
                if is_ours || missing {
                    let tmp = path.with_extension("pvpn-tmp");
                    let _ = std::fs::remove_file(&tmp);
                    match symlink {
                        Some(target) => std::os::unix::fs::symlink(target, &tmp)?,
                        None => std::fs::write(&tmp, original)?,
                    }
                    std::fs::rename(&tmp, &path)?;
                }
            }
            _ => {}
        }
        self.flush_dns_cache().await;
        Ok(())
    }

    async fn flush_dns_cache(&self) {
        if resolved_active() {
            let _ = run("resolvectl", &["flush-caches"]).await;
        }
    }

    async fn underlying(&self, tunnel_interface: Option<&str>) -> UnderlyingNetwork {
        let mut local_networks = Vec::new();
        if let Ok(out) = run("ip", &["-j", "addr", "show"]).await {
            local_networks = parse_ip_addr_json(&out, tunnel_interface);
        }
        let dns_text = if resolved_active() {
            std::fs::read_to_string("/run/systemd/resolve/resolv.conf").unwrap_or_default()
        } else {
            let t = std::fs::read_to_string(resolv_conf()).unwrap_or_default();
            if t.starts_with(MARKER) {
                // While connected, the backup in the recovery state is authoritative.
                crate::recovery::RecoveryState::load()
                    .and_then(|s| match s.dns {
                        Some(AppliedDns::ResolvConf { original, .. }) => Some(original),
                        _ => None,
                    })
                    .unwrap_or_default()
            } else {
                t
            }
        };
        let dns_servers = parse_resolv_conf(&dns_text)
            .into_iter()
            .filter(|ip| *ip != DNS_LISTEN.ip() && !ip.is_loopback())
            .map(|ip| SocketAddr::new(ip, 53))
            .collect();
        UnderlyingNetwork {
            local_networks,
            dns_servers,
        }
    }

    async fn interface_counters(&self, interface: &str) -> Option<(u64, u64)> {
        let read = |f: &str| -> Option<u64> {
            std::fs::read_to_string(format!("/sys/class/net/{interface}/statistics/{f}"))
                .ok()?
                .trim()
                .parse()
                .ok()
        };
        Some((read("rx_bytes")?, read("tx_bytes")?))
    }

    async fn route_interface(&self, dest: std::net::IpAddr) -> Option<String> {
        let out = run("ip", &["-j", "route", "get", &dest.to_string()])
            .await
            .ok()?;
        let v: serde_json::Value = serde_json::from_str(&out).ok()?;
        v.get(0)?.get("dev")?.as_str().map(str::to_owned)
    }

    async fn cleanup_stale(&self, interface: Option<&str>, _routes: &[IpNet], _blocked: &[IpNet]) {
        let _ = run("ip", &["-4", "route", "flush", "proto", ROUTE_PROTO]).await;
        let _ = run("ip", &["-6", "route", "flush", "proto", ROUTE_PROTO]).await;
        if Path::new(DROPIN_FILE).exists() {
            let _ = std::fs::remove_file(DROPIN_FILE);
            reload_resolved().await;
        }
        if let Some(dev) = interface {
            let _ = run("resolvectl", &["revert", dev]).await;
        }
    }
}

/// Extracts non-tunnel, non-loopback interface networks from `ip -j addr`.
pub fn parse_ip_addr_json(json: &str, tunnel_interface: Option<&str>) -> Vec<IpNet> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for iface in v.as_array().into_iter().flatten() {
        let name = iface["ifname"].as_str().unwrap_or_default();
        if name == "lo" || Some(name) == tunnel_interface {
            continue;
        }
        for a in iface["addr_info"].as_array().into_iter().flatten() {
            let (Some(local), Some(len)) = (a["local"].as_str(), a["prefixlen"].as_u64()) else {
                continue;
            };
            let Ok(ip) = local.parse::<IpAddr>() else {
                continue;
            };
            if ip.is_loopback()
                || matches!(ip, IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80)
            {
                continue;
            }
            if let Ok(net) = IpNet::new(ip, len as u8) {
                out.push(net.trunc());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolv_conf_symlink_is_restored() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("managed-resolv.conf");
        std::fs::write(&target, "nameserver 10.255.255.254\nsearch lan\n").unwrap();
        let link = dir.path().join("resolv.conf");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        // SAFETY: only this test reads PVPN_RESOLV_CONF in this process.
        unsafe { std::env::set_var("PVPN_RESOLV_CONF", &link) };
        let b = LinuxBackend;
        let cfg = TunnelConfig {
            tundev: "pvpn-t".into(),
            ..Default::default()
        };
        let setup = DnsSetup::Split {
            proxy: DNS_LISTEN,
            domains: vec!["postech.ac.kr".into()],
        };
        let applied = b.apply_dns(&cfg, &setup).await.unwrap();
        let during = std::fs::read_to_string(&link).unwrap();
        assert!(during.contains("nameserver 127.80.86.53") && during.contains("search lan"));
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_file()
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "nameserver 10.255.255.254\nsearch lan\n",
            "link target untouched"
        );
        b.restore_dns(&applied).await.unwrap();
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            target,
            "symlink restored"
        );
        // A second apply/restore cycle on a regular file keeps it a regular file.
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "nameserver 1.1.1.1\n").unwrap();
        let applied = b.apply_dns(&cfg, &setup).await.unwrap();
        b.restore_dns(&applied).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(&link).unwrap(),
            "nameserver 1.1.1.1\n"
        );
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_file()
        );
    }

    #[test]
    fn parses_ip_json() {
        let j = r#"[{"ifname":"lo","addr_info":[{"local":"127.0.0.1","prefixlen":8}]},
            {"ifname":"eth0","addr_info":[{"local":"172.20.1.5","prefixlen":20},{"local":"fe80::1","prefixlen":64},{"local":"2001:db8::5","prefixlen":64}]},
            {"ifname":"pvpn0","addr_info":[{"local":"10.10.1.23","prefixlen":32}]}]"#;
        let nets = parse_ip_addr_json(j, Some("pvpn0"));
        assert_eq!(
            nets,
            vec![
                "172.20.0.0/20".parse::<IpNet>().unwrap(),
                "2001:db8::/64".parse().unwrap()
            ]
        );
    }
}
