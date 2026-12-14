# The sandhi daemon as a home-manager module (ADR-0006).
#
# Runs `sandhi up` for the logged-in user: a launchd user agent on Darwin, a systemd user
# service on Linux, restarted whenever it exits. The config is rendered from the options
# below, given to the daemon by its store path (a changed config is a changed service, so
# the switch restarts it), and also installed at `$XDG_CONFIG_HOME/sandhi/config.toml`,
# where `sandhi connect` and `sandhi status` read it to find the daemon's socket.
#
# `self` is this flake, for the default package.
self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.sandhi;
  toml = pkgs.formats.toml { };

  backend =
    b:
    {
      inherit (b) domains forwards;
    }
    // lib.optionalAttrs (b.tailnet != null) {
      tailnet = lib.filterAttrs (_: v: v != null) {
        inherit (b.tailnet) hostname ephemeral;
        authkey_file = b.tailnet.authKeyFile;
      };
    }
    // lib.optionalAttrs (b.iroh != null) {
      iroh = {
        key_file = b.iroh.keyFile;
        inherit (b.iroh) relay peers;
      };
    };
  configFile = toml.generate "sandhi.toml" (
    lib.filterAttrs (_: v: v != null) {
      state_dir = cfg.stateDir;
      inherit (cfg) socket dns;
      tun = if cfg.tun == null then null else lib.filterAttrs (_: v: v != null) cfg.tun;
      backends = lib.mapAttrs (_: backend) cfg.backends;
    }
  );
  args = [
    (lib.getExe cfg.package)
    "--config"
    "${configFile}"
    "up"
  ];
