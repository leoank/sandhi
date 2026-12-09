#!/usr/bin/env bash
# RUN-20261209-psgsrk (EXP-20261209-psg601): does a DNS entry in configd's dynamic store
# (ServerAddresses 127.0.0.1, ServerPort 53153, SupplementalMatchDomains <domain>) route a
# domain to the port within seconds, both ways, and does an /etc/resolver file with a HUP?
# Three rounds of each, alternating, each on a fresh domain; a stand-in on the port answers
# A queries with 198.19.0.9.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. Leaves nothing
# behind: the store entry and any file are removed, the stand-in stopped and the cache
# flushed at the end. Takes 2 to 15 minutes. Writes run.log beside itself (or into
# $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261209-psgsrk
out=${YAJNA_RUN_DIR:-$here}
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
key=State:/Network/Service/$(uuidgen)/DNS
ts() { "$py" -c 'import time;print(f"{time.time():.2f}")'; }
since() { "$py" -c "print(f'{$(ts)-$1:.2f}')"; }
listed() { scutil --dns | grep -q "domain   : $1\$"; }
# waits up to 60 s for `listed $1` to be $2 (0 listed, 1 not); prints the seconds or "none"
wait_for() {
  local t0=$1 d=$2 want=$3
  while :; do
    listed "$d"; [ $? -eq "$want" ] && { since "$t0"; return; }
    [ "$("$py" -c "print(int($(ts)-$t0 >= 60))")" = 1 ] && { echo none; return; }
    sleep 0.1
  done
}
lookup() { # a fresh name under $1: seconds and what getaddrinfo said (or that it hung 20 s)
  local name=n$RANDOM$RANDOM.$1 t0=$(ts) said
  said=$("$py" -I -c "
import os, socket, sys, threading
out = []
def ask():
    try: out.append(socket.getaddrinfo(sys.argv[1], None, socket.AF_INET)[0][4][0])
    except Exception as e: out.append(f'{type(e).__name__} {e}')
t = threading.Thread(target=ask, daemon=True); t.start(); t.join(20)
print(out[0] if out else 'no answer in 20 s', flush=True); os._exit(0)" "$name" 2>&1)
  echo "$(since "$t0") $name -> $said"
}
set_store() {
  printf 'd.init\nd.add ServerAddresses * 127.0.0.1\nd.add ServerPort # 53153\nd.add SupplementalMatchDomains * %s\nset %s\nquit\n' "$1" "$key" | sudo scutil
}
del_store() { printf 'remove %s\nquit\n' "$key" | sudo scutil; }
set_file() { printf 'nameserver 127.0.0.1\nport 53153\n' | sudo tee "/etc/resolver/$1" >/dev/null; sudo killall -HUP mDNSResponder; }
del_file() { sudo rm -f "/etc/resolver/$1"; sudo killall -HUP mDNSResponder; }
files=() stand=
{
echo "== host"; uname -a; sw_vers | tr '\n' ' '; echo; date -u; ls /etc/resolver | wc -l; echo "key $key"
sudo -v || exit 1
trap '[ -n "$stand" ] && kill $stand 2>/dev/null; del_store >/dev/null 2>&1; for f in "${files[@]}"; do sudo rm -f "/etc/resolver/$f"; done; sudo killall -HUP mDNSResponder; sudo dscacheutil -flushcache' EXIT
"$py" -I "$here/stand_in.py" --port 53153 & stand=$!
sleep 0.5
for n in 1 2 3; do
  for way in store file; do
    d=sandhi-exp-${way:0:1}$n-$RANDOM.ts.net
    echo "== round $n, $way, $d"
    [ $way = file ] && files+=("$d")
    t0=$(ts); set_$way "$d"; up=$(wait_for "$t0" "$d" 0)
    echo "listed after $up s"
    [ "$up" != none ] && scutil --dns | grep -B1 -A7 "domain   : $d\$" | sed 's/^/  | /'
    look=$(lookup "$d"); echo "lookup $look"
    t0=$(ts); del_$way "$d"; down=$(wait_for "$t0" "$d" 1)
    echo "dropped after $down s"
    echo "RESULT ${way}$n listed=$up lookup_s=${look%% *} answer=${look##* } dropped=$down"
    sudo -v
  done
done
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | cut -d' ' -f2- | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
