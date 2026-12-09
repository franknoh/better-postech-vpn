#!/usr/bin/env bash
# Linux integration test for the network service. Requires root.
#
# Runs `pvpn daemon` inside private network and mount namespaces with a fake
# OpenConnect (real TUN device, real `pvpn hook`) and checks routes, DNS
# takeover, rule updates, mode switching, disconnect and crash recovery.
# The host's routes and /etc/resolv.conf are never touched.
#
#   sudo scripts/e2e/linux-netns.sh target/debug/pvpn
set -euo pipefail
PVPN=$(readlink -f "${1:?usage: linux-netns.sh <path-to-pvpn>}")
HERE=$(cd "$(dirname "$0")" && pwd)
if [ -z "${PVPN_IN_NS:-}" ]; then
  exec unshare --net --mount env PVPN_IN_NS=1 "$0" "$@"
fi
WORK=$(mktemp -d)
# Guard: the host's resolver configuration must be identical afterwards.
HOST_RESOLV_BEFORE="$(readlink /etc/resolv.conf || true):$(sha256sum < /etc/resolv.conf)"
check_host() {
  local now="$(readlink /etc/resolv.conf || true):$(sha256sum < /etc/resolv.conf)"
  [ "$now" = "$HOST_RESOLV_BEFORE" ] || { echo "FAIL: host /etc/resolv.conf changed"; exit 1; }
}
trap 'kill -INT ${DAEMON:-0} 2>/dev/null || true; sleep 1; check_host; rm -rf "$WORK"' EXIT
mount --make-rprivate /
# sysfs must reflect this network namespace (interface counters).
mount -t sysfs sysfs /sys
# Hide systemd-resolved so the resolv.conf backend is exercised.
mount -t tmpfs tmpfs /run/systemd 2>/dev/null || true
# A private resolv.conf that is a symlink, like NetworkManager/WSL setups.
printf 'nameserver 192.168.50.1\nsearch example.lan\n' > "$WORK/managed-resolv.conf"
ln -s "$WORK/managed-resolv.conf" "$WORK/resolv.conf"
export PVPN_RESOLV_CONF="$WORK/resolv.conf"
RESOLV="$WORK/resolv.conf"

ip link set lo up
ip link add eth0 type dummy
ip addr add 192.168.50.2/24 dev eth0
ip link set eth0 up
ip route add default via 192.168.50.1 dev eth0

export PVPN_STATE_DIR="$WORK/state" PVPN_LOG=info
SOCK="$WORK/pvpn.sock"
cp "$HERE/fake-openconnect.py" "$WORK/openconnect"; chmod +x "$WORK/openconnect"
start_daemon() {
  "$PVPN" daemon --socket "$SOCK" --openconnect "$WORK/openconnect" >>"$WORK/daemon.log" 2>&1 &
  DAEMON=$!
  for _ in $(seq 50); do [ -S "$SOCK" ] && break; sleep 0.1; done
}
fail() { echo "FAIL: $*"; echo "--- daemon log"; tail -40 "$WORK/daemon.log"; ip route; exit 1; }
dev_for() { ip -o route get "$1" | sed -n 's/.* dev \([^ ]*\).*/\1/p'; }
ipc() { python3 -I "$HERE/ipc.py" "$SOCK" "$@"; }

start_daemon
ipc connect
[ "$(dev_for 141.223.1.1)" = pvpn0 ] || fail "campus address not via tunnel"
[ "$(dev_for 141.223.253.123)" = eth0 ] || fail "VPN server must use the physical interface"
[ "$(dev_for 141.223.10.5)" = eth0 ] || fail "excluded network must be direct"
[ "$(dev_for 10.10.0.53)" = pvpn0 ] || fail "VPN DNS must use the tunnel"
[ "$(dev_for 8.8.8.8)" = eth0 ] || fail "internet must stay direct"
grep -q '^nameserver 127.80.86.53' $RESOLV || fail "resolv.conf not pointed at the DNS service"
grep -q '^search example.lan' $RESOLV || fail "search domains not preserved"
python3 -I - <<'PY' || fail "DNS service did not answer"
import socket, struct
q = struct.pack(">HHHHHH", 0x1234, 0x0100, 1, 0, 0, 0) + b"\x13use-application-dns\x03net\x00" + struct.pack(">HH", 1, 1)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(3)
s.sendto(q, ("127.80.86.53", 53)); r = s.recv(512)
assert r[:2] == b"\x12\x34" and (r[3] & 0x0f) == 3, r  # NXDOMAIN for the DoH canary
PY
echo "ok: split routes, transport protection, exclusions, DNS takeover"

ipc full
[ "$(dev_for 8.8.8.8)" = pvpn0 ] || fail "full tunnel must carry internet traffic"
[ "$(dev_for 141.223.253.123)" = eth0 ] || fail "VPN server must stay outside the tunnel in full mode"
[ "$(dev_for 192.168.50.20)" = eth0 ] || fail "local network must stay local"
grep -q '^nameserver 10.10.0.53' $RESOLV || fail "full tunnel must use VPN DNS"
ipc split
[ "$(dev_for 8.8.8.8)" = eth0 ] || fail "back to split routing"
echo "ok: switching modes without reconnecting"

ipc disconnect
[ -z "$(ip route show proto 213)" ] || fail "routes left after disconnect"
grep -q '^nameserver 192.168.50.1' $RESOLV || fail "resolv.conf not restored"
[ "$(readlink "$RESOLV")" = "$WORK/managed-resolv.conf" ] || fail "resolv.conf symlink not restored"
echo "ok: clean disconnect"

ipc connect
# Simulate a crash of the service only: OpenConnect and all changes stay behind.
kill -9 "$DAEMON"; wait "$DAEMON" 2>/dev/null || true
[ -n "$(ip route show proto 213)" ] || fail "expected stale routes after crash"
grep -q '^nameserver 127.80.86.53' $RESOLV || fail "expected stale resolv.conf after crash"
pgrep -f "$WORK/openconnect --protocol" >/dev/null || fail "expected orphaned OpenConnect"
start_daemon
sleep 2
[ -z "$(ip route show proto 213)" ] || fail "stale routes not recovered"
grep -q '^nameserver 192.168.50.1' $RESOLV || fail "resolv.conf not recovered after crash"
[ "$(readlink "$RESOLV")" = "$WORK/managed-resolv.conf" ] || fail "resolv.conf symlink not recovered"
! pgrep -f "$WORK/openconnect --protocol" >/dev/null || { pgrep -af "$WORK/openconnect --protocol"; cat "$WORK/state/recovery.json" 2>&1; fail "orphaned OpenConnect not stopped"; }
echo "ok: crash recovery"
check_host
echo "PASS"
