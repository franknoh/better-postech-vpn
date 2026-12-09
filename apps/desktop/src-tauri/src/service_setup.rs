//! Installs the network service with the platform's administrator prompt.
//! The bundled `pvpn` executable does the actual work
//! (`pvpn service install`), so the CLI and the app install the same thing.

use std::path::PathBuf;

use pvpn_core::state::{AppError, ErrorCode};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

fn pvpn_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "pvpn.exe" } else { "pvpn" };
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join(name);
    if beside.exists() {
        return Some(beside);
    }
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(name))
            .find(|c| c.exists())
    })
}

fn current_user() -> Option<String> {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
}

pub async fn install(app: &AppHandle) -> Result<(), AppError> {
    let pvpn = pvpn_path().ok_or_else(|| {
        AppError::new(
            ErrorCode::ServiceUnavailable,
            "the pvpn executable was not found next to the app",
        )
    })?;
    let st = app.state::<AppState>();
    st.log(format!(
        "installing network service with {}",
        pvpn.display()
    ));
    let status = tokio::task::spawn_blocking(move || run_elevated(&pvpn))
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?;
    match status {
        Ok(true) => Ok(()),
        Ok(false) => Err(AppError::new(
            ErrorCode::PermissionDenied,
            "installation was cancelled or failed",
        )),
        Err(e) => Err(AppError::new(ErrorCode::Internal, e.to_string())),
    }
}

#[cfg(target_os = "linux")]
fn run_elevated(pvpn: &std::path::Path) -> std::io::Result<bool> {
    let mut cmd = std::process::Command::new("pkexec");
    cmd.arg(pvpn).args(["service", "install"]);
    if let Some(u) = current_user() {
        cmd.args(["--user", &u]);
    }
    Ok(cmd.status()?.success())
}

#[cfg(target_os = "macos")]
fn run_elevated(pvpn: &std::path::Path) -> std::io::Result<bool> {
    // Quote for the shell inside AppleScript, then for the AppleScript string.
    let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut shell = format!("{} service install", sh_quote(&pvpn.display().to_string()));
    if let Some(u) = current_user() {
        shell.push_str(&format!(" --user {}", sh_quote(&u)));
    }
    let script = format!(
        "do shell script \"{}\" with prompt \"Better VPN needs to install its network service.\" with administrator privileges",
        shell.replace('\\', "\\\\").replace('"', "\\\"")
    );
    Ok(std::process::Command::new("osascript")
        .args(["-e", &script])
        .status()?
        .success())
}

#[cfg(windows)]
fn run_elevated(pvpn: &std::path::Path) -> std::io::Result<bool> {
    let _ = current_user;
    let path = pvpn.display().to_string().replace('\'', "''");
    let ps = format!(
        "$p = Start-Process -FilePath '{path}' -ArgumentList 'service','install' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode"
    );
    Ok(std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .status()?
        .success())
}
