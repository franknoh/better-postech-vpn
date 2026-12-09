//! Service state machine tests with a fake OpenConnect process and an
//! in-memory network backend.

#![cfg(unix)]

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pvpn_core::config::Config;
use pvpn_core::ipc::{ConnectRequest, HookEvent, Secret};
use pvpn_core::policy::RoutingSpec;
use pvpn_core::rules::RuleAction;
use pvpn_core::state::{ConnState, DaemonStatus, ErrorCode};
use pvpn_daemon::controller::{Command, Controller};
use pvpn_daemon::engine::EngineSettings;
use pvpn_daemon::net::fake::FakeBackend;
use tokio::sync::{mpsc, oneshot, watch};

const TOKEN: &str = "test-token";
const COOKIE: &str = "MRHSession=s3cr3t-session";

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 'OpenConnect version v9.12-fake'; exit 0; }}\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

struct Harness {
    tx: mpsc::Sender<Command>,
    status: watch::Receiver<DaemonStatus>,
    backend: Arc<FakeBackend>,
    dir: tempfile::TempDir,
}

fn harness(script_body: &str) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: each test binary sets the same value before spawning tasks.
    unsafe { std::env::set_var("PVPN_STATE_DIR", dir.path().join("state")) };
    let oc = write_script(
        dir.path(),
        "openconnect",
        &script_body.replace("$DIR", &dir.path().display().to_string()),
    );
    let backend = Arc::new(FakeBackend::default());
    let settings = EngineSettings {
        openconnect: Some(oc),
        script: "unused".into(),
        endpoint: "unused".into(),
        token: TOKEN.into(),
        interface: Some("pvpn-test0".into()),
    };
    let (tx, status, _) = Controller::spawn(backend.clone(), settings);
    Harness {
        tx,
        status,
        backend,
        dir,
    }
}

async fn call<T>(tx: &mpsc::Sender<Command>, f: impl FnOnce(oneshot::Sender<T>) -> Command) -> T {
    let (rtx, rrx) = oneshot::channel();
    tx.send(f(rtx)).await.unwrap();
    rrx.await.unwrap()
}

