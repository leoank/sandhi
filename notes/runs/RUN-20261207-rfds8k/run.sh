#!/usr/bin/env bash
# RUN-20261207-rfds8k (EXP-20261207-rc4pn4): EXP-20261207-k2fgfy's netmapprobe, unchanged,
# against the libtailscale the dev shell now builds with tsnet's netmap cache off
# (nix/libtailscale-no-netmap-cache.go): a fresh join, then eight restarts from saved state.
# RUN-20261207-rc4qr1 again: no round of it joined, the control plane's doing.
#
# Run from the repo root on rogue. Builds netmapprobe (release, --locked) in the flake's dev
# shell, its target outside the repo, and runs round 0 (a fresh join with rogue's sandhi
# key, ~/.config/sandhi/leoank-authkey, read by the probe, never printed), then rounds 1 to
# 8 from the saved state, each in a new process that exits without closing, as a killed
# daemon would. The state holds a node key, so it lives in a temporary directory deleted
# at the end; the ephemeral identity is left offline for the control plane to delete.
# tsnet's own stderr goes to a file and only lines without a login URL are kept. Takes
# about 4 minutes. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261207-rfds8k
exp=notes/experiments/EXP-20261207-k2fgfy
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-netmap.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/netmapprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  for n in 0 1 2 3 4 5 6 7 8; do
    "$tmp/target/release/netmapprobe" "$tmp/state" "$n" 2>>"$tmp/stderr" || echo "round $n exited $?"
    sleep 2
  done
  echo "== tsnet's stderr, login URLs dropped"
  grep -a -v 'login.tailscale.com' "$tmp/stderr" | head -40
  echo "== tsnet's log: lines about the cache or the state"
  grep -a -i -E 'disk cache|netmap cache|ipn state|LoggedOut' "$tmp/state/id.tsnet.log" | grep -a -v -i -E 'login.tailscale|authkey|tskey' | head -80
} 2>&1 | tee "$out/run.log.tmp"
rounds=$(grep -a '^ROUND r' "$out/run.log.tmp" | sed 's/^ROUND //' | tr '\n' ' ')
echo "===RESULT=== $rounds" | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
