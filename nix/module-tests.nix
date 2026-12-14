# Tests of the modules, run as `checks.module`. The home-manager module and the darwin one
# are evaluated against stubs of the options they set, so the flake needs neither
# home-manager nor nix-darwin as an input; the NixOS module by NixOS itself, which renders
# the networkd units. Every platform is evaluated wherever the check runs. A failing
# evaluation test fails evaluation and names itself. The rendered config is then read by
# the real `sandhi`, so a file the daemon would refuse fails the check; on darwin the real
# `sandhi-helper` is given the daemon's arguments, so one it would refuse fails too.
{
  pkgs,
  lib,
  nixpkgs,
  self,
  sandhi,
  helper,
}:
let
  stubHm =
    { lib, ... }:
    let
      anything = lib.mkOption {
        type = lib.types.attrsOf lib.types.anything;
        default = { };
      };
    in
    {
      options = {
        assertions = lib.mkOption {
          type = lib.types.listOf lib.types.anything;
          default = [ ];
        };
        home.packages = lib.mkOption {
          type = lib.types.listOf lib.types.package;
          default = [ ];
        };
        xdg.configFile = anything;
        launchd.agents = anything;
        systemd.user.services = anything;
      };
    };

  eval =
    system: extra:
    let
      p = import nixpkgs { inherit system; };
      pkg = p.writeShellScriptBin "sandhi" "exit 0";
    in
    {
      bin = lib.getExe pkg;
      inherit pkg;
      config =
        (lib.evalModules {
          modules = [
            stubHm
            self.homeModules.sandhi
            {
              _module.args.pkgs = p;
              services.sandhi = {
                enable = true;
                package = pkg;
              }
              // extra;
            }
          ];
        }).config;
    };

  full = {
    socket = "/nonexistent/sandhi.sock";
    dns = "127.0.0.1:53054";
    tun.device = "sandhi0";
    backends = {
      leoank = {
        domains = [ "tail1234.ts.net" ];
        forwards = [
          {
            port = 22;
            to = "127.0.0.1:22";
          }
          {
            port = 60001;
            to = "127.0.0.1:60001";
            protocol = "udp";
          }
        ];
        tailnet = {
          hostname = "rogue";
          authKeyFile = "/run/agenix/leoankTsAuthKey";
        };
      };
      runxi.tailnet.ephemeral = true;
      anklab = {
        forwards = [
          {
            port = 22;
            to = "127.0.0.1:22";
          }
        ];
        iroh = {
          keyFile = "/run/agenix/sandhiIrohKey";
          relay = "https://relay.example.com/";
          peers.ghost001 = "67c8121f65db9b5feed71e5c9a4b61bb5688e178e363ed685b2f8d7c95bfbd9d";
        };
      };
    };
  };

  argv =
    c:
    if c.launchd.agents ? sandhi then
      c.launchd.agents.sandhi.config.ProgramArguments
    else
      lib.splitString " " c.systemd.user.services.sandhi.Service.ExecStart;
  # The rendered config, as the daemon is given it.
  rendered = c: builtins.elemAt (argv c) 2;

  tests = lib.concatMapAttrs (
    tag: system:
    let
      base = eval system { };
      rich = eval system full;
      isDarwin = lib.hasSuffix "darwin" system;
      a = argv rich.config;
    in
    {
      "test-${tag}-service" = {
        expr =
          if isDarwin then
            let
              s = base.config.launchd.agents.sandhi;
            in
            {
              on = s.enable && s.config.RunAtLoad;
              keep = s.config.KeepAlive;
              linux = base.config.systemd.user.services ? sandhi;
            }
          else
            let
              s = base.config.systemd.user.services.sandhi;
            in
            {
              on = s.Install.WantedBy == [ "default.target" ];
              keep = s.Service.Restart == "always";
              darwin = base.config.launchd.agents ? sandhi;
            };
        expected = {
          on = true;
          keep = true;
        }
        // (if isDarwin then { linux = false; } else { darwin = false; });
      };
      "test-${tag}-command" = {
        expr = {
          argv = [ (builtins.elemAt a 0) (builtins.elemAt a 1) (builtins.elemAt a 3) ];
          sameFile = rendered rich.config == "${rich.config.xdg.configFile."sandhi/config.toml".source}";
          onPath = rich.config.home.packages == [ rich.pkg ];
          asserted = builtins.all (x: x.assertion) rich.config.assertions;
        };
        expected = {
          argv = [ rich.bin "--config" "up" ];
          sameFile = true;
          onPath = true;
          asserted = true;
        };
      };
    }
  ) {
    darwin = "aarch64-darwin";
    linux = "x86_64-linux";
  };

  noKind = (eval "x86_64-linux" { backends.a.domains = [ ]; }).config.assertions;
  assertionTests.test-a-backend-needs-a-kind = {
    expr = map (x: x.assertion) noKind;
    expected = [
      false # the backend
      true # the tun
    ];
  };

  bothKinds = (eval "x86_64-linux" {
    backends.a = {
      tailnet = { };
      iroh = {
        keyFile = "/k";
        relay = "https://r/";
      };
    };
  }).config.assertions;
  assertionTests.test-a-backend-has-one-kind = {
    expr = map (x: x.assertion) bothKinds;
    expected = [
      false # the backend
      true # the tun
    ];
  };

  bothTuns = (eval "x86_64-linux" { tun = { device = "sandhi0"; helper = "/s"; }; }).config.assertions;
  assertionTests.test-a-tun-comes-from-one-place = {
    expr = map (x: x.assertion) bothTuns;
    expected = [ false ];
  };

  # The NixOS module as NixOS evaluates it: the units networkd is given.
  nixos =
    extra:
    (import "${nixpkgs}/nixos/lib/eval-config.nix" {
      system = "x86_64-linux";
      modules = [
        self.nixosModules.sandhi
        {
          networking.sandhi = {
            enable = true;
            user = "ank";
            domains = [
              "tail1234.ts.net"
              "leoank"
            ];
          };
          services.resolved.enable = true;
          boot.isContainer = true;
          networking.useHostResolvConf = false;
          system.stateVersion = "26.05";
        }
        extra
      ];
    }).config;
  failing = c: map (a: a.message) (builtins.filter (a: !a.assertion) c.assertions);
  linux = nixos { };
  nixosTests = {
    test-nixos-netdev = {
      expr = linux.systemd.network.units."50-sandhi0.netdev".text;
      expected = ''
        [NetDev]
        Kind=tun
        Name=sandhi0

        [Tun]
        User=ank

      '';
    };
    test-nixos-network = {
      expr = linux.systemd.network.units."50-sandhi0.network".text;
      expected = ''
        [Match]
        Name=sandhi0

        [Link]
        RequiredForOnline=no

        [Network]
        ConfigureWithoutCarrier=true
        DNSDefaultRoute=false
        Domains=~tail1234.ts.net ~leoank
        IPv6AcceptRA=false
        LLMNR=false
        LinkLocalAddressing=no
        MulticastDNS=false
        Address=198.19.0.1/32
        DNS=127.0.0.1:53053

        [RoutingPolicyRule]
        Priority=5260
        Table=main
        To=198.19.0.0/16

        [Route]
        Destination=198.19.0.0/16

      '';
    };
    test-nixos-asserts-nothing = {
      expr = failing linux;
      expected = [ ];
    };
    test-nixos-networkmanager-leaves-sandhi0-alone = {
      expr =
        let
          c = nixos { networking.networkmanager.enable = true; };
        in
        {
          inherit (c.networking.networkmanager) unmanaged;
          waitOnline = c.systemd.network.wait-online.enable;
        };
      expected = {
        unmanaged = [ "interface-name:sandhi0" ];
        waitOnline = false;
      };
    };
    test-nixos-networkd-machines-keep-wait-online = {
      expr = (nixos { networking.useNetworkd = true; }).systemd.network.wait-online.enable;
      expected = true;
    };
    test-nixos-needs-resolved = {
      expr = failing (nixos { services.resolved.enable = lib.mkForce false; });
      expected = [
        "networking.sandhi routes its domains through systemd-resolved: set services.resolved.enable"
      ];
    };
  };

  # The relay module as NixOS evaluates it.
  relay =
    extra:
    (import "${nixpkgs}/nixos/lib/eval-config.nix" {
      system = "x86_64-linux";
      modules = [
        self.nixosModules.sandhi-relay
        {
          services.sandhi-relay = {
            enable = true;
            url = "https://relay.example.com/";
            contact = "ops@example.com";
            openFirewall = true;
          };
          boot.isContainer = true;
          system.stateVersion = "26.05";
        }
        extra
      ];
    }).config;
  relayTests = {
    test-relay-letsencrypt-opens-https-and-quic = {
      expr =
        let
          c = relay { };
        in
        {
          tcp = c.networking.firewall.allowedTCPPorts;
          udp = c.networking.firewall.allowedUDPPorts;
          failing = failing c;
          bindsLow = c.systemd.services.sandhi-relay.serviceConfig.AmbientCapabilities;
        };
      expected = {
        tcp = [
          80
          443
        ];
        udp = [ 7842 ];
        failing = [ ];
        bindsLow = [ "CAP_NET_BIND_SERVICE" ];
      };
    };
    test-relay-behind-a-proxy-opens-its-http-port-only = {
      expr =
        let
          c = relay {
            services.sandhi-relay = {
              tls = "none";
              contact = lib.mkForce null;
              httpBind = "127.0.0.1:3340";
            };
          };
        in
        {
          tcp = c.networking.firewall.allowedTCPPorts;
          udp = c.networking.firewall.allowedUDPPorts;
          failing = failing c;
        };
      expected = {
        tcp = [ 3340 ];
        udp = [ ];
        failing = [ ];
      };
    };
    test-relay-letsencrypt-needs-a-contact = {
      expr = failing (relay { services.sandhi-relay.contact = lib.mkForce null; });
      expected = [ "services.sandhi-relay: Let's Encrypt needs a contact email" ];
    };
  };

  # The darwin module against a stub of nix-darwin's launchd.daemons.
  darwin =
    (lib.evalModules {
      modules = [
        {
          options.launchd.daemons = lib.mkOption {
            type = lib.types.attrsOf lib.types.anything;
            default = { };
          };
        }
        self.darwinModules.sandhi
        {
          _module.args.pkgs = import nixpkgs { system = "aarch64-darwin"; };
          networking.sandhi = {
            enable = true;
            package = helperStub;
            user = "ank";
            domains = [
              "tail1234.ts.net"
              "leoank"
            ];
          };
        }
      ];
    }).config.launchd.daemons.sandhi-helper.serviceConfig;
  helperStub = (import nixpkgs { system = "aarch64-darwin"; }).writeShellScriptBin "sandhi-helper" "exit 0";
  darwinTests.test-darwin-helper-daemon = {
    expr = {
      args = builtins.tail darwin.ProgramArguments;
      inherit (darwin) KeepAlive RunAtLoad;
    };
    expected = {
      args = [
        "--user"
        "ank"
        "--dns-port"
        "53053"
        "--socket"
        "/var/run/sandhi-helper.sock"
        "--domain"
        "tail1234.ts.net"
        "--domain"
        "leoank"
      ];
      KeepAlive = true;
      RunAtLoad = true;
    };
  };

  failures = lib.runTests (tests // assertionTests // nixosTests // relayTests // darwinTests);
  host = eval pkgs.stdenv.hostPlatform.system full;
in
if failures != [ ] then
  throw "module tests failed: ${builtins.toJSON failures}"
else
  # `status` loads the config and then reaches for its socket: an error about the socket
  # means sandhi read every field, the socket among them.
  pkgs.runCommand "sandhi-module" { } (
    ''
    cat ${rendered host.config}
    if msg=$(${lib.getExe sandhi} --config ${rendered host.config} status 2>&1); then
      echo "status succeeded without a daemon: $msg"; exit 1
    fi
    echo "$msg"
    case "$msg" in
      *"reaching sandhi at /nonexistent/sandhi.sock"*) ;;
      *) exit 1 ;;
    esac
  ''
  # The helper parses its arguments before it checks for root: refused for not being root,
  # it took every one.
  + lib.optionalString pkgs.stdenv.hostPlatform.isDarwin ''
    if msg=$(${lib.getExe helper} ${lib.escapeShellArgs (builtins.tail darwin.ProgramArguments)} 2>&1); then
      echo "the helper ran without root: $msg"; exit 1
    fi
    echo "$msg"
    case "$msg" in
      *"must run as root"*) ;;
      *) exit 1 ;;
    esac
  ''
  + ''
    touch $out
  ''
  )
