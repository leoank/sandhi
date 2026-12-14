# An iroh relay for sandhi's iroh backends (ADR-0014), as a NixOS module: `iroh-relay` at
# the iroh version sandhi is built with, homing the members and carrying their traffic
# until they go direct, for the members' endpoint ids only.
#
# Two ways to serve it: TLS of its own (`tls = "letsencrypt"`: TCP 443, where Let's Encrypt
# checks the name by TLS-ALPN and the members connect, and UDP 7842 for QUIC address
# discovery, which helps members find their public addresses), or plain HTTP on `httpBind`
# behind a proxy that terminates TLS for `url` (`tls = "none"`).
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
  cfg = config.services.sandhi-relay;
  toml = pkgs.formats.toml { };
  host = builtins.head (builtins.match "https?://([^/:]+).*" cfg.url);
  quicPort = 7842;
  configFile = toml.generate "iroh-relay.toml" (
    {
      http_bind_addr = cfg.httpBind;
      relay_urls = [ cfg.url ];
      # its own metrics server would take port 9090
      enable_metrics = false;
    }
    // lib.optionalAttrs (cfg.tls == "letsencrypt") {
      enable_quic_addr_discovery = true;
      tls = {
        cert_mode = "LetsEncrypt";
        hostname = host;
        inherit (cfg) contact;
        cert_dir = "/var/lib/sandhi-relay/certs";
      };
    }
    // lib.optionalAttrs (cfg.allow != [ ]) { access.allowlist = cfg.allow; }
  );
in
{
  options.services.sandhi-relay = {
    enable = lib.mkEnableOption "an iroh relay for sandhi's iroh backends";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.iroh-relay;
      defaultText = lib.literalExpression "sandhi.packages.\${system}.iroh-relay";
      description = "The package providing `iroh-relay`, at the iroh version sandhi uses.";
    };

    url = lib.mkOption {
      type = lib.types.str;
      example = "https://relay.example.com/";
      description = ''
        The URL members reach the relay at: the backends' `iroh.relay`. With
        `tls = "letsencrypt"` its host is the certificate's name.
      '';
    };

    tls = lib.mkOption {
      type = lib.types.enum [
        "letsencrypt"
        "none"
      ];
      default = "letsencrypt";
      description = ''
        `letsencrypt`: the relay gets a certificate for the URL's host (Let's Encrypt's
        TLS-ALPN challenge, on 443) and serves HTTPS on 443 and QUIC address discovery on
        UDP 7842; its HTTP server on `httpBind` only answers captive-portal checks and
        need not be public. `none`: plain HTTP on `httpBind` only, for a proxy in front
        that terminates TLS for the URL.
      '';
    };

    contact = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The contact email Let's Encrypt is given (`tls = \"letsencrypt\"`).";
    };

    httpBind = lib.mkOption {
      type = lib.types.str;
      default = "[::]:80";
      example = "127.0.0.1:3340";
      description = "Where the relay's HTTP server listens, `address:port`.";
    };

    allow = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = ''
        The endpoint ids the relay serves (the members of the backends homed on it). Empty:
        everyone.
      '';
    };

    openFirewall = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Open the relay's ports: TCP 443 and UDP 7842 with TLS, else `httpBind`'s.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.tls != "letsencrypt" || cfg.contact != null;
        message = "services.sandhi-relay: Let's Encrypt needs a contact email";
      }
      {
        assertion = builtins.match "https?://([^/:]+).*" cfg.url != null;
        message = "services.sandhi-relay.url: an http(s) URL with a host";
      }
    ];

    networking.firewall = lib.mkIf cfg.openFirewall (
      if cfg.tls == "letsencrypt" then
        {
          allowedTCPPorts = [ 443 ];
          allowedUDPPorts = [ quicPort ];
        }
      else
        {
          allowedTCPPorts = [ (lib.toInt (lib.last (lib.splitString ":" cfg.httpBind))) ];
        }
    );

    systemd.services.sandhi-relay = {
      description = "iroh relay for sandhi";
      wantedBy = [ "multi-user.target" ];
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} --config-path ${configFile}";
        Restart = "always";
        RestartSec = 5;
        DynamicUser = true;
        StateDirectory = "sandhi-relay";
        WorkingDirectory = "/var/lib/sandhi-relay";
        AmbientCapabilities = [ "CAP_NET_BIND_SERVICE" ];
        CapabilityBoundingSet = [ "CAP_NET_BIND_SERVICE" ];
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
      };
    };
  };
}
