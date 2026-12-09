#!/usr/bin/env bash
# RUN-20261208-bvgbj4 (EXP-20261208-08hnzq): with /etc/resolver/sandhi-exp-ff.ts.net listed,
# how fast does a lookup under it fail when 127.0.0.1:53153 answers SERVFAIL, REFUSED, or
# nothing? Four fresh names a mode, getaddrinfo in a child killed after 45 s.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password for the file.
# Leaves nothing behind: the file is removed, the stand-in stopped and the cache flushed at
# the end. Takes up to about 20 minutes, most of it waiting for macOS to list the file.
# The rerun of RUN-20261208-08hn90, where the file was not listed in 180 s: this one waits
# up to 15 minutes and sends mDNSResponder a HUP each minute the file is still not listed
# (which also keeps sudo's timestamp fresh). How the file came to be listed does not bear on
# the question, which is about lookups once it is.
# Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261208-bvgbj4
out=${YAJNA_RUN_DIR:-$here}
d=sandhi-exp-ff.ts.net
f=/etc/resolver/$d
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
ts() { "$py" -c 'import time;print(f"{time.time():.2f}")'; }
since() { "$py" -c "print(f'{$(ts)-$1:.2f}')"; }
listed() { scutil --dns | grep -q "domain   : $d\$"; }
lookup() { # one fresh name; prints the time and what getaddrinfo said (or that it hung 45 s)
  local name=n$RANDOM$RANDOM.$d t0=$(ts) said
  said=$("$py" -I -c "
import os, socket, sys, threading
out = []
def ask():
    try: out.append(socket.getaddrinfo(sys.argv[1], None, socket.AF_INET)[0][4][0])
    except Exception as e: out.append(f'{type(e).__name__} {e}')
t = threading.Thread(target=ask, daemon=True); t.start(); t.join(45)
print(out[0] if out else 'no answer in 45 s', flush=True); os._exit(0)" "$name" 2>&1)
  echo "RESULT $mode $(since "$t0") s: $name -> $said"
}
stand=
{
echo "== host"; uname -a; sw_vers | tr '\n' ' '; echo; date -u; ls /etc/resolver | wc -l
[ -e "$f" ] && { echo "$f exists; stopping"; exit 1; }
sudo -v || exit 1
trap '[ -n "$stand" ] && kill $stand 2>/dev/null; sudo rm -f "$f"; sudo dscacheutil -flushcache' EXIT
printf 'nameserver 127.0.0.1\nport 53153\n' | sudo tee "$f" >/dev/null
t0=$(ts); hups=0; SECONDS=0
while (( SECONDS < 900 )); do
  listed && break; sleep 0.1
  (( SECONDS >= 60 * (hups + 1) )) && { sudo -n killall -HUP mDNSResponder; hups=$((hups+1)); echo "not listed after $(since "$t0") s; HUP $hups"; }
done
listed && echo "listed after $(since "$t0") s, $hups HUPs" || { echo "not listed after 900 s; stopping"; exit 1; }
for mode in servfail refused nothing; do
  echo "== $mode"
  case $mode in
    servfail) "$py" -I "$here/stand_in.py" --rcode 2 & stand=$! ;;
    refused) "$py" -I "$here/stand_in.py" --rcode 5 & stand=$! ;;
    nothing) stand= ;;
  esac
  sleep 0.5
  for _ in 1 2 3 4; do lookup; done
  [ -n "$stand" ] && { kill $stand; wait $stand 2>/dev/null; stand=; }
done
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | awk '{print $2"="$3}' | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
