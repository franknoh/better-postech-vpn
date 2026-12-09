//! Human-readable output.

use pvpn_core::config::{Config, RoutingMode};
use pvpn_core::ipc::{DiagnosticsReport, Explanation};
use pvpn_core::policy::{ConflictKind, DecisionReason, RuleConflict};
use pvpn_core::rules::{RuleAction, RuleOrigin};
use pvpn_core::state::{AppError, ConnState, DaemonStatus, ErrorCode};

pub fn describe_error(e: &AppError) -> String {
    let base = match e.code {
        ErrorCode::InvalidCredentials => "HEMOS ID or password is incorrect",
        ErrorCode::MfaFailed => "the verification code was not accepted",
        ErrorCode::SessionExpired => "the sign-in session expired; connect again",
        ErrorCode::ServerUnavailable => "cannot reach vpn.postech.ac.kr",
        ErrorCode::ServiceUnavailable => {
            "the network service is not running (install it with `sudo pvpn service install`)"
        }
        ErrorCode::PermissionDenied => "permission denied",
        ErrorCode::InvalidRule => "invalid routing rule",
        ErrorCode::RuleConflict => "conflicting routing rules",
        ErrorCode::KeyringUnavailable => "the system credential store is unavailable",
        ErrorCode::UnsupportedServerPolicy => {
            "the server requires a policy this client does not support"
        }
        ErrorCode::BrowserRequired => "this step must be completed in a web browser",
        ErrorCode::EngineMissing => "OpenConnect is not installed",
        ErrorCode::TunnelFailed => "the tunnel could not be established",
        ErrorCode::NetworkUnavailable => "the network is unavailable",
        ErrorCode::Cancelled => "cancelled",
        ErrorCode::ProtocolMismatch => "unexpected response",
        ErrorCode::Internal => "internal error",
    };
    if e.detail.is_empty() {
        base.to_string()
    } else {
        format!("{base} ({})", e.detail)
    }
}

pub fn describe_conflict(c: &RuleConflict) -> String {
    match c.kind {
        ConflictKind::Contradiction => format!(
            "{} and {} target the same value; the exclusion wins",
            c.rule_id, c.other_rule_id
        ),
        ConflictKind::Shadowed => format!(
            "{} never applies because {} excludes all of it",
            c.rule_id, c.other_rule_id
        ),
        ConflictKind::NoEffect => format!(
            "{} excludes addresses that are not routed through the VPN anyway",
            c.rule_id
        ),
    }
}

pub fn human_bytes(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1000.0 && i < U.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

fn state_name(s: ConnState) -> &'static str {
    match s {
        ConnState::Disconnected => "Disconnected",
        ConnState::Connecting => "Connecting…",
        ConnState::Authenticating => "Authenticating…",
        ConnState::Connected => "Connected",
        ConnState::Reconnecting => "Reconnecting…",
        ConnState::Disconnecting => "Disconnecting…",
        ConnState::Failed => "Connection failed",
    }
}

pub fn print_status(s: &DaemonStatus) {
    println!("{}", state_name(s.state));
    if let Some(since) = s.connected_since {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(since);
        let t = now.saturating_sub(since);
        println!(
            "  Time      {:02}:{:02}:{:02}",
            t / 3600,
            t / 60 % 60,
            t % 60
        );
    }
    println!("  Server    POSTECH ({})", pvpn_core::OFFICIAL_SERVER_HOST);
    if s.state == ConnState::Connected {
        println!(
            "  Latency   {}",
            s.stats
                .latency_ms
                .map(|m| format!("{m} ms"))
                .unwrap_or_else(|| "—".into())
        );
        println!(
            "  Traffic   {} received, {} sent",
            human_bytes(s.stats.rx_bytes),
            human_bytes(s.stats.tx_bytes)
        );
        if let Some(r) = &s.stats.rates {
            let mbps = |b: u64| format!("{:.1}", b as f64 / 1e6);
            let direct = match (r.direct_rx_bps, r.direct_tx_bps) {
                (Some(d), Some(u)) => format!(" · direct ↓{} ↑{} Mbps", mbps(d), mbps(u)),
                _ => String::new(),
            };
            println!(
                "  Speed     VPN ↓{} ↑{} Mbps{direct}",
                mbps(r.vpn_rx_bps),
                mbps(r.vpn_tx_bps)
            );
        }
    }
    println!(
        "  Routing   {}",
        if s.mode == RoutingMode::Split {
            "split tunnel"
        } else {
            "full tunnel"
        }
    );
    if let Some(e) = &s.last_error {
        println!(
            "  Error     {}",
            describe_error(&AppError::new(e.code, String::new()))
        );
    }
    if let Some(p) = &s.server_policy
        && p.full_tunnel_requested
        && s.mode == RoutingMode::Split
    {
        println!(
            "  Note      the server provided no split routes; only your routing rules use the VPN"
        );
    }
    for c in &s.address_conflicts {
        println!(
            "  Shared    {} is used by {} (VPN) and {} (direct); routed through the VPN",
            c.ip,
            c.vpn_names.join(", "),
            c.direct_names.join(", ")
        );
    }
}

