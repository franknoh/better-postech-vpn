//! Crash recovery state. Written before system changes are made and
//! removed after they are undone, so a service restart after a crash,
//! kill or power loss can restore routes and DNS.

use std::path::PathBuf;

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

use crate::net::AppliedDns;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryState {
    pub interface: Option<String>,
    pub routes: Vec<IpNet>,
    pub blocked: Vec<IpNet>,
    pub dns: Option<AppliedDns>,
    pub openconnect_pid: Option<u32>,
}

fn path() -> PathBuf {
    pvpn_core::paths::service_state_dir().join("recovery.json")
}

impl RecoveryState {
    pub fn load() -> Option<RecoveryState> {
        let text = std::fs::read_to_string(path()).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = p.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(tmp, p)
    }

    pub fn clear() {
        let _ = std::fs::remove_file(path());
    }

    pub fn is_empty(&self) -> bool {
        self == &RecoveryState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_clear() {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: tests in this module do not run concurrently with other env readers.
        unsafe { std::env::set_var("PVPN_STATE_DIR", dir.path()) };
        let s = RecoveryState {
            interface: Some("pvpn0".into()),
            routes: vec!["141.223.0.0/17".parse().unwrap()],
            dns: Some(AppliedDns::ResolvConf {
                original: "nameserver 1.1.1.1\n".into(),
                symlink: Some("/run/NetworkManager/resolv.conf".into()),
            }),
            ..Default::default()
        };
        s.save().unwrap();
        assert_eq!(RecoveryState::load().unwrap(), s);
        RecoveryState::clear();
        assert!(RecoveryState::load().is_none());
    }
}
