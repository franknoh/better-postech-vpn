//! End-to-end logon flow against a local mock of the F5 web logon pages.
//! This verifies the client's protocol handling only; it is not evidence
//! that authentication against the real server works (see docs/testing.md).

use std::collections::HashMap;
use std::sync::Arc;

use pvpn_auth::{AuthClient, AuthError, AuthStep, BrowserReason, FieldRole, FormKind};
use pvpn_core::state::ErrorCode;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const LOGIN: &str = include_str!("fixtures/login.html");
const LOGIN_ERROR: &str = include_str!("fixtures/login_error.html");
const CHALLENGE: &str = include_str!("fixtures/challenge.html");
const ENROLL: &str = include_str!("fixtures/enrollment.html");
const LOGOUT: &str = include_str!("fixtures/logout.html");

#[derive(Clone, Copy)]
enum Scenario {
    Normal,
    Enrollment,
    DenyAfterOtp,
}

async fn serve(scenario: Scenario) -> url::Url {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let scenario = Arc::new(scenario);
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let scenario = scenario.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let mut n = 0;
                loop {
                    let r = sock.read(&mut buf[n..]).await.unwrap();
                    if r == 0 {
                        return;
                    }
                    n += r;
                    let text = String::from_utf8_lossy(&buf[..n]).to_string();
                    if let Some(idx) = text.find("\r\n\r\n") {
                        let len = text
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if n >= idx + 4 + len {
                            break;
                        }
                    }
                }
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let (head, body) = req.split_once("\r\n\r\n").unwrap();
                let first = head.lines().next().unwrap().to_string();
                let has_cookie = head
                    .to_ascii_lowercase()
                    .contains("cookie: mrhsession=s3cr3t");
                let response = route(*scenario, &first, body, has_cookie);
                sock.write_all(response.as_bytes()).await.unwrap();
                let _ = sock.shutdown().await;
            });
        }
    });
    url::Url::parse(&format!("http://{addr}/")).unwrap()
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
fn redirect(to: &str, cookie: Option<&str>) -> String {
    let c = cookie
        .map(|c| format!("Set-Cookie: {c}\r\n"))
        .unwrap_or_default();
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {to}\r\n{c}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn route(s: Scenario, first: &str, body: &str, has_cookie: bool) -> String {
    match first
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["GET", "/"] => redirect("/my.policy", Some("MRHSession=s3cr3t; path=/")),
        ["GET", "/my.policy"] if has_cookie => ok(LOGIN),
        ["POST", "/my.policy"] if has_cookie => {
            if body.contains("password=good")
                && body.contains("auth=QR")
                && matches!(s, Scenario::Enrollment)
            {
                ok(ENROLL)
            } else if body.starts_with("username=alice&password=good&auth=SMTP&vhost=standard") {
                ok(CHALLENGE)
            } else if body.contains("_F5_challenge=123456") {
                match s {
                    Scenario::DenyAfterOtp => redirect("/my.logout.php3?errorcode=20", None),
                    _ => redirect("/vdesk/webtop.eui?webtop=/Common/webtop", None),
                }
            } else if body.contains("_F5_challenge=") {
                ok(CHALLENGE)
            } else {
                ok(LOGIN_ERROR)
            }
        }
        ["GET", p] if p.starts_with("/my.logout.php3") => ok(LOGOUT),
        ["GET", p] if p.starts_with("/vdesk/") && has_cookie => {
            ok("<html><body>webtop</body></html>")
        }
        _ => redirect("/my.logout.php3?errorcode=19", None),
    }
}

fn values(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[tokio::test]
async fn full_flow_with_email_otp() {
    let client = AuthClient::with_base_url(serve(Scenario::Normal).await).unwrap();
    let AuthStep::Prompt(p) = client.start().await.unwrap() else {
        panic!()
    };
    assert_eq!(p.kind, FormKind::Logon);
    assert!(p.fields.iter().any(|f| f.role == FieldRole::MfaMethod));

    // Wrong password: the server re-renders the logon form with its message.
    let AuthStep::Prompt(p) = client
        .submit(&values(&[
            ("username", "alice"),
            ("password", "bad"),
            ("auth", "SMTP"),
        ]))
        .await
        .unwrap()
    else {
        panic!()
    };
    let err = p.error.unwrap();
    assert_eq!(err.code, ErrorCode::InvalidCredentials);
    assert!(err.server_message.unwrap().contains("올바르지"));

    let AuthStep::Prompt(p) = client
        .submit(&values(&[
            ("username", "alice"),
            ("password", "good"),
            ("auth", "SMTP"),
        ]))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(p.kind, FormKind::Challenge);
    assert_eq!(p.fields[0].role, FieldRole::Otp);

    let AuthStep::Prompt(p) = client
        .submit(&values(&[("_F5_challenge", "000000")]))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(p.error.unwrap().code, ErrorCode::MfaFailed);

    match client
        .submit(&values(&[("_F5_challenge", "123456")]))
        .await
        .unwrap()
    {
        AuthStep::Success { session_cookie } => {
            assert!(session_cookie.expose().contains("MRHSession=s3cr3t"))
        }
        other => panic!("{other:?}"),
    }
    // Secrets never appear in Debug output.
    let dbg = format!("{:?}", client.submit(&values(&[])).await);
    assert!(!dbg.contains("s3cr3t"));
}

#[tokio::test]
async fn enrollment_requires_browser() {
    let client = AuthClient::with_base_url(serve(Scenario::Enrollment).await).unwrap();
    client.start().await.unwrap();
    let step = client
        .submit(&values(&[
            ("username", "alice"),
            ("password", "good"),
            ("auth", "QR"),
        ]))
        .await
        .unwrap();
    assert!(matches!(
        step,
        AuthStep::BrowserRequired {
            reason: BrowserReason::Enrollment,
            ..
        }
    ));
}

#[tokio::test]
async fn denial_after_otp_is_reported() {
    let client = AuthClient::with_base_url(serve(Scenario::DenyAfterOtp).await).unwrap();
    client.start().await.unwrap();
    client
        .submit(&values(&[
            ("username", "alice"),
            ("password", "good"),
            ("auth", "SMTP"),
        ]))
        .await
        .unwrap();
    let err = client
        .submit(&values(&[("_F5_challenge", "123456")]))
        .await
        .unwrap_err();
    assert!(matches!(err, AuthError::MfaFailed(Some(_))));
}

#[tokio::test]
async fn unreachable_server_is_reported() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let client =
        AuthClient::with_base_url(url::Url::parse(&format!("http://{addr}/")).unwrap()).unwrap();
    assert!(matches!(
        client.start().await,
        Err(AuthError::ServerUnavailable(_))
    ));
}
