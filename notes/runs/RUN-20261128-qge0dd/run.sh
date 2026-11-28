#!/usr/bin/env bash
# RUN-20261128-qge0dd (EXP-20261128-qg18as): on rogue, can a root helper create a utun and
# hand its descriptor to ank's unprivileged process, which then answers a ping through it?
#
# Run from the repo root on rogue, in a terminal: `sudo` asks for a password. The probe is
# the one of RUN-20261128-qgdgxn. The output goes to the terminal and to run.log here.
# Leaves nothing behind: the utun goes with the last descriptor, the route is deleted by
# the helper, the temporary directory at the end.
set -u
here=notes/runs/RUN-20261128-qge0dd
probe=notes/runs/RUN-20261128-qgdgxn/probe.py
step() { printf '\n== %s\n' "$*"; }
{
step "host"; uname -a; date -u; id
py=$(nix build --inputs-from . nixpkgs#python3 --no-link --print-out-paths)/bin/python3
"$py" --version
dir=$(mktemp -d /tmp/sandhi-utun.XXXXXX)
cp "$probe" "$here/utun_helper.py" "$dir/"
chmod 755 "$dir"; chmod 644 "$dir"/*.py
sock=$dir/helper.sock
trap 'sudo rm -rf "$dir"' EXIT

step "ank creates a utun (expect EPERM)"
"$py" -I "$dir/utun_helper.py" --try; echo "exit $?"

step "root helper: a utun, 198.19.0.1, route 198.19.0.0/16, socket for uid $(id -u)"
sudo -v || exit 1
sudo "$py" -I "$dir/utun_helper.py" --socket "$sock" --uid "$(id -u)" &
helper=$!
for _ in $(seq 50); do [ -S "$sock" ] && break; sleep 0.1; done
netstat -rn -f inet | grep '^198.19'

step "nobody asks for it (expect refused)"
sudo -u nobody "$py" -I "$dir/probe.py" --from "$sock" --open-only; echo "exit $?"

step "ank receives it and answers ping"
"$py" -I "$dir/probe.py" --from "$sock" --replies 3 --timeout 20 > "$dir/probe.out" 2>&1 &
pid=$!
for _ in $(seq 50); do grep -q ready "$dir/probe.out" 2>/dev/null && break; sleep 0.1; done
ping -c 3 -t 6 198.19.0.7; echo "ping exit $?"
wait "$pid"; echo "probe exit $?"
cat "$dir/probe.out"
wait "$helper"; echo "helper exit $?"

step "after: no utun with 198.19.0.1, no route"
ifconfig | grep -B3 '198\.19\.' || echo "no interface holds 198.19.x"
netstat -rn -f inet | grep '^198.19' || echo "no 198.19 route"
} 2>&1 | tee "$here/run.log"
