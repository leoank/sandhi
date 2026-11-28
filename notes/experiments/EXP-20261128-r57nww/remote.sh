# On ghost001, from run.sh: build stackprobe, then the bench in a fresh namespace.
set -u
stack=$1 nowscale=${2:-0}
dir=$(cd "$(dirname "$0")" && pwd)
trap 'rm -rf "$dir"' EXIT
step() { printf '\n== %s\n' "$*"; }
step "host"; uname -a; date -u; nproc
step "build"
py=$(nix build nixpkgs#python3 --no-link --print-out-paths)/bin/python3
"$py" --version
nix shell nixpkgs#cargo nixpkgs#rustc nixpkgs#gcc -c sh -c '
  rustc --version
  cd "$1/stackprobe" && cargo build --release --locked -q || exit 1
  for c in tun-rs ipstack netstack-smoltcp; do
    v=$(cargo tree --locked -e normal -p "$c" --depth 0 --prefix none | head -1)
    n=$(cargo tree --locked -e normal -p "$c" --prefix none | sort -u | wc -l)
    echo "$v: $n crates in its tree"
  done' sh "$dir" || exit 1
step "bench: $stack, in a user and network namespace"
unshare --user --map-root-user --net bash "$dir/netns.sh" "$stack" "$py" "$nowscale"
