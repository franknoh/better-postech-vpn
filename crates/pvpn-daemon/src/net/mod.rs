//! Platform network configuration: tunnel interface, routes and scoped DNS.
//!
//! Every change is recorded in [`crate::recovery::RecoveryState`] before it
//! is made, so a crashed or killed service restores the system on its next
//! start.

use std::net::{IpAddr, SocketAddr};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

use crate::hook::TunnelConfig;

pub mod fake;
#[cfg(windows)]
mod iphlp;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::LinuxBackend as SystemBackend;
#[cfg(target_os = "macos")]
pub use macos::MacBackend as SystemBackend;
#[cfg(windows)]
pub use windows::WindowsBackend as SystemBackend;

/// DNS configuration to apply while connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsSetup {
    /// Split mode: queries for `domains` (and their subdomains) go to the
    /// local DNS service at `proxy`; everything else is untouched.
    Split {
        proxy: SocketAddr,
        domains: Vec<String>,
    },
    /// Full mode: all queries go to the VPN DNS servers.
    Full {
        servers: Vec<IpAddr>,
        search: Vec<String>,
    },
}

/// What was changed, so it can be undone even after a crash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppliedDns {
    /// systemd-resolved drop-in file (Linux).
    ResolvedDropIn {
        path: String,
    },
    /// Per-link systemd-resolved configuration (Linux).
    ResolvedLink {
        interface: String,
    },
    /// /etc/resolv.conf replaced; original content kept here (Linux). When
    /// the file was a symlink (NetworkManager, resolvconf, WSL), the link
    /// target is recorded and the link itself is restored.
    ResolvConf {
        original: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symlink: Option<String>,
    },
    /// Files created under /etc/resolver (macOS).
    ResolverFiles {
        paths: Vec<String>,
    },
    /// Dynamic store DNS override for a network service (macOS).
    Scutil {
        service: String,
        original: Option<String>,
    },
    /// NRPT rules identified by comment (Windows).
    Nrpt {
        comment: String,
    },
    None,
}

/// Facts about the underlying (non-VPN) network.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnderlyingNetwork {
    /// Directly connected networks of non-tunnel interfaces.
    pub local_networks: Vec<IpNet>,
    /// System DNS servers to use for queries that do not go to the VPN.
    pub dns_servers: Vec<SocketAddr>,
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("{program} failed: {detail}")]
    Command { program: String, detail: String },
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

/// Operations a platform must provide. Implementations must be idempotent.
pub trait NetBackend: Send + Sync + 'static {
    fn name(&self) -> &'static str;
    /// Interface name to request from OpenConnect, if the platform allows naming it.
    fn requested_interface(&self) -> Option<String>;
    fn configure_interface(
        &self,
        cfg: &TunnelConfig,
    ) -> impl Future<Output = Result<(), NetError>> + Send;
    fn add_routes(
        &self,
        cfg: &TunnelConfig,
        nets: &[IpNet],
    ) -> impl Future<Output = Result<(), NetError>> + Send;
    fn remove_routes(
        &self,
        interface: &str,
        nets: &[IpNet],
    ) -> impl Future<Output = Result<(), NetError>> + Send;
    fn add_blocked(&self, nets: &[IpNet]) -> impl Future<Output = Result<(), NetError>> + Send;
    fn remove_blocked(&self, nets: &[IpNet]) -> impl Future<Output = Result<(), NetError>> + Send;
    fn apply_dns(
        &self,
        cfg: &TunnelConfig,
        setup: &DnsSetup,
    ) -> impl Future<Output = Result<AppliedDns, NetError>> + Send;
    fn restore_dns(
        &self,
        applied: &AppliedDns,
    ) -> impl Future<Output = Result<(), NetError>> + Send;
    fn flush_dns_cache(&self) -> impl Future<Output = ()> + Send;
    fn underlying(
        &self,
        tunnel_interface: Option<&str>,
    ) -> impl Future<Output = UnderlyingNetwork> + Send;
    fn interface_counters(
        &self,
        interface: &str,
    ) -> impl Future<Output = Option<(u64, u64)>> + Send;
    /// The interface that carries traffic to `dest` outside the tunnel
    /// (used with the VPN server's address to find the physical interface).
    fn route_interface(
        &self,
        _dest: std::net::IpAddr,
    ) -> impl Future<Output = Option<String>> + Send {
        async { None }
    }
    /// Removes anything left behind by a previous run.
    fn cleanup_stale(
        &self,
        interface: Option<&str>,
        routes: &[IpNet],
        blocked: &[IpNet],
    ) -> impl Future<Output = ()> + Send;
    /// Address the local DNS service listens on.
    fn dns_listen_addr(&self) -> SocketAddr;
}

/// Runs a program and returns stdout. Arguments never contain secrets.
pub(crate) async fn run(program: &str, args: &[&str]) -> Result<String, NetError> {
    run_with_input(program, args, None).await
}

pub(crate) async fn run_with_input(
    program: &str,
    args: &[&str],
    input: Option<&str>,
) -> Result<String, NetError> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    tracing::debug!(program, ?args, "exec");
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| NetError::Command {
        program: program.to_string(),
        detail: e.to_string(),
    })?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(input.as_bytes()).await?;
        drop(stdin);
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait_with_output())
        .await
        .map_err(|_| NetError::Command {
            program: program.to_string(),
            detail: "timed out".into(),
        })??;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.contains("Operation not permitted")
            || stderr.contains("Permission denied")
            || stderr.contains("Access is denied")
        {
            return Err(NetError::PermissionDenied(format!("{program}: {stderr}")));
        }
        return Err(NetError::Command {
            program: program.to_string(),
            detail: format!(
                "{}: {}",
                out.status,
                stderr.lines().take(5).collect::<Vec<_>>().join(" / ")
            ),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Parses `nameserver` lines of a resolv.conf.
pub fn parse_resolv_conf(text: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            (it.next()? == "nameserver")
                .then(|| it.next()?.split('%').next()?.parse().ok())
                .flatten()
        })
        .collect()
}

/// Domain suffixes for scoped DNS: `*.example.com` and `example.com` both
/// map to `example.com` (the local service applies exact semantics).
pub fn routing_domains(patterns: &[pvpn_core::rules::DomainPattern]) -> Vec<String> {
    let mut out: Vec<String> = patterns.iter().map(|p| p.base().to_string()).collect();
    out.push(crate::dns::DOH_CANARY.to_string());
    out.sort();
    out.dedup();
    // Drop names already covered by a shorter suffix in the list.
    let all = out.clone();
    out.retain(|d| !all.iter().any(|s| s != d && d.ends_with(&format!(".{s}"))));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolv_conf_parsing() {
        let t = "# comment\nnameserver 10.255.255.254\nnameserver fe80::1%eth0\nsearch lan\noptions edns0\n";
        assert_eq!(
            parse_resolv_conf(t),
            vec![
                "10.255.255.254".parse::<IpAddr>().unwrap(),
                "fe80::1".parse().unwrap()
            ]
        );
    }

    #[test]
    fn routing_domain_reduction() {
        let pats: Vec<_> = ["*.postech.ac.kr", "example.postech.ac.kr", "*.example.com"]
            .iter()
            .map(|s| match pvpn_core::rules::RuleTarget::parse(s).unwrap() {
                pvpn_core::rules::RuleTarget::Domain(d) => d,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            routing_domains(&pats),
            vec!["example.com", "postech.ac.kr", "use-application-dns.net"]
        );
    }
}
