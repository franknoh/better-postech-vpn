//! The OpenConnect script hook.
//!
//! OpenConnect runs `pvpn hook` (instead of the stock vpnc-script) with the
//! tunnel configuration in environment variables. The hook relays the
//! variables to the service over local IPC and waits until the service has
//! configured the interface, routes and DNS. Only an allowlist of variables
//! is forwarded.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};

use ipnet::{IpNet, Ipv4Net, Ipv6Net};
use pvpn_core::ipc::{HookEvent, Request, Response, Secret};
use pvpn_core::state::ServerPolicy;

pub const TOKEN_ENV: &str = "PVPN_HOOK_TOKEN";
pub const SOCKET_ENV: &str = "PVPN_SOCKET";

const ALLOWED_PREFIXES: &[&str] = &[
    "INTERNAL_IP4_",
    "INTERNAL_IP6_",
    "CISCO_SPLIT_",
    "CISCO_IPV6_SPLIT_",
];
const ALLOWED_NAMES: &[&str] = &[
    "reason",
    "TUNDEV",
    "TUNIDX",
    "VPNGATEWAY",
    "VPNPID",
    "CISCO_DEF_DOMAIN",
    "CISCO_BANNER",
    "CISCO_SPLIT_DNS",
    "IDLE_TIMEOUT",
    "LOG_LEVEL",
];

/// Selects the vpnc-script variables from an environment.
pub fn filter_env(vars: impl IntoIterator<Item = (String, String)>) -> BTreeMap<String, String> {
    vars.into_iter()
        .filter(|(k, _)| {
            ALLOWED_NAMES.contains(&k.as_str()) || ALLOWED_PREFIXES.iter().any(|p| k.starts_with(p))
        })
        .collect()
}

/// Appends one line to a dedicated hook log file. The hook runs as a
/// short-lived child of OpenConnect whose stderr is discarded, so this is the
/// only place its progress and failures become visible. It writes to its own
/// `hook.log` (not the service log the daemon holds open) and flushes
/// explicitly, trying a chain of locations so a single unwritable directory
/// cannot silence it.
fn hook_log(msg: &str) {
    use std::io::Write;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut candidates: Vec<std::path::PathBuf> =
        vec![pvpn_core::paths::service_state_dir().join("hook.log")];
    #[cfg(windows)]
    {
        if let Some(pd) = std::env::var_os("ProgramData") {
            candidates.push(
                std::path::PathBuf::from(pd)
                    .join(pvpn_core::paths::DIR_NAME)
                    .join("hook.log"),
            );
        }
        candidates.push(std::path::PathBuf::from(r"C:\ProgramData\better-postech-vpn\hook.log"));
    }
    if let Some(tmp) = std::env::var_os("TEMP").or_else(|| std::env::var_os("TMPDIR")) {
        candidates.push(std::path::PathBuf::from(tmp).join("pvpn-hook.log"));
    }
    for path in candidates {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            if writeln!(f, "[{secs}] HOOK pid={pid} {msg}").is_ok() {
                let _ = f.flush();
                return;
            }
        }
    }
}

/// Entry point of `pvpn hook`. Returns the process exit code.
pub async fn hook_main() -> i32 {
    hook_log("entry");
    let Ok(token) = std::env::var(TOKEN_ENV) else {
        hook_log("no token in environment (not started by the service)");
        eprintln!("pvpn hook: must be started by the Better POSTECH VPN service");
        return 2;
    };
    let endpoint =
        std::env::var(SOCKET_ENV).unwrap_or_else(|_| pvpn_core::paths::service_endpoint());
    let env = filter_env(std::env::vars());
    let reason = env.get("reason").cloned().unwrap_or_default();
    hook_log(&format!(
        "start reason={reason} endpoint={endpoint} token_len={}",
        token.len()
    ));
    let mut conn = match pvpn_core::transport::connect(&endpoint).await {
        Ok(c) => c,
        Err(e) => {
            hook_log(&format!(
                "cannot reach service: {e} (os error {:?})",
                e.raw_os_error()
            ));
            eprintln!("pvpn hook: cannot reach service: {e}");
            return 1;
        }
    };
    hook_log("connected to service");
    let req = Request::Hook(HookEvent {
        token: Secret(token),
        reason,
        env,
    });
    if let Err(e) = conn.send(&req).await {
        hook_log(&format!("send failed: {e}"));
        eprintln!("pvpn hook: {e}");
        return 1;
    }
    match conn.recv::<Response>().await {
        Ok(Some(Response::Ok)) => {
            hook_log("ok");
            0
        }
        Ok(Some(Response::Error(e))) => {
            hook_log(&format!("service error: {e}"));
            eprintln!("pvpn hook: {e}");
            1
        }
        other => {
            hook_log(&format!("unexpected reply: {other:?}"));
            eprintln!("pvpn hook: unexpected reply: {other:?}");
            1
        }
    }
}

