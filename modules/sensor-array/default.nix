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

      path = [
        config.programs.holodeck.package
        config.nix.package
        pkgs.bubblewrap
        pkgs.coreutils
        pkgs.systemd
        pkgs.wireplumber
      ];

      serviceConfig = {
        ExecStart = "${cfg.package}/bin/sensor-array --socket %t/sensor-array.sock";
        WorkingDirectory = "%h";
        Restart = "on-failure";
        RestartSec = "3s";
      };
    };
  };
}