pub fn print_rules(cfg: &Config) {
    let rules = cfg.rules();
    println!("Built-in rules");
    for r in rules.iter().filter(|r| r.origin == RuleOrigin::Builtin) {
        println!(
            "  [{}] {:<28} {}  ({})",
            if r.enabled { "on " } else { "off" },
            r.target.display(),
            if r.action == RuleAction::Vpn {
                "VPN"
            } else {
                "direct"
            },
            r.id
        );
    }
    println!("Custom rules");
    let custom: Vec<_> = rules
        .iter()
        .filter(|r| r.origin == RuleOrigin::Custom)
        .collect();
    if custom.is_empty() {
        println!("  (none)");
    }
    for r in custom {
        println!(
            "  [{}] {:<28} {}  ({})",
            if r.enabled { "on " } else { "off" },
            r.target.display(),
            if r.action == RuleAction::Vpn {
                "VPN"
            } else {
                "direct"
            },
            r.id
        );
    }
    for i in cfg.rule_issues() {
        println!("  invalid: {} — {}", i.rule_id, i.message);
    }
    if cfg.routing.mode == RoutingMode::Full {
        println!("Full tunnel is active: these rules are kept but not applied.");
    }
}

fn reason(r: &DecisionReason) -> String {
    match r {
        DecisionReason::FullTunnel => "full tunnel".into(),
        DecisionReason::Rule(m) => format!(
            "rule {} ({}{})",
            m.value,
            m.id,
            if m.origin == RuleOrigin::Builtin {
                ", built-in"
            } else {
                ""
            }
        ),
        DecisionReason::Default => "no rule matches".into(),
        DecisionReason::Transport => "VPN server connection".into(),
        DecisionReason::ServerExcluded => "excluded by the server".into(),
    }
}

fn note_text(n: &str) -> &'static str {
    match n {
        "unrealizable_family" => "the tunnel has no address of this IP version",
        "shared_address" => "another name on this address requires the VPN",
        "pending_dns" => {
            "applied when an application resolves the name through the system resolver"
        }
        "protected_local" => "kept on the local network",
        "blocked_no_tunnel_family" => {
            "blocked to prevent a leak (no tunnel address of this IP version)"
        }
        "server_policy" => "server routing policy",
        "doh_bypass" => "applications using their own DNS-over-HTTPS bypass domain rules",
        "not_connected" => "not connected: showing the intended policy only",
        "name_not_resolved" => "the name did not resolve",
        _ => "",
    }
}

pub fn print_explanation(e: &Explanation) {
    if let (Some(name), Some(d)) = (&e.name, &e.name_decision) {
        println!(
            "{name}: {} by name — {}",
            if d.action == RuleAction::Vpn {
                "VPN"
            } else {
                "direct"
            },
            reason(&d.reason)
        );
    }
    for a in &e.addresses {
        let act = |x: RuleAction| {
            if x == RuleAction::Vpn {
                "VPN"
            } else {
                "direct"
            }
        };
        let via = a
            .interface
            .as_deref()
            .map(|i| format!("via {i}"))
            .unwrap_or_default();
        println!(
            "  {:<40} {:<6} {:<14} {}",
            a.address.to_string(),
            act(a.intended.action),
            via,
            reason(&a.intended.reason)
        );
        if a.mismatch {
            println!(
                "    actually {}: {}",
                act(a.effective),
                a.note
                    .as_deref()
                    .map(note_text)
                    .unwrap_or("differs from the intended route")
            );
        } else if let Some(n) = &a.note {
            println!("    {}", note_text(n));
        }
        for (n, act) in &a.shared_with {
            println!(
                "    shared with {n} ({})",
                if *act == RuleAction::Vpn {
                    "VPN"
                } else {
                    "direct"
                }
            );
        }
    }
    for n in &e.notes {
        println!("note: {}", note_text(n));
    }
}

pub fn print_diagnostics(s: &DaemonStatus, d: &DiagnosticsReport) {
    println!("Service      {} ({})", d.service_version, d.platform);
    println!(
        "OpenConnect  {}",
        d.openconnect.as_deref().unwrap_or("not found")
    );
    println!(
        "Routes       {} [{}]",
        d.routes.len(),
        d.route_backend.as_deref().unwrap_or("-")
    );
    println!("DNS          {}", d.dns_backend.as_deref().unwrap_or("-"));
    if let Some(t) = &s.tunnel {
        println!("Interface    {}", t.interface);
    }
    if let Some(p) = &s.server_policy {
        println!(
            "Server       address {} · DNS {} · split routes {} · excludes {}",
            p.ipv4.as_deref().unwrap_or("-"),
            p.dns.join(" "),
            p.includes.len(),
            p.excludes.len()
        );
    }
    for r in &d.routes {
        println!("  route   {r}");
    }
    for r in &d.blocked {
        println!("  blocked {r}");
    }
    for l in &d.learned {
        println!("  learned {l}");
    }
    if !d.recent_log.is_empty() {
        println!("Recent OpenConnect output:");
        for l in &d.recent_log {
            println!("  {l}");
        }
    }
}
