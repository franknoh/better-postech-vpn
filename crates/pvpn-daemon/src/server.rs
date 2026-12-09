//! Local IPC endpoint of the service.
//!
//! Unix: a socket whose peers are authorized by credentials (root, members
//! of the `better-postech-vpn` group, or explicitly allowed users).
//! Windows: a named pipe restricted to local authenticated users.

use pvpn_core::ipc::{PROTOCOL_VERSION, Request, Response};
use pvpn_core::state::{AppError, DaemonStatus, ErrorCode};
use pvpn_core::transport::Framed;
use tokio::sync::{mpsc, oneshot, watch};

use crate::controller::Command;

pub const SERVICE_GROUP: &str = "better-postech-vpn";

#[derive(Debug, Clone, Default)]
pub struct AccessPolicy {
    pub allowed_uids: Vec<u32>,
}

#[cfg(unix)]
impl AccessPolicy {
    pub fn allows(&self, uid: u32) -> bool {
        if uid == 0 || uid == nix::unistd::geteuid().as_raw() || self.allowed_uids.contains(&uid) {
            return true;
        }
        use nix::unistd::{Group, Uid, User};
        let Ok(Some(group)) = Group::from_name(SERVICE_GROUP) else {
            return false;
        };
        let Ok(Some(user)) = User::from_uid(Uid::from_raw(uid)) else {
            return false;
        };
        if user.gid == group.gid || group.mem.contains(&user.name) {
            return true;
        }
        #[cfg(target_os = "linux")]
        {
            let cname = std::ffi::CString::new(user.name.clone()).unwrap_or_default();
            if let Ok(groups) = nix::unistd::getgrouplist(&cname, user.gid) {
                return groups.contains(&group.gid);
            }
        }
        false
    }
}

async fn call<T>(
    tx: &mpsc::Sender<Command>,
    make: impl FnOnce(oneshot::Sender<Result<T, AppError>>) -> Command,
) -> Result<T, AppError> {
    let (rtx, rrx) = oneshot::channel();
    tx.send(make(rtx))
        .await
        .map_err(|_| AppError::new(ErrorCode::ServiceUnavailable, "service is stopping"))?;
    rrx.await
        .map_err(|_| AppError::new(ErrorCode::ServiceUnavailable, "service is stopping"))?
}

fn reply<T>(r: Result<T, AppError>, ok: impl FnOnce(T) -> Response) -> Response {
    match r {
        Ok(v) => ok(v),
        Err(e) => Response::Error(e),
    }
}

/// Serves one client connection until it closes.
pub async fn serve_connection(
    mut conn: Framed,
    tx: mpsc::Sender<Command>,
    mut status: watch::Receiver<DaemonStatus>,
) {
    loop {
        let req = match conn.recv::<Request>().await {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!("client request could not be read: {e}");
                let _ = conn
                    .send(&Response::Error(AppError::new(
                        ErrorCode::ProtocolMismatch,
                        e.to_string(),
                    )))
                    .await;
                return;
            }
        };
        let resp = match req {
            Request::Hello { protocol, .. } => {
                if protocol != PROTOCOL_VERSION {
                    Response::Error(AppError::new(
                        ErrorCode::ProtocolMismatch,
                        format!("client protocol {protocol}, service protocol {PROTOCOL_VERSION}"),
                    ))
                } else {
                    Response::Hello {
                        service: pvpn_core::PRODUCT_NAME.to_string(),
                        version: pvpn_core::VERSION.to_string(),
                        protocol: PROTOCOL_VERSION,
                    }
                }
            }
            Request::GetStatus => Response::Status(status.borrow().clone()),
            Request::Subscribe => {
                let first = status.borrow_and_update().clone();
                if conn.send(&Response::Event(first)).await.is_err() {
                    return;
                }
                loop {
                    tokio::select! {
                        changed = status.changed() => {
                            if changed.is_err() { return; }
                            let s = status.borrow_and_update().clone();
                            if conn.send(&Response::Event(s)).await.is_err() { return; }
                        }
                        next = conn.recv::<Request>() => {
                            // Subscribers only send a close; anything else ends the stream.
                            if !matches!(next, Ok(Some(_))) { return; }
                        }
                    }
                }
            }
            Request::Connect(req) => reply(
                call(&tx, |r| Command::Connect(Box::new(req), r)).await,
                |_| Response::Ok,
            ),
            Request::Disconnect => reply(call(&tx, Command::Disconnect).await, |_| Response::Ok),
            Request::UpdateRouting(spec) => {
                reply(call(&tx, |r| Command::UpdateRouting(spec, r)).await, |_| {
                    Response::Ok
                })
            }
            Request::Explain { target } => reply(
                call(&tx, |r| Command::Explain(target, r)).await,
                Response::Explain,
            ),
            Request::Diagnostics => {
                let (rtx, rrx) = oneshot::channel();
                if tx.send(Command::Diagnostics(rtx)).await.is_err() {
                    return;
                }
                match rrx.await {
                    Ok(d) => Response::Diagnostics(d),
                    Err(_) => return,
                }
            }
            Request::Hook(ev) => reply(call(&tx, |r| Command::Hook(ev, r)).await, |_| Response::Ok),
        };
        if conn.send(&resp).await.is_err() {
            return;
        }
    }
}

