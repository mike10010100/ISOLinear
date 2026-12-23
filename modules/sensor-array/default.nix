{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.sensor-array;
  sensorArrayPkg = pkgs.sensor-array or (pkgs.callPackage ../../pkgs/sensor-array { });
in
{
  options.services.sensor-array = {
    enable = lib.mkEnableOption "ISOLinear Sensor Array MCP Telemetry Daemon";

    package = lib.mkOption {
      type = lib.types.package;
      default = sensorArrayPkg;
      description = "The sensor-array package to run.";
    };

    socketPath = lib.mkOption {
      type = lib.types.str;
      default = "%t/sensor-array.sock";
      description = "Unix domain socket path for ambient MCP JSON-RPC.";
    };

    logLevel = lib.mkOption {
      type = lib.types.enum [
        "trace"
        "debug"
        "info"
        "warn"
        "error"
      ];
      default = "info";
      description = "Daemon tracing log verbosity.";
    };
  };

  config = lib.mkIf cfg.enable {
    # Expose sensor-array CLI in system environment for stdio MCP usage
    environment.systemPackages = [ cfg.package ];

    # Ambient daemon running under the user's graphical session
    systemd.user.services.sensor-array = {
      description = "ISOLinear Sensor Array MCP Telemetry Daemon";
      wantedBy = [ "graphical-session.target" ];
      after = [ "graphical-session.target" ];
      partOf = [ "graphical-session.target" ];

      environment = {
        RUST_LOG = cfg.logLevel;
      };

      path = [
        (config.isolinear.services.agent-bridge.package or (
          pkgs.agent-bridge or (pkgs.callPackage ../../pkgs/agent-bridge { })
        ))
        config.programs.holodeck.package
        config.nix.package
        pkgs.brightnessctl
        pkgs.bubblewrap
        pkgs.coreutils
        pkgs.git
        pkgs.grim
        pkgs.hyprlock
        pkgs.quickshell
        pkgs.systemd
        pkgs.wireplumber
        pkgs.wl-clipboard
        pkgs.wtype
        pkgs.ydotool
      ];

      serviceConfig = {
        ExecStart = "${cfg.package}/bin/sensor-array --socket ${cfg.socketPath}";
        WorkingDirectory = "%h";
        Restart = "on-failure";
        RestartSec = "3s";
      };
    };
  };
}
