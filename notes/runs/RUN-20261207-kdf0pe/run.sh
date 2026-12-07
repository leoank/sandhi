#!/usr/bin/env bash
# RUN-20261207-kdf0pe (EXP-20261207-kcqt92): netstack-smoltcp through tun-rs on a utun handed over by the
# root helper, on rogue, with the bench of EXP-20261128-r57nww.
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password for the helper
# (RUN-20261128-qge0dd's utun_helper.py: a utun, 198.19.0.1, the route 198.19.0.0/16, the
# descriptor to this uid only). Builds stackprobe (release, --locked) in the flake's dev
# shell with its target outside the repo; the bench's servers listen on 127.0.0.1 ports
# 8080, 18080, 50000 and UDP 5300, which must be free. No tailnet is joined. Leaves nothing
# behind: the utun goes with the probe's descriptor, the helper deletes the route, the
# temporary directory is removed. Takes about a minute. Writes run.log beside itself (or
# into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261207-kdf0pe
exp=notes/experiments/EXP-20261207-kcqt92
helper=notes/runs/RUN-20261128-qge0dd/utun_helper.py
out=${YAJNA_RUN_DIR:-$here}
step() { printf '\n== %s\n' "$*"; }
{
step "host"; uname -a; sw_vers | tr '\n' ' '; echo; date -u; id -un; sysctl -n hw.ncpu
for p in 8080 18080 50000; do lsof -nP -iTCP:$p -sTCP:LISTEN >/dev/null && { echo "port $p is taken"; exit 1; }; done
dir=$(mktemp -d /tmp/sandhi-utunstack.XXXXXX)
trap 'kill $probe 2>/dev/null; sudo rm -rf "$dir"' EXIT
probe=
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
"$py" --version
step "build"
export CARGO_TARGET_DIR=$dir/target
nix develop -c sh -c 'rustc --version; cargo build -q --release --locked --manifest-path "$1/stackprobe/Cargo.toml" &&
  for c in tun-rs netstack-smoltcp; do cargo tree --locked -e normal -p "$c" --depth 0 --prefix none --manifest-path "$1/stackprobe/Cargo.toml" | head -1; done' sh "$exp" || exit 1
cp "$helper" "$dir/"; chmod 755 "$dir"; chmod 644 "$dir/utun_helper.py"
sock=$dir/helper.sock

step "root helper: a utun, 198.19.0.1, route 198.19.0.0/16, for uid $(id -u)"
sudo -v || exit 1
sudo "$py" -I "$dir/utun_helper.py" --socket "$sock" --uid "$(id -u)" &
helper_pid=$!
for _ in $(seq 50); do [ -S "$sock" ] && break; sleep 0.1; done
netstat -rn -f inet | grep '^198.19'

step "stackprobe (netstack) takes the descriptor"
"$dir/target/release/stackprobe" --stack netstack --fd-from "$sock" > "$dir/probe.out" 2> "$dir/probe.err" &
probe=$!
for _ in $(seq 100); do grep -q ready "$dir/probe.out" 2>/dev/null && break; sleep 0.1; done
cat "$dir/probe.out" "$dir/probe.err"
ifconfig | grep -B3 '198\.19\.0\.1'

step "bench"
"$py" -I "$exp/bench.py" --stack netstack --pid "$probe" --ports 8080,18080,50000

step "stackprobe's stderr"
kill "$probe"; wait "$probe" 2>/dev/null; probe=
head -40 "$dir/probe.err"
wait "$helper_pid"; echo "helper exit $?"

step "after: no utun with 198.19.0.1, no route"
ifconfig | grep -B3 '198\.19\.' || echo "no interface holds 198.19.x"
netstat -rn -f inet | grep '^198.19' || echo "no 198.19 route"
} 2>&1 | tee "$out/run.log"