#[cfg(unix)]
pub async fn listen(
    endpoint: &str,
    access: AccessPolicy,
    tx: mpsc::Sender<Command>,
    status: watch::Receiver<DaemonStatus>,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::path::Path::new(endpoint);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let listener = tokio::net::UnixListener::bind(path)?;
    // Access is enforced per connection with peer credentials.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    tracing::info!(%endpoint, "listening");
    loop {
        let (stream, _) = listener.accept().await?;
        let uid = stream.peer_cred().map(|c| c.uid()).unwrap_or(u32::MAX);
        let mut conn = Framed::new(stream);
        if !access.allows(uid) {
            tracing::warn!(uid, "rejected client");
            let _ = conn
                .send(&Response::Error(AppError::new(
                    ErrorCode::PermissionDenied,
                    format!("user is not allowed to control the VPN service (add the user to the '{SERVICE_GROUP}' group)"),
                )))
                .await;
            continue;
        }
        tokio::spawn(serve_connection(conn, tx.clone(), status.clone()));
    }
}

#[cfg(windows)]
pub async fn listen(
    endpoint: &str,
    _access: AccessPolicy,
    tx: mpsc::Sender<Command>,
    status: watch::Receiver<DaemonStatus>,
) -> std::io::Result<()> {
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    fn create(endpoint: &str, first: bool) -> std::io::Result<NamedPipeServer> {
        // SYSTEM and Administrators: full control; authenticated local users: read/write.
        // Remote clients are rejected.
        let sddl: Vec<u16> = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)\0"
            .encode_utf16()
            .collect();
        let mut sd: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: valid NUL-terminated SDDL string; the descriptor is freed below.
        let ok = unsafe {
            windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut sd, std::ptr::null_mut())
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut attrs = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>()
                as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let mut opts = ServerOptions::new();
        opts.first_pipe_instance(first).reject_remote_clients(true);
        // SAFETY: attrs points to a valid SECURITY_ATTRIBUTES for the duration of the call.
        let server = unsafe {
            opts.create_with_security_attributes_raw(
                endpoint,
                &mut attrs as *mut _ as *mut std::ffi::c_void,
            )
        };
        // SAFETY: sd was allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { windows_sys::Win32::Foundation::LocalFree(sd as _) };
        server
    }

    let mut server = create(endpoint, true)?;
    tracing::info!(%endpoint, "listening");
    loop {
        server.connect().await?;
        let connected = server;
        server = create(endpoint, false)?;
        tokio::spawn(serve_connection(
            Framed::new(connected),
            tx.clone(),
            status.clone(),
        ));
    }
}
