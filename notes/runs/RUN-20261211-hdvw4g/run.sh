#!/usr/bin/env bash
# RUN-20261211-hdvw4g (EXP-20261211-fa152n): sandhi's own names, built (ADR-0012), on rogue:
# does this tree's sandhi answer `<peer>.leoank.internal` with the address of the peer's
# tailnet name, and do `connect`, ping and ssh reach the peer by it?
#
# Run from the repo root on rogue, by the agent; no sudo. It builds sandhi from this tree,
# stops the sandhi agent for the length of the run, runs this tree's sandhi on the agent's
# own config, and puts the agent back at the end, whatever happens. The system does not
# send `leoank.internal` to sandhi yet (that is the system modules' `domains`, set by
# neusis), so DNS is asked directly on sandhi's port, with dig. Writes run.log beside
# itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261211-hdvw4g
out=${YAJNA_RUN_DIR:-$here}
agent=gui/$(id -u)/org.nix-community.home.sandhi
plist=$HOME/Library/LaunchAgents/org.nix-community.home.sandhi.plist
config=$(launchctl print "$agent" | grep -o '/nix/store/[a-z0-9]*-sandhi.toml' | head -1)
log=$(mktemp -d /tmp/sandhi-names.XXXXXX)
ask() { dig +time=3 +tries=1 @127.0.0.1 -p 53053 "$@"; }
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
target/release/sandhi --config "$config" up > "$log/rogue.log" 2>&1 &
newpid=$!
for _ in $(seq 120); do grep -q 'ready backend=leoank' "$log/rogue.log" && break; sleep 0.5; done
grep -E 'TUN|ready|error' "$log/rogue.log" | cut -c1-160 | sed 's/^/  rogue | /'
sleep 3

echo "== DNS on sandhi's port"
real=$(ask +short sandhi-ghost001.tail73031.ts.net A)
own=$(ask +short sandhi-ghost001.leoank.internal A)
echo "sandhi-ghost001.tail73031.ts.net A -> $real"
echo "sandhi-ghost001.leoank.internal A -> $own"
[ -n "$own" ] && [ "$own" = "$real" ] && echo "RESULT same_address=yes" || echo "RESULT same_address=no"
for q in "sandhi-ghost001.leoank.internal AAAA" "missing.leoank.internal A" "a.sandhi-ghost001.leoank.internal A" "leoank.internal A" "nitya.leoank.internal A"; do
  set -- $q
  echo "$1 $2 -> $(ask "$1" "$2" | grep -oE 'status: [A-Z]+' | head -1), answers: $(ask +short "$1" "$2" | tr '\n' ' ')"
done

echo "== by the name, through sandhi"
b=$(target/release/sandhi --config "$config" connect sandhi-ghost001.leoank.internal 22 < /dev/null 2>&1 | head -c 20 | tr -d '\r')
echo "connect sandhi-ghost001.leoank.internal 22: ${b:-nothing}"
case "$b" in SSH-*) echo "RESULT connect=yes";; *) echo "RESULT connect=no";; esac
got=$(ping -c 3 "$own" 2>/dev/null | grep -c 'bytes from')
echo "ping -c 3 $own: $got/3"; echo "RESULT ping=$got/3"
b=$(nc -w 30 "$own" 22 < /dev/null | head -c 20 | tr -d '\r')
echo "ssh banner from $own: ${b:-none}"
case "$b" in SSH-*) echo "RESULT ssh=yes";; *) echo "RESULT ssh=no";; esac
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | cut -d' ' -f2- | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
