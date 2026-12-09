//! Connection to the privileged network service over local IPC.

use pvpn_core::ipc::{
    ConnectRequest, DiagnosticsReport, Explanation, PROTOCOL_VERSION, Request, Response,
};
use pvpn_core::policy::RoutingSpec;
use pvpn_core::state::{AppError, DaemonStatus, ErrorCode};
use pvpn_core::transport::Framed;

pub struct ServiceClient {
    conn: Framed,
}

fn unavailable(e: std::io::Error) -> AppError {
    let code = if e.kind() == std::io::ErrorKind::PermissionDenied {
        ErrorCode::PermissionDenied
    } else {
        ErrorCode::ServiceUnavailable
    };
    AppError::new(code, format!("network service: {e}"))
}

impl ServiceClient {
    /// Connects and performs the protocol handshake.
    pub async fn connect() -> Result<ServiceClient, AppError> {
        Self::connect_to(&pvpn_core::paths::service_endpoint()).await
    }

    pub async fn connect_to(endpoint: &str) -> Result<ServiceClient, AppError> {
        let conn = pvpn_core::transport::connect(endpoint)
            .await
            .map_err(unavailable)?;
        let mut c = ServiceClient { conn };
        match c
            .request(&Request::Hello {
                client: format!("{} {}", pvpn_core::PRODUCT_NAME, pvpn_core::VERSION),
                protocol: PROTOCOL_VERSION,
            })
            .await?
        {
            Response::Hello { .. } => Ok(c),
            other => Err(unexpected(other)),
        }
    }

    async fn request(&mut self, req: &Request) -> Result<Response, AppError> {
        self.conn.send(req).await.map_err(unavailable)?;
        match self.conn.recv::<Response>().await.map_err(unavailable)? {
            Some(Response::Error(e)) => Err(e),
            Some(r) => Ok(r),
            None => Err(AppError::new(
                ErrorCode::ServiceUnavailable,
                "network service closed the connection",
            )),
        }
    }

    pub async fn status(&mut self) -> Result<DaemonStatus, AppError> {
        match self.request(&Request::GetStatus).await? {
            Response::Status(s) => Ok(s),
            other => Err(unexpected(other)),
        }
    }

    pub async fn connect_vpn(&mut self, req: ConnectRequest) -> Result<(), AppError> {
        self.ok(Request::Connect(req)).await
    }

    pub async fn disconnect(&mut self) -> Result<(), AppError> {
        self.ok(Request::Disconnect).await
    }

    pub async fn update_routing(&mut self, spec: RoutingSpec) -> Result<(), AppError> {
        self.ok(Request::UpdateRouting(spec)).await
    }

    pub async fn explain(&mut self, target: &str) -> Result<Explanation, AppError> {
        match self
            .request(&Request::Explain {
                target: target.to_string(),
            })
            .await?
        {
            Response::Explain(e) => Ok(e),
            other => Err(unexpected(other)),
        }
    }

    pub async fn diagnostics(&mut self) -> Result<DiagnosticsReport, AppError> {
        match self.request(&Request::Diagnostics).await? {
            Response::Diagnostics(d) => Ok(d),
            other => Err(unexpected(other)),
        }
    }

    async fn ok(&mut self, req: Request) -> Result<(), AppError> {
        match self.request(&req).await? {
            Response::Ok => Ok(()),
            other => Err(unexpected(other)),
        }
    }

    /// Turns this connection into a status event stream.
    pub async fn subscribe(mut self) -> Result<StatusStream, AppError> {
        self.conn
            .send(&Request::Subscribe)
            .await
            .map_err(unavailable)?;
        Ok(StatusStream { conn: self.conn })
    }
}

pub struct StatusStream {
    conn: Framed,
}

impl StatusStream {
    /// Next status; `None` when the service goes away.
    pub async fn next(&mut self) -> Option<DaemonStatus> {
        match self.conn.recv::<Response>().await {
            Ok(Some(Response::Event(s))) => Some(s),
            _ => None,
        }
    }
}

fn unexpected(r: Response) -> AppError {
    AppError::new(
        ErrorCode::ProtocolMismatch,
        format!(
            "unexpected response: {}",
            serde_json::to_string(&r)
                .unwrap_or_default()
                .chars()
                .take(120)
                .collect::<String>()
        ),
    )
}
