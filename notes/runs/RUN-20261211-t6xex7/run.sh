#!/usr/bin/env bash
# RUN-20261211-t6xex7 (EXP-20261211-t6xd7g): no address lookup, one relay (n0's use1 standing
# in for ours), and the path selector refusing tailnet and sandhi-TUN addresses, from rogue
# to karkinos and ghost001: twice each with the selector, then once without it (control).
#
# Run from the repo root on rogue, by the agent; no sudo. Builds the probe here and on both
# peers (this repo's flake's dev shell), serves there, kills it at the end whatever happens.
# Fresh keys every start.
set -u
here=notes/runs/RUN-20261211-t6xex7
out=${YAJNA_RUN_DIR:-$here}
src=notes/experiments/EXP-20261211-t6xd7g/irohprobe
flake=github:leoank/sandhi/6cf76fd4e54df3873760541ead766a903ed622e3
tag=irohprobe-t6xex7
probe=$src/target/release/irohprobe
relay=https://use1-1.relay.n0.iroh.link./
log=$(mktemp -d /tmp/irohprobe.XXXXXX)
peers="karkinos ghost001"
cleanup() {
  for p in $peers; do ssh -o BatchMode=yes "$p" "pkill -f /tmp/$tag/target/release/irohprobe" 2>/dev/null; done
  jobs -p | xargs kill 2>/dev/null
  rm -rf "$log"
}
serve() { # peer, flags...
  local p=$1; shift
  ssh -o BatchMode=yes "$p" "pkill -f /tmp/$tag/target/release/irohprobe" 2>/dev/null; sleep 1
  ssh -o BatchMode=yes "$p" "/tmp/$tag/target/release/irohprobe serve $*" > "$log/$p.serve" 2>&1 &
  for _ in $(seq 120); do grep -q '^relay' "$log/$p.serve" && break; sleep 0.5; done
  sed 's/^/  | /' "$log/$p.serve" | cut -c1-200
  id=$(awk '/^id /{print $2}' "$log/$p.serve")
}
{
trap cleanup EXIT
echo "== host"; date -u
echo "== build here"
nix develop -c sh -c "cd $src && cargo build -q --release" 2>&1 | grep -v '^warning: Git' | tail -3
for p in $peers; do
  echo "== $p: build"
  ssh -o BatchMode=yes "$p" "mkdir -p /tmp/$tag"
  tar -C "$src" -cf - Cargo.toml Cargo.lock src | ssh -o BatchMode=yes "$p" "tar -C /tmp/$tag -xf -"
  ssh -o BatchMode=yes "$p" "cd /tmp/$tag && nix develop $flake -c cargo build -q --release" 2>&1 | grep -v '^warning: Git' | tail -3
  echo "== $p: serve --no-lookup --relay --selector"
  serve "$p" --no-lookup --selector --relay "$relay"
  for i in 1 2; do
    echo "== $p: probe --no-lookup --relay --selector ($i)"
    "$probe" probe "$id" --no-lookup --selector --relay "$relay" 2>&1 | grep -v '^stats' | cut -c1-260
  done
  echo "== $p: serve --no-lookup --relay (control, iroh's own selector)"
  serve "$p" --no-lookup --relay "$relay"
  echo "== $p: probe --no-lookup --relay (control)"
  "$probe" probe "$id" --no-lookup --relay "$relay" 2>&1 | grep -v '^stats' | cut -c1-260
done
} 2>&1 | tee "$out/run.log"
