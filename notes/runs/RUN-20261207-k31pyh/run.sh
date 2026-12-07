#!/usr/bin/env bash
# RUN-20261207-k31pyh (EXP-20261207-k2fgfy): netmapprobe on rogue, on leoank.
#
# Run from the repo root on rogue. Builds netmapprobe (release, --locked) in the flake's dev
# shell, its target outside the repo, and runs it with rogue's sandhi key
# (~/.config/sandhi/leoank-authkey, read by the probe, never printed). One ephemeral
# identity, joined once and restarted three times from its state; its state holds a node
# key, so it lives in a temporary directory deleted at the end, and the identity is left
# closed for the control plane to delete. Takes about 90 s. Writes run.log beside itself
# (or into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261207-k31pyh
exp=notes/experiments/EXP-20261207-k2fgfy
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-netmap.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/netmapprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/netmapprobe" "$tmp/state"
  echo "== tsnet's log: lines about the netmap or the state"
  grep -a -i -E 'netmap|state is|NeedsLogin|Running' "$tmp/state/id.tsnet.log" | grep -a -v -i -E 'https://login|authkey|tskey' | head -60
} 2>&1 | tee "$out/run.log"
