# Routing and DNS

## Precedence (split tunnel)

1. Traffic to the VPN server and other network-control destinations uses the
   underlying interface (protects the tunnel from routing loops — note the server
   IP lies inside the default `141.223.0.0/16` rule).
2. Enabled **exclusion** rules → Direct (these win over inclusions, including the
   built-in ones).
3. Enabled **inclusion** rules → VPN.
4. Everything else → Direct.

Full tunnel routes all eligible traffic through the VPN and ignores split rules
(they are preserved and reapplied when you switch back).

## Built-in rules

`141.223.0.0/16` (CIDR) and `*.postech.ac.kr` (subdomains only). They cannot be
edited or deleted — only enabled or disabled — and only their enabled state is
persisted. The apex `postech.ac.kr` is not a built-in domain rule, but still
reaches the VPN when it resolves into the campus CIDR.

## Domain semantics

Case-insensitive, trailing dot normalized, IDN handled, malformed wildcards
rejected. `*.x` matches subdomains at any depth but not the apex. No naive suffix
matching. Matching domains are resolved through a scoped DNS proxy that tracks
A/AAAA and CNAME chains, respects TTL, and installs/expires routes dynamically.

## Limits

Routing is ultimately by IP, so where an inclusion and an exclusion resolve to
the **same** address (shared hosting, CDNs), they cannot be separated at the IP
layer. The client detects known conflicts, prefers protecting required VPN
traffic, and explains the effective behavior (`pvpn explain`, or the app's
diagnostics). Browsers using their own **DNS-over-HTTPS** bypass the system
resolver, so domain rules may not apply to them; use a CIDR rule or disable the
browser's secure DNS.
