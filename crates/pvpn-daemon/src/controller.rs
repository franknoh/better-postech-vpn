//! The service state machine. A single task owns all state and processes
//! commands sequentially, so network changes never race each other.

use std::collections::{BTreeSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ipnet::IpNet;
use pvpn_core::config::RoutingMode;
use pvpn_core::dynamic::DynamicRoutes;
use pvpn_core::ipc::{
    AddressExplanation, ConnectRequest, DiagnosticsReport, Explanation, HookEvent, Secret,
};
use pvpn_core::plan::{PlanInput, RoutePlan, plan_routes};
use pvpn_core::policy::{Decision, DecisionReason, RoutingPolicy, RoutingSpec};
use pvpn_core::rules::{RuleAction, normalize_query_name};
use pvpn_core::state::{AppError, ConnState, DaemonStatus, ErrorCode, Stats, TunnelInfo};
use tokio::sync::{mpsc, oneshot, watch};

use crate::dns::{DnsProxy, Learned, ProxyConfig};
use crate::engine::{EngineHandle, EngineSettings};
use crate::hook::TunnelConfig;
use crate::net::{AppliedDns, DnsSetup, NetBackend, NetError, UnderlyingNetwork, routing_domains};
use crate::recovery::RecoveryState;

pub type Reply<T> = oneshot::Sender<Result<T, AppError>>;

#[derive(Debug)]
pub enum Command {
    Connect(Box<ConnectRequest>, Reply<()>),
    Disconnect(Reply<()>),
    UpdateRouting(RoutingSpec, Reply<()>),
    Hook(HookEvent, Reply<()>),
    Learned(Learned),
    EngineExited {
        generation: u64,
        success: bool,
        error: Option<AppError>,
    },
    EngineLog(String),
    Latency(Option<u32>),
    Tick,
    Explain(String, Reply<Explanation>),
    Diagnostics(oneshot::Sender<DiagnosticsReport>),
    Shutdown(oneshot::Sender<()>),
}

const MAX_RETRIES: u32 = 8;
const TICK: Duration = Duration::from_secs(1);

/// Interface counters at one point in time (bytes received, sent).
struct RateSample {
    at: Instant,
    vpn: (u64, u64),
    phys: Option<(u64, u64)>,
}

/// Throughput between two samples. Direct traffic is the physical
/// interface's traffic minus the tunnel's (whose packets also cross it,
/// encrypted).
fn compute_rates(prev: &RateSample, cur: &RateSample) -> Option<pvpn_core::state::Rates> {
    let secs = cur.at.duration_since(prev.at).as_secs_f64();
    if secs < 0.2 {
        return None;
    }
    let bps = |bytes: u64| (bytes as f64 * 8.0 / secs).round() as u64;
    let vrx = cur.vpn.0.saturating_sub(prev.vpn.0);
    let vtx = cur.vpn.1.saturating_sub(prev.vpn.1);
    let (drx, dtx) = match (prev.phys, cur.phys) {
        (Some(p), Some(c)) => (
            Some(bps(c.0.saturating_sub(p.0).saturating_sub(vrx))),
            Some(bps(c.1.saturating_sub(p.1).saturating_sub(vtx))),
        ),
        _ => (None, None),
    };
    Some(pvpn_core::state::Rates {
        vpn_rx_bps: bps(vrx),
        vpn_tx_bps: bps(vtx),
        direct_rx_bps: drx,
        direct_tx_bps: dtx,
    })
}
const NET_CHECK: Duration = Duration::from_secs(10);
const LATENCY_EVERY: Duration = Duration::from_secs(10);

struct Session {
    cookie: Secret,
    auto_reconnect: bool,
    username: Option<String>,
    engine: Option<EngineHandle>,
    user_stop: bool,
    retries: u32,
    next_retry: Option<Instant>,
}

pub struct Controller<B: NetBackend> {
    backend: Arc<B>,
    settings: EngineSettings,
    tx: mpsc::Sender<Command>,
    status_tx: watch::Sender<DaemonStatus>,
    status: DaemonStatus,
    policy: RoutingPolicy,
    session: Option<Session>,
    generation: u64,
    tunnel: Option<TunnelConfig>,
    dns_applied: Option<AppliedDns>,
    dns_mode: Option<RoutingMode>,
    proxy: Option<DnsProxy>,
    learned_tx: mpsc::Sender<Learned>,
    dynamic: DynamicRoutes,
    plan: RoutePlan,
    installed: BTreeSet<IpNet>,
    blocked: BTreeSet<IpNet>,
    underlying: UnderlyingNetwork,
    counters_base: Option<(u64, u64)>,
    /// Physical interface carrying the VPN connection, for direct throughput.
    transport_iface: Option<String>,
    rate_sample: Option<RateSample>,
    log: VecDeque<String>,
    last_net_check: Instant,
    last_latency: Instant,
    openconnect_version: Option<String>,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn net_err(e: NetError) -> AppError {
    match e {
        NetError::PermissionDenied(d) => AppError::new(ErrorCode::PermissionDenied, d),
        other => AppError::new(ErrorCode::TunnelFailed, other.to_string()),
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

impl<B: NetBackend> Controller<B> {
    /// Creates the controller and returns the command sender and status receiver.
    pub fn spawn(
        backend: Arc<B>,
        settings: EngineSettings,
    ) -> (
        mpsc::Sender<Command>,
        watch::Receiver<DaemonStatus>,
        tokio::task::JoinHandle<()>,
    ) {
        let (tx, rx) = mpsc::channel(256);
        let (status_tx, status_rx) = watch::channel(DaemonStatus::default());
        let (learned_tx, mut learned_rx) = mpsc::channel::<Learned>(256);
        // Forward learned addresses into the command queue.
        let fwd = tx.clone();
        tokio::spawn(async move {
            while let Some(l) = learned_rx.recv().await {
                if fwd.send(Command::Learned(l)).await.is_err() {
                    break;
                }
            }
        });
        let ticker = tx.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(TICK);
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                iv.tick().await;
                if ticker.send(Command::Tick).await.is_err() {
                    break;
                }
            }
        });
        let ctl = Controller {
            backend,
            settings,
            tx: tx.clone(),
            status_tx,
            status: DaemonStatus::default(),
            policy: RoutingPolicy::from_config(&pvpn_core::config::Config::default()),
            session: None,
            generation: 0,
            tunnel: None,
            dns_applied: None,
            dns_mode: None,
            proxy: None,
            learned_tx,
            dynamic: DynamicRoutes::new(),
            plan: RoutePlan::default(),
            installed: BTreeSet::new(),
            blocked: BTreeSet::new(),
            underlying: UnderlyingNetwork::default(),
            counters_base: None,
            transport_iface: None,
            rate_sample: None,
            log: VecDeque::new(),
            last_net_check: Instant::now(),
            last_latency: Instant::now() - LATENCY_EVERY,
            openconnect_version: None,
        };
        let handle = tokio::spawn(ctl.run(rx));
        (tx, status_rx, handle)
    }

    async fn run(mut self, mut rx: mpsc::Receiver<Command>) {
        self.openconnect_version =
            match crate::engine::find_openconnect(self.settings.openconnect.as_deref()) {
                Some(p) => crate::engine::openconnect_version(&p).await,
                None => None,
            };
        self.publish();
        while let Some(cmd) = rx.recv().await {
            match cmd {
                Command::Connect(req, reply) => {
                    let r = self.connect(*req).await;
                    let _ = reply.send(r);
                }
                Command::Disconnect(reply) => {
                    self.disconnect();
                    let _ = reply.send(Ok(()));
                }
                Command::UpdateRouting(spec, reply) => {
                    let r = self.update_routing(&spec).await;
                    let _ = reply.send(r);
                }
                Command::Hook(ev, reply) => self.handle_hook(ev, reply).await,
                Command::Learned(l) => {
                    let changed = self.dynamic.record(
                        &l.name,
                        &l.rule_id,
                        l.action,
                        &l.addrs,
                        Instant::now(),
                    );
                    if changed {
                        self.apply_plan().await;
                    }
                    let _ = l.ack.send(());
                }
                Command::EngineExited {
                    generation,
                    success,
                    error,
                } => self.engine_exited(generation, success, error).await,
                Command::EngineLog(line) => self.push_log(line),
                Command::Latency(ms) => {
                    if self.status.state == ConnState::Connected {
                        self.status.stats.latency_ms = ms;
                    }
                }
                Command::Tick => self.tick().await,
                Command::Explain(target, reply) => {
                    let r = self.explain(&target).await;
                    let _ = reply.send(r);
                }
                Command::Diagnostics(reply) => {
                    let _ = reply.send(self.diagnostics());
                }
                Command::Shutdown(reply) => {
                    if let Some(s) = self.session.as_mut() {
                        s.user_stop = true;
                        if let Some(e) = s.engine.as_mut() {
                            e.stop();
                        }
                    }
                    self.teardown().await;
                    let _ = reply.send(());
                    // Keep serving hooks briefly so OpenConnect can finish.
                }
            }
            self.publish();
        }
    }

    fn push_log(&mut self, line: String) {
        tracing::info!(target: "openconnect", "{line}");
        self.log.push_back(line);
        while self.log.len() > 200 {
            self.log.pop_front();
        }
    }

    fn set_state(&mut self, state: ConnState) {
        if self.status.state != state {
            tracing::info!(?state, "state");
        }
        self.status.state = state;
        if state != ConnState::Connected && state != ConnState::Reconnecting {
            self.status.connected_since = None;
            self.status.stats = Stats::default();
        }
    }

    fn fail(&mut self, err: AppError) {
        tracing::warn!(code = %err.code, detail = %err.detail, "failure");
        self.status.last_error = Some(err);
        self.set_state(ConnState::Failed);
    }

    fn publish(&mut self) {
        self.status.mode = self.policy.mode;
        self.status.rule_conflicts = self.policy.conflicts();
        self.status.address_conflicts = self.dynamic.conflicts();
        self.status.username = self.session.as_ref().and_then(|s| s.username.clone());
        self.status.tunnel = self.tunnel.as_ref().map(|t| TunnelInfo {
            interface: t.tundev.clone(),
            server_address: t.gateway.map(|g| g.to_string()),
            routes: self.installed.len(),
            learned: self.dynamic.len(),
            unrealizable: self.plan.unrealizable.clone(),
        });
        self.status.server_policy = self.tunnel.as_ref().map(|t| t.server_policy());
        let s = self.status.clone();
        self.status_tx.send_if_modified(|cur| {
            if *cur != s {
                *cur = s;
                true
            } else {
                false
            }
        });
    }

    async fn connect(&mut self, req: ConnectRequest) -> Result<(), AppError> {
        if self.session.is_some() && self.status.state.is_active() {
            return Err(AppError::new(
                ErrorCode::Internal,
                "a connection is already active",
            ));
        }
        self.policy = RoutingPolicy::from_spec(&req.routing)
            .map_err(|e| AppError::new(ErrorCode::InvalidRule, e.to_string()))?;
        if req.session_cookie.expose().trim().is_empty()
            || req.session_cookie.expose().contains('\n')
        {
            return Err(AppError::new(
                ErrorCode::SessionExpired,
                "missing or malformed session",
            ));
        }
        self.teardown().await;
        self.status.last_error = None;
        self.session = Some(Session {
            cookie: req.session_cookie,
            auto_reconnect: req.auto_reconnect,
            username: req.username,
            engine: None,
            user_stop: false,
            retries: 0,
            next_retry: None,
        });
        self.set_state(ConnState::Connecting);
        self.start_engine().await
    }

    async fn start_engine(&mut self) -> Result<(), AppError> {
        let Some(path) = crate::engine::find_openconnect(self.settings.openconnect.as_deref())
        else {
            let err = AppError::new(ErrorCode::EngineMissing, "OpenConnect was not found");
            self.session = None;
            self.fail(err.clone());
            return Err(err);
        };
        self.generation += 1;
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        match crate::engine::spawn(
            &self.settings,
            &path,
            &session.cookie,
            self.generation,
            self.tx.clone(),
        )
        .await
        {
            Ok(handle) => {
                if let Some(pid) = handle.pid {
                    let mut rec = RecoveryState::load().unwrap_or_default();
                    rec.openconnect_pid = Some(pid);
                    let _ = rec.save();
                }
                if let Some(s) = self.session.as_mut() {
                    s.engine = Some(handle);
                    s.next_retry = None;
                }
                Ok(())
            }
            Err(e) => {
                self.session = None;
                self.fail(e.clone());
                Err(e)
            }
        }
    }

    fn disconnect(&mut self) {
        let Some(s) = self.session.as_mut() else {
            if self.status.state == ConnState::Failed {
                self.status.last_error = None;
                self.set_state(ConnState::Disconnected);
            }
            return;
        };
        s.user_stop = true;
        match s.engine.as_mut() {
            Some(e) => {
                e.stop();
                self.set_state(ConnState::Disconnecting);
            }
            None => {
                // Waiting for a retry: nothing is running.
                self.session = None;
                self.set_state(ConnState::Disconnected);
            }
        }
    }

    async fn engine_exited(&mut self, generation: u64, success: bool, error: Option<AppError>) {
        if generation != self.generation {
            return;
        }
        self.teardown().await;
        let Some(s) = self.session.as_mut() else {
            if self.status.state != ConnState::Failed {
                self.set_state(ConnState::Disconnected);
            }
            return;
        };
        s.engine = None;
        if s.user_stop {
            self.session = None;
            self.set_state(ConnState::Disconnected);
            return;
        }
        let err = error.unwrap_or_else(|| {
            if success {
                AppError::new(ErrorCode::SessionExpired, "the server ended the session")
            } else {
                AppError::new(ErrorCode::TunnelFailed, "OpenConnect exited")
            }
        });
        let retryable = matches!(
            err.code,
            ErrorCode::ServerUnavailable | ErrorCode::TunnelFailed | ErrorCode::NetworkUnavailable
        );
        if s.auto_reconnect && retryable && s.retries < MAX_RETRIES {
            s.retries += 1;
            let delay = Duration::from_secs((2u64 << s.retries.min(5)).min(60));
            s.next_retry = Some(Instant::now() + delay);
            self.status.last_error = Some(err);
            self.set_state(ConnState::Reconnecting);
        } else {
            self.session = None;
            self.fail(err);
        }
    }

    async fn handle_hook(
        &mut self,
        ev: HookEvent,
        reply: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    ) {
        tracing::info!(reason = %ev.reason, "hook");
        if !constant_time_eq(ev.token.expose(), &self.settings.token) {
            tracing::warn!("hook rejected: token mismatch");
            let _ = reply.send(Err(AppError::new(
                ErrorCode::PermissionDenied,
                "invalid hook token",
            )));
            return;
        }
        // OpenConnect on Windows gives a script 10 seconds before failing the
        // connection, and bringing the tunnel up there runs PowerShell several
        // times. Acknowledge first; stop the engine ourselves if it fails.
        if cfg!(windows) && ev.reason == "connect" {
            let _ = reply.send(Ok(()));
            if self.hook(ev).await.is_err()
                && let Some(e) = self.session.as_mut().and_then(|s| s.engine.as_mut())
            {
                e.stop();
            }
            return;
        }
        let r = self.hook(ev).await;
        let _ = reply.send(r);
    }

    async fn hook(&mut self, ev: HookEvent) -> Result<(), AppError> {
        match ev.reason.as_str() {
            "pre-init" => Ok(()),
            "connect" => {
                let cfg = TunnelConfig::from_env(&ev.env);
                if cfg.tundev.is_empty() {
                    return Err(AppError::new(ErrorCode::TunnelFailed, "no tunnel device"));
                }
                match self.bring_up(cfg).await {
                    Ok(()) => {
                        self.set_state(ConnState::Connected);
                        self.status.connected_since = Some(now_unix());
                        self.status.last_error = None;
                        if let Some(s) = self.session.as_mut() {
                            s.retries = 0;
                        }
                        Ok(())
                    }
                    Err(e) => {
                        self.teardown().await;
                        self.status.last_error = Some(e.clone());
                        Err(e)
                    }
                }
            }
            "reconnect" => {
                let cfg = TunnelConfig::from_env(&ev.env);
                if !cfg.tundev.is_empty() {
                    if let Err(e) = self.backend.configure_interface(&cfg).await {
                        tracing::warn!("reconfigure after reconnect: {e}");
                    }
                    if self
                        .tunnel
                        .as_ref()
                        .map(|t| t.tundev != cfg.tundev)
                        .unwrap_or(true)
                    {
                        self.teardown().await;
                        self.bring_up(cfg).await?;
                    } else {
                        // Routes may have been removed while the link was down.
                        self.installed.clear();
                        self.blocked.clear();
                        self.apply_plan().await;
                    }
                }
                self.set_state(ConnState::Connected);
                if self.status.connected_since.is_none() {
                    self.status.connected_since = Some(now_unix());
                }
                Ok(())
            }
            "attempt-reconnect" => {
                self.set_state(ConnState::Reconnecting);
                Ok(())
            }
            "disconnect" => {
                self.teardown().await;
                Ok(())
            }
            other => {
                tracing::debug!(reason = other, "ignored hook reason");
                Ok(())
            }
        }
    }

    async fn bring_up(&mut self, cfg: TunnelConfig) -> Result<(), AppError> {
        if let Err(e) = self.backend.configure_interface(&cfg).await {
            let e = net_err(e);
            self.push_log(format!(
                "configure interface '{}' failed: {}",
                cfg.tundev, e.detail
            ));
            return Err(e);
        }
        self.underlying = self.backend.underlying(Some(&cfg.tundev)).await;
        self.counters_base = self.backend.interface_counters(&cfg.tundev).await;
        self.transport_iface = match cfg.gateway {
            Some(g) => self
                .backend
                .route_interface(g)
                .await
                .filter(|i| *i != cfg.tundev),
            None => None,
        };
        self.rate_sample = None;
        let mut rec = RecoveryState::load().unwrap_or_default();
        rec.interface = Some(cfg.tundev.clone());
        let _ = rec.save();
        self.tunnel = Some(cfg);
        self.configure_dns().await?;
        if let Err(e) = self.try_apply_plan().await {
            self.push_log(format!("apply routes failed: {}", e.detail));
            return Err(e);
        }
        Ok(())
    }

    fn vpn_dns(&self) -> Vec<SocketAddr> {
        self.tunnel
            .as_ref()
            .map(|t| t.dns.iter().map(|ip| SocketAddr::new(*ip, 53)).collect())
            .unwrap_or_default()
    }

    async fn configure_dns(&mut self) -> Result<(), AppError> {
        let Some(cfg) = self.tunnel.clone() else {
            return Ok(());
        };
        let setup = match self.policy.mode {
            RoutingMode::Full => {
                self.proxy = None;
                if cfg.dns.is_empty() {
                    None
                } else {
                    Some(DnsSetup::Full {
                        servers: cfg.dns.clone(),
                        search: cfg.default_domain.clone(),
                    })
                }
            }
            RoutingMode::Split => {
                let domains = routing_domains(&self.policy.dns_domains());
                let pc = ProxyConfig {
                    policy: self.policy.clone(),
                    vpn_dns: self.vpn_dns(),
                    upstream: self.underlying.dns_servers.clone(),
                    listen: self.backend.dns_listen_addr(),
                };
                match DnsProxy::start(pc, self.learned_tx.clone()).await {
                    Ok(p) => {
                        let addr = p.local_addr;
                        self.proxy = Some(p);
                        Some(DnsSetup::Split {
                            proxy: addr,
                            domains,
                        })
                    }
                    Err(e) => {
                        // CIDR rules still work; domain rules cannot be applied.
                        self.push_log(format!(
                            "DNS service unavailable on {}: {e}",
                            self.backend.dns_listen_addr()
                        ));
                        self.status.last_error = Some(AppError::new(
                            ErrorCode::NetworkUnavailable,
                            format!("local DNS service could not start: {e}"),
                        ));
                        None
                    }
                }
            }
        };
        if let Some(setup) = setup {
            let applied = match self.backend.apply_dns(&cfg, &setup).await {
                Ok(a) => a,
                Err(e) => {
                    let e = net_err(e);
                    self.push_log(format!("apply DNS failed: {}", e.detail));
                    return Err(e);
                }
            };
            let mut rec = RecoveryState::load().unwrap_or_default();
            rec.dns = Some(applied.clone());
            let _ = rec.save();
            self.dns_applied = Some(applied);
            self.backend.flush_dns_cache().await;
        }
        self.dns_mode = Some(self.policy.mode);
        Ok(())
    }

    async fn restore_dns(&mut self) {
        self.proxy = None;
        if let Some(applied) = self.dns_applied.take()
            && let Err(e) = self.backend.restore_dns(&applied).await
        {
            tracing::warn!("restore DNS: {e}");
        }
        self.dns_mode = None;
    }

    fn compute_plan(&self) -> RoutePlan {
        let Some(t) = self.tunnel.as_ref() else {
            return RoutePlan::default();
        };
        let mut protected = self.underlying.local_networks.clone();
        if self.policy.mode == RoutingMode::Split {
            protected.extend(
                self.underlying
                    .dns_servers
                    .iter()
                    .map(|s| IpNet::from(s.ip())),
            );
        }
        let input = PlanInput {
            transport: t.gateway.into_iter().collect(),
            protected,
            vpn_dns: t.dns.clone(),
            server_excludes: t.excludes.clone(),
            learned: self.dynamic.effective(),
            tunnel_v4: t.ip4.is_some(),
            tunnel_v6: t.ip6.is_some(),
        };
        plan_routes(&self.policy, &input)
    }

    /// Applies the current plan as a diff. New routes are added before old
    /// ones are removed so traffic never falls back to the wrong path.
    async fn apply_plan(&mut self) {
        if let Err(e) = self.try_apply_plan().await {
            self.push_log(format!("routing update failed: {}", e.detail));
            self.status.last_error = Some(e);
        }
    }

    async fn try_apply_plan(&mut self) -> Result<(), AppError> {
        let Some(t) = self.tunnel.clone() else {
            return Ok(());
        };
        let plan = self.compute_plan();
        let want: BTreeSet<IpNet> = plan.tunnel.iter().copied().collect();
        let want_blocked: BTreeSet<IpNet> = plan.blocked.iter().copied().collect();
        let add: Vec<IpNet> = want.difference(&self.installed).copied().collect();
        let remove: Vec<IpNet> = self.installed.difference(&want).copied().collect();
        let add_b: Vec<IpNet> = want_blocked.difference(&self.blocked).copied().collect();
        let remove_b: Vec<IpNet> = self.blocked.difference(&want_blocked).copied().collect();

        let mut rec = RecoveryState::load().unwrap_or_default();
        rec.interface = Some(t.tundev.clone());
        rec.routes = self.installed.union(&want).copied().collect();
        rec.blocked = self.blocked.union(&want_blocked).copied().collect();
        let _ = rec.save();

        if !add.is_empty() {
            self.backend.add_routes(&t, &add).await.map_err(net_err)?;
            self.installed.extend(add.iter().copied());
        }
        if !add_b.is_empty() {
            self.backend.add_blocked(&add_b).await.map_err(net_err)?;
            self.blocked.extend(add_b.iter().copied());
        }
        if !remove.is_empty() {
            let _ = self.backend.remove_routes(&t.tundev, &remove).await;
            for r in &remove {
                self.installed.remove(r);
            }
        }
        if !remove_b.is_empty() {
            let _ = self.backend.remove_blocked(&remove_b).await;
            for r in &remove_b {
                self.blocked.remove(r);
            }
        }
        rec.routes = self.installed.iter().copied().collect();
        rec.blocked = self.blocked.iter().copied().collect();
        let _ = rec.save();
        self.plan = plan;
        Ok(())
    }

    /// Undoes all network changes. Safe to call repeatedly.
    async fn teardown(&mut self) {
        self.restore_dns().await;
        if let Some(t) = self.tunnel.take() {
            let routes: Vec<IpNet> = self.installed.iter().copied().collect();
            let _ = self.backend.remove_routes(&t.tundev, &routes).await;
        }
        let blocked: Vec<IpNet> = self.blocked.iter().copied().collect();
        if !blocked.is_empty() {
            let _ = self.backend.remove_blocked(&blocked).await;
        }
        self.installed.clear();
        self.blocked.clear();
        self.dynamic.clear();
        self.plan = RoutePlan::default();
        self.counters_base = None;
        self.transport_iface = None;
        self.rate_sample = None;
        self.status.stats.rates = None;
        RecoveryState::clear();
    }

    async fn update_routing(&mut self, spec: &RoutingSpec) -> Result<(), AppError> {
        let policy = RoutingPolicy::from_spec(spec)
            .map_err(|e| AppError::new(ErrorCode::InvalidRule, e.to_string()))?;
        let mode_changed = policy.mode != self.policy.mode;
        let domains_changed = policy.dns_domains() != self.policy.dns_domains();
        self.policy = policy;
        let p = self.policy.clone();
        self.dynamic
            .retain_rules(|id, action| p.active_rules().any(|r| r.id == id && r.action == action));
        if self.tunnel.is_some() {
            if mode_changed || domains_changed {
                // DNS scoping changes without reconnecting the tunnel.
                self.restore_dns().await;
                self.configure_dns().await?;
            } else if let Some(proxy) = &self.proxy {
                proxy.update(|c| c.policy = p.clone());
            }
            self.apply_plan().await;
        }
        Ok(())
    }

    async fn tick(&mut self) {
        // Scheduled reconnection.
        let due = self.session.as_ref().is_some_and(|s| {
            s.engine.is_none() && s.next_retry.is_some_and(|t| Instant::now() >= t)
        });
        if due {
            self.set_state(ConnState::Reconnecting);
            let _ = self.start_engine().await;
        }
        let Some(t) = self.tunnel.clone() else { return };
        if self.status.state != ConnState::Connected {
            return;
        }
        if let Some((rx, tx)) = self.backend.interface_counters(&t.tundev).await {
            let (brx, btx) = self.counters_base.unwrap_or((0, 0));
            self.status.stats.rx_bytes = rx.saturating_sub(brx);
            self.status.stats.tx_bytes = tx.saturating_sub(btx);
            let phys = match &self.transport_iface {
                Some(i) => self.backend.interface_counters(i).await,
                None => None,
            };
            let now = RateSample {
                at: Instant::now(),
                vpn: (rx, tx),
                phys,
            };
            if let Some(prev) = &self.rate_sample {
                self.status.stats.rates = compute_rates(prev, &now);
            }
            self.rate_sample = Some(now);
        }
        if self.dynamic.expire(Instant::now()) {
            self.apply_plan().await;
        }
        if self.last_net_check.elapsed() >= NET_CHECK {
            self.last_net_check = Instant::now();
            let u = self.backend.underlying(Some(&t.tundev)).await;
            if u != self.underlying {
                tracing::info!("underlying network changed");
                self.underlying = u;
                if let Some(g) = t.gateway {
                    self.transport_iface = self
                        .backend
                        .route_interface(g)
                        .await
                        .filter(|i| *i != t.tundev);
                    self.rate_sample = None;
                }
                if let Some(proxy) = &self.proxy {
                    let up = self.underlying.dns_servers.clone();
                    proxy.update(|c| c.upstream = up);
                }
                self.apply_plan().await;
                self.backend.flush_dns_cache().await;
            }
        }
        if self.last_latency.elapsed() >= LATENCY_EVERY {
            self.last_latency = Instant::now();
            if let Some(server) = self.vpn_dns().first().copied() {
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let ms = crate::dns::probe_latency(server).await;
                    let _ = tx.send(Command::Latency(ms)).await;
                });
            }
        }
    }

    async fn explain(&mut self, target: &str) -> Result<Explanation, AppError> {
        let target = target.trim();
        let mut notes = Vec::new();
        let connected = self.status.state == ConnState::Connected && self.tunnel.is_some();
        let (name, addrs): (Option<String>, Vec<IpAddr>) = if let Ok(ip) = target.parse::<IpAddr>()
        {
            (None, vec![ip])
        } else {
            let name = normalize_query_name(target).ok_or_else(|| {
                AppError::new(ErrorCode::InvalidRule, "not a valid host name or address")
            })?;
            let via_vpn = matches!(self.policy.match_domain(&name), Some(m) if m.action == RuleAction::Vpn)
                && connected;
            let servers = if via_vpn {
                self.vpn_dns()
            } else if connected {
                self.underlying.dns_servers.clone()
            } else {
                self.backend.underlying(None).await.dns_servers
            };
            let resolved = crate::dns::resolve(&name, &servers).await;
            if resolved.is_empty() {
                notes.push("name_not_resolved".to_string());
            }
            (Some(name), resolved.into_iter().map(|(ip, _)| ip).collect())
        };
        let name_decision = name.as_deref().map(|n| self.policy.decide(Some(n), None));
        if name.is_some() {
            notes.push("doh_bypass".to_string());
        }
        if !connected {
            notes.push("not_connected".to_string());
        }
        let gateway = self.tunnel.as_ref().and_then(|t| t.gateway);
        let mut out = Vec::new();
        for ip in addrs {
            let mut intended = self.policy.decide(name.as_deref(), Some(ip));
            if Some(ip) == gateway {
                intended = Decision {
                    action: RuleAction::Direct,
                    reason: DecisionReason::Transport,
                };
            }
            let effective = if connected && self.plan.routes_through_tunnel(ip) {
                RuleAction::Vpn
            } else {
                RuleAction::Direct
            };
            let shared_with: Vec<(String, RuleAction)> = self
                .dynamic
                .names_for(ip)
                .into_iter()
                .filter(|(n, _)| Some(n) != name.as_ref())
                .collect();
            let mut note = None;
            if connected && intended.action != effective {
                note = Some(if self.plan.unrealizable.iter().any(|n| n.contains(&ip)) {
                    "unrealizable_family"
                } else if shared_with.iter().any(|(_, a)| *a != intended.action) {
                    "shared_address"
                } else if matches!(&intended.reason, DecisionReason::Rule(m) if m.value.contains('.') && !m.value.contains('/')) {
                    "pending_dns"
                } else if self.underlying.local_networks.iter().any(|n| n.contains(&ip)) || self.underlying.dns_servers.iter().any(|s| s.ip() == ip) {
                    "protected_local"
                } else {
                    "server_policy"
                }
                .to_string());
            }
            if self.plan.is_blocked(ip) {
                note = Some("blocked_no_tunnel_family".to_string());
            }
            let matched = match &intended.reason {
                DecisionReason::Rule(m) => Some(m.clone()),
                _ => None,
            };
            out.push(AddressExplanation {
                address: ip,
                mismatch: connected && intended.action != effective,
                interface: (effective == RuleAction::Vpn)
                    .then(|| self.tunnel.as_ref().map(|t| t.tundev.clone()))
                    .flatten(),
                intended,
                effective,
                note,
                shared_with,
                matched,
            });
        }
        Ok(Explanation {
            target: target.to_string(),
            name,
            name_decision,
            addresses: out,
            notes,
        })
    }

    fn diagnostics(&self) -> DiagnosticsReport {
        DiagnosticsReport {
            service_version: pvpn_core::VERSION.to_string(),
            platform: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            openconnect: self.openconnect_version.clone(),
            dns_backend: self.dns_applied.as_ref().map(|d| format!("{d:?}")),
            route_backend: Some(self.backend.name().to_string()),
            routes: self.installed.iter().map(ToString::to_string).collect(),
            blocked: self.blocked.iter().map(ToString::to_string).collect(),
            learned: self
                .dynamic
                .effective()
                .iter()
                .map(|l| {
                    format!(
                        "{} {} {}{}",
                        l.ip,
                        l.action,
                        l.names.join(","),
                        if l.conflict { " (conflict)" } else { "" }
                    )
                })
                .collect(),
            recent_log: self.log.iter().rev().take(80).rev().cloned().collect(),
        }
    }

    #[doc(hidden)]
    pub fn token(&self) -> &str {
        &self.settings.token
    }
}

