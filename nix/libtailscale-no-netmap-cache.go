package main

// Added to libtailscale by sandhi's flake, as nitya's flake adds it (nitya's
// nix/libtailscale-no-netmap-cache.go, whose measurements are in nitya's log of
// 2026-12-07). Turns off tsnet's on-disk network map cache before any tailscale_* call.
// With the cache, a start from saved state loads a map holding no peers and may wait on a
// map poll control never answers: one of three such restarts had no live netmap after
// 20 s in [[EXP-20261207-k2fgfy]], and about half of nitya's starts failed or hung; with
// TS_USE_CACHED_NETMAP=false, 20 of 20 of nitya's starts joined within 8 s. Go reads the
// process environment when the library loads, before the Rust code that links it runs, so
// the knob is set here rather than by sandhi at runtime.

import "os"

func init() {
	if _, set := os.LookupEnv("TS_USE_CACHED_NETMAP"); !set {
		os.Setenv("TS_USE_CACHED_NETMAP", "false")
	}
}
