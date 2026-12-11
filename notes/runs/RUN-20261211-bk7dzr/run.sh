#!/usr/bin/env bash
# RUN-20261211-bk7dzr (EXP-20261211-bk7d7h): udpprobe on ghost001 (Linux, the patch's
# SOCK_SEQPACKET path), on leoank: with the datagram socketpair patched into the flake's
# libtailscale, are udp boundaries kept both ways, and is a closed connection noticed?
#
# Run from the repo root on rogue. Copies this tree (tracked and new files, as they are) to a
# temporary directory on ghost001, builds udpprobe there in the flake's dev shell, and runs it
# with ghost001's sandhi key (/run/agenix/sandhiLeoankTsAuthKey, owned by ank, read by the
# probe, never printed). Both identities are ephemeral and closed at the end. The remote
# directory, state included, is deleted at the end. Writes run.log beside itself (or into
# $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261211-bk7dzr
exp=notes/experiments/EXP-20261211-bk7d7h
out=${YAJNA_RUN_DIR:-$here}
rdir=$(ssh -o BatchMode=yes ghost001 'mktemp -d /tmp/sandhi-udp.XXXXXX')
trap 'ssh -o BatchMode=yes ghost001 "rm -rf $rdir"' EXIT
git ls-files -co --exclude-standard -z | rsync -a --from0 --files-from=- ./ "ghost001:$rdir/src/"
{
  echo "== host"; ssh -o BatchMode=yes ghost001 'uname -a; date -u; id -un'
  ssh -o BatchMode=yes ghost001 "cd $rdir/src && git init -q && git add -A >/dev/null 2>&1; export SANDHI_EXP_KEY=/run/agenix/sandhiLeoankTsAuthKey CARGO_TARGET_DIR=$rdir/target; nix develop -c cargo build -q --release --locked --manifest-path $exp/udpprobe/Cargo.toml 2>&1 | grep -v '^warning: Git' | tail -5; $rdir/target/release/udpprobe $rdir/state 2>>$rdir/stderr || echo \"udpprobe exited \$?\"; echo '== tsnet logs: the patch and state changes'; for f in $rdir/state/*.tsnet.log; do echo \"-- \$(basename \$f)\"; grep -a -i -E 'libtailscale.udp|ipn state|LoggedOut' \$f | grep -a -v -i -E 'login.tailscale|authkey|tskey' | tail -20; done"
} 2>&1 | tee "$out/run.log"
