#!/usr/bin/env bash
# RUN-20261129-4ey3gr (EXP-20261129-32esk5): peerprobe on rogue, on leoank.
#
# Run from the repo root on rogue. Builds peerprobe (release, --locked) in the flake's dev
# shell, its target outside the repo, and runs it with rogue's sandhi key
# (~/.config/sandhi/leoank-authkey, read by the probe, never printed). Every identity is
# ephemeral; their state directories hold node keys, so they live in a temporary directory
# that is deleted at the end. A and B1 log out before the probe exits; B2 is closed without
# logging out, as the step needs, and left for the control plane to delete. Takes up to
# ~13 minutes. Writes run.log beside
# itself (or into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261129-4ey3gr
exp=notes/experiments/EXP-20261129-32esk5
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-peers.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/peerprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/peerprobe" "$tmp/state"
  echo "== tsnet's logs: lines naming a peer change"
  cat "$tmp"/state/*.tsnet.log 2>/dev/null | grep -i -E 'netmap|peer.*(add|remov)|logout' | head -40
} 2>&1 | tee "$out/run.log"