#[cfg(test)]
mod rate_tests {
    use super::*;

    #[test]
    fn direct_rate_excludes_tunnel_traffic() {
        let t0 = Instant::now();
        let prev = RateSample {
            at: t0,
            vpn: (1_000, 2_000),
            phys: Some((10_000, 20_000)),
        };
        let cur = RateSample {
            at: t0 + Duration::from_secs(2),
            vpn: (1_000 + 250_000, 2_000 + 50_000),
            phys: Some((10_000 + 260_000 + 125_000, 20_000 + 55_000 + 25_000)),
        };
        let r = compute_rates(&prev, &cur).unwrap();
        assert_eq!(r.vpn_rx_bps, 1_000_000);
        assert_eq!(r.vpn_tx_bps, 200_000);
        // 135 KB over 2 s outside the tunnel (incl. 10 KB transport overhead).
        assert_eq!(r.direct_rx_bps, Some(540_000));
        assert_eq!(r.direct_tx_bps, Some(120_000));
    }

    #[test]
    fn missing_physical_counters_give_no_direct_rate() {
        let t0 = Instant::now();
        let prev = RateSample {
            at: t0,
            vpn: (0, 0),
            phys: None,
        };
        let cur = RateSample {
            at: t0 + Duration::from_secs(1),
            vpn: (125, 0),
            phys: None,
        };
        let r = compute_rates(&prev, &cur).unwrap();
        assert_eq!((r.vpn_rx_bps, r.direct_rx_bps), (1_000, None));
        // Counter resets never produce huge numbers.
        let back = RateSample {
            at: t0 + Duration::from_secs(2),
            vpn: (0, 0),
            phys: None,
        };
        assert_eq!(compute_rates(&cur, &back).unwrap().vpn_rx_bps, 0);
    }
}
