#!/usr/bin/env bash
# RUN-20261129-2mzjmx (EXP-20261128-rn6jge): RUN-20261128-rndmh0 again, waiting for the
# resolver to load. On rogue, does /etc/resolver/tail73031.ts.net with `nameserver 127.0.0.1`
# and `port 53053`, served by ank's dnsd.py, win over /etc/resolver/ts.net in mDNSResponder?
#
# In RUN-20261128-rndmh0 `scutil --dns` did not list the file two seconds after it was
# written. Here the script polls `scutil --dns` for up to 15 s, then HUPs mDNSResponder and
# polls 10 s more, saying which made it appear (or that neither did), and keeps the whole
# resolver entry and what configd and mDNSResponder logged about the domain.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. The output
# goes to the terminal and to run.log here. Leaves nothing behind: the resolver file is
# removed and the DNS cache flushed at the end, whatever happened.
set -u
here=notes/runs/RUN-20261129-2mzjmx
exp=notes/experiments/EXP-20261128-rn6jge
leo=sandhi-ghost001.tail73031.ts.net
file=/etc/resolver/tail73031.ts.net
step() { printf '\n== %s\n' "$*"; }
listed() { scutil --dns | grep -q 'domain   : tail73031.ts.net'; }
wait_listed() { # $1 seconds; prints how long it took
  local i
  for i in $(seq $(($1 * 10))); do listed && { echo "listed after $(echo "$i" | sed 's/.$/.&/;s/^\./0./') s"; return 0; }; sleep 0.1; done
  echo "not listed after $1 s"; return 1
}
{
step "host"; uname -a; date -u; id; sw_vers | tr '\n' ' '; echo
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
log=$(mktemp /tmp/sandhi-dnsd.XXXXXX)
[ -e "$file" ] && { echo "$file exists already; not touching it"; exit 1; }
sudo -v || exit 1
dnsd=
trap '[ -n "$dnsd" ] && kill $dnsd 2>/dev/null; sudo rm -f "$file"; sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder; ls -l "$file" 2>&1; rm -f "$log"' EXIT
start=$(date '+%Y-%m-%d %H:%M:%S')

step "before: a leoank name with only ts.net"
"$py" -I "$exp/lookup.py" "$leo"

step "ank's dnsd on 127.0.0.1:53053"
"$py" -I "$exp/dnsd.py" --seconds 300 > "$log" 2>&1 &
dnsd=$!
for _ in $(seq 50); do grep -q ready "$log" 2>/dev/null && break; sleep 0.1; done

step "root: $file"
printf 'nameserver 127.0.0.1\nport 53053\n' | sudo tee "$file"
ls -l "$file"
sudo dscacheutil -flushcache
if ! wait_listed 15; then
  step "HUP mDNSResponder"
  sudo killall -HUP mDNSResponder
  wait_listed 10
fi
scutil --dns | grep -B1 -A8 'domain   : tail73031.ts.net'

step "queries as programs make them (getaddrinfo, dscacheutil)"
dscacheutil -q host -a name "$leo"; echo "(dscacheutil exit $?)"
"$py" -I "$exp/lookup.py" "$leo" sandhi-curiosity.tail73031.ts.net missing-y.tail73031.ts.net ghost001.tail27b080.ts.net rogue.tail27b080.ts.net example.com

step "dnsd stops: nothing on the port"
kill "$dnsd"; wait "$dnsd" 2>/dev/null
"$py" -I "$exp/lookup.py" sandhi-rogue.tail73031.ts.net ghost001.tail27b080.ts.net

step "dnsd's log"
cat "$log"

step "configd and mDNSResponder on the domain or the port"
log show --start "$start" --style compact \
  --predicate 'process == "mDNSResponder" OR process == "configd"' 2>&1 |
  grep -i -E 'tail73031|53053|/etc/resolver' | head -60
} 2>&1 | tee "$here/run.log"
