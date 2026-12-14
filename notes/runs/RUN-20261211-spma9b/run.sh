#!/usr/bin/env bash
# RUN-20261211-spma9b (EXP-20261211-rnzq5h): RUN-20261211-sn2b8j found iroh's fast "direct"
# path to karkinos was its runxi tailnet address (tunnelled through tailscaled), and
# RUN-20261211-rqnqxm's public one ran at 0.1 MB/s. Here both sides publish no tailnet or
# TUN address (`--filter`: iroh's addr_filter, which covers address lookup only): does iroh
# still find a tailnet path (from its own exchange of candidates), and how fast is its own
# path to karkinos and to ghost001? Twice each, to see whether the speed holds.
#
# Run from the repo root on rogue, by the agent; no sudo. Builds the probe here and on both
# peers, serves there with --filter, kills it at the end whatever happens.
set -u
here=notes/runs/RUN-20261211-spma9b
out=${YAJNA_RUN_DIR:-$here}
src=notes/experiments/EXP-20261211-rnzq5h/irohprobe
flake=github:leoank/sandhi/6cf76fd4e54df3873760541ead766a903ed622e3
tag=irohprobe-spma9b
probe=$src/target/release/irohprobe
log=$(mktemp -d /tmp/irohprobe.XXXXXX)
peers="karkinos ghost001"
cleanup() {
  for p in $peers; do ssh -o BatchMode=yes "$p" "pkill -f /tmp/$tag/target/release/irohprobe" 2>/dev/null; done
  jobs -p | xargs kill 2>/dev/null
  rm -rf "$log"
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
  echo "== $p: serve --filter"
  ssh -o BatchMode=yes "$p" "/tmp/$tag/target/release/irohprobe serve --filter" > "$log/$p.serve" 2>&1 &
  for _ in $(seq 120); do grep -q '^online' "$log/$p.serve" && break; sleep 0.5; done
  id=$(awk '/^id /{print $2}' "$log/$p.serve")
  sed 's/^/  | /' "$log/$p.serve"
  for i in 1 2; do
    echo "== $p: probe --filter ($i)"
    "$probe" probe "$id" --filter 2>&1 | grep -v '^stats' | cut -c1-260
  done
  ssh -o BatchMode=yes "$p" "pkill -f /tmp/$tag/target/release/irohprobe"
  sleep 1
done
} 2>&1 | tee "$out/run.log"
