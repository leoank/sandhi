#!/usr/bin/env python3
"""EXP-20261128-rn6jge: a stand-in for sandhi's DNS server, UDP on 127.0.0.1:53053.

For names under `--zone` (tail73031.ts.net): A answers `--answer` (198.19.0.7), TTL 60; any
other type is NODATA with the zone's SOA; a name whose first label starts `missing-` is
NXDOMAIN with the SOA (negative TTL 60). Names outside the zone are REFUSED. Every query is
logged with its type and answer. `--hold NAME` (Linux) also holds that TUN open, so its link
has a carrier, as sandhi's daemon would; packets read from it are counted and dropped.
Stops on SIGTERM or after `--seconds`.
"""
import argparse
import fcntl
import os
import signal
import socket
import struct
import sys
import threading
import time

TYPES = {1: "A", 2: "NS", 5: "CNAME", 6: "SOA", 12: "PTR", 15: "MX", 16: "TXT", 28: "AAAA", 33: "SRV", 41: "OPT", 64: "SVCB", 65: "HTTPS"}


def say(*a):
    print(time.strftime("%H:%M:%S"), "[dnsd]", *a, flush=True)


def encode(name):
    out = b""
    for label in name.strip(".").split("."):
        out += bytes([len(label)]) + label.encode()
    return out + b"\0"


def parse_name(msg, i):
    labels = []
    while msg[i]:
        n = msg[i]
        labels.append(msg[i + 1 : i + 1 + n].decode(errors="replace"))
        i += 1 + n
    return ".".join(labels), i + 1


def soa(zone):
    rdata = encode("sandhi." + zone) + encode("hostmaster." + zone) + struct.pack("!IIIII", 1, 60, 60, 60, 60)
    return encode(zone) + struct.pack("!HHIH", 6, 1, 60, len(rdata)) + rdata


def answer(msg, zone, ip):
    qid, flags = struct.unpack("!HH", msg[:4])
    qname, i = parse_name(msg, 12)
    qtype, qclass = struct.unpack("!HH", msg[i : i + 4])
    question = msg[12 : i + 4]
    name = qname.lower().rstrip(".")
    rd = flags & 0x0100
    an, ns, rcode = [], [], 0
    if not (name == zone or name.endswith("." + zone)):
        rcode = 5
    elif name.split(".")[0].startswith("missing-"):
        rcode, ns = 3, [soa(zone)]
    elif qtype == 1 and name != zone:
        an = [b"\xc0\x0c" + struct.pack("!HHIH", 1, 1, 60, 4) + socket.inet_aton(ip)]
    else:
        ns = [soa(zone)]
    head = struct.pack("!HHHHHH", qid, 0x8000 | 0x0400 | rd | 0x0080 | rcode, 1, len(an), len(ns), 0)
    what = {0: f"{len(an)} answer(s)" if an else "NODATA", 3: "NXDOMAIN", 5: "REFUSED"}[rcode]
    return head + question + b"".join(an) + b"".join(ns), qname, TYPES.get(qtype, str(qtype)), what


def hold(name):
    fd = os.open("/dev/net/tun", os.O_RDWR)
    fcntl.ioctl(fd, 0x400454CA, struct.pack("16sH", name.encode(), 0x0001 | 0x1000))
    say(f"holding {name}")
    count = [0]

    def drain():
        while True:
            try:
                os.read(fd, 65535)
                count[0] += 1
            except OSError:
                return

    threading.Thread(target=drain, daemon=True).start()
    return fd, count


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=53053)
    ap.add_argument("--zone", default="tail73031.ts.net")
    ap.add_argument("--answer", default="198.19.0.7")
    ap.add_argument("--hold")
    ap.add_argument("--seconds", type=float, default=300)
    a = ap.parse_args()
    held = hold(a.hold) if a.hold else None
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", a.port))
    s.settimeout(0.5)
    stop = [False]
    signal.signal(signal.SIGTERM, lambda *_: stop.__setitem__(0, True))
    say(f"ready on 127.0.0.1:{a.port} for {a.zone} (pid {os.getpid()})")
    end = time.monotonic() + a.seconds
    while not stop[0] and time.monotonic() < end:
        try:
            msg, peer = s.recvfrom(4096)
        except socket.timeout:
            continue
        try:
            out, qname, qtype, what = answer(msg, a.zone, a.answer)
        except (IndexError, struct.error, UnicodeError) as e:
            say(f"{peer}: unparsable query ({e!r})")
            continue
        s.sendto(out, peer)
        say(f"{peer[0]}:{peer[1]} {qtype} {qname} -> {what}")
    if held:
        say(f"stopping; {held[1][0]} packets read from the TUN")
    else:
        say("stopping")
    return 0


if __name__ == "__main__":
    sys.exit(main())
