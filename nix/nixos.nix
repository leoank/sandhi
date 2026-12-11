# What sandhi needs from root on Linux (ADR-0010): `sandhi0`, a persistent TUN the user's
# sandhi opens, with its address, route and policy rule, and each backend's domains routed
# to sandhi's DNS through systemd-resolved. resolved uses the link's DNS only while sandhi
# holds the device; otherwise the link has no DNS scope and those names fail as unknown
# ones do ([[EXP-20261209-t1k2k8]]).
{
  config,
  lib,
  ...
}:
let
  cfg = config.networking.sandhi;
  dev = "sandhi0";
in
{
  options.networking.sandhi = {
    enable = lib.mkEnableOption "the TUN, route and DNS routing for one user's sandhi";
    user = lib.mkOption {
      type = lib.types.str;
      example = "ank";
      description = "The user whose sandhi opens `sandhi0` (its `[tun] device`).";
    };
    domains = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [
        "tail1234.ts.net"
        "leoank.internal"
      ];
      description = ''
        Domains sent to sandhi's DNS: the backends' domains, as the user's
        `services.sandhi` has them, and `<backend>.internal` for each backend whose peers
        are to be reached by sandhi's own names (ADR-0012). Never the system tailnet's.
      '';
    };
    dnsPort = lib.mkOption {
      type = lib.types.port;
      default = 53053;
      description = "The port sandhi's DNS answers on, on 127.0.0.1 (the config's `dns`).";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = config.services.resolved.enable;
        message = "networking.sandhi routes its domains through systemd-resolved: set services.resolved.enable";
      }
    ];
    # networkd for this link alone where the machine is otherwise managed by something else.
    systemd.network.enable = true;
    systemd.network.netdevs."50-${dev}" = {
      netdevConfig = {
        Kind = "tun";
        Name = dev;
      };
      tunConfig.User = cfg.user;
    };
    systemd.network.networks."50-${dev}" = {
      matchConfig.Name = dev;
      address = [ "198.19.0.1/32" ];
      routes = [ { Destination = "198.19.0.0/16"; } ];
      # Ahead of tailscaled's 5270, so an exit node never takes the range.
      routingPolicyRules = [
        {
          To = "198.19.0.0/16";
          Table = "main";
          Priority = 5260;
        }
      ];
      dns = [ "127.0.0.1:${toString cfg.dnsPort}" ];
      domains = map (d: "~${d}") cfg.domains;
      networkConfig = {
        ConfigureWithoutCarrier = true; # no carrier until sandhi opens it
        DNSDefaultRoute = false;
        LinkLocalAddressing = "no";
        IPv6AcceptRA = false;
        LLMNR = false;
        MulticastDNS = false;
      };
      linkConfig.RequiredForOnline = "no";
    };
    networking.networkmanager.unmanaged = lib.mkIf config.networking.networkmanager.enable [
      "interface-name:${dev}"
    ];
    # Where NetworkManager runs the real links, networkd manages sandhi0 alone, which is not
    # required for online: its wait-online would have nothing to wait for and fail after 120 s,
    # failing every switch (seen on curiosity, 2026-12-10). NetworkManager's own wait-online
    # still orders network-online.target.
    systemd.network.wait-online.enable = lib.mkIf (
      config.networking.networkmanager.enable && !config.networking.useNetworkd
    ) (lib.mkDefault false);
  };
}
