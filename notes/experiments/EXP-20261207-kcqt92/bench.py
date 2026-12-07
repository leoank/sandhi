#!/usr/bin/env python3
"""EXP-20261207-kcqt92 (from EXP-20261128-r57nww's): servers on 127.0.0.1 and a client of
198.19.0.7 through the TUN, on darwin: the ports come from `--ports` (rogue refuses an
unprivileged bind below 1024 on loopback) and the probe's memory from `ps`.

Servers (threads): TCP on each of `--ports` speaking one line, `GET n` (n bytes back, then
close) or `PUT n` (n bytes in, their sha256 back); UDP echo on 5300. The client reaches them
as 198.19.0.7:<port>, which the route sends into the TUN, where stackprobe's stack accepts
the flow and splices it back to 127.0.0.1:<port>. Each MiB of the byte stream starts with
its index, so a lost, repeated or reordered MiB changes the hash.

Prints the tests as it goes and one `===RESULT=== {...}` line at the end.
"""
import argparse
import concurrent.futures as cf
import hashlib
import json
import subprocess
import random
import socket
import socketserver
import struct
import threading
import time

PEER = "198.19.0.7"
PORTS = [80, 8080, 50000]
UDP_PORT = 5300
MiB = 1 << 20
BASE = random.Random(20261128).randbytes(MiB)


def chunk(i):
    return struct.pack("!Q", i) + BASE[8:]


def stream(n):
    i = 0
    while n > 0:
        c = chunk(i)[: min(MiB, n)]
        yield c
        n -= len(c)
        i += 1


def expected(n, _cache={}):
    if n not in _cache:
        h = hashlib.sha256()
        for c in stream(n):
            h.update(c)
        _cache[n] = h.hexdigest()
    return _cache[n]


class Tcp(socketserver.StreamRequestHandler):
    def handle(self):
        verb, n = self.rfile.readline().split()
        n = int(n)
        if verb == b"GET":
            for c in stream(n):
                self.wfile.write(c)
        else:
            h, left = hashlib.sha256(), n
            while left:
                b = self.rfile.read(min(MiB, left))
                if not b:
                    break
                h.update(b)
                left -= len(b)
            self.wfile.write(h.hexdigest().encode() + b"\n")


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True
    request_queue_size = 512


def serve():
    for p in PORTS:
        s = Server(("127.0.0.1", p), Tcp)
        threading.Thread(target=s.serve_forever, daemon=True).start()
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.bind(("127.0.0.1", UDP_PORT))

    def echo():
        while True:
            d, a = u.recvfrom(65535)
            u.sendto(d, a)

    threading.Thread(target=echo, daemon=True).start()


def get(host, port, n, timeout=120):
    with socket.create_connection((host, port), timeout=timeout) as s:
        s.sendall(f"GET {n}\n".encode())
        h, got = hashlib.sha256(), 0
        while True:
            b = s.recv(MiB)
            if not b:
                break
            h.update(b)
            got += len(b)
    return got == n and h.hexdigest() == expected(n), got


def put(host, port, n, timeout=120):
    with socket.create_connection((host, port), timeout=timeout) as s:
        s.sendall(f"PUT {n}\n".encode())
        for c in stream(n):
            s.sendall(c)
        line = s.makefile().readline().strip()
    return line == expected(n)


def timed(f, *a):
    t = time.monotonic()
    r = f(*a)
    return r, time.monotonic() - t


def say(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def proc(pid):
    try:
        rss = int(subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True).stdout.split()[0])
        threads = len(subprocess.run(["ps", "-M", "-p", str(pid)], capture_output=True, text=True).stdout.splitlines()) - 1
        return {"VmRSS": round(rss / 1024, 1), "Threads": threads}
    except (OSError, IndexError, ValueError):
        pass
    out = {}
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            k, _, v = line.partition(":")
            if k in ("VmRSS", "VmHWM"):
                out[k] = round(int(v.split()[0]) / 1024, 1)
            elif k == "Threads":
                out[k] = int(v)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--stack", required=True)
    ap.add_argument("--pid", type=int, required=True)
    ap.add_argument("--big", type=int, default=512)
    ap.add_argument("--ports", default="80,8080,50000")
    a = ap.parse_args()
    PORTS[:] = [int(p) for p in a.ports.split(",")]
    serve()
    time.sleep(0.2)
    big = a.big * MiB
    expected(MiB), expected(big)
    r = {"stack": a.stack}

    (ok, _), dt = timed(get, "127.0.0.1", PORTS[1], big)
    r["baseline_down_MBps"] = round(a.big / dt, 1)
    say(f"baseline, no stack: {a.big} MiB down from 127.0.0.1 in {dt:.2f}s ({r['baseline_down_MBps']} MB/s), ok={ok}")

    t1 = []
    for p in PORTS:
        try:
            (d, got), _ = timed(get, PEER, p, MiB)
            u = put(PEER, p, MiB)
        except OSError as e:
            d, u, got = False, False, repr(e)
        t1.append(d and u)
        say(f"T1 port {p}: 1 MiB down ok={d} ({got}), up ok={u}")
    r["t1_ok"] = sum(t1)

    try:
        (ok, got), dt = timed(get, PEER, PORTS[1], big)
        r["t2_down_MBps"] = round(a.big / dt, 1) if ok else 0
        say(f"T2 down: {a.big} MiB in {dt:.2f}s ({r['t2_down_MBps']} MB/s), ok={ok} ({got})")
    except OSError as e:
        r["t2_down_MBps"] = 0
        say(f"T2 down failed: {e!r}")
    try:
        ok, dt = timed(put, PEER, PORTS[1], big)
        r["t2_up_MBps"] = round(a.big / dt, 1) if ok else 0
        say(f"T2 up: {a.big} MiB in {dt:.2f}s ({r['t2_up_MBps']} MB/s), ok={ok}")
    except OSError as e:
        r["t2_up_MBps"] = 0
        say(f"T2 up failed: {e!r}")

    def one(_):
        try:
            return get(PEER, PORTS[1], MiB, timeout=60)[0]
        except OSError:
            return False

    t = time.monotonic()
    with cf.ThreadPoolExecutor(200) as ex:
        res = list(ex.map(one, range(200)))
    r["t3_ok"] = sum(res)
    r["t3_s"] = round(time.monotonic() - t, 2)
    say(f"T3: {r['t3_ok']}/200 flows of 1 MiB intact in {r['t3_s']}s")
    p = proc(a.pid)
    r["rss_MB"], r["hwm_MB"], r["threads"] = p.get("VmRSS"), p.get("VmHWM"), p.get("Threads")
    say(f"probe after T3: {p}")

    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.settimeout(1)
    back = 0
    for i in range(100):
        d = struct.pack("!I", i) + BASE[: 1200 - 4]
        s.sendto(d, (PEER, UDP_PORT))
        try:
            b, _ = s.recvfrom(65535)
            back += b == d
        except OSError:
            pass
    r["t4_udp_back"] = back
    say(f"T4 UDP: {back}/100 datagrams of 1200 bytes came back intact")

    print("===RESULT===", json.dumps(r), flush=True)


if __name__ == "__main__":
    main()
