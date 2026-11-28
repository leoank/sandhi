#!/usr/bin/env python3
"""The darwin root helper of ADR-0008, reduced to what EXP-20261128-qg18as asks.

Run as root. Creates a utun, gives it 198.19.0.1 and the route 198.19.0.0/16, then listens
on a unix socket anyone may connect to and checks each caller's uid (LOCAL_PEERCRED): a
caller other than `--uid` is told `refused`; the first that is `--uid` gets the utun's
descriptor (SCM_RIGHTS), after which the helper closes its own copy, waits for the caller
to hang up, deletes the route if it is still there, and exits. `--try` only tries to create
a utun and reports, for running unprivileged.
"""
import argparse
import os
import socket
import struct
import subprocess
import sys
import time

UTUN_CONTROL = "com.apple.net.utun_control"
UTUN_OPT_IFNAME = 2
SOL_LOCAL = 0
LOCAL_PEERCRED = 1


def say(*a):
    print(f"{time.strftime('%H:%M:%S')} [helper uid={os.getuid()}]", *a, flush=True)


def make_utun():
    s = socket.socket(socket.PF_SYSTEM, socket.SOCK_DGRAM, socket.SYSPROTO_CONTROL)
    s.connect(UTUN_CONTROL)  # unit 0: the kernel picks the next free utunN
    name = s.getsockopt(socket.SYSPROTO_CONTROL, UTUN_OPT_IFNAME, 32).rstrip(b"\0").decode()
    return s, name


def sh(*cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    say("$", " ".join(cmd), f"-> {r.returncode}", (r.stdout + r.stderr).strip())
    return r.returncode


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--socket")
    ap.add_argument("--uid", type=int)
    ap.add_argument("--try", dest="try_only", action="store_true")
    a = ap.parse_args()
    try:
        tun, name = make_utun()
    except OSError as e:
        say(f"cannot create a utun: {e!r}")
        return 2
    say(f"created {name}")
    if a.try_only:
        tun.close()
        return 0
    sh("ifconfig", name, "inet", "198.19.0.1", "198.19.0.1", "up")
    sh("route", "-n", "add", "-net", "198.19.0.0/16", "-interface", name)

    if os.path.exists(a.socket):
        os.unlink(a.socket)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(a.socket)
    os.chmod(a.socket, 0o666)
    srv.listen(4)
    say(f"listening on {a.socket} for uid {a.uid}")
    try:
        while True:
            conn, _ = srv.accept()
            cred = conn.getsockopt(SOL_LOCAL, LOCAL_PEERCRED, 76)
            uid = struct.unpack_from("I", cred, 4)[0]
            if uid != a.uid:
                say(f"caller uid {uid}: refused")
                conn.sendall(b"refused")
                conn.close()
                continue
            say(f"caller uid {uid}: passing {name}")
            socket.send_fds(conn, [name.encode()], [tun.fileno()])
            tun.close()
            say("closed the helper's copy; waiting for the caller to hang up")
            conn.recv(1)
            conn.close()
            break
    finally:
        srv.close()
        os.unlink(a.socket)
    sh("route", "-n", "delete", "-net", "198.19.0.0/16")
    sh("ifconfig", name)
    return 0


if __name__ == "__main__":
    sys.exit(main())
