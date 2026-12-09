//! Installation of the network service: systemd (Linux), launchd (macOS)
//! and the Service Control Manager (Windows). Requires administrator rights.

use anyhow::Result;
#[cfg(unix)]
use anyhow::{Context, bail};

#[cfg(target_os = "linux")]
const UNIT_PATH: &str = "/etc/systemd/system/better-postech-vpn.service";
#[cfg(target_os = "macos")]
const PLIST_PATH: &str = "/Library/LaunchDaemons/dev.franknoh.better-postech-vpn.plist";

#[cfg(unix)]
fn require_root() -> Result<()> {
    if !nix::unistd::Uid::effective().is_root() {
        bail!("administrator rights are required (try: sudo pvpn service install)");
    }
    Ok(())
}

#[cfg(unix)]
fn sh(program: &str, args: &[&str]) -> Result<()> {
    let st = std::process::Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("running {program}"))?;
    if !st.success() {
        bail!("{program} {} failed", args.join(" "));
    }
    Ok(())
}

#[cfg(unix)]
fn invoking_user(user: Option<String>) -> Option<String> {
    user.or_else(|| std::env::var("SUDO_USER").ok())
        .or_else(|| {
            std::env::var("PKEXEC_UID").ok().and_then(|uid| {
                uid.parse()
                    .ok()
                    .and_then(|u| {
                        nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(u))
                            .ok()
                            .flatten()
                    })
                    .map(|u| u.name)
            })
        })
        .filter(|u| u != "root")
}

