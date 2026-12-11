#!/usr/bin/env python3
"""RUN-20261211-fb9hqg (copied from RUN-20261209-psgsrk, with --addr): a DNS stand-in on
127.0.0.1:<port> that answers every A query with --addr (default
198.19.0.9), TTL 0, and anything else with no answers, logging each query: an answer of
that address to a lookup shows the query reached this port."""
import argparse
import socket
import sys
import time

ADDR = bytes([198, 19, 0, 9])  # replaced by --addr


def reply(q):
    if len(q) < 12 or q[2] & 0x80 or int.from_bytes(q[4:6], "big") != 1:
        return None, None, None
    i, labels = 12, []
    while q[i] != 0:
        labels.append(q[i + 1 : i + 1 + q[i]].decode(errors="replace"))
        i += 1 + q[i]
    end = i + 5
    qtype = int.from_bytes(q[i + 1 : i + 3], "big")
    a = qtype == 1
    r = q[:2] + bytes([0x84 | (q[2] & 0x79), 0]) + b"\0\x01" + (b"\0\x01" if a else b"\0\0") + b"\0\0\0\0" + q[12:end]
    if a:
        r += b"\xc0\x0c\0\x01\0\x01\0\0\0\0\0\x04" + ADDR
    return r, ".".join(labels), qtype


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=53153)
    ap.add_argument("--addr", default="198.19.0.9")
    a = ap.parse_args()
    global ADDR
    ADDR = socket.inet_aton(a.addr)
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", a.port))
    print(f"{time.time():.2f} [stand-in] on 127.0.0.1:{a.port}", flush=True)
    while True:
        q, peer = s.recvfrom(4096)
        r, name, qtype = reply(q)
        if r:
            s.sendto(r, peer)
            print(f"{time.time():.2f} [stand-in] {name} type {qtype}", flush=True)


if __name__ == "__main__":
    sys.exit(main())