/// Tunnel configuration provided by the server via OpenConnect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TunnelConfig {
    pub tundev: String,
    pub tunidx: Option<u32>,
    pub ip4: Option<Ipv4Addr>,
    pub ip4_netmask: Option<Ipv4Addr>,
    pub ip6: Option<Ipv6Net>,
    pub mtu: Option<u32>,
    pub dns: Vec<IpAddr>,
    pub gateway: Option<IpAddr>,
    pub default_domain: Vec<String>,
    pub split_dns: Vec<String>,
    pub includes: Vec<IpNet>,
    pub excludes: Vec<IpNet>,
    pub banner: Option<String>,
}

fn split_list(v: Option<&String>, seps: &[char]) -> Vec<String> {
    v.map(|s| {
        s.split(|c| seps.contains(&c))
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

fn split_routes(env: &BTreeMap<String, String>, prefix: &str) -> Vec<IpNet> {
    let count: usize = env.get(prefix).and_then(|v| v.parse().ok()).unwrap_or(0);
    (0..count.min(4096))
        .filter_map(|i| {
            let addr = env.get(&format!("{prefix}_{i}_ADDR"))?;
            let len = env
                .get(&format!("{prefix}_{i}_MASKLEN"))
                .and_then(|v| v.parse::<u8>().ok());
            let ip: IpAddr = addr.parse().ok()?;
            let len = len.or_else(|| {
                let mask: Ipv4Addr = env.get(&format!("{prefix}_{i}_MASK"))?.parse().ok()?;
                Some(u32::from(mask).count_ones() as u8)
            })?;
            IpNet::new(ip, len).ok().map(|n| n.trunc())
        })
        .collect()
}

impl TunnelConfig {
    pub fn from_env(env: &BTreeMap<String, String>) -> TunnelConfig {
        let mut dns: Vec<IpAddr> = split_list(env.get("INTERNAL_IP4_DNS"), &[' ', ','])
            .iter()
            .chain(split_list(env.get("INTERNAL_IP6_DNS"), &[' ', ',']).iter())
            .filter_map(|s| s.parse().ok())
            .collect();
        dns.dedup();
        let ip6 = env
            .get("INTERNAL_IP6_NETMASK")
            .and_then(|n| n.parse::<Ipv6Net>().ok())
            .or_else(|| {
                env.get("INTERNAL_IP6_ADDRESS")
                    .and_then(|a| a.parse().ok())
                    .map(|a| Ipv6Net::new(a, 128).expect("valid"))
            });
        let mut includes = split_routes(env, "CISCO_SPLIT_INC");
        includes.extend(split_routes(env, "CISCO_IPV6_SPLIT_INC"));
        let mut excludes = split_routes(env, "CISCO_SPLIT_EXC");
        excludes.extend(split_routes(env, "CISCO_IPV6_SPLIT_EXC"));
        TunnelConfig {
            tundev: env.get("TUNDEV").cloned().unwrap_or_default(),
            tunidx: env.get("TUNIDX").and_then(|v| v.parse().ok()),
            ip4: env.get("INTERNAL_IP4_ADDRESS").and_then(|v| v.parse().ok()),
            ip4_netmask: env.get("INTERNAL_IP4_NETMASK").and_then(|v| v.parse().ok()),
            ip6,
            mtu: env.get("INTERNAL_IP4_MTU").and_then(|v| v.parse().ok()),
            dns,
            gateway: env.get("VPNGATEWAY").and_then(|v| v.parse().ok()),
            default_domain: split_list(env.get("CISCO_DEF_DOMAIN"), &[' ', ',', ';']),
            split_dns: split_list(env.get("CISCO_SPLIT_DNS"), &[' ', ',', ';']),
            includes,
            excludes,
            banner: env.get("CISCO_BANNER").and_then(|b| pvpn_core_clean(b)),
        }
    }

    pub fn server_policy(&self) -> ServerPolicy {
        ServerPolicy {
            ipv4: self.ip4.map(|a| a.to_string()),
            ipv6: self.ip6.map(|n| n.to_string()),
            dns: self.dns.iter().map(ToString::to_string).collect(),
            search_domains: self.default_domain.clone(),
            split_dns: self.split_dns.clone(),
            includes: self.includes.clone(),
            excludes: self.excludes.clone(),
            full_tunnel_requested: self.includes.is_empty(),
            mtu: self.mtu,
            banner: self.banner.clone(),
        }
    }

    pub fn ip4_net(&self) -> Option<Ipv4Net> {
        self.ip4.map(|a| Ipv4Net::new(a, 32).expect("valid"))
    }
}

fn pvpn_core_clean(s: &str) -> Option<String> {
    let t: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(500)
        .collect();
    (!t.is_empty()).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn filters_unrelated_variables() {
        let f = filter_env(vec![
            ("reason".into(), "connect".into()),
            ("TUNDEV".into(), "pvpn0".into()),
            ("CISCO_SPLIT_INC".into(), "1".into()),
            ("HOME".into(), "/root".into()),
            ("PVPN_HOOK_TOKEN".into(), "secret".into()),
        ]);
        assert_eq!(
            f.keys().cloned().collect::<Vec<_>>(),
            vec!["CISCO_SPLIT_INC", "TUNDEV", "reason"]
        );
    }

    #[test]
    fn parses_tunnel_config() {
        let e = env(&[
            ("reason", "connect"),
            ("TUNDEV", "pvpn0"),
            ("INTERNAL_IP4_ADDRESS", "10.10.1.23"),
            ("INTERNAL_IP4_MTU", "1300"),
            ("INTERNAL_IP4_DNS", "141.223.1.2 141.223.1.3"),
            ("VPNGATEWAY", "141.223.253.123"),
            ("CISCO_DEF_DOMAIN", "postech.ac.kr"),
            ("CISCO_SPLIT_INC", "2"),
            ("CISCO_SPLIT_INC_0_ADDR", "141.223.0.0"),
            ("CISCO_SPLIT_INC_0_MASK", "255.255.0.0"),
            ("CISCO_SPLIT_INC_0_MASKLEN", "16"),
            ("CISCO_SPLIT_INC_1_ADDR", "10.0.0.0"),
            ("CISCO_SPLIT_INC_1_MASK", "255.0.0.0"),
            ("CISCO_SPLIT_EXC", "1"),
            ("CISCO_SPLIT_EXC_0_ADDR", "141.223.99.0"),
            ("CISCO_SPLIT_EXC_0_MASKLEN", "24"),
        ]);
        let c = TunnelConfig::from_env(&e);
        assert_eq!(c.tundev, "pvpn0");
        assert_eq!(c.ip4, Some("10.10.1.23".parse().unwrap()));
        assert_eq!(c.mtu, Some(1300));
        assert_eq!(c.dns.len(), 2);
        assert_eq!(
            c.includes,
            vec![
                "141.223.0.0/16".parse::<IpNet>().unwrap(),
                "10.0.0.0/8".parse().unwrap()
            ]
        );
        assert_eq!(
            c.excludes,
            vec!["141.223.99.0/24".parse::<IpNet>().unwrap()]
        );
        let p = c.server_policy();
        assert!(!p.full_tunnel_requested);
        assert_eq!(p.search_domains, vec!["postech.ac.kr"]);
    }

    #[test]
    fn no_split_routes_means_full_tunnel_requested() {
        let c = TunnelConfig::from_env(&env(&[
            ("TUNDEV", "utun4"),
            ("INTERNAL_IP4_ADDRESS", "10.0.0.2"),
        ]));
        assert!(c.server_policy().full_tunnel_requested);
    }
}
