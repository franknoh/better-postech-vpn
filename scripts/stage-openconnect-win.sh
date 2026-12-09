#!/usr/bin/env bash
#
# Stages a self-contained OpenConnect bundle for Windows into
#   apps/desktop/src-tauri/binaries/openconnect/
# namely openconnect.exe, its full MinGW DLL closure, and wintun.dll.
#
# Run under the MSYS2 MINGW64 shell (see .github/workflows/release.yml), with
# mingw-w64-x86_64-openconnect and mingw-w64-x86_64-binutils installed. The app
# finds this folder next to the installed pvpn.exe at runtime, so Windows users
# do not install OpenConnect themselves. Routing and DNS are driven by our own
# --script hook, so no vpnc-script is bundled; wintun.dll is the tunnel adapter.
set -euo pipefail

MB=/mingw64/bin
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/apps/desktop/src-tauri/binaries/openconnect"

# Pinned Wintun release (verified by SHA-256; downloads are untrusted).
WINTUN_VER=0.14.1
WINTUN_SHA=07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51

rm -rf "$OUT"
mkdir -p "$OUT"

# 1) openconnect.exe plus every MinGW DLL it transitively needs. OpenConnect
#    itself is installed by pacman, which verifies package signatures.
test -f "$MB/openconnect.exe" || { echo "openconnect.exe not found in $MB" >&2; exit 1; }
cp "$MB/openconnect.exe" "$OUT/"

declare -A seen=()
queue=("openconnect.exe")
while [ "${#queue[@]}" -gt 0 ]; do
  cur="${queue[0]}"
  queue=("${queue[@]:1}")
  [ -n "${seen[$cur]:-}" ] && continue
  seen[$cur]=1
  # Only DLLs that ship in the MinGW prefix are ours to bundle; system DLLs
  # (KERNEL32, etc.) are provided by Windows.
  while read -r dll; do
    [ -z "$dll" ] && continue
    if [ -z "${seen[$dll]:-}" ] && [ -f "$MB/$dll" ]; then
      cp -n "$MB/$dll" "$OUT/"
      queue+=("$dll")
    fi
  done < <(objdump -p "$OUT/$cur" 2>/dev/null | awk '/DLL Name:/ {print $3}')
done

# 2) wintun.dll (OpenConnect 9 loads it as the Windows tunnel adapter).
tmp="$(mktemp -d)"
curl -fsSL -o "$tmp/wintun.zip" "https://www.wintun.net/builds/wintun-${WINTUN_VER}.zip"
echo "${WINTUN_SHA}  $tmp/wintun.zip" | sha256sum -c -
unzip -j -o "$tmp/wintun.zip" "wintun/bin/amd64/wintun.dll" -d "$OUT"
rm -rf "$tmp"

# 3) Prove the DLL closure is complete: run openconnect with PATH pointing only
#    at a copy of the staged folder. A missing DLL makes this fail the build
#    here, before anything is packaged or published.
probe="$(mktemp -d)"
cp -r "$OUT/." "$probe/"
( cd "$probe" && PATH="$probe" ./openconnect.exe --version )
rm -rf "$probe"

echo "staged $(find "$OUT" -maxdepth 1 -type f | wc -l) files into $OUT"
ls -la "$OUT"
