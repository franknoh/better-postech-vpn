# Architecture

Better POSTECH VPN is a client for POSTECH's existing F5 BIG-IP APM VPN. It adds
no server of its own.

## Processes

```
┌─────────────┐   authenticates (HTTPS)    ┌──────────────────────┐
│ app / CLI   │ ─────────────────────────▶ │ vpn.postech.ac.kr    │
│ (unprivileged)                            │ (F5 BIG-IP APM)      │
│             │ ◀── F5 session cookie ───── └──────────────────────┘
│             │
│             │  local socket (session cookie, routing spec, status)
│             ▼
│      ┌──────────────┐   cookie on stdin   ┌──────────────────────┐
└────▶ │ pvpn-daemon  │ ──────────────────▶ │ openconnect          │
       │ (privileged) │                     │ (--protocol=f5)      │
       └──────────────┘                     └──────────────────────┘
          routes · scoped DNS · tun device
```

- **Authentication** happens in the unprivileged process (`pvpn-auth`, a reqwest
  client that parses the real F5 logon pages). It never needs root.
- The only thing crossing to the privileged side is the **F5 session cookie**,
  over a local IPC socket. It is handed to OpenConnect **on stdin** — never on the
  command line, so it cannot leak through the process table.
- The **daemon** (`pvpn-daemon`) runs OpenConnect, then installs routes and a
  scoped DNS proxy according to the routing policy, and restores everything on
  disconnect, crash, or interrupted connection (recovery state on disk).

## IPC and authorization

Newline-delimited JSON over a Unix socket (`0666`, peer-credential checked:
root, allow-listed uids, or the `better-postech-vpn` group) or a Windows named
pipe with a restrictive SDDL. The session cookie is marked secret and redacted
from logs and diagnostics.

## User-Agent / MFA

F5 APM access policies branch on the connecting client. The official native
Linux client is often exempt from the browser logon's second factor, so
`pvpn-auth` presents the native-client User-Agent by default (override with
`PVPN_USER_AGENT`). The flow stays server-driven: it only prompts for the steps
the server actually sends, and still handles MFA if the server requires it.
