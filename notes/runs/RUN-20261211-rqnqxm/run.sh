#!/usr/bin/env bash
# RUN-20261211-rqnqxm (EXP-20261211-rnzq5h): irohprobe, iroh 1.7.0 with n0's relays and
# address lookup, from rogue to ghost001 (OCI, public address) and karkinos (lab, campus
# NAT): connect by id alone, the paths as they settle, sshd's banner and a whole ssh session
# through a stream, 64 MiB, 100 datagrams, then the same forced through the relay.
#
# Run from the repo root on rogue, by the agent; no sudo. It builds the probe here and on
# each peer (this repo's flake's dev shell, at the commit pushed), reaching the peers over
# ssh by their runxi names, runs `serve` there, and kills it at the end whatever happens.
# Fresh iroh keys every start. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261211-rqnqxm
out=${YAJNA_RUN_DIR:-$here}
src=notes/experiments/EXP-20261211-rnzq5h/irohprobe
flake=github:leoank/sandhi/6cf76fd4e54df3873760541ead766a903ed622e3
tag=irohprobe-rqnqxm
probe=$src/target/release/irohprobe
log=$(mktemp -d /tmp/irohprobe.XXXXXX)
peers="ghost001 karkinos"
cleanup() {
  for p in $peers; do ssh -o BatchMode=yes "$p" "pkill -f /tmp/$tag/target/release/irohprobe" 2>/dev/null; done
  jobs -p | xargs kill 2>/dev/null
  rm -rf "$log"
}
{
trap cleanup EXIT
echo "== host"; date -u; uname -m
echo "== build here"
nix develop -c sh -c "cd $src && cargo build -q --release" 2>&1 | grep -v '^warning: Git' | tail -3
for p in $peers; do
  echo "== $p: build"
  ssh -o BatchMode=yes "$p" "mkdir -p /tmp/$tag && uname -m"
  tar -C "$src" -cf - Cargo.toml Cargo.lock src | ssh -o BatchMode=yes "$p" "tar -C /tmp/$tag -xf -"
  ssh -o BatchMode=yes "$p" "cd /tmp/$tag && nix develop $flake -c cargo build -q --release" 2>&1 | grep -v '^warning: Git' | tail -3

  echo "== $p: serve"
  ssh -o BatchMode=yes "$p" "/tmp/$tag/target/release/irohprobe serve" > "$log/$p.serve" 2>&1 &
  for _ in $(seq 120); do grep -q '^online' "$log/$p.serve" && break; sleep 0.5; done
  id=$(awk '/^id /{print $2}' "$log/$p.serve")
  sed 's/^/  | /' "$log/$p.serve"
  [ -n "$id" ] || { echo "no id from $p"; continue; }

  echo "== $p: probe"
  "$probe" probe "$id" 2>&1 | cut -c1-600
  echo "== $p: ssh through a stream (irohprobe dial as ProxyCommand)"
  ssh -o BatchMode=yes -o HostKeyAlias="$p" -o ProxyCommand="$PWD/$probe dial $id 22" "$p" 'echo "$(hostname) over iroh"' 2>&1 | tail -1
  echo "== $p: probe, relay only"
  "$probe" probe "$id" --relay-only 2>&1 | cut -c1-600

  echo "== $p: what serve saw"
  sed 's/^/  | /' "$log/$p.serve" | tail -n +3 | cut -c1-300
  ssh -o BatchMode=yes "$p" "pkill -f /tmp/$tag/target/release/irohprobe"
  sleep 1
done
} 2>&1 | tee "$out/run.log"
