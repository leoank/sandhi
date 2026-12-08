#!/usr/bin/env bash
# RUN-20261207-rj0d2w (EXP-20261207-rj0dy0): how long until `scutil --dns` lists a new /etc/resolver file and drops
# a removed one, on rogue, with no nudge, with a HUP to mDNSResponder, and with a cache
# flush and a HUP after each change. One domain, sandhi-exp-nudge.ts.net; two cycles of each
# variant, interleaved; up to 30 s per change.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. Leaves nothing
# behind: the file is removed and the cache flushed at the end, whatever happened. Takes up
# to about 6 minutes. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261207-rj0d2w
out=${YAJNA_RUN_DIR:-$here}
d=sandhi-exp-nudge.ts.net
f=/etc/resolver/$d
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
ts() { "$py" -c 'import time;print(f"{time.time():.2f}")'; }
since() { "$py" -c "print(f'{$(ts)-$1:.1f}')"; }
listed() { scutil --dns | grep -q "domain   : $d\$"; }
nudge() { case $1 in none) ;; hup) sudo killall -HUP mDNSResponder ;; flush+hup) sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder ;; esac; }
{
echo "== host"; uname -a; sw_vers | tr '\n' ' '; echo; date -u; ls /etc/resolver | wc -l
[ -e "$f" ] && { echo "$f exists; stopping"; exit 1; }
sudo -v || exit 1
trap 'sudo rm -f "$f"; sudo dscacheutil -flushcache' EXIT
for cycle in 1 2; do
  for v in none hup flush+hup; do
    printf 'nameserver 127.0.0.1\nport 53153\n' | sudo tee "$f" >/dev/null
    t0=$(ts); nudge $v
    for _ in $(seq 300); do listed && break; sleep 0.1; done
    listed && add=$(since "$t0") || add=">30"
    sudo rm -f "$f"
    t0=$(ts); nudge $v
    for _ in $(seq 300); do listed || break; sleep 0.1; done
    listed && del=">30" || del=$(since "$t0")
    echo "RESULT $v cycle$cycle listed_s=$add dropped_s=$del"
    # wait until it is really gone before the next variant
    for _ in $(seq 300); do listed || break; sleep 0.1; done
  done
done
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | sed 's/^RESULT //' | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
