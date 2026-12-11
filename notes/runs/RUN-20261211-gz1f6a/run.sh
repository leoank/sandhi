#!/usr/bin/env bash
# RUN-20261211-gz1f6a (EXP-20261211-gns3e4): `ping` to peers by their tailnet names through
# sandhi's TUN on rogue, with this tree's sandhi (the echo answered after the backend's
# in-process ping, ADR-0011).
#
# Run from the repo root on rogue, by the agent; no sudo. It builds sandhi from this tree,
# stops the sandhi agent for the length of the run and runs this tree's sandhi on the
# agent's own config (so rogue's TUN and DNS are the new code's), and puts the agent back
# at the end, whatever happens. Then, from rogue: `ping -c 5` to a machine's tailscaled
# (nitya) and to a tsnet peer (sandhi-ghost001), `ping -c 3` to an offline peer (nitya-1),
# expecting no replies, and an ssh banner through the TUN, so TCP still works beside it.
# Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261211-gz1f6a
out=${YAJNA_RUN_DIR:-$here}
agent=gui/$(id -u)/org.nix-community.home.sandhi
plist=$HOME/Library/LaunchAgents/org.nix-community.home.sandhi.plist
config=$(launchctl print "$agent" | grep -o '/nix/store/[a-z0-9]*-sandhi.toml' | head -1)
log=$(mktemp -d /tmp/sandhi-ping.XXXXXX)
d=tail73031.ts.net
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
pgrep -f "sandhi --config $config up" >/dev/null && echo "the agent's sandhi is still running"
sleep 1
RUST_LOG=sandhi=debug target/release/sandhi --config "$config" up > "$log/rogue.log" 2>&1 &
newpid=$!
for _ in $(seq 120); do grep -q 'ready backend=leoank' "$log/rogue.log" && break; sleep 0.5; done
grep -E 'TUN|ready|error' "$log/rogue.log" | cut -c1-160 | sed 's/^/  rogue | /'
sleep 3

for peer in nitya sandhi-ghost001; do
  echo "== ping -c 5 $peer.$d"
  ping -c 5 "$peer.$d" 2>&1 | sed 's/^/  | /'
  got=$(ping -c 5 "$peer.$d" 2>/dev/null | grep -c 'bytes from')
  echo "RESULT ${peer}_replies=$got/5"
done
echo "== ping -c 3 nitya-1.$d (offline)"
t0=$(date +%s)
ping -c 3 -t 10 "nitya-1.$d" 2>&1 | sed 's/^/  | /'
got=$(grep -c 'bytes from' <<<"$(ping -c 3 -t 10 "nitya-1.$d" 2>/dev/null)")
echo "RESULT offline_replies=$got/3"

echo "== an ssh banner through the TUN"
b=$(nc -w 30 "sandhi-ghost001.$d" 22 < /dev/null | head -c 20 | tr -d '\r')
echo "banner: ${b:-none}"
case "$b" in SSH-*) echo "RESULT ssh=yes";; *) echo "RESULT ssh=no";; esac

echo "== sandhi's lines about pings and flows"
grep -E 'ping|echo|flow' "$log/rogue.log" | cut -c1-200 | sed 's/^/  rogue | /' | tail -15
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | cut -d' ' -f2- | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
