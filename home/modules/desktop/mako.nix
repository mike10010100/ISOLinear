# ISOLinear — Mako notification daemon configuration (Phase 2).
#
# Clean, high-contrast Wayland notifications matching the ISOLinear palette.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  theme = import ./theme.nix;
in
{
  services.mako = {
    enable = true;
    settings = {
      font = "${theme.fonts.mono} 10";
      background-color = theme.colors.surface;
      text-color = theme.colors.fg;
      border-color = theme.colors.accent;
      border-size = 2;
      border-radius = 4;
      padding = "10,14";
      margin = "12";
      default-timeout = 5000;
    };
    extraConfig = ''
      [urgency=low]
      border-color=${theme.colors.surfaceBorder}
      default-timeout=3000

      [urgency=critical]
      border-color=${theme.colors.red}
      text-color=${theme.colors.red}
      default-timeout=0
    '';
  };
}
