# Inside the namespace: root here only. The TUN and route of ADR-0008, the probe, the bench.
set -u
stack=$1 py=$2 nowscale=${3:-0}
dir=$(cd "$(dirname "$0")" && pwd)
ip link set lo up
if [ "$nowscale" = 1 ]; then sysctl -w net.ipv4.tcp_window_scaling=0; fi
sysctl net.ipv4.tcp_window_scaling
ip tuntap add dev sandhi0 mode tun
ip addr add 198.19.0.1/32 dev sandhi0
ip link set sandhi0 up
ip route add 198.19.0.0/16 dev sandhi0
ip -br addr; ip route
"$dir/stackprobe/target/release/stackprobe" --stack "$stack" --tun sandhi0 > "$dir/probe.out" 2> "$dir/probe.err" &
probe=$!
for _ in $(seq 50); do grep -q ready "$dir/probe.out" 2>/dev/null && break; sleep 0.1; done
cat "$dir/probe.out"
timeout 600 "$py" -I "$dir/bench.py" --stack "$stack" --pid "$probe"
echo "bench exit $?"
kill "$probe" 2>/dev/null; wait "$probe" 2>/dev/null
echo "--- probe stderr (first 40 lines of $(wc -l < "$dir/probe.err"))"
head -40 "$dir/probe.err"