async fn wait_for(
    status: &mut watch::Receiver<DaemonStatus>,
    pred: impl Fn(&DaemonStatus) -> bool,
) -> DaemonStatus {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            {
                let s = status.borrow_and_update();
                if pred(&s) {
                    return s.clone();
                }
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("timed out waiting for status")
}

fn spec(cfg: &Config) -> RoutingSpec {
    RoutingSpec::from_config(cfg)
}

fn hook(reason: &str, token: &str) -> HookEvent {
    let env: BTreeMap<String, String> = [
        ("reason", reason),
        ("TUNDEV", "pvpn-test0"),
        ("INTERNAL_IP4_ADDRESS", "10.10.1.23"),
        ("INTERNAL_IP4_DNS", "10.10.0.53"),
        ("VPNGATEWAY", "141.223.253.123"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    HookEvent {
        token: Secret(token.into()),
        reason: reason.into(),
        env,
    }
}

const SLEEPER: &str = r#"echo "$@" > "$DIR/args"
read -r cookie
echo "$cookie" > "$DIR/stdin"
trap 'exit 0' INT TERM
while true; do sleep 0.1; done"#;

#[tokio::test(flavor = "multi_thread")]
async fn connect_route_update_explain_disconnect() {
    let mut h = harness(SLEEPER);
    let mut cfg = Config::default();
    cfg.add_custom_rule("141.223.10.0/24", RuleAction::Direct)
        .unwrap();

    let r = call(&h.tx, |r| {
        Command::Connect(
            Box::new(ConnectRequest {
                session_cookie: Secret(COOKIE.into()),
                routing: spec(&cfg),
                auto_reconnect: true,
                username: Some("alice".into()),
            }),
            r,
        )
    })
    .await;
    assert!(r.is_ok(), "{r:?}");
    wait_for(&mut h.status, |s| s.state == ConnState::Connecting).await;

    // The cookie travels via stdin only.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let args = std::fs::read_to_string(h.dir.path().join("args")).unwrap();
    assert!(
        args.contains("--cookie-on-stdin")
            && args.contains("--protocol=f5")
            && args.contains("vpn.postech.ac.kr")
    );
    assert!(!args.contains("s3cr3t"));
    assert_eq!(
        std::fs::read_to_string(h.dir.path().join("stdin"))
            .unwrap()
            .trim(),
        COOKIE
    );

    // Forged hooks are rejected.
    let bad = call(&h.tx, |r| Command::Hook(hook("connect", "wrong"), r)).await;
    assert_eq!(bad.unwrap_err().code, ErrorCode::PermissionDenied);

    call(&h.tx, |r| Command::Hook(hook("connect", TOKEN), r))
        .await
        .unwrap();
    let s = wait_for(&mut h.status, |s| s.state == ConnState::Connected).await;
    assert!(s.connected_since.is_some());
    assert_eq!(s.username.as_deref(), Some("alice"));
    let routes = h.backend.snapshot_routes();
    let covers = |ip: &str| {
        routes
            .iter()
            .any(|n| n.contains(&ip.parse::<IpAddr>().unwrap()))
    };
    assert!(covers("141.223.1.1"));
    assert!(
        !covers("141.223.253.123"),
        "VPN server must stay outside the tunnel"
    );
    assert!(!covers("141.223.10.5"), "exclusion applied");
    assert!(covers("10.10.0.53"), "VPN DNS reachable");
    assert!(!covers("8.8.8.8"));
    assert!(h.backend.state.lock().unwrap().dns.is_some());

    // Explanation of an address.
    let e = call(&h.tx, |r| Command::Explain("141.223.10.5".into(), r))
        .await
        .unwrap();
    assert_eq!(e.addresses[0].intended.action, RuleAction::Direct);
    assert_eq!(e.addresses[0].effective, RuleAction::Direct);
    assert!(!e.addresses[0].mismatch);
    let e = call(&h.tx, |r| Command::Explain("141.223.253.123".into(), r))
        .await
        .unwrap();
    assert_eq!(
        e.addresses[0].intended.action,
        RuleAction::Direct,
        "transport is direct"
    );

    // Rule changes apply without reconnecting.
    cfg.set_rule_enabled("postech-cidr", false).unwrap();
    call(&h.tx, |r| Command::UpdateRouting(spec(&cfg), r))
        .await
        .unwrap();
    assert!(
        !h.backend
            .snapshot_routes()
            .iter()
            .any(|n| n.contains(&"141.223.1.1".parse::<IpAddr>().unwrap()))
    );

    // Learned DNS addresses are routed before the DNS answer is released.
    let (ack, ack_rx) = oneshot::channel();
    h.tx.send(Command::Learned(pvpn_daemon::dns::Learned {
        name: "lib.postech.ac.kr".into(),
        rule_id: "postech-domain".into(),
        action: RuleAction::Vpn,
        addrs: vec![("141.223.7.7".parse().unwrap(), 60)],
        ack,
    }))
    .await
    .unwrap();
    ack_rx.await.unwrap();
    assert!(
        h.backend
            .snapshot_routes()
            .iter()
            .any(|n| n.contains(&"141.223.7.7".parse::<IpAddr>().unwrap()))
    );

    // Switching to full tunnel reconfigures without reconnecting.
    cfg.routing.mode = pvpn_core::config::RoutingMode::Full;
    call(&h.tx, |r| Command::UpdateRouting(spec(&cfg), r))
        .await
        .unwrap();
    let routes = h.backend.snapshot_routes();
    assert!(
        routes
            .iter()
            .any(|n| n.contains(&"8.8.8.8".parse::<IpAddr>().unwrap()))
    );
    assert!(
        !routes
            .iter()
            .any(|n| n.contains(&"141.223.253.123".parse::<IpAddr>().unwrap()))
    );
    assert!(matches!(
        h.backend.state.lock().unwrap().dns,
        Some(pvpn_daemon::net::DnsSetup::Full { .. })
    ));

    call(&h.tx, Command::Disconnect).await.unwrap();
    let s = wait_for(&mut h.status, |s| s.state == ConnState::Disconnected).await;
    assert!(s.last_error.is_none());
    assert!(h.backend.snapshot_routes().is_empty());
    assert!(h.backend.state.lock().unwrap().dns.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_session_is_not_retried() {
    let mut h = harness("read -r cookie\necho 'Unexpected 302 result from server' >&2\nexit 1");
    call(&h.tx, |r| {
        Command::Connect(
            Box::new(ConnectRequest {
                session_cookie: Secret(COOKIE.into()),
                routing: spec(&Config::default()),
                auto_reconnect: true,
                username: None,
            }),
            r,
        )
    })
    .await
    .unwrap();
    let s = wait_for(&mut h.status, |s| s.state == ConnState::Failed).await;
    assert_eq!(s.last_error.unwrap().code, ErrorCode::SessionExpired);
}

#[tokio::test(flavor = "multi_thread")]
async fn transient_failure_schedules_reconnect() {
    let mut h =
        harness("read -r cookie\necho 'Failed to connect to host vpn.postech.ac.kr' >&2\nexit 1");
    call(&h.tx, |r| {
        Command::Connect(
            Box::new(ConnectRequest {
                session_cookie: Secret(COOKIE.into()),
                routing: spec(&Config::default()),
                auto_reconnect: true,
                username: None,
            }),
            r,
        )
    })
    .await
    .unwrap();
    let s = wait_for(&mut h.status, |s| s.state == ConnState::Reconnecting).await;
    assert_eq!(s.last_error.unwrap().code, ErrorCode::ServerUnavailable);
    // The user can cancel while waiting.
    call(&h.tx, Command::Disconnect).await.unwrap();
    wait_for(&mut h.status, |s| s.state == ConnState::Disconnected).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_rules_are_rejected() {
    let h = harness(SLEEPER);
    let mut s = spec(&Config::default());
    s.rules.push(pvpn_core::policy::RuleSpec {
        id: "x".into(),
        origin: pvpn_core::rules::RuleOrigin::Custom,
        value: "*bad*".into(),
        action: RuleAction::Vpn,
        enabled: true,
    });
    let r = call(&h.tx, |r| {
        Command::Connect(
            Box::new(ConnectRequest {
                session_cookie: Secret(COOKIE.into()),
                routing: s,
                auto_reconnect: false,
                username: None,
            }),
            r,
        )
    })
    .await;
    assert_eq!(r.unwrap_err().code, ErrorCode::InvalidRule);
}
