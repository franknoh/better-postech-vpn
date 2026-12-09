//! Local IPC protocol between clients (desktop app, CLI) and the privileged
//! network service. Messages are newline-delimited JSON over a Unix domain
//! socket or a Windows named pipe that is only accessible locally.

use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::policy::{Decision, MatchedRule, RoutingSpec};
use crate::rules::RuleAction;
use crate::state::{AppError, DaemonStatus};

/// Bumped on incompatible changes.
pub const PROTOCOL_VERSION: u32 = 1;
/// Maximum accepted message size.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// A string whose value is never printed by `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectRequest {
    /// Authenticated F5 session cookie (`MRHSession=...`).
    pub session_cookie: Secret,
    pub routing: RoutingSpec,
    pub auto_reconnect: bool,
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hello {
        client: String,
        protocol: u32,
    },
    GetStatus,
    /// Keep the connection open and stream status events.
    Subscribe,
    Connect(ConnectRequest),
    Disconnect,
    UpdateRouting(RoutingSpec),
    Explain {
        target: String,
    },
    Diagnostics,
    /// Sent by the OpenConnect script hook running under the service.
    Hook(HookEvent),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookEvent {
    pub token: Secret,
    pub reason: String,
    /// vpnc-script environment variables (no secrets are present in these).
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Hello {
        service: String,
        version: String,
        protocol: u32,
    },
    Ok,
    Status(DaemonStatus),
    Event(DaemonStatus),
    Explain(Explanation),
    Diagnostics(DiagnosticsReport),
    Error(AppError),
}

/// Why a destination is routed the way it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Explanation {
    pub target: String,
    /// The name, when the target was a domain.
    pub name: Option<String>,
    /// Decision for the name alone (domain rules).
    pub name_decision: Option<Decision>,
    pub addresses: Vec<AddressExplanation>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressExplanation {
    pub address: IpAddr,
    /// What the policy intends.
    pub intended: Decision,
    /// What the operating system will actually do with the current routes.
    pub effective: RuleAction,
    /// Interface name, or `None` for the system default route.
    pub interface: Option<String>,
    /// True when intended and effective differ.
    pub mismatch: bool,
    pub note: Option<String>,
    /// Other names that share this address.
    pub shared_with: Vec<(String, RuleAction)>,
    pub matched: Option<MatchedRule>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub service_version: String,
    pub platform: String,
    pub openconnect: Option<String>,
    pub dns_backend: Option<String>,
    pub route_backend: Option<String>,
    pub routes: Vec<String>,
    pub blocked: Vec<String>,
    pub learned: Vec<String>,
    pub recent_log: Vec<String>,
}
