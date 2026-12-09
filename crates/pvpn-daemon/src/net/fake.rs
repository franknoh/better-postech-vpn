//! An in-memory backend that records operations. Used by tests and by
//! `pvpn daemon --dry-run` to exercise the service without touching the system.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Mutex;

use ipnet::IpNet;

use super::{AppliedDns, DnsSetup, NetBackend, NetError, UnderlyingNetwork};
use crate::hook::TunnelConfig;

#[derive(Debug, Default)]
pub struct FakeState {
    pub interface_configured: Option<String>,
    pub routes: BTreeSet<IpNet>,
    pub blocked: BTreeSet<IpNet>,
    pub dns: Option<DnsSetup>,
    pub log: Vec<String>,
}

#[derive(Debug)]
pub struct FakeBackend {
    pub state: Mutex<FakeState>,
    pub underlying: UnderlyingNetwork,
    pub listen: SocketAddr,
}

impl Default for FakeBackend {
    fn default() -> Self {
        FakeBackend {
            state: Mutex::new(FakeState::default()),
            underlying: UnderlyingNetwork {
                local_networks: vec!["192.168.0.0/24".parse().expect("valid")],
                dns_servers: vec![SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1)),
                    53,
                )],
            },
            listen: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        }
    }
}

impl FakeBackend {
    pub fn snapshot_routes(&self) -> Vec<IpNet> {
        self.state
            .lock()
            .expect("lock")
            .routes
            .iter()
            .copied()
            .collect()
    }
}

impl NetBackend for FakeBackend {
    fn name(&self) -> &'static str {
        "dry-run"
    }
    fn requested_interface(&self) -> Option<String> {
        Some("pvpn-test0".into())
    }
    fn dns_listen_addr(&self) -> SocketAddr {
        self.listen
    }
    async fn configure_interface(&self, cfg: &TunnelConfig) -> Result<(), NetError> {
        let mut s = self.state.lock().expect("lock");
        s.interface_configured = Some(cfg.tundev.clone());
        s.log.push(format!("configure {}", cfg.tundev));
        Ok(())
    }
    async fn add_routes(&self, _cfg: &TunnelConfig, nets: &[IpNet]) -> Result<(), NetError> {
        let mut s = self.state.lock().expect("lock");
        s.routes.extend(nets.iter().copied());
        s.log.push(format!("add {} routes", nets.len()));
        Ok(())
    }
    async fn remove_routes(&self, _interface: &str, nets: &[IpNet]) -> Result<(), NetError> {
        let mut s = self.state.lock().expect("lock");
        for n in nets {
            s.routes.remove(n);
        }
        s.log.push(format!("remove {} routes", nets.len()));
        Ok(())
    }
    async fn add_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        self.state
            .lock()
            .expect("lock")
            .blocked
            .extend(nets.iter().copied());
        Ok(())
    }
    async fn remove_blocked(&self, nets: &[IpNet]) -> Result<(), NetError> {
        let mut s = self.state.lock().expect("lock");
        for n in nets {
            s.blocked.remove(n);
        }
        Ok(())
    }
    async fn apply_dns(
        &self,
        _cfg: &TunnelConfig,
        setup: &DnsSetup,
    ) -> Result<AppliedDns, NetError> {
        self.state.lock().expect("lock").dns = Some(setup.clone());
        Ok(AppliedDns::None)
    }
    async fn restore_dns(&self, _applied: &AppliedDns) -> Result<(), NetError> {
        self.state.lock().expect("lock").dns = None;
        Ok(())
    }
    async fn flush_dns_cache(&self) {}
    async fn underlying(&self, _tunnel_interface: Option<&str>) -> UnderlyingNetwork {
        self.underlying.clone()
    }
    async fn interface_counters(&self, _interface: &str) -> Option<(u64, u64)> {
        Some((1024, 512))
    }
    async fn route_interface(&self, _dest: std::net::IpAddr) -> Option<String> {
        Some("eth0".into())
    }
    async fn cleanup_stale(&self, _interface: Option<&str>, _routes: &[IpNet], _blocked: &[IpNet]) {
        let mut s = self.state.lock().expect("lock");
        s.routes.clear();
        s.blocked.clear();
        s.dns = None;
    }
}
