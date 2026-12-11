#!/usr/bin/env bash
# RUN-20261211-fb9hqg (EXP-20261211-fa152n): does macOS send names under leoank.internal,
# and under a bare made-up top-level domain (leoank), to 127.0.0.1 and a port through an
# /etc/resolver file written with a HUP, as it does a tailnet's ts.net domain, and do
# getaddrinfo, dscacheutil, ssh, curl and mosh all get the answer?
#
# A stand-in on 127.0.0.1:53153 answers every A query with 192.0.2.9 (TEST-NET-1, routed
# nowhere, so ssh, curl and mosh show the address they tried and then time out; nothing is
# reached). For each domain: a lookup before the file (what the system does without it),
# the file written and waited for in `scutil --dns`, each tool on a fresh name, then the
# file removed. ssh runs with -F /dev/null so the user's config (ProxyCommand) stays out.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. Leaves nothing
# behind: the files are removed, the stand-in stopped and the cache flushed at the end.
# Takes about 2 minutes. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261211-fb9hqg
out=${YAJNA_RUN_DIR:-$here}
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
tmo=$(nix build --inputs-from . nixpkgs#coreutils --no-link --print-out-paths)/bin/timeout
mosh=$(nix build --inputs-from . nixpkgs#mosh --no-link --print-out-paths)/bin/mosh
addr=192.0.2.9
ts() { "$py" -c 'import time;print(f"{time.time():.2f}")'; }
since() { "$py" -c "print(f'{$(ts)-$1:.2f}')"; }
listed() { scutil --dns | grep -q "domain   : $1\$"; }
wait_listed() { # up to 60 s; prints the seconds or "none"
  local t0=$1 d=$2
  while ! listed "$d"; do
    [ "$("$py" -c "print(int($(ts)-$t0 >= 60))")" = 1 ] && { echo none; return; }
    sleep 0.1
  done
  since "$t0"
}
fresh() { echo "n$RANDOM$RANDOM.$1"; }
# each tool prints "<seconds> <what it resolved to, or what it said>"
t_getaddrinfo() {
  local t0=$(ts) said
  said=$("$py" -I -c "
import os, socket, sys, threading
out = []
def ask():
    try: out.append(socket.getaddrinfo(sys.argv[1], None, socket.AF_INET)[0][4][0])
    except Exception as e: out.append(f'{type(e).__name__}:{e}'.replace(' ', '_'))
t = threading.Thread(target=ask, daemon=True); t.start(); t.join(20)
print(out[0] if out else 'no-answer-in-20s', flush=True); os._exit(0)" "$1" 2>&1)
  echo "$(since "$t0") $said"
}
t_dscacheutil() {
  local t0=$(ts) said
  said=$("$tmo" 20 dscacheutil -q host -a name "$1" | awk '/ip_address/{print $2; exit}')
  echo "$(since "$t0") ${said:-nothing}"
}
t_ssh() {
  local t0=$(ts) said
  said=$("$tmo" 20 ssh -v -F /dev/null -o BatchMode=yes -o ConnectTimeout=2 "$1" true 2>&1 |
    grep -m1 -oE 'Connecting to [^ ]+ \[[^]]*\]|Could not resolve hostname[^:]*: .*' | tr ' ' '_')
  echo "$(since "$t0") ${said:-nothing}"
}
t_curl() {
  local t0=$(ts) said
  said=$("$tmo" 20 /usr/bin/curl -sv --connect-timeout 2 "http://$1/" 2>&1 |
    grep -m1 -oE 'Trying [0-9.]+|Could not resolve host: .*' | tr ' ' '_')
  echo "$(since "$t0") ${said:-nothing}"
}
t_mosh() { # how neusis's alias runs it: --experimental-remote-ip=local resolves the name here
  local t0=$(ts) all said
  all=$("$tmo" 20 "$mosh" --experimental-remote-ip=local -p 60001 \
    --ssh="ssh -v -F /dev/null -o BatchMode=yes -o ConnectTimeout=2" "$1" 2>&1)
  said=$(grep -m1 -oE 'Connecting to [^ ]+ \[[^]]*\]|Could not resolve hostname[^:]*: .*' <<<"$all")
  [ -z "$said" ] && said=$(grep -m1 . <<<"$all")  # mosh's own error, when it stops before ssh
  echo "$(since "$t0") $(tr ' ' '_' <<<"${said:-nothing}")"
}
tools="getaddrinfo dscacheutil ssh curl mosh"
files=() stand=
{
echo "== host"; uname -a; sw_vers | tr '\n' ' '; echo; date -u; "$mosh" --version | head -1
echo "resolver files: $(ls /etc/resolver | tr '\n' ' ')"
sudo -v || exit 1
trap '[ -n "$stand" ] && kill $stand 2>/dev/null; for f in "${files[@]}"; do sudo rm -f "/etc/resolver/$f"; done; sudo killall -HUP mDNSResponder; sudo dscacheutil -flushcache' EXIT
"$py" -I "$here/stand_in.py" --port 53153 --addr $addr & stand=$!
sleep 0.5
for d in leoank.internal leoank; do
  echo "== $d"
  [ -e "/etc/resolver/$d" ] && { echo "/etc/resolver/$d exists already; skipped"; continue; }
  echo "before the file: getaddrinfo $(t_getaddrinfo "$(fresh "$d")")"
  files+=("$d")
  t0=$(ts)
  printf 'nameserver 127.0.0.1\nport 53153\n' | sudo tee "/etc/resolver/$d" >/dev/null
  sudo killall -HUP mDNSResponder
  up=$(wait_listed "$t0" "$d"); echo "listed after $up s"
  [ "$up" != none ] && scutil --dns | grep -B1 -A7 "domain   : $d\$" | sed 's/^/  | /'
  res="RESULT $d listed=$up"
  for t in $tools; do
    n=$(fresh "$d"); r=$(t_$t "$n")
    echo "$t $n -> $r"
    ok=no; case "$r" in *"$addr"*) ok=yes;; esac
    res="$res $t=$ok/${r%% *}s"
  done
  sudo rm -f "/etc/resolver/$d"; sudo killall -HUP mDNSResponder
  echo "$res"
  sudo -v
done
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | cut -d' ' -f2- | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
