#!/usr/bin/env python3
"""Attach a TUN as an unprivileged process and answer ICMP echo requests on it.

EXP-20261128-qg18as. Linux: `--tun NAME` attaches a persistent TUN through /dev/net/tun
(IFF_TUN|IFF_NO_PI, raw IP). darwin: `--from SOCKET` receives a utun descriptor from the
root helper over a unix socket (each packet carries a 4-byte address family first).
Prints `ready` once attached, one line per packet read, one per reply written; exits 0
after `--replies` replies, 1 on timeout, 2 when the TUN cannot be had.
"""
import argparse
import fcntl
import os
import select
import socket
import struct
import sys
import time

TUNSETIFF = 0x400454CA
IFF_TUN = 0x0001
IFF_NO_PI = 0x1000


def say(*a):
    print(f"{time.strftime('%H:%M:%S')} [probe uid={os.getuid()}]", *a, flush=True)


def checksum(b):
    if len(b) % 2:
        b += b"\0"
    s = sum(struct.unpack(f"!{len(b) // 2}H", b))
    while s >> 16:
        s = (s & 0xFFFF) + (s >> 16)
    return ~s & 0xFFFF


def describe(pkt):
    if len(pkt) < 20 or pkt[0] >> 4 != 4:
        return f"{len(pkt)} bytes, not IPv4 (version {pkt[0] >> 4 if pkt else '-'})"
    ihl = (pkt[0] & 15) * 4
    src, dst = socket.inet_ntoa(pkt[12:16]), socket.inet_ntoa(pkt[16:20])
    proto = {1: "icmp", 6: "tcp", 17: "udp"}.get(pkt[9], str(pkt[9]))
    extra = f" type {pkt[ihl]}" if pkt[9] == 1 and len(pkt) > ihl else ""
    return f"{len(pkt)} bytes {proto}{extra} {src} -> {dst}"


def echo_reply(pkt):
    """The echo reply to an IPv4 ICMP echo request, else None."""
    if len(pkt) < 28 or pkt[0] >> 4 != 4 or pkt[9] != 1:
        return None
    ihl = (pkt[0] & 15) * 4
    if pkt[ihl] != 8:
        return None
    ip = bytearray(pkt[:ihl])
    ip[12:16], ip[16:20] = pkt[16:20], pkt[12:16]
    ip[10:12] = b"\0\0"
    ip[10:12] = struct.pack("!H", checksum(bytes(ip)))
    icmp = bytearray(pkt[ihl:])
    icmp[0] = 0
    icmp[2:4] = b"\0\0"
    icmp[2:4] = struct.pack("!H", checksum(bytes(icmp)))
    return bytes(ip + icmp)


def attach_linux(name):
    fd = os.open("/dev/net/tun", os.O_RDWR)
    fcntl.ioctl(fd, TUNSETIFF, struct.pack("16sH", name.encode(), IFF_TUN | IFF_NO_PI))
    return fd, 0


def attach_darwin(path):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(path)
    msg, fds, _, _ = socket.recv_fds(s, 64, 1)
    if not fds:
        raise PermissionError(f"helper refused: {msg.decode(errors='replace')}")
    say(f"received {msg.decode()} as fd {fds[0]}")
    return fds[0], 4, s


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tun")
    ap.add_argument("--from", dest="sock")
    ap.add_argument("--open-only", action="store_true")
    ap.add_argument("--replies", type=int, default=3)
    ap.add_argument("--timeout", type=float, default=20)
    a = ap.parse_args()
    keep = None
    try:
        if a.tun:
            fd, head = attach_linux(a.tun)
        else:
            fd, head, keep = attach_darwin(a.sock)
    except OSError as e:
        say(f"cannot attach: {e!r}")
        return 2
    say("attached")
    if a.open_only:
        return 0
    say("ready")
    replies, deadline = 0, time.monotonic() + a.timeout
    while replies < a.replies:
        left = deadline - time.monotonic()
        if left <= 0:
            say(f"timeout after {replies} replies")
            return 1
        if not select.select([fd], [], [], left)[0]:
            continue
        data = os.read(fd, 65535)
        pkt = data[head:]
        say("read", describe(pkt))
        out = echo_reply(pkt)
        if out:
            os.write(fd, data[:head] + out)
            replies += 1
            say("wrote", describe(out))
    say(f"answered {replies}")
    del keep
    return 0


if __name__ == "__main__":
    sys.exit(main())
