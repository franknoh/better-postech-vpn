//! Supervision of the OpenConnect process.
//!
//! The session cookie is written to OpenConnect's standard input
//! (`--cookie-on-stdin`) and never appears in command-line arguments or the
//! environment. OpenConnect's output is kept in a small redacted ring buffer
//! for diagnostics and used to classify failures.
//!
//! Migration path: everything OpenConnect-specific is in this module and
//! [`crate::hook`]. Replacing the subprocess with libopenconnect means
//! implementing `spawn`/`stop` on top of `openconnect_setup_cmd_pipe`,
//! `openconnect_make_cstp_connection` and `openconnect_mainloop`, with the
//! hook replaced by the library's setup-tun callback.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pvpn_core::ipc::Secret;
use pvpn_core::state::{AppError, ErrorCode};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::controller::Command as Ctl;

#[derive(Debug, Clone)]
pub struct EngineSettings {
    pub openconnect: Option<PathBuf>,
    /// Command line OpenConnect runs as its script (`"<pvpn>" hook`).
    pub script: String,
    pub endpoint: String,
    pub token: String,
    pub interface: Option<String>,
}

/// Locates the OpenConnect executable.
pub fn find_openconnect(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return p.is_file().then(|| p.to_path_buf());
    }
    if let Some(p) = std::env::var_os("PVPN_OPENCONNECT").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let exe_name = if cfg!(windows) {
        "openconnect.exe"
    } else {
        "openconnect"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(exe_name));
        candidates.push(dir.join("openconnect").join(exe_name));
        // Bundled with the app: next to the executable (our Windows installer
        // ships openconnect/ there) or in a Tauri resource directory.
        candidates.push(dir.join("resources").join("openconnect").join(exe_name));
        candidates.push(dir.join("../Resources/openconnect").join(exe_name));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe_name)));
    }
    for d in [
        "/usr/sbin",
        "/usr/bin",
        "/usr/local/sbin",
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
    ] {
        candidates.push(Path::new(d).join(exe_name));
    }
    if cfg!(windows) {
        for base in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(pf) = std::env::var_os(base) {
                candidates.push(PathBuf::from(&pf).join("OpenConnect").join(exe_name));
                candidates.push(PathBuf::from(&pf).join("OpenConnect-GUI").join(exe_name));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub async fn openconnect_version(path: &Path) -> Option<String> {
    let child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let out = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    text.lines().next().map(|l| l.trim().to_string())
}

pub struct EngineHandle {
    pub pid: Option<u32>,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl EngineHandle {
    /// Requests a graceful stop (SIGINT: OpenConnect logs out of the
    /// session and runs the disconnect hook). Forces termination after a
    /// timeout. Does not wait; completion is reported as `EngineExited`.
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Redacts anything that looks like a session token from a log line.
pub fn redact(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for (i, part) in line.split(';').enumerate() {
        if i > 0 {
            out.push(';');
        }
        let lower = part.to_ascii_lowercase();
        if ["mrhsession", "f5_st", "cookie", "lastmrh_session", "webvpn"]
            .iter()
            .any(|k| lower.contains(k))
        {
            match part.split_once('=') {
                Some((k, _)) => {
                    out.push_str(k);
                    out.push_str("=<redacted>");
                }
                None => out.push_str(part),
            }
        } else {
            out.push_str(part);
        }
    }
    out
}

/// Maps OpenConnect output to a user-facing error code.
pub fn classify_failure(lines: &[String]) -> ErrorCode {
    let text = lines.join("\n").to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| text.contains(n));
    if has(&[
        "failed to open tun",
        "operation not permitted",
        "permission denied",
        "cannot open \"/dev/net/tun\"",
        "access is denied",
        "wintun",
    ]) && has(&["tun", "permission", "denied", "permitted"])
    {
        ErrorCode::PermissionDenied
    } else if (text.contains("/vdesk/vpn/index.php3") && text.contains("302 found"))
        || has(&[
            "cookie was rejected",
            "cookie is no longer valid",
            "session has expired",
            "session terminated by server",
            "unexpected 302",
            "my.logout.php3",
            "authentication failed",
            "invalid session",
        ])
    {
        ErrorCode::SessionExpired
    } else if has(&[
        "failed to connect to host",
        "connection refused",
        "getaddrinfo failed",
        "network is unreachable",
        "no route to host",
        "ssl connection failure",
        "failed to reconnect",
        "timed out",
    ]) {
        ErrorCode::ServerUnavailable
    } else if has(&[
        "failed to find vpn profile",
        "no vpn profile",
        "unknown protocol",
        "unsupported",
    ]) {
        ErrorCode::UnsupportedServerPolicy
    } else {
        ErrorCode::TunnelFailed
    }
}

pub async fn spawn(
    settings: &EngineSettings,
    openconnect: &Path,
    cookie: &Secret,
    generation: u64,
    events: mpsc::Sender<Ctl>,
) -> Result<EngineHandle, AppError> {
    let mut cmd = Command::new(openconnect);
    cmd.arg("--protocol=f5")
        .arg("--cookie-on-stdin")
        .arg("--non-inter")
        .arg("--reconnect-timeout")
        .arg("120")
        .arg("--script")
        .arg(&settings.script);
    if let Some(i) = &settings.interface {
        cmd.arg("--interface").arg(i);
    }
    cmd.arg(format!("https://{}/", pvpn_core::OFFICIAL_SERVER_HOST))
        .env(crate::hook::TOKEN_ENV, &settings.token)
        .env(crate::hook::SOCKET_ENV, &settings.endpoint)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    let mut child: Child = cmd.spawn().map_err(|e| {
        let code = if e.kind() == std::io::ErrorKind::PermissionDenied {
            ErrorCode::PermissionDenied
        } else {
            ErrorCode::EngineMissing
        };
        AppError::new(code, format!("cannot start OpenConnect: {e}"))
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let data = format!("{}\n", cookie.expose());
        stdin.write_all(data.as_bytes()).await.map_err(|e| {
            AppError::new(
                ErrorCode::TunnelFailed,
                format!("cannot pass session to OpenConnect: {e}"),
            )
        })?;
        drop(stdin);
    }
    let pid = child.id();

    let (line_tx, mut line_rx) = mpsc::channel::<String>(256);
    for stream in [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = line_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let _ = tx.send(redact(&l)).await;
            }
        });
    }
    drop(line_tx);

    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let mut tail: Vec<String> = Vec::new();
        let mut stop_rx = stop_rx;
        let mut stopping = false;
        let status = loop {
            tokio::select! {
                line = line_rx.recv() => {
                    if let Some(l) = line {
                        tail.push(l.clone());
                        if tail.len() > 40 { tail.remove(0); }
                        let _ = events.send(Ctl::EngineLog(l)).await;
                    }
                }
                _ = &mut stop_rx, if !stopping => {
                    stopping = true;
                    graceful_stop(&mut child).await;
                }
                st = child.wait() => break st,
            }
        };
        // Drain remaining output.
        while let Ok(l) = line_rx.try_recv() {
            tail.push(l);
        }
        let success = status.as_ref().map(|s| s.success()).unwrap_or(false);
        let error = if success || stopping {
            None
        } else {
            let code = classify_failure(&tail);
            Some(AppError::new(
                code,
                tail.iter()
                    .rev()
                    .take(6)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" / "),
            ))
        };
        let _ = events
            .send(Ctl::EngineExited {
                generation,
                success,
                error,
            })
            .await;
    });

    Ok(EngineHandle {
        pid,
        stop_tx: Some(stop_tx),
    })
}

