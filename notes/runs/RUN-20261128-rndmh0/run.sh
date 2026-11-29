#!/usr/bin/env bash
# RUN-20261128-rndmh0 (EXP-20261128-rn6jge): on rogue, does /etc/resolver/tail73031.ts.net
# with `nameserver 127.0.0.1` and `port 53053`, served by ank's dnsd.py, win over
# tailscaled's /etc/resolver/ts.net in mDNSResponder?
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. The output
# goes to the terminal and to run.log here. Leaves nothing behind: the resolver file is
# removed and the DNS cache flushed at the end, whatever happened.
set -u
here=notes/runs/RUN-20261128-rndmh0
exp=notes/experiments/EXP-20261128-rn6jge
leo=sandhi-ghost001.tail73031.ts.net
file=/etc/resolver/tail73031.ts.net
step() { printf '\n== %s\n' "$*"; }
{
step "host"; uname -a; date -u; id
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
log=$(mktemp /tmp/sandhi-dnsd.XXXXXX)
[ -e "$file" ] && { echo "$file exists already; not touching it"; exit 1; }
sudo -v || exit 1
dnsd=
trap '[ -n "$dnsd" ] && kill $dnsd 2>/dev/null; sudo rm -f "$file"; sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder; ls -l "$file" 2>&1; rm -f "$log"' EXIT

step "before: a leoank name with only tailscaled's ts.net"
"$py" -I "$exp/lookup.py" "$leo"

step "ank's dnsd on 127.0.0.1:53053"
"$py" -I "$exp/dnsd.py" --seconds 300 > "$log" 2>&1 &
dnsd=$!
for _ in $(seq 50); do grep -q ready "$log" 2>/dev/null && break; sleep 0.1; done

step "root: $file"
printf 'nameserver 127.0.0.1\nport 53053\n' | sudo tee "$file"
sudo dscacheutil -flushcache
sleep 2
scutil --dns | grep -B1 -A7 'tail73031.ts.net'

step "queries as programs make them (getaddrinfo, dscacheutil)"
dscacheutil -q host -a name "$leo"
"$py" -I "$exp/lookup.py" "$leo" sandhi-curiosity.tail73031.ts.net missing-y.tail73031.ts.net ghost001.tail27b080.ts.net rogue.tail27b080.ts.net example.com

step "dnsd stops: nothing on the port"
kill "$dnsd"; wait "$dnsd" 2>/dev/null
"$py" -I "$exp/lookup.py" sandhi-rogue.tail73031.ts.net ghost001.tail27b080.ts.net

step "dnsd's log"
cat "$log"
} 2>&1 | tee "$here/run.log"
