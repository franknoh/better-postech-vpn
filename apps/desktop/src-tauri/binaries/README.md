The `pvpn` command-line tool and network service is bundled with the app as a
Tauri sidecar. `node scripts/prepare-sidecar.mjs [--release]` builds it and
copies it here as `pvpn-<target-triple>[.exe]`. The binaries are not committed.
