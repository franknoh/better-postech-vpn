//! Native system tray. Where the desktop has no tray host (for example GNOME
//! without an AppIndicator extension), the tray is reported unavailable and
//! closing the window quits instead of hiding it.

use pvpn_core::config::RoutingMode;
use pvpn_core::state::ConnState;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::state::{AppState, ServiceState, Snapshot};

pub struct TrayItems {
    icon: TrayIcon,
    status: MenuItem<Wry>,
    toggle: MenuItem<Wry>,
    split: CheckMenuItem<Wry>,
    full: CheckMenuItem<Wry>,
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

const CONNECTED: &[u8] = include_bytes!("../icons/tray/connected.png");
const DISCONNECTED: &[u8] = include_bytes!("../icons/tray/disconnected.png");
const TEMPLATE_CONNECTED: &[u8] = include_bytes!("../icons/tray/template-connected.png");
const TEMPLATE_DISCONNECTED: &[u8] = include_bytes!("../icons/tray/template-disconnected.png");

fn icon(connected: bool) -> Image<'static> {
    let bytes = match (cfg!(target_os = "macos"), connected) {
        (true, true) => TEMPLATE_CONNECTED,
        (true, false) => TEMPLATE_DISCONNECTED,
        (false, true) => CONNECTED,
        (false, false) => DISCONNECTED,
    };
    Image::from_bytes(bytes).expect("tray icon")
}

/// Whether a tray host is present on this desktop.
fn tray_host_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        // AppIndicator icons need a StatusNotifier host on the session bus.
        let out = std::process::Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.DBus",
                "--object-path",
                "/org/freedesktop/DBus",
                "--method",
                "org.freedesktop.DBus.NameHasOwner",
                "org.kde.StatusNotifierWatcher",
            ])
            .output();
        match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).contains("true"),
            // Without gdbus, assume a tray exists (most non-GNOME desktops).
            Err(_) => true,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let ko = crate::state::korean(app);
    let l = labels(ko);
    let status = MenuItem::with_id(app, "status", l.disconnected, false, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", l.connect, true, None::<&str>)?;
    let split = CheckMenuItem::with_id(app, "split", l.split, true, true, None::<&str>)?;
    let full = CheckMenuItem::with_id(app, "full", l.full, true, false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", l.open, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", l.quit, true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &sep()?,
            &toggle,
            &sep()?,
            &split,
            &full,
            &sep()?,
            &open,
            &quit,
        ],
    )?;
    let icon = TrayIconBuilder::with_id("main")
        .icon(icon(false))
        .tooltip("Better VPN")
        .menu(&menu)
        .show_menu_on_left_click(!cfg!(windows))
        .on_menu_event(|app, event| match event.id().as_ref() {
            "toggle" => {
                let st = app.state::<AppState>();
                if st.conn_state().is_active() || st.conn_state() == ConnState::Disconnecting {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = crate::commands::disconnect(app).await;
                    });
                } else {
                    // Sign-in may need input, so the window handles it.
                    crate::show_main(app);
                    let _ = app.emit("tray-connect", ());
                }
            }
            "split" | "full" => {
                let mode = if event.id().as_ref() == "full" {
                    RoutingMode::Full
                } else {
                    RoutingMode::Split
                };
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::commands::set_mode(app.clone(), mode).await;
                    crate::state::emit(&app);
                });
            }
            "open" => crate::show_main(app),
            "quit" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { crate::quit(&app).await });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && cfg!(windows)
            {
                crate::show_main(tray.app_handle());
            }
        })
        .build(app)?;
    let available = tray_host_available();
    app.state::<AppState>()
        .tray_available
        .store(available, std::sync::atomic::Ordering::SeqCst);
    app.manage(TrayItems {
        icon,
        status,
        toggle,
        split,
        full,
        open,
        quit,
    });
    Ok(())
}

struct Labels {
    disconnected: &'static str,
    connect: &'static str,
    disconnect: &'static str,
    cancel: &'static str,
    split: &'static str,
    full: &'static str,
    open: &'static str,
    quit: &'static str,
    unavailable: &'static str,
}

fn labels(ko: bool) -> Labels {
    if ko {
        Labels {
            disconnected: "연결 안 됨",
            connect: "연결",
            disconnect: "연결 해제",
            cancel: "연결 취소",
            split: "선택적 라우팅",
            full: "전체 트래픽",
            open: "Better VPN 열기",
            quit: "종료",
            unavailable: "네트워크 서비스 없음",
        }
    } else {
        Labels {
            disconnected: "Disconnected",
            connect: "Connect",
            disconnect: "Disconnect",
            cancel: "Cancel connection",
            split: "Split tunnel",
            full: "Full tunnel",
            open: "Open Better VPN",
            quit: "Quit",
            unavailable: "Network service unavailable",
        }
    }
}

fn state_label(s: ConnState, ko: bool) -> &'static str {
    match (s, ko) {
        (ConnState::Disconnected, true) => "연결 안 됨",
        (ConnState::Connecting, true) => "연결 중…",
        (ConnState::Authenticating, true) => "인증 중…",
        (ConnState::Connected, true) => "연결됨",
        (ConnState::Reconnecting, true) => "재연결 중…",
        (ConnState::Disconnecting, true) => "연결 해제 중…",
        (ConnState::Failed, true) => "연결 실패",
        (ConnState::Disconnected, false) => "Disconnected",
        (ConnState::Connecting, false) => "Connecting…",
        (ConnState::Authenticating, false) => "Authenticating…",
        (ConnState::Connected, false) => "Connected",
        (ConnState::Reconnecting, false) => "Reconnecting…",
        (ConnState::Disconnecting, false) => "Disconnecting…",
        (ConnState::Failed, false) => "Connection failed",
    }
}

pub fn update(app: &AppHandle, snap: &Snapshot) {
    let Some(t) = app.try_state::<TrayItems>() else {
        return;
    };
    let ko = crate::state::korean(app);
    let l = labels(ko);
    let state = match (&snap.status, snap.authenticating) {
        (_, true) => ConnState::Authenticating,
        (Some(s), false) => s.state,
        (None, false) => ConnState::Disconnected,
    };
    let status =
        if snap.service != ServiceState::Available && snap.service != ServiceState::Checking {
            l.unavailable
        } else {
            state_label(state, ko)
        };
    let _ = t.status.set_text(status);
    let toggle = match state {
        ConnState::Connected => l.disconnect,
        s if s.is_busy() => l.cancel,
        _ => l.connect,
    };
    let _ = t.toggle.set_text(toggle);
    let _ = t
        .toggle
        .set_enabled(snap.service == ServiceState::Available);
    let _ = t.split.set_text(l.split);
    let _ = t.full.set_text(l.full);
    let _ = t.split.set_checked(snap.mode == RoutingMode::Split);
    let _ = t.full.set_checked(snap.mode == RoutingMode::Full);
    let _ = t.open.set_text(l.open);
    let _ = t.quit.set_text(l.quit);
    let connected = state == ConnState::Connected;
    if cfg!(target_os = "macos") {
        let _ = t.icon.set_icon_templated(Some(icon(connected)));
    } else {
        let _ = t.icon.set_icon(Some(icon(connected)));
    }
    let _ = t
        .icon
        .set_tooltip(Some(format!("Better VPN — {}", state_label(state, ko))));
}
