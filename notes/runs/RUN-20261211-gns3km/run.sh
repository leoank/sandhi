#!/usr/bin/env bash
# RUN-20261211-gns3km (EXP-20261211-gns3e4): pingprobe on rogue, on leoank: can a dutavas
# ping a peer through tsnet's LocalAPI ping, by disco, TSMP and ICMP, and how fast does an
# online peer answer and an offline one fail?
#
# Run from the repo root on rogue. Builds pingprobe (release, --locked) in the flake's dev
# shell against its libtailscale, its target outside the repo, and runs it with rogue's
# sandhi key (~/.config/sandhi/leoank-authkey, read by the probe, never printed). The
# identity is ephemeral and logs out at the end. Its state holds node keys, so it lives in
# a temporary directory deleted at the end. tsnet's stderr is kept only for lines without a
# login URL. Takes about two minutes. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261211-gns3km
exp=notes/experiments/EXP-20261211-gns3e4
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-ping.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/pingprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/pingprobe" "$tmp/state" 2>>"$tmp/stderr" || echo "pingprobe exited $?"
  echo "== tsnet's stderr, login URLs dropped"
  grep -a -v 'login.tailscale.com' "$tmp/stderr" | tail -30
  echo "== tsnet's log: ping lines"
  grep -a -i -E 'ping|disco' "$tmp"/state/*.tsnet.log | grep -a -v -i -E 'login.tailscale|authkey|tskey' | tail -60
} 2>&1 | tee "$out/run.log"
