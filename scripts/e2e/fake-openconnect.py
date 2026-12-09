#!/usr/bin/env python3
"""Stand-in for OpenConnect in the Linux integration test.

Opens a real TUN device (keeping it open so the link has carrier), reads the
session from stdin like `--cookie-on-stdin`, and runs the configured script
with vpnc-script environment variables, exactly as OpenConnect would.
"""
import fcntl
import os
import signal
import struct
import subprocess
import sys
import time

if sys.argv[1:2] == ["--version"]:
    print("OpenConnect version v0-e2e-fake")
    sys.exit(0)

args = sys.argv[1:]
script = args[args.index("--script") + 1]
ifname = args[args.index("--interface") + 1] if "--interface" in args else "pvpn0"
cookie = sys.stdin.readline().strip()
if not cookie.startswith("MRHSession="):
    print("no session on stdin", file=sys.stderr)
    sys.exit(1)

TUNSETIFF, IFF_TUN, IFF_NO_PI = 0x400454CA, 0x0001, 0x1000
tun = os.open("/dev/net/tun", os.O_RDWR)
fcntl.ioctl(tun, TUNSETIFF, struct.pack("16sH", ifname.encode(), IFF_TUN | IFF_NO_PI))

env = dict(os.environ, TUNDEV=ifname, INTERNAL_IP4_ADDRESS="10.10.1.23", INTERNAL_IP4_MTU="1300",
           INTERNAL_IP4_DNS="10.10.0.53", VPNGATEWAY="141.223.253.123", CISCO_DEF_DOMAIN="postech.ac.kr")


def hook(reason):
    return subprocess.call(["sh", "-c", script], env=dict(env, reason=reason))


if hook("connect") != 0:
    print("hook failed", file=sys.stderr)
    sys.exit(1)


def stop(*_):
    hook("disconnect")
    os.close(tun)
    sys.exit(0)


signal.signal(signal.SIGINT, stop)
signal.signal(signal.SIGTERM, stop)
while True:
    time.sleep(0.2)
