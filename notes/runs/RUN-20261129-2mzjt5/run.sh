#!/usr/bin/env bash
# RUN-20261129-2mzjt5 (EXP-20261128-rn6jge): RUN-20261128-rnd2ze again, with the TUN carrying
# sandhi0's address and route. On ghost001, does a routing domain ~tail73031.ts.net on the
# TUN's link, served by ank's dnsd.py on 127.0.0.1:53053, win over tailscale0's ~ts.net in
# systemd-resolved?
#
# RUN-20261128-rnd2ze's link had no address, and resolved makes no DNS scope for such a
# link. Here the link gets 198.19.0.1/32 and 198.19.0.0/16 as sandhi0 will; resolved logs
# at debug level for the run, and its lines about the link, the domain or the port are kept.
#
# Run from the repo root on rogue, in a terminal: `sudo` on ghost001 asks for a password.
# Copies dnsd.py, lookup.py and the remote steps to a temporary directory on ghost001 and
# runs them under `ssh -t`; the output goes to the terminal and to run.log here. Leaves
# nothing behind: resolved's log level is restored, the link's DNS settings reverted, the
# device (and its address and route) removed.
set -u
here=notes/runs/RUN-20261129-2mzjt5
exp=notes/experiments/EXP-20261128-rn6jge
host=${HOST:-ghost001}
dir=$(ssh "$host" mktemp -d /tmp/sandhi-dns.XXXXXX) || exit 1
scp -q "$exp/dnsd.py" "$exp/lookup.py" "$host:$dir/" || exit 1
ssh "$host" "cat > $dir/remote.sh" <<'REMOTE'
set -u
export SYSTEMD_COLORS=0 SYSTEMD_PAGER=cat
dir=$(dirname "$0")
dev=sandhi-test
leo=sandhi-ghost001.tail73031.ts.net
TIMEFORMAT="  took %R s"
step() { printf '\n== %s\n' "$*"; }
q() { time { resolvectl query --cache=no "$@" 2>&1; echo "(exit $?)"; }; }
scopes() { resolvectl status "$dev" 2>&1 | grep -E 'Current Scopes|DNS Servers|DNS Domain'; }
cleanup() {
  step "cleanup"
  [ -n "${dnsd:-}" ] && kill "$dnsd" 2>/dev/null
  [ -n "${level:-}" ] && sudo resolvectl log-level "$level"
  sudo resolvectl revert "$dev" 2>&1
  sudo ip link del "$dev" 2>&1
  ip link show "$dev" 2>&1 | head -1
  echo "resolved log level: $(resolvectl log-level)"
  rm -rf "$dir"
}
step "host"; uname -a; date -u; id; resolvectl --version | head -1
sudo -v || exit 1
trap cleanup EXIT
py=$(nix build nixpkgs#python3 --no-link --print-out-paths)/bin/python3
since=$(date -u '+%Y-%m-%d %H:%M:%S')
level=$(resolvectl log-level)
sudo resolvectl log-level debug
echo "resolved log level: $level -> $(resolvectl log-level)"

step "before: a leoank name with only tailscale0's ~ts.net"
q -t A "$leo"

step "root: $dev owned by $(id -u), 198.19.0.1/32, 198.19.0.0/16, up; ank's dnsd holds it"
sudo ip tuntap add dev "$dev" mode tun user "$(id -u)" &&
sudo ip addr add 198.19.0.1/32 dev "$dev" &&
sudo ip link set "$dev" up &&
sudo ip route add 198.19.0.0/16 dev "$dev" || exit 1
"$py" -I "$dir/dnsd.py" --hold "$dev" --seconds 300 > "$dir/dnsd.log" 2>&1 &
dnsd=$!
for _ in $(seq 50); do grep -q ready "$dir/dnsd.log" 2>/dev/null && break; sleep 0.1; done
ip -br addr show "$dev"
ip route get 198.19.0.7

step "root: the link's DNS 127.0.0.1:53053, ~tail73031.ts.net, no default route, no LLMNR or mDNS"
sudo resolvectl dns "$dev" 127.0.0.1:53053 &&
sudo resolvectl domain "$dev" '~tail73031.ts.net' &&
sudo resolvectl default-route "$dev" false &&
sudo resolvectl llmnr "$dev" no &&
sudo resolvectl mdns "$dev" no || exit 1
for i in $(seq 50); do scopes | grep -q 'Current Scopes: DNS' && break; sleep 0.1; done
echo "after $i polls:"; scopes

step "queries through resolved"
q -t A "$leo"
q -t AAAA "$leo"
q -t A missing-x.tail73031.ts.net
q -t A ghost001.tail27b080.ts.net
q -t A rogue.tail27b080.ts.net
q -t A example.com
step "queries as programs make them (glibc getaddrinfo)"
"$py" -I "$dir/lookup.py" "$leo" sandhi-curiosity.tail73031.ts.net missing-y.tail73031.ts.net ghost001.tail27b080.ts.net example.com
getent ahosts "$leo"; echo "(getent exit $?)"

step "dnsd stops: the TUN loses its holder and its carrier"
kill "$dnsd"; wait "$dnsd" 2>/dev/null; dnsd=
sleep 1
ip -br link show "$dev"
scopes
q -t A sandhi-rogue.tail73031.ts.net
"$py" -I "$dir/lookup.py" sandhi-rogue2.tail73031.ts.net

step "dnsd's log"
cat "$dir/dnsd.log"

step "resolved's log: lines naming the link, the zone or the port"
sudo journalctl -u systemd-resolved --since "$since" --no-pager -o short-precise 2>&1 |
  grep -E "$dev|tail73031|53053|Link 1?[0-9]+ |scope" | head -150
REMOTE
ssh -t "$host" bash "$dir/remote.sh" 2>&1 | tee "$here/run.log"
