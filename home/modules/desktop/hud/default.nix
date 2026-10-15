# ISOLinear — Ambient HUD desktop module (Phase 5).
#
# Provides the Quickshell QtQuick/Wayland layer-shell HUD overlay,
# the `isolinear-agent` orchestration bridge, and the systemd user
# service managing the resident Quickshell daemon.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  agentBridge = pkgs.agent-bridge or (pkgs.callPackage ../../../../pkgs/agent-bridge { });
in
{
  # Install Quickshell and the agent bridge into user profile
  home.packages = [
    pkgs.quickshell
    agentBridge
  ];

  # Deploy Quickshell shell.qml into XDG config directory
  xdg.configFile."quickshell/shell.qml".source = ./shell.qml;

  # Resident Quickshell daemon managed under the user's graphical session
  systemd.user.services.quickshell = {
    Unit = {
      Description = "ISOLinear Quickshell Ambient HUD Daemon";
      PartOf = [ "graphical-session.target" ];
      After = [
        "graphical-session.target"
        "sensor-array.service"
      ];
    };

    Install = {
      WantedBy = [ "graphical-session.target" ];
    };

    Service = {
      ExecStart = "${pkgs.quickshell}/bin/quickshell";
      Restart = "on-failure";
      RestartSec = "2s";
      Environment = [
        "PATH=${
          lib.makeBinPath [
            agentBridge
            pkgs.kitty
            pkgs.quickshell
            pkgs.coreutils
          ]
        }:/run/current-system/sw/bin"
      ];
    };
  };
}
