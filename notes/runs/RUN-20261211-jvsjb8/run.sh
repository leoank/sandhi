#!/usr/bin/env bash
# RUN-20261211-jvsjb8 (EXP-20261211-jcg5xs): the phase 6 CLI, built (ADR-0013), on rogue:
# `sandhi status`, `backends`, `peers`, `peer`, `ping` and `frontends` against this tree's
# sandhi, after some traffic through each front end.
#
# Run from the repo root on rogue, by the agent; no sudo. It builds sandhi from this tree,
# stops the sandhi agent for the length of the run, runs this tree's sandhi on the agent's
# own config, and puts the agent back at the end, whatever happens. Traffic: DNS queries on
# sandhi's port (dig), `ping` and an ssh banner through the TUN, a `sandhi connect`. Writes
# run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261211-jvsjb8
out=${YAJNA_RUN_DIR:-$here}
agent=gui/$(id -u)/org.nix-community.home.sandhi
plist=$HOME/Library/LaunchAgents/org.nix-community.home.sandhi.plist
config=$(launchctl print "$agent" | grep -o '/nix/store/[a-z0-9]*-sandhi.toml' | head -1)
log=$(mktemp -d /tmp/sandhi-cli.XXXXXX)
sandhi() { target/release/sandhi --config "$config" "$@"; }
cleanup() {
  [ -n "${newpid:-}" ] && kill "$newpid" 2>/dev/null; sleep 2
  launchctl print "$agent" >/dev/null 2>&1 || launchctl bootstrap "gui/$(id -u)" "$plist"
  rm -rf "$log"
}
{
# inside the piped block, where newpid is set, or the cleanup cannot see it
trap cleanup EXIT
echo "== host"; date -u; echo "rogue's config $config"
echo "== build"
nix develop -c cargo build -q --release -p sandhi 2>&1 | grep -v '^warning: Git' | tail -3

echo "== rogue: this tree's sandhi in place of the agent"
launchctl bootout "$agent" 2>/dev/null
for _ in $(seq 60); do pgrep -f "sandhi --config $config up" >/dev/null || break; sleep 0.5; done
sleep 1
target/release/sandhi --config "$config" up > "$log/rogue.log" 2>&1 &
newpid=$!
for _ in $(seq 120); do grep -q 'ready backend=leoank' "$log/rogue.log" && break; sleep 0.5; done
sleep 3

echo "== traffic"
own=$(dig +short @127.0.0.1 -p 53053 sandhi-ghost001.leoank.internal A)
dig +short @127.0.0.1 -p 53053 missing.leoank.internal A >/dev/null
dig +short @127.0.0.1 -p 53053 example.com A >/dev/null
echo "sandhi-ghost001.leoank.internal -> $own"
echo "ping: $(ping -c 2 "$own" 2>/dev/null | grep -c 'bytes from')/2"
echo "ssh banner through the TUN: $(nc -w 20 "$own" 22 < /dev/null | head -c 20 | tr -d '\r')"
echo "connect: $(sandhi connect sandhi-karkinos.leoank.internal 22 < /dev/null 2>&1 | head -c 20 | tr -d '\r')"
sleep 1

for c in status backends "peers" "peer sandhi-ghost001" "peer sandhi-ghost001.leoank.internal" "ping sandhi-lgspark1 -c 3" "ping sandhi-oppy -c 5" frontends "peer nobody"; do
  echo "== sandhi $c"
  sandhi $c 2>&1 | sed 's/^/  | /'
  echo "  exit ${PIPESTATUS[0]}"
done
echo "== sandhi peers --json (first 400 bytes)"
sandhi peers --json | head -c 400; echo
echo "== sandhi frontends --json"
sandhi frontends --json
} 2>&1 | tee "$out/run.log"
