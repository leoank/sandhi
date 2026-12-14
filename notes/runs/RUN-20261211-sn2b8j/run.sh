#!/usr/bin/env bash
# RUN-20261211-sn2b8j (EXP-20261211-rnzq5h): why 64 MiB to karkinos ran at the relay's
# 0.1 MB/s on a direct path in RUN-20261211-rqnqxm. The probe now prints the paths every 5 s
# during the transfer and each path's own stats after it. Against it, the same 64 MiB
# through ssh over runxi (tailscaled's WireGuard, also UDP) to karkinos and to ghost001.
#
# Run from the repo root on rogue, by the agent; no sudo. Builds the probe here and on
# karkinos (as RUN-20261211-rqnqxm), serves there, kills it at the end whatever happens.
set -u
here=notes/runs/RUN-20261211-sn2b8j
out=${YAJNA_RUN_DIR:-$here}
src=notes/experiments/EXP-20261211-rnzq5h/irohprobe
flake=github:leoank/sandhi/6cf76fd4e54df3873760541ead766a903ed622e3
tag=irohprobe-sn2b8j
probe=$src/target/release/irohprobe
log=$(mktemp -d /tmp/irohprobe.XXXXXX)
cleanup() {
  ssh -o BatchMode=yes karkinos "pkill -f /tmp/$tag/target/release/irohprobe" 2>/dev/null
  jobs -p | xargs kill 2>/dev/null
  rm -rf "$log"
}
{
trap cleanup EXIT
echo "== host"; date -u
echo "== 64 MiB through ssh over runxi (tailscale)"
for p in ghost001 karkinos; do
  echo "$p: $(tailscale status 2>/dev/null | awk -v h=$p '$2==h{$1=$2=$3=$4="";print}')"
  t0=$(python3 -c 'import time;print(time.time())')
  head -c 67108864 /dev/zero | ssh -o BatchMode=yes -c aes128-gcm@openssh.com "$p" 'cat > /dev/null'
  python3 -c "import time;d=time.time()-$t0;print(f'  {d:.1f} s, {67108864/d/1e6:.1f} MB/s')"
done
echo "== build here"
nix develop -c sh -c "cd $src && cargo build -q --release" 2>&1 | grep -v '^warning: Git' | tail -3
echo "== karkinos: build"
ssh -o BatchMode=yes karkinos "mkdir -p /tmp/$tag"
tar -C "$src" -cf - Cargo.toml Cargo.lock src | ssh -o BatchMode=yes karkinos "tar -C /tmp/$tag -xf -"
ssh -o BatchMode=yes karkinos "cd /tmp/$tag && nix develop $flake -c cargo build -q --release" 2>&1 | grep -v '^warning: Git' | tail -3
echo "== karkinos: serve"
ssh -o BatchMode=yes karkinos "/tmp/$tag/target/release/irohprobe serve" > "$log/serve" 2>&1 &
for _ in $(seq 120); do grep -q '^online' "$log/serve" && break; sleep 0.5; done
id=$(awk '/^id /{print $2}' "$log/serve")
sed 's/^/  | /' "$log/serve"
echo "== karkinos: probe"
"$probe" probe "$id" 2>&1 | grep -v '^stats' | cut -c1-500
} 2>&1 | tee "$out/run.log"
