#!/usr/bin/env python3
"""RUN-20261209-r5j3kq: the helper's stand-in DNS in Python, `--rcode 2` (SERVFAIL) or 5
(REFUSED): every query on 127.0.0.1:<port> gets the rcode with its id, opcode, RD and
question, no EDNS, as sandhi-helper's `servfail` builds it. Logs each query's name."""
import argparse
import socket
import sys
import time


def reply(q, rcode):
    if len(q) < 12 or q[2] & 0x80 or int.from_bytes(q[4:6], "big") != 1:
        return None, None
    i, labels = 12, []
    while True:
        n = q[i]
        if n == 0:
            break
        labels.append(q[i + 1 : i + 1 + n].decode(errors="replace"))
        i += 1 + n
    end = i + 5
    r = q[:2] + bytes([0x80 | (q[2] & 0x79), rcode]) + b"\0\x01\0\0\0\0\0\0" + q[12:end]
    return r, ".".join(labels)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=53153)
    ap.add_argument("--rcode", type=int, required=True)
    a = ap.parse_args()
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", a.port))
    print(time.strftime("%H:%M:%S"), f"[stand-in] rcode {a.rcode} on 127.0.0.1:{a.port}", flush=True)
    while True:
        q, peer = s.recvfrom(4096)
        r, name = reply(q, a.rcode)
        if r:
            s.sendto(r, peer)
            qtype = int.from_bytes(q[len(r) - 4 : len(r) - 2], "big")
            print(f"{time.time():.2f} [stand-in] {name} type {qtype} -> rcode {a.rcode}", flush=True)


if __name__ == "__main__":
    sys.exit(main())
