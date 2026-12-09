# Better POSTECH VPN

An unofficial, open-source client for POSTECH's VPN service. It connects to the
university's **existing official VPN server** (`vpn.postech.ac.kr`, F5 BIG-IP APM)
and sends only the traffic you choose through it — campus addresses go over the
VPN, everything else stays on your normal connection (**split tunneling**).

> Not affiliated with, operated by, or endorsed by POSTECH. It introduces no new
> VPN server, proxy, relay, or authentication service — all traffic and
> credentials go directly to the university's own infrastructure.

<p align="center"><em>POSTECH VPN · 비공식 클라이언트 · 필요한 트래픽만 학교 네트워크로</em></p>

## Features

- **Split tunneling by default** — `141.223.0.0/16` and `*.postech.ac.kr` use the
  VPN; add your own domain / CIDR include & exclude rules. Optional full tunnel.
- **Direct to the official server** — HEMOS sign-in and the server's own MFA; no
  third party ever sees your credentials or traffic.
- **Desktop app** (Windows, macOS, Linux) — Tauri 2 + React, system tray,
  auto-reconnect, light/dark, Korean/English.
- **CLI (`pvpn`)** — headless connect, routing rules, and `pvpn explain` to see
  how any host is routed.
- **No telemetry, no external backend.**

## Install

Download the latest installers from the
[**Releases**](https://github.com/franknoh/better-postech-vpn/releases/latest)
page, or build from source (below). OpenConnect is required at runtime (bundled
as a dependency in the Linux packages).

## Architecture

A monorepo:

| Path | What |
|---|---|
| `crates/pvpn-core` | Config, routing policy, DNS/route planning (typed, versioned TOML). |
| `crates/pvpn-auth` | F5 BIG-IP APM web-logon client (HEMOS + server MFA). |
| `crates/pvpn-daemon` | Privileged network service: OpenConnect, routes, scoped DNS. |
| `crates/pvpn-client` | Shared client: IPC, keyring, config. |
| `crates/pvpn-cli` | The `pvpn` command-line tool and service installer. |
| `apps/desktop` | Tauri 2 desktop app (React + TypeScript). |
| `apps/website` | Static product site (Next.js export). |
| `packages/ui` | Shared design tokens, components, brand/icon. |

An unprivileged client authenticates and passes only the resulting F5 session
cookie to the privileged daemon over a local socket; the daemon runs OpenConnect
(`--protocol=f5`, cookie on stdin — never on the command line) and manages routes
and DNS. See [`docs/`](docs/) for details.

## Build from source

Requires [Volta](https://volta.sh) (or Node ≥ 22 + pnpm) and a Rust toolchain
(see `rust-toolchain.toml`). On Linux you also need the Tauri/WebKitGTK system
dependencies and `openconnect`.

```sh
pnpm install

# Icons and third-party notices (generated, checked into the tree)
pnpm icons
node scripts/generate-notices.mjs

# Desktop app (installers under apps/desktop/src-tauri/target/release/bundle)
pnpm build:desktop

# CLI only
cargo build -p pvpn-cli --release

# Static website (output in apps/website/out)
pnpm build:website
```

## Test

```sh
cargo test --workspace                 # Rust unit + integration tests
pnpm --filter @bpvpn/desktop test      # UI unit tests (Vitest)
pnpm --filter @bpvpn/desktop test:e2e  # UI flows (Playwright, mock backend)
pnpm --filter @bpvpn/website test:e2e  # Website (Playwright)

# Linux network integration test (routes, DNS takeover, crash recovery)
sudo scripts/e2e/linux-netns.sh target/debug/pvpn
```

Real HEMOS authentication is verified by a manual procedure (no credentials are
committed); see [`docs/testing.md`](docs/testing.md).

## License

[Apache-2.0](LICENSE). Third-party components are listed in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Bundled fonts (Inter,
Pretendard) are under the SIL Open Font License 1.1. OpenConnect (LGPL-2.1) is
run as a separate process, not linked.
