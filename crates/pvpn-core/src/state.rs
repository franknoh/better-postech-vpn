//! Connection state, statistics and user-facing error codes.

use std::fmt;

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

use crate::config::RoutingMode;
use crate::dynamic::AddressConflict;
use crate::policy::RuleConflict;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnState {
    #[default]
    Disconnected,
    Connecting,
    Authenticating,
    Connected,
    Reconnecting,
    Disconnecting,
    Failed,
}

impl ConnState {
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            ConnState::Connecting
                | ConnState::Authenticating
                | ConnState::Reconnecting
                | ConnState::Disconnecting
        )
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            ConnState::Connecting
                | ConnState::Authenticating
                | ConnState::Connected
                | ConnState::Reconnecting
        )
    }
}

/// Stable error codes. Clients localize them; details go to diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidCredentials,
    MfaFailed,
    SessionExpired,
    ServerUnavailable,
    ServiceUnavailable,
    PermissionDenied,
    InvalidRule,
    RuleConflict,
    KeyringUnavailable,
    UnsupportedServerPolicy,
    BrowserRequired,
    EngineMissing,
    TunnelFailed,
    NetworkUnavailable,
    Cancelled,
    ProtocolMismatch,
    Internal,
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        f.write_str(&s)
    }
}

/// An error suitable for crossing process boundaries. `detail` is technical,
/// shown only in diagnostics, and must never contain secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {detail}")]
pub struct AppError {
    pub code: ErrorCode,
    pub detail: String,
}

impl AppError {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        AppError {
            code,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    /// Round-trip time through the tunnel to the VPN DNS server, measured.
    pub latency_ms: Option<u32>,
    /// Current throughput, measured from interface counters.
    #[serde(default)]
    pub rates: Option<Rates>,
}

/// Throughput in bits per second over the last sampling interval.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rates {
    /// Traffic inside the tunnel.
    pub vpn_rx_bps: u64,
    pub vpn_tx_bps: u64,
    /// Traffic on the physical interface that carries the VPN connection,
    /// minus the tunnel's own traffic: everything routed directly. It still
    /// includes the VPN's encryption overhead (a few percent of VPN traffic).
    /// `None` when that interface or its counters are unavailable.
    pub direct_rx_bps: Option<u64>,
    pub direct_tx_bps: Option<u64>,
}

/// Configuration the server provided for the tunnel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerPolicy {
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
    pub dns: Vec<String>,
    pub search_domains: Vec<String>,
    pub split_dns: Vec<String>,
    pub includes: Vec<IpNet>,
    pub excludes: Vec<IpNet>,
    /// The server provided no split routes, i.e. it expects a full tunnel.
    pub full_tunnel_requested: bool,
    pub mtu: Option<u32>,
    pub banner: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelInfo {
    pub interface: String,
    pub server_address: Option<String>,
    pub routes: usize,
    pub learned: usize,
    pub unrealizable: Vec<IpNet>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub state: ConnState,
    /// Unix seconds when the current session became connected.
    pub connected_since: Option<u64>,
    pub mode: RoutingMode,
    pub stats: Stats,
    pub tunnel: Option<TunnelInfo>,
    pub server_policy: Option<ServerPolicy>,
    pub rule_conflicts: Vec<RuleConflict>,
    pub address_conflicts: Vec<AddressConflict>,
    pub last_error: Option<AppError>,
    pub username: Option<String>,
}
