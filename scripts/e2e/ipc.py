#!/usr/bin/env python3
"""Minimal client for the Better POSTECH VPN service protocol (test use only)."""
import json
import socket
import sys
import time

SPEC = {
    "mode": "split",
    "default_action": "direct",
    "rules": [
        {"id": "postech-cidr", "origin": "builtin", "value": "141.223.0.0/16", "action": "vpn", "enabled": True},
        {"id": "postech-domain", "origin": "builtin", "value": "*.postech.ac.kr", "action": "vpn", "enabled": True},
        {"id": "excluded-network", "origin": "custom", "value": "141.223.10.0/24", "action": "direct", "enabled": True},
    ],
}


class Client:
    def __init__(self, path):
        self.s = socket.socket(socket.AF_UNIX)
        self.s.connect(path)
        self.f = self.s.makefile("rw")
        assert self.req({"type": "hello", "client": "e2e", "protocol": 1})["type"] == "hello"

    def req(self, obj):
        self.f.write(json.dumps(obj) + "\n")
        self.f.flush()
        return json.loads(self.f.readline())

    def wait(self, states, timeout=20):
        end = time.time() + timeout
        while time.time() < end:
            st = self.req({"type": "get_status"})
            if st["state"] in states:
                return st
            time.sleep(0.2)
        raise SystemExit(f"timeout waiting for {states}, last={st}")


if __name__ == "__main__":
    path, cmd = sys.argv[1], sys.argv[2]
    c = Client(path)
    if cmd == "connect":
        r = c.req({"type": "connect", "session_cookie": "MRHSession=e2e-not-a-real-session", "routing": SPEC, "auto_reconnect": False, "username": "e2e"})
        assert r["type"] == "ok", r
        st = c.wait(["connected", "failed"])
        assert st["state"] == "connected", st
        time.sleep(2.5)
        rates = c.req({"type": "get_status"})["stats"]["rates"]
        assert rates is not None and rates["direct_rx_bps"] is not None, rates
        print("connected", st["tunnel"], "rates", rates)
    elif cmd == "full":
        spec = dict(SPEC, mode="full")
        assert c.req({"type": "update_routing", **spec})["type"] == "ok"
        print("full")
    elif cmd == "split":
        assert c.req({"type": "update_routing", **SPEC})["type"] == "ok"
        print("split")
    elif cmd == "explain":
        print(json.dumps(c.req({"type": "explain", "target": sys.argv[3]})))
    elif cmd == "disconnect":
        assert c.req({"type": "disconnect"})["type"] == "ok"
        c.wait(["disconnected"])
        print("disconnected")
    else:
        raise SystemExit("unknown command")
