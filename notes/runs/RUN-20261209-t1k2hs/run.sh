#!/usr/bin/env bash
# RUN-20261209-t1k2hs (EXP-20261209-t1k2k8): does systemd-resolved send a domain to
# 127.0.0.1:53153 when that is the DNS server of a TUN link (as sandhi0 would be), with and
# without a process holding the TUN, and with and without anything on the port?
#
# Runs on ghost001 (systemd-networkd and -resolved), fed from rogue over ssh; sudo asks for
# ank's password on the terminal. From the repo root on rogue:
#   scp notes/runs/RUN-20261209-t1k2hs/run.sh ghost001:/tmp/t1k2hs.sh
#   ssh -t ghost001 bash /tmp/t1k2hs.sh | tr -d '\r' | tee notes/runs/RUN-20261209-t1k2hs/run.log
# (fed on stdin, ssh gives sudo no terminal: the first try stopped there)
# Uses its own device, sandhiexp0, and domain, sandhi-exp-rd.ts.net, so nothing of the real
# sandhi0 is touched; the device (and with it resolved's settings for it) is deleted on exit.
# Takes 2 to 6 minutes.
set -u
dev=sandhiexp0
d=sandhi-exp-rd.ts.net
port=53153
py=$(nix build nixpkgs#python3 --no-link --print-out-paths 2>/dev/null)/bin/python3
work=$(mktemp -d)
cat > "$work/stand_in.py" <<'PY'
# answers every A query on 127.0.0.1:<port> with 198.19.0.9, others with no answers; logs each
import socket, sys, time
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", int(sys.argv[1])))
print(f"{time.time():.2f} [stand-in] on 127.0.0.1:{sys.argv[1]}", flush=True)
while True:
    q, peer = s.recvfrom(4096)
    if len(q) < 12 or q[2] & 0x80: continue
    i, labels = 12, []
    while q[i]: labels.append(q[i+1:i+1+q[i]].decode(errors="replace")); i += 1 + q[i]
    qtype = int.from_bytes(q[i+1:i+3], "big"); a = qtype == 1
    r = q[:2] + bytes([0x84 | (q[2] & 0x79), 0]) + b"\0\x01" + (b"\0\x01" if a else b"\0\0") + b"\0\0\0\0" + q[12:i+5]
    if a: r += b"\xc0\x0c\0\x01\0\x01\0\0\0\0\0\x04" + bytes([198, 19, 0, 9])
    s.sendto(r, peer)
    print(f"{time.time():.2f} [stand-in] {'.'.join(labels)} type {qtype}", flush=True)
PY
cat > "$work/hold.py" <<'PY'
# opens the TUN by name (IFF_TUN | IFF_NO_PI) and holds it until killed, as sandhi would
import fcntl, os, struct, sys, time
fd = os.open("/dev/net/tun", os.O_RDWR)
fcntl.ioctl(fd, 0x400454ca, struct.pack("16sH", sys.argv[1].encode(), 0x0001 | 0x1000))
print(f"{time.time():.2f} [hold] holding {sys.argv[1]}", flush=True)
while True: time.sleep(3600)
PY
stand= hold=
start_stand() { "$py" -u "$work/stand_in.py" $port & stand=$!; sleep 0.5; }
stop_stand() { [ -n "$stand" ] && { kill $stand; wait $stand 2>/dev/null; stand=; }; }
start_hold() { "$py" -u "$work/hold.py" $dev & hold=$!; sleep 2; }
stop_hold() { [ -n "$hold" ] && { kill $hold; wait $hold 2>/dev/null; hold=; }; sleep 2; }
state() { echo "  link: $(ip -br link show $dev)"; resolvectl status $dev 2>&1 | sed 's/^/  | /'; }
lookup() { # a fresh name: seconds, and what getaddrinfo said (or that it hung 40 s)
  "$py" -I -c "
import os, socket, sys, threading, time
out = []
def ask():
    try: out.append(socket.getaddrinfo(sys.argv[1], None, socket.AF_INET)[0][4][0])
    except Exception as e: out.append(f'{type(e).__name__} {e}')
t0 = time.time(); t = threading.Thread(target=ask, daemon=True); t.start(); t.join(40)
print(f'RESULT {sys.argv[2]} {time.time()-t0:.2f} s: {sys.argv[1]} -> {out[0] if out else \"no answer in 40 s\"}', flush=True); os._exit(0)" "n$RANDOM$RANDOM.$d" "$mode"
}
{
echo "== host"; uname -a; date -u; systemctl --version | head -1
sudo -v || exit 1
trap 'stop_stand; stop_hold; sudo ip link del '$dev' 2>/dev/null; rm -rf "'$work'"' EXIT
sudo ip tuntap add dev $dev mode tun user "$(id -un)"
sudo ip addr add 198.19.0.1/32 dev $dev
sudo ip link set $dev up
sudo resolvectl dns $dev 127.0.0.1:$port
sudo resolvectl domain $dev "~$d"
sudo resolvectl llmnr $dev no; sudo resolvectl mdns $dev no; sudo resolvectl default-route $dev no
sleep 1
for mode in nocarrier-standin carrier-standin carrier-nothing nocarrier-nothing; do
  echo "== $mode"
  case $mode in
    nocarrier-standin) start_stand ;;
    carrier-standin) start_hold ;;
    carrier-nothing) stop_stand ;;
    nocarrier-nothing) stop_hold ;;
  esac
  state
  for _ in 1 2 3; do lookup; done
done
} 2>&1
echo "===RESULT=== see the RESULT lines"
