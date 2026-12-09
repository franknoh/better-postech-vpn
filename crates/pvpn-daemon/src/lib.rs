//! Privileged network service ("daemon") for Better POSTECH VPN.
//!
//! The service is the only privileged component. It receives an already
//! authenticated F5 session from an unprivileged client over local IPC,
//! runs OpenConnect against the official server, and applies the routing
//! policy (routes and scoped DNS). It has no network listener.

pub mod controller;
pub mod dns;
pub mod engine;
pub mod hook;
pub mod net;
pub mod recovery;
pub mod server;

use std::path::PathBuf;
use std::sync::Arc;

use controller::{Command, Controller};
use engine::EngineSettings;
use net::NetBackend;
use recovery::RecoveryState;

#[derive(Debug, Clone, Default)]
pub struct ServiceOptions {
    pub endpoint: Option<String>,
    pub openconnect: Option<PathBuf>,
    pub allowed_uids: Vec<u32>,
    /// Record network operations instead of performing them.
    pub dry_run: bool,
}

fn random_token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("system random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The command line OpenConnect uses to invoke this executable's hook.
pub fn hook_command() -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "pvpn".into());
    if cfg!(windows) {
        format!("\"{exe}\" hook")
    } else {
        format!("'{}' hook", exe.replace('\'', "'\\''"))
    }
}

/// Restores routes and DNS left behind by a previous run.
pub async fn recover<B: NetBackend>(backend: &B) {
    if let Some(state) = RecoveryState::load() {
        tracing::warn!("restoring network state left by a previous session");
        if let Some(pid) = state.openconnect_pid {
            engine::kill_stale(pid);
        }
        if let Some(dns) = &state.dns {
            let _ = backend.restore_dns(dns).await;
        }
        backend
            .cleanup_stale(state.interface.as_deref(), &state.routes, &state.blocked)
            .await;
        RecoveryState::clear();
    } else {
        // Routes tagged by this service are removed even without a state file.
        backend.cleanup_stale(None, &[], &[]).await;
    }
}

/// Runs the service until interrupted.
pub async fn run(opts: ServiceOptions) -> anyhow::Result<()> {
    if opts.dry_run {
        // Dry run: no system changes, but real DNS so `explain` is useful.
        let mut fake = net::fake::FakeBackend::default();
        #[cfg(unix)]
        if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
            let servers: Vec<_> = net::parse_resolv_conf(&text)
                .into_iter()
                .map(|ip| std::net::SocketAddr::new(ip, 53))
                .collect();
            if !servers.is_empty() {
                fake.underlying.dns_servers = servers;
            }
        }
        return run_with(Arc::new(fake), opts).await;
    }
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        run_with(Arc::new(net::SystemBackend), opts).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        anyhow::bail!("unsupported platform")
    }
}

pub async fn run_with<B: NetBackend>(backend: Arc<B>, opts: ServiceOptions) -> anyhow::Result<()> {
    let endpoint = opts
        .endpoint
        .clone()
        .unwrap_or_else(pvpn_core::paths::service_endpoint);
    recover(backend.as_ref()).await;
    let settings = EngineSettings {
        openconnect: opts.openconnect.clone(),
        script: hook_command(),
        endpoint: endpoint.clone(),
        token: random_token(),
        interface: backend.requested_interface(),
    };
    let (tx, status, ctl_task) = Controller::spawn(backend.clone(), settings);
    let access = server::AccessPolicy {
        allowed_uids: opts.allowed_uids.clone(),
    };
    let listen_task = {
        let (tx, status, endpoint) = (tx.clone(), status.clone(), endpoint.clone());
        tokio::spawn(async move { server::listen(&endpoint, access, tx, status).await })
    };

    shutdown_signal().await;
    tracing::info!("shutting down");
    let (rtx, rrx) = tokio::sync::oneshot::channel();
    if tx.send(Command::Shutdown(rtx)).await.is_ok() {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), rrx).await;
    }
    // Give OpenConnect time to run its disconnect hook and log out.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    listen_task.abort();
    ctl_task.abort();
    recover(backend.as_ref()).await;
    #[cfg(unix)]
    let _ = std::fs::remove_file(&endpoint);
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("signal handler");
        let mut int = signal(SignalKind::interrupt()).expect("signal handler");
        let mut hup = signal(SignalKind::hangup()).expect("signal handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
            _ = hup.recv() => {}
        }
    }
    #[cfg(windows)]
    {
        let stop = STOP.get_or_init(tokio::sync::Notify::new);
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = stop.notified() => {}
        }
    }
}

/// Lets the Windows service control handler request a stop.
#[cfg(windows)]
pub static STOP: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();
