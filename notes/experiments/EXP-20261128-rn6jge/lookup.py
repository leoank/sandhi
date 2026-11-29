#!/usr/bin/env python3
"""EXP-20261128-rn6jge: resolve names as programs do, through the OS (getaddrinfo, any
family), and print each one's addresses or error and how long it took."""
import socket
import sys
import time

for name in sys.argv[1:]:
    t = time.monotonic()
    try:
        addrs = sorted({ai[4][0] for ai in socket.getaddrinfo(name, 443, type=socket.SOCK_STREAM)})
        out = " ".join(addrs)
    except socket.gaierror as e:
        out = f"error: {e}"
    print(f"lookup {name}: {out} ({(time.monotonic() - t) * 1000:.0f} ms)", flush=True)