in
{
  options.services.sandhi = {
    enable = lib.mkEnableOption "the sandhi daemon, this machine on several networks at once";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.sandhi;
      defaultText = lib.literalExpression "sandhi.packages.\${system}.sandhi";
      description = ''
        The package providing the `sandhi` binary. It is also put on the user's PATH, for
        `sandhi connect` (ssh's `ProxyCommand`) and `sandhi status`.
      '';
    };

    backends = lib.mkOption {
      default = { };
      description = ''
        The networks this machine is a member of, one dutavas each. `<peer>.<name>` reaches
        a peer of backend `<name>`, `<peer>.<domain>` one of each of its `domains`; a name
        is owned by one backend only (ADR-0005).
      '';
      example = lib.literalExpression ''
        {
          leoank = {
            domains = [ "tail1234.ts.net" ];
            forwards = [
              { port = 22; to = "127.0.0.1:22"; }
              { port = 60001; to = "127.0.0.1:60001"; protocol = "udp"; } # mosh -p 60001
            ];
            tailnet.authKeyFile = "/run/agenix/leoankTsAuthKey";
          };
        }
      '';
      type = lib.types.attrsOf (
        lib.types.submodule {
          options = {
            domains = lib.mkOption {
              type = lib.types.listOf lib.types.str;
              default = [ ];
              description = "DNS domains this backend owns besides its own name, such as its MagicDNS domain.";
            };
            forwards = lib.mkOption {
              type = lib.types.listOf (
                lib.types.submodule {
                  options = {
                    port = lib.mkOption {
                      type = lib.types.port;
                      description = "The port callers on the backend reach this machine on.";
                    };
                    to = lib.mkOption {
                      type = lib.types.str;
                      example = "127.0.0.1:22";
                      description = "The local service each caller is connected to, `host:port`.";
                    };
                    protocol = lib.mkOption {
                      type = lib.types.enum [
                        "tcp"
                        "udp"
                      ];
                      default = "tcp";
                      description = "TCP, or UDP: each calling address relayed to `to` until 60 s pass without a datagram.";
                    };
                  };
                }
              );
              default = [ ];
              description = "Local services published into this backend.";
            };
            tailnet = lib.mkOption {
              description = "The backend is a tailnet, with an embedded tsnet dutavas.";
              type = lib.types.nullOr (
                lib.types.submodule {
                  options = {
                    hostname = lib.mkOption {
                      type = lib.types.nullOr lib.types.str;
                      default = null;
                      description = "The machine's name on the tailnet. Null: this machine's hostname.";
                    };
                    authKeyFile = lib.mkOption {
                      type = lib.types.nullOr lib.types.str;
                      default = null;
                      example = "/run/agenix/leoankTsAuthKey";
                      description = ''
                        File holding an auth key, for the first join and after the tailnet
                        logs the dutavas out. On Darwin give a fixed path: launchd does not
                        expand the per-user temporary directory agenix defaults to.
                      '';
                    };
                    ephemeral = lib.mkOption {
                      type = lib.types.bool;
                      default = false;
                      description = "The tailnet removes the device soon after it goes offline: for tests.";
                    };
                  };
                }
              );
              default = null;
            };
            iroh = lib.mkOption {
              description = ''
                The backend is an iroh network (ADR-0014): sandhi to sandhi by endpoint id,
                with no control server. Its peers are the roster's names.
              '';
              type = lib.types.nullOr (
                lib.types.submodule {
                  options = {
                    keyFile = lib.mkOption {
                      type = lib.types.str;
                      example = "/run/agenix/sandhiIrohKey";
                      description = ''
                        File holding this machine's secret key (64 hex characters, as
                        `sandhi key new` writes it). The daemon waits for it to appear. On
                        Darwin give a fixed path, as for `tailnet.authKeyFile`.
                      '';
                    };
                    relay = lib.mkOption {
                      type = lib.types.str;
                      example = "https://relay.example.com/";
                      description = "The relay every member is homed on: peers find each other through it.";
                    };
                    peers = lib.mkOption {
                      type = lib.types.attrsOf lib.types.str;
                      default = { };
                      example = {
                        rogue = "67c8121f65db9b5feed71e5c9a4b61bb5688e178e363ed685b2f8d7c95bfbd9d";
                      };
                      description = ''
                        The roster: each member's name and endpoint id (`sandhi key id`).
                        Only these may call; this machine's own entry, if listed, is itself.
                      '';
                    };
                  };
                }
              );
              default = null;
            };
          };
        }
      );
    };

    stateDir = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Where each dutavas keeps its state. Null: `$XDG_STATE_HOME/sandhi`.";
    };

    socket = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = ''
        The control socket. Null: `$XDG_RUNTIME_DIR/sandhi.sock`, else in the state
        directory. macOS caps socket paths at 104 bytes.
      '';
    };

    dns = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "127.0.0.1:53053";
      description = ''
        Where sandhi's DNS server listens, `address:port`. Null: `127.0.0.1:53053`. The
        system's `networking.sandhi.dnsPort` (ADR-0010) must name the same port.
      '';
    };

    tun = lib.mkOption {
      description = ''
        The TUN front end (ADR-0008): every TCP port of every peer at its address in
        `198.19.0.0/16`. Null: none. The device comes from the system's
        `networking.sandhi` (ADR-0010).
      '';
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            device = lib.mkOption {
              type = lib.types.nullOr lib.types.str;
              default = null;
              example = "sandhi0";
              description = "Linux: the TUN to open by name.";
            };
            helper = lib.mkOption {
              type = lib.types.nullOr lib.types.str;
              default = null;
              example = "/var/run/sandhi-helper.sock";
              description = "darwin: the root helper's socket.";
            };
          };
        }
      );
      default = null;
    };

    logDir = lib.mkOption {
      type = lib.types.str;
      default = "/tmp";
      description = ''
        Directory of the Darwin logs, `<logDir>/sandhi.{out,err}.log`. On Linux the output
        goes to the user journal: `journalctl --user -u sandhi`.
      '';
    };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        assertions =
          lib.mapAttrsToList (name: b: {
            assertion = (b.tailnet != null) != (b.iroh != null);
            message = "services.sandhi.backends.${name}: set one kind of network (tailnet or iroh)";
          }) cfg.backends
          ++ [
            {
              assertion = cfg.tun == null || (cfg.tun.device == null) != (cfg.tun.helper == null);
              message = "services.sandhi.tun: give either device (Linux) or helper (darwin)";
            }
          ];
        home.packages = [ cfg.package ];
        xdg.configFile."sandhi/config.toml".source = configFile;
      }

      (lib.mkIf pkgs.stdenv.hostPlatform.isDarwin {
        launchd.agents.sandhi = {
          enable = true;
          config = {
            ProgramArguments = args;
            KeepAlive = true;
            RunAtLoad = true;
            StandardErrorPath = "${cfg.logDir}/sandhi.err.log";
            StandardOutPath = "${cfg.logDir}/sandhi.out.log";
          };
        };
      })

      (lib.mkIf pkgs.stdenv.hostPlatform.isLinux {
        systemd.user.services.sandhi = {
          Unit.Description = "sandhi, this machine on several networks at once";
          Service = {
            ExecStart = lib.escapeShellArgs args;
            Restart = "always";
            RestartSec = 5;
          };
          Install.WantedBy = [ "default.target" ];
        };
      })
    ]
  );
}
