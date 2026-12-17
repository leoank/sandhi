{
  description = "sandhi - reach every network from every machine (PRJ-0001)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    flake-parts.inputs.nixpkgs-lib.follows = "nixpkgs";
    # The yajna CLI for the notebook under notes/ (github:leoank/yajna).
    yajna.url = "github:leoank/yajna";
    yajna.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];

      # The home-manager module that runs `sandhi up` for the user (ADR-0006); it defaults
      # to this flake's package for the host's system.
      flake.homeModules.sandhi = {
        _file = ./nix/module.nix;
        imports = [ (import ./nix/module.nix inputs.self) ];
      };
      # What sandhi needs from root (ADR-0010): on Linux `sandhi0`, its route and rule, and
      # DNS routing through resolved; on darwin the root helper's launchd daemon.
      flake.nixosModules.sandhi = {
        _file = ./nix/nixos.nix;
        imports = [ ./nix/nixos.nix ];
      };
      # An iroh relay for the iroh backends (ADR-0014), at the iroh version sandhi uses.
      flake.nixosModules.sandhi-relay = {
        _file = ./nix/relay.nix;
        imports = [ (import ./nix/relay.nix inputs.self) ];
      };
      flake.darwinModules.sandhi = {
        _file = ./nix/darwin.nix;
        imports = [ (import ./nix/darwin.nix inputs.self) ];
      };

      perSystem = { config, pkgs, system, lib, ... }:
        let
          # libtailscale as a static archive for the tailnet crate (ADR-0002), as saarthi
          # builds it: `ac7ed43` marks the descriptors it hands out close-on-exec
          # ([[saarthi/EXP-20261112-rq8kgc]]). Bump the Go attribute with the rev when its
          # go.mod moves.
          libtailscale = pkgs.buildGo127Module {
            pname = "libtailscale";
            version = "0-unstable-2026-10-30";
            src = pkgs.fetchFromGitHub {
              owner = "tailscale";
              repo = "libtailscale";
              rev = "ac7ed43af14e19e1c1810ee9f8319872c6beb412";
              hash = "sha256-K8QGeCyKBcYqBt9O192QpQ4EFRjgiPPE5djD+jyoM3M=";
            };
            vendorHash = "sha256-1Y21dNgCNMfVQvZN6k66GHvgdZo8lle5J8B5UES2Ryg=";
            env.CGO_ENABLED = "1";
            # tsnet's network map cache off, as nitya builds it (the file says why).
            postPatch = ''
              cp ${./nix/libtailscale-no-netmap-cache.go} sandhi_no_netmap_cache.go
              # udp connections keep their datagram boundaries ([[EXP-20261211-b9nsnw]])
              cp ${./nix/libtailscale-udp-datagrams.go} sandhi_udp_datagrams.go
              # TsnetPing, tsnet's ping in process ([[EXP-20261211-gns3e4]])
              cp ${./nix/libtailscale-ping.go} sandhi_ping.go
              substituteInPlace tailscale.go --replace-fail \
                'func newConn(s *server, netConn net.Conn, connOut *C.int) error {' \
                'func newConn(s *server, netConn net.Conn, connOut *C.int) error {
              	if isDatagram(netConn) {
              		return newDatagramConn(s, netConn, connOut)
              	}'
            '';
            # A `package main` with cgo exports, built as a c-archive.
            buildPhase = ''
              runHook preBuild
              go build -buildvcs=false -buildmode=c-archive -o libtailscale.a .
              runHook postBuild
            '';
            installPhase = ''
              runHook preInstall
              install -Dm644 libtailscale.a $out/lib/libtailscale.a
              install -Dm644 tailscale.h $out/include/tailscale.h
              runHook postInstall
            '';
            doCheck = false;
          };

          # The cargo workspace; docs/ and notes/ stay out of it.
          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./crates ];
          };

          # The `sandhi` library alone with `feature` (null: none): built, clippy with warnings
          # as errors, and its tests. Nothing to install.
          libraryCheck =
            feature:
            let
              features = lib.optional (feature != null) feature;
              flags = "-p sandhi --no-default-features" + lib.optionalString (feature != null) " --features ${feature}";
            in
            pkgs.rustPlatform.buildRustPackage {
              pname = "sandhi-library-${if feature == null then "core" else feature}";
              version = "0.1.0";
              inherit src;
              cargoLock.lockFile = ./Cargo.lock;
              LIBTAILSCALE_LIB_DIR = "${libtailscale}/lib";
              nativeBuildInputs = [ pkgs.clippy ];
              cargoBuildFlags = [ "-p" "sandhi" ];
              cargoTestFlags = [ "-p" "sandhi" ];
              buildNoDefaultFeatures = true;
              buildFeatures = features;
              checkNoDefaultFeatures = true;
              checkFeatures = features;
              postBuild = "cargo clippy --offline ${flags} --all-targets -- -D warnings";
              installPhase = "touch $out";
            };
        in
        {
          packages = rec {
            inherit libtailscale;
            # The `sandhi` binary; tests run in checks.workspace.
            sandhi = pkgs.rustPlatform.buildRustPackage {
              pname = "sandhi";
              version = "0.1.0";
              inherit src;
              cargoLock.lockFile = ./Cargo.lock;
              LIBTAILSCALE_LIB_DIR = "${libtailscale}/lib";
              cargoBuildFlags = [ "--bin" "sandhi" ];
              doCheck = false;
              meta.mainProgram = "sandhi";
            };
            # The darwin root helper (ADR-0009): no tailnet code, so it links no libtailscale.
            sandhi-helper = pkgs.rustPlatform.buildRustPackage {
              pname = "sandhi-helper";
              version = "0.1.0";
              inherit src;
              cargoLock.lockFile = ./Cargo.lock;
              LIBTAILSCALE_LIB_DIR = "${libtailscale}/lib";
              cargoBuildFlags = [ "--bin" "sandhi-helper" ];
              doCheck = false;
              meta.mainProgram = "sandhi-helper";
              meta.platforms = lib.platforms.darwin;
            };
            # iroh's relay server, at the version in Cargo.lock: the relay protocol is
            # iroh's, so the two move together (nixpkgs has 0.98).
            iroh-relay = pkgs.rustPlatform.buildRustPackage rec {
              pname = "iroh-relay";
              version = "1.7.0";
              src = pkgs.fetchCrate {
                inherit pname version;
                hash = "sha256-mqXLSG0EzJpHkMqY4dF78VUIkV+gF53z518+tbGGOxs=";
              };
              cargoHash = "sha256-sZLtJ1cbURtgtsLKZQnUX6HibevRj+05ttFJpTMVuAo=";
              buildFeatures = [ "server" ];
              cargoBuildFlags = [ "--bin" "iroh-relay" ];
              doCheck = false;
              meta.mainProgram = "iroh-relay";
            };
            default = sandhi;
          };

          devShells.default = pkgs.mkShell {
            packages = [
              pkgs.cargo
              pkgs.rustc
              pkgs.clippy
              pkgs.rustfmt
              pkgs.rust-analyzer
              inputs.yajna.packages.${system}.yajna
            ];
            LIBTAILSCALE_LIB_DIR = "${libtailscale}/lib";
            RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          };

          # The cargo workspace, built and tested.
          checks.workspace = pkgs.rustPlatform.buildRustPackage {
            pname = "sandhi";
            version = "0.1.0";
            inherit src;
            cargoLock.lockFile = ./Cargo.lock;
            LIBTAILSCALE_LIB_DIR = "${libtailscale}/lib";
          };

          # The library with no feature and with each alone (ADR-0015), built, linted (missing
          # docs included) and tested; all of them together is checks.workspace.
          checks.library-core = libraryCheck null;
          checks.library-tailnet = libraryCheck "tailnet";
          checks.library-iroh = libraryCheck "iroh";
          checks.library-dns = libraryCheck "dns";
          checks.library-tun = libraryCheck "tun";
          checks.library-policy = libraryCheck "policy";
          checks.library-hub = libraryCheck "hub";

          # The module evaluates to the service it promises and renders a config sandhi reads.
          checks.module = import ./nix/module-tests.nix {
            inherit pkgs lib;
            inherit (inputs) nixpkgs self;
            inherit (config.packages) sandhi;
            helper = config.packages.sandhi-helper;
          };

          # The notebook passes yajna validate.
          checks.notebook = pkgs.runCommand "sandhi-notebook" {
            nativeBuildInputs = [ inputs.yajna.packages.${system}.yajna ];
          } ''
            cd ${lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [ ./yajna.toml ./notes ];
            }}
            yajna --root . validate
            touch $out
          '';
        };
    };
}
