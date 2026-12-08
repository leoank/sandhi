#!/usr/bin/env bash
# RUN-20261207-mt0skt (EXP-20261207-msw2gc): which /etc/resolver files does macOS load at
# once, on rogue? Variants A (# comment), B (no comment), E (; comment) without a cache
# flush, then C (# comment) and D (no comment) with `dscacheutil -flushcache` after the
# write; A again with a HUP to mDNSResponder if A was not listed. Each variant has its own
# domain under ts.net, `sandhi-exp-<v>.ts.net`, with nameserver 127.0.0.1 and port 53153;
# nothing answers there, so only the listing is looked at.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. Leaves
# nothing behind: every file is removed, whatever happened, and the cache flushed at the
# end. Takes up to about 3 minutes. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261207-mt0skt
out=${YAJNA_RUN_DIR:-$here}
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
ts() { "$py" -c 'import time;print(f"{time.time():.2f}")'; }
since() { "$py" -c "print(f'{$(ts)-$1:.1f}')"; }
listed() { scutil --dns | grep -q "domain   : $1\$"; }
step() { printf '\n== %s\n' "$*"; }
files=()
cleanup() { for f in "${files[@]}"; do sudo rm -f "$f"; done; sudo dscacheutil -flushcache; }
{
step "host"; uname -a; sw_vers | tr '\n' ' '; echo; date -u
for v in a b e c d a2; do [ -e "/etc/resolver/sandhi-exp-$v.ts.net" ] && { echo "/etc/resolver/sandhi-exp-$v.ts.net exists; stopping"; exit 1; }; done
ls -l /etc/resolver/
sudo -v || exit 1
trap cleanup EXIT

# variant <name> <first line or ""> <flush 0|1> <hup 0|1>
variant() {
  local v=$1 first=$2 flush=$3 hup=$4 d=sandhi-exp-$1.ts.net f=/etc/resolver/sandhi-exp-$1.ts.net t0
  step "$v: first line ${first:-(none)}, flush $flush, hup $hup"
  files+=("$f")
  { [ -n "$first" ] && printf '%s\n' "$first"; printf 'nameserver 127.0.0.1\nport 53153\n'; } | sudo tee "$f" >/dev/null
  ls -l "$f"
  t0=$(ts)
  [ "$flush" = 1 ] && sudo dscacheutil -flushcache
  for _ in $(seq 150); do listed "$d" && break; sleep 0.1; done
  if ! listed "$d" && [ "$hup" = 1 ]; then
    echo "not listed after 15 s; HUP mDNSResponder"
    sudo killall -HUP mDNSResponder; t0=$(ts)
    for _ in $(seq 100); do listed "$d" && break; sleep 0.1; done
  fi
  if listed "$d"; then
    echo "RESULT $v listed_after_s=$(since "$t0")"
    scutil --dns | grep -B1 -A6 "domain   : $d\$" | head -8
    sudo rm -f "$f"; t0=$(ts)
    for _ in $(seq 150); do listed "$d" || break; sleep 0.1; done
    listed "$d" && echo "RESULT $v still_listed_15s_after_removal" || echo "RESULT $v gone_after_removal_s=$(since "$t0")"
  else
    echo "RESULT $v not_listed"
    sudo rm -f "$f"
  fi
}
variant a "# written by sandhi-helper; removed when sandhi stops" 0 0
variant b "" 0 0
variant e "; written by sandhi-helper; removed when sandhi stops" 0 0
variant c "# written by sandhi-helper; removed when sandhi stops" 1 0
variant d "" 1 0
variant a2 "# written by sandhi-helper; removed when sandhi stops" 0 1
step "summary"
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | sed 's/^RESULT //' | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
