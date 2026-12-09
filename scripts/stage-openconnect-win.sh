#!/usr/bin/env bash
#
# Builds OpenConnect for Windows from a pinned source release and stages a
# self-contained bundle into apps/desktop/src-tauri/binaries/openconnect/ :
# openconnect.exe, its full MinGW DLL closure, and wintun.dll.
#
# MSYS2 does not package openconnect, so we compile it (GnuTLS backend) under the
# MSYS2 MINGW64 shell. See .github/workflows/release.yml for the toolchain and
# library packages this expects. The app finds this folder next to the installed
# pvpn.exe at runtime, so Windows users do not install OpenConnect themselves.
# Routing and DNS are driven by our own --script hook, so no vpnc-script is
# bundled; wintun.dll is the tunnel adapter.
set -euo pipefail

MB=/mingw64/bin
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/apps/desktop/src-tauri/binaries/openconnect"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# Pinned sources, verified by SHA-256 (downloads are untrusted).
OC_VER=9.12
OC_SHA=a2bedce3aa4dfe75e36e407e48e8e8bc91d46def5335ac9564fbf91bd4b2413e
WINTUN_VER=0.14.1
WINTUN_SHA=07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51

# infradead.org can be slow, so download with generous retries.
CURL=(curl -fsSL --retry 6 --retry-all-errors --retry-delay 5 --connect-timeout 30 --max-time 600)

rm -rf "$OUT"
mkdir -p "$OUT"

# Wintun provides the Windows tunnel adapter. OpenConnect needs wintun.h at build
# time and loads wintun.dll at runtime; the pinned zip carries both.
echo "== fetching wintun ${WINTUN_VER} =="
"${CURL[@]}" -o "$WORK/wintun.zip" "https://www.wintun.net/builds/wintun-${WINTUN_VER}.zip"
echo "${WINTUN_SHA}  $WORK/wintun.zip" | sha256sum -c -
unzip -j -o "$WORK/wintun.zip" "wintun/include/wintun.h" -d "$WORK/wintun-include"
unzip -j -o "$WORK/wintun.zip" "wintun/bin/amd64/wintun.dll" -d "$OUT"

# 1) Build openconnect.exe from the pinned release tarball (configure is
#    pre-generated in the tarball, so no autotools/autogen are needed).
echo "== fetching openconnect ${OC_VER} =="
"${CURL[@]}" -o "$WORK/oc.tar.gz" "https://www.infradead.org/openconnect/download/openconnect-${OC_VER}.tar.gz"
echo "${OC_SHA}  $WORK/oc.tar.gz" | sha256sum -c -
tar -xzf "$WORK/oc.tar.gz" -C "$WORK"
SRC="$WORK/openconnect-${OC_VER}"

# Recent mingw-w64 dropped <sec_api/stdlib_s.h>, which openconnect's compat.c
# includes only for errno_t and size_t (it declares getenv_s/_putenv_s itself).
# Supply a minimal shim on the include path so 9.12 builds on current headers.
mkdir -p "$WORK/compat-include/sec_api"
cat > "$WORK/compat-include/sec_api/stdlib_s.h" <<'EOF'
#ifndef OPENCONNECT_SEC_API_STDLIB_S_SHIM
#define OPENCONNECT_SEC_API_STDLIB_S_SHIM
#include <stddef.h>
#include <errno.h>
#ifndef _ERRNO_T_DEFINED
#define _ERRNO_T_DEFINED
typedef int errno_t;
#endif
#endif
EOF

echo "== configuring =="
mkdir "$SRC/build"
# GCC 14+ turns these legacy-C warnings into errors by default; OpenConnect 9.12
# predates that, so keep them as warnings (as the MSYS2 openconnect recipe does).
OC_CFLAGS="-O2 -Wno-error=incompatible-pointer-types -Wno-error=implicit-function-declaration -Wno-error=int-conversion"
( cd "$SRC/build" && CPPFLAGS="-I$WORK/wintun-include -I$WORK/compat-include" CFLAGS="$OC_CFLAGS" ../configure \
    --disable-dependency-tracking \
    --disable-shared --enable-static \
    --with-gnutls --without-openssl \
    --without-stoken --without-libproxy --without-libpskc \
    --without-gssapi --without-libpcsclite \
    --disable-nls \
    --with-vpnc-script=vpnc-script-win.js )

echo "== building =="
make -C "$SRC/build" -j"$(nproc)"

# With --disable-shared the CLI links libopenconnect statically, so openconnect.exe
# depends only on external MinGW DLLs (no libopenconnect-5.dll to ship). The real
# binary is under .libs when libtool used it, else at the build root.
OCEXE="$SRC/build/.libs/openconnect.exe"
[ -f "$OCEXE" ] || OCEXE="$SRC/build/openconnect.exe"
[ -f "$OCEXE" ] || { echo "built openconnect.exe not found:" >&2; find "$SRC/build" -name 'openconnect.exe' >&2; exit 1; }
cp "$OCEXE" "$OUT/"

# 2) Recursively collect the MinGW DLLs it needs. System DLLs (KERNEL32, etc.)
#    are provided by Windows and skipped.
declare -A seen=()
queue=("openconnect.exe")
while [ "${#queue[@]}" -gt 0 ]; do
  cur="${queue[0]}"
  queue=("${queue[@]:1}")
  [ -n "${seen[$cur]:-}" ] && continue
  seen[$cur]=1
  while read -r dll; do
    [ -z "$dll" ] && continue
    if [ -z "${seen[$dll]:-}" ] && [ -f "$MB/$dll" ]; then
      cp -n "$MB/$dll" "$OUT/"
      queue+=("$dll")
    fi
  done < <(objdump -p "$OUT/$cur" 2>/dev/null | awk '/DLL Name:/ {print $3}')
done

# 3) Prove the DLL closure is complete: run openconnect with PATH pointing only
#    at a copy of the staged folder. A missing DLL fails the build here, before
#    anything is packaged or published.
probe="$WORK/probe"
mkdir "$probe"
cp -r "$OUT/." "$probe/"
( cd "$probe" && PATH="$probe" ./openconnect.exe --version )

echo "staged $(find "$OUT" -maxdepth 1 -type f | wc -l) files into $OUT"
ls -la "$OUT"
