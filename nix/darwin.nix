# What sandhi needs from root on darwin (ADR-0009, ADR-0010): `sandhi-helper` as a launchd
# daemon, which hands each start of the user's sandhi a `utun` with its address and route,
# and keeps a resolver file for each domain pointing at sandhi's DNS port.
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
  cfg = config.networking.sandhi;
in
{
  options.networking.sandhi = {
    enable = lib.mkEnableOption "the root helper for one user's sandhi";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.sandhi-helper;
      defaultText = lib.literalExpression "sandhi.packages.\${system}.sandhi-helper";
      description = "The package providing `sandhi-helper`.";
    };
    user = lib.mkOption {
      type = lib.types.str;
      example = "ank";
      description = "The one user whose sandhi the helper serves.";
    };
    domains = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [
        "tail1234.ts.net"
        "leoank.internal"
      ];
      description = ''
        Domains sent to sandhi's DNS, one `/etc/resolver` file each: the backends' domains,
        as the user's `services.sandhi` has them, and `<backend>.internal` for each backend
        whose peers are to be reached by sandhi's own names (ADR-0012). Never the system
        tailnet's.
      '';
    };
    dnsPort = lib.mkOption {
      type = lib.types.port;
      default = 53053;
      description = "The port sandhi's DNS answers on, on 127.0.0.1 (the config's `dns`).";
    };
    socket = lib.mkOption {
      type = lib.types.str;
      default = "/var/run/sandhi-helper.sock";
      description = "The socket sandhi asks on (the config's `[tun] helper`).";
    };
  };

  config = lib.mkIf cfg.enable {
    launchd.daemons.sandhi-helper.serviceConfig = {
      ProgramArguments = [
        (lib.getExe cfg.package)
        "--user"
        cfg.user
        "--dns-port"
        (toString cfg.dnsPort)
        "--socket"
        cfg.socket
      ]
      ++ lib.concatMap (d: [
        "--domain"
        d
      ]) cfg.domains;
      KeepAlive = true;
      RunAtLoad = true;
      StandardErrorPath = "/var/log/sandhi-helper.log";
      StandardOutPath = "/var/log/sandhi-helper.log";
    };
  };
}