async fn graceful_stop(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGINT,
        );
        if tokio::time::timeout(Duration::from_secs(8), child.wait())
            .await
            .is_ok()
        {
            return;
        }
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
}

/// Terminates an OpenConnect process left over from a crashed service.
pub fn kill_stale(pid: u32) {
    #[cfg(target_os = "linux")]
    {
        use nix::sys::signal::{Signal, kill};
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let is_openconnect = cmdline
            .split(|b| *b == 0)
            .take(2)
            .any(|arg| String::from_utf8_lossy(arg).ends_with("openconnect"));
        if is_openconnect {
            let p = nix::unistd::Pid::from_raw(pid as i32);
            let _ = kill(p, Signal::SIGINT);
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if kill(p, None).is_err() {
                    return;
                }
            }
            let _ = kill(p, Signal::SIGKILL);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_cookies() {
        assert_eq!(
            redact("Cookie: MRHSession=abc123; F5_ST=zz"),
            "Cookie: MRHSession=<redacted>; F5_ST=<redacted>"
        );
        assert_eq!(
            redact("Connected to 141.223.253.123:443"),
            "Connected to 141.223.253.123:443"
        );
    }

    #[test]
    fn classifies_failures() {
        let l = |s: &str| vec![s.to_string()];
        assert_eq!(
            classify_failure(&l("Failed to open tun device: Operation not permitted")),
            ErrorCode::PermissionDenied
        );
        assert_eq!(
            classify_failure(&l("Unexpected 302 result from server")),
            ErrorCode::SessionExpired
        );
        // Real OpenConnect 9.12 output for an invalid F5 session against vpn.postech.ac.kr.
        let real: Vec<String> = [
            "GET https://vpn.postech.ac.kr/vdesk/vpn/index.php3?outform=xml&client_version=2.0",
            "Connected to 141.223.253.123:443",
            "Got HTTP response: HTTP/1.0 302 Found",
            "Creating SSL connection failed",
            "Unknown error; exiting.",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(classify_failure(&real), ErrorCode::SessionExpired);
        assert_eq!(
            classify_failure(&l("Failed to connect to host vpn.postech.ac.kr")),
            ErrorCode::ServerUnavailable
        );
        assert_eq!(
            classify_failure(&l("Failed to find VPN profile on server")),
            ErrorCode::UnsupportedServerPolicy
        );
        assert_eq!(
            classify_failure(&l("something odd")),
            ErrorCode::TunnelFailed
        );
    }
}