#[cfg(target_os = "linux")]
pub fn install(user: Option<String>) -> Result<()> {
    require_root()?;
    let exe = std::env::current_exe()?.canonicalize()?;
    let user = invoking_user(user);
    // The installing user may control the service right away; group
    // membership (for other users) only takes effect at their next login.
    let allow = user
        .as_deref()
        .and_then(|u| nix::unistd::User::from_name(u).ok().flatten())
        .map(|u| format!(" --allow-uid {}", u.uid))
        .unwrap_or_default();
    let unit = format!(
        "[Unit]\n\
         Description=Better POSTECH VPN network service\n\
         After=network-online.target\n\
         Wants=network-online.target\n\n\
         [Service]\n\
         Type=simple\n\
         ExecStart={} daemon{allow}\n\
         Restart=on-failure\n\
         RestartSec=2\n\
         RuntimeDirectory=better-postech-vpn\n\
         StateDirectory=better-postech-vpn\n\
         CapabilityBoundingSet=CAP_NET_ADMIN CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_DAC_OVERRIDE CAP_KILL CAP_SETGID CAP_SETUID\n\
         NoNewPrivileges=yes\n\
         ProtectHome=read-only\n\n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        exe.display()
    );
    std::fs::write(UNIT_PATH, unit)?;
    let group = pvpn_daemon::server::SERVICE_GROUP;
    if nix::unistd::Group::from_name(group)?.is_none() {
        sh("groupadd", &["--system", group])?;
    }
    match user {
        Some(u) => {
            sh("usermod", &["-aG", group, &u])?;
            println!("Allowed {u} to control the VPN (member of '{group}').");
        }
        None => println!("Add desktop users to the '{group}' group to let them control the VPN."),
    }
    sh("systemctl", &["daemon-reload"])?;
    sh(
        "systemctl",
        &["enable", "--now", "better-postech-vpn.service"],
    )?;
    sh("systemctl", &["restart", "better-postech-vpn.service"])?;
    println!("Network service installed and started.");
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn uninstall() -> Result<()> {
    require_root()?;
    let _ = sh(
        "systemctl",
        &["disable", "--now", "better-postech-vpn.service"],
    );
    let _ = std::fs::remove_file(UNIT_PATH);
    let _ = sh("systemctl", &["daemon-reload"]);
    println!("Network service removed.");
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn install(user: Option<String>) -> Result<()> {
    require_root()?;
    let exe = std::env::current_exe()?.canonicalize()?;
    let mut extra = String::new();
    if let Some(u) = invoking_user(user) {
        if let Ok(Some(pw)) = nix::unistd::User::from_name(&u) {
            extra = format!("<string>--allow-uid</string><string>{}</string>", pw.uid);
        }
    }
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.franknoh.better-postech-vpn</string>
  <key>ProgramArguments</key><array><string>{}</string><string>daemon</string>{extra}</array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>/Library/Logs/better-postech-vpn.log</string>
</dict>
</plist>
"#,
        exe.display()
    );
    let _ = sh("launchctl", &["bootout", "system", PLIST_PATH]);
    std::fs::write(PLIST_PATH, plist)?;
    sh("launchctl", &["bootstrap", "system", PLIST_PATH])?;
    println!("Network service installed and started.");
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn uninstall() -> Result<()> {
    require_root()?;
    let _ = sh("launchctl", &["bootout", "system", PLIST_PATH]);
    let _ = std::fs::remove_file(PLIST_PATH);
    println!("Network service removed.");
    Ok(())
}

#[cfg(windows)]
pub fn install(_user: Option<String>) -> Result<()> {
    windows::install()
}

#[cfg(windows)]
pub fn uninstall() -> Result<()> {
    windows::uninstall()
}

#[cfg(windows)]
pub mod windows {
    use std::ffi::OsString;
    use std::time::Duration;

    use anyhow::Result;
    use windows_service::service::{
        ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    use windows_service::{define_windows_service, service_dispatcher};

    pub const SERVICE_NAME: &str = "BetterPOSTECHVPN";

    // Returned by CreateServiceW when a service of the same name already exists.
    const ERROR_SERVICE_EXISTS: i32 = 1073;

    pub fn install() -> Result<()> {
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )?;
        let info = ServiceInfo {
            name: OsString::from(SERVICE_NAME),
            display_name: OsString::from("Better POSTECH VPN"),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: std::env::current_exe()?,
            launch_arguments: vec![OsString::from("daemon"), OsString::from("--service")],
            dependencies: vec![],
            account_name: None,
            account_password: None,
        };
        let access = ServiceAccess::CHANGE_CONFIG
            | ServiceAccess::START
            | ServiceAccess::STOP
            | ServiceAccess::QUERY_STATUS;

        // Make install idempotent. A service left over from a previous version
        // (often pointing at an executable that has since moved or been
        // deleted) would otherwise make CreateServiceW fail with
        // ERROR_SERVICE_EXISTS, leaving a broken service that never starts. In
        // that case we reuse it and repoint it at the current executable.
        let service = match manager.create_service(&info, access) {
            Ok(service) => service,
            Err(windows_service::Error::Winapi(e))
                if e.raw_os_error() == Some(ERROR_SERVICE_EXISTS) =>
            {
                let service = manager.open_service(SERVICE_NAME, access)?;
                service.change_config(&info)?;
                service
            }
            Err(e) => return Err(e.into()),
        };
        let _ = service.set_description(
            "Network service for Better POSTECH VPN (routes and DNS for the POSTECH VPN tunnel)",
        );

        // Restart so the (possibly repointed) executable path takes effect.
        if service.query_status()?.current_state != ServiceState::Stopped {
            let _ = service.stop();
            for _ in 0..20 {
                if service.query_status()?.current_state == ServiceState::Stopped {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        service.start::<&str>(&[])?;
        println!("Network service installed and started.");
        Ok(())
    }

    pub fn uninstall() -> Result<()> {
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
        let service = manager.open_service(
            SERVICE_NAME,
            ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
        )?;
        if service.query_status()?.current_state != ServiceState::Stopped {
            let _ = service.stop();
            std::thread::sleep(Duration::from_secs(2));
        }
        service.delete()?;
        println!("Network service removed.");
        Ok(())
    }

    define_windows_service!(ffi_service_main, service_main);

    pub fn run_as_service() -> Result<()> {
        service_dispatcher::start(SERVICE_NAME, ffi_service_main)?;
        Ok(())
    }

    fn service_main(_args: Vec<OsString>) {
        use std::sync::{Arc, Mutex};
        use service_control_handler::ServiceStatusHandle;

        let status = |state, accept, wait_hint| ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint,
            process_id: None,
        };

        // The control handler runs on a separate thread and must acknowledge a
        // stop at once. Share the status handle so it can report StopPending
        // immediately: tearing down the tunnel takes a few seconds, and without
        // that report SCM (and `net stop`) would consider the stop failed and
        // the installer could not replace the locked executable.
        let handle_cell: Arc<Mutex<Option<ServiceStatusHandle>>> = Arc::new(Mutex::new(None));
        let hc = handle_cell.clone();
        let handler = service_control_handler::register(SERVICE_NAME, move |event| match event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                if let Some(h) = hc.lock().unwrap().as_ref() {
                    let _ = h.set_service_status(ServiceStatus {
                        service_type: ServiceType::OWN_PROCESS,
                        current_state: ServiceState::StopPending,
                        controls_accepted: ServiceControlAccept::empty(),
                        exit_code: ServiceExitCode::Win32(0),
                        checkpoint: 0,
                        wait_hint: Duration::from_secs(30),
                        process_id: None,
                    });
                }
                pvpn_daemon::STOP
                    .get_or_init(tokio::sync::Notify::new)
                    .notify_one();
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        });
        let Ok(handle) = handler else { return };
        *handle_cell.lock().unwrap() = Some(handle);
        let _ = handle.set_service_status(status(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            Duration::from_secs(10),
        ));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let _ = rt.block_on(pvpn_daemon::run(pvpn_daemon::ServiceOptions::default()));
        let _ = handle.set_service_status(status(
            ServiceState::Stopped,
            ServiceControlAccept::empty(),
            Duration::from_secs(0),
        ));
    }
}
