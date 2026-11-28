#!/usr/bin/env bash
# RUN-20261128-qgdgxn (EXP-20261128-qg18as): on ghost001, can ank's unprivileged process
# attach a persistent TUN that root made owned by ank, and answer a ping through it?
#
# Run from the repo root on rogue, in a terminal: `sudo` on ghost001 asks for a password.
# Copies probe.py and the remote steps to a temporary directory on ghost001 and runs them
# under `ssh -t`; the output goes to the terminal and to run.log here. Leaves nothing
# behind: the device, its route and the rule are removed at the end, whatever happened.
set -u
here=notes/runs/RUN-20261128-qgdgxn
host=${HOST:-ghost001}
dir=$(ssh "$host" mktemp -d /tmp/sandhi-tun.XXXXXX) || exit 1
scp -q "$here/probe.py" "$host:$dir/probe.py" || exit 1
ssh "$host" "cat > $dir/remote.sh" <<'REMOTE'
set -u
dir=$(dirname "$0")
dev=sandhi-test
step() { printf '\n== %s\n' "$*"; }
cleanup() {
  step "cleanup"
  sudo ip rule del to 198.19.0.0/16 lookup main priority 5260 2>&1
  sudo ip link del "$dev" 2>&1
  ip link show "$dev" 2>&1 | head -1
  rm -rf "$dir"
}
step "host"; uname -a; date -u; id
sudo -v || exit 1
trap cleanup EXIT
py=$(nix build nixpkgs#python3 --no-link --print-out-paths)/bin/python3
"$py" --version
chmod 755 "$dir"; chmod 644 "$dir/probe.py"

step "root: $dev owned by $(id -u), 198.19.0.1, route 198.19.0.0/16, rule 5260"
sudo ip tuntap add dev "$dev" mode tun user "$(id -u)" &&
sudo ip addr add 198.19.0.1/32 dev "$dev" &&
sudo ip link set "$dev" up &&
sudo ip route add 198.19.0.0/16 dev "$dev" &&
sudo ip rule add to 198.19.0.0/16 lookup main priority 5260 || exit 1
ip -d link show "$dev"
ip rule
ip route get 198.19.0.7

step "nobody attaches it (expect EPERM)"
sudo -u nobody "$py" -I "$dir/probe.py" --tun "$dev" --open-only; echo "exit $?"

step "ank attaches it and answers ping"
"$py" -I "$dir/probe.py" --tun "$dev" --replies 3 --timeout 20 > "$dir/probe.out" 2>&1 &
probe=$!
for _ in $(seq 50); do grep -q ready "$dir/probe.out" 2>/dev/null && break; sleep 0.1; done
ping -c 3 -W 2 198.19.0.7; echo "ping exit $?"
wait "$probe"; echo "probe exit $?"
cat "$dir/probe.out"
ip route get 198.19.0.7
REMOTE
ssh -t "$host" bash "$dir/remote.sh" 2>&1 | tee "$here/run.log"
