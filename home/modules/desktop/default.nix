# ISOLinear — operator desktop environment aggregator (Phase 2).
#
# Bundles the compositor (Hyprland), terminal (Kitty), notification daemon
# (Mako), and Wayland environment variables.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  imports = [
    ./hyprland.nix
    ./kitty.nix
    ./mako.nix
  ];

  # Wayland session variables for seamless tool integration
  home.sessionVariables = {
    # Force Electron and Chromium apps to use Wayland natively
    NIXOS_OZONE_WL = "1";
    # Force Firefox to use Wayland
    MOZ_ENABLE_WAYLAND = "1";
    # Desktop identity
    XDG_CURRENT_DESKTOP = "Hyprland";
    XDG_SESSION_DESKTOP = "Hyprland";
    XDG_SESSION_TYPE = "wayland";
    # Qt Wayland support
    QT_QPA_PLATFORM = "wayland;xcb";
    QT_WAYLAND_DISABLE_WINDOWDECORATION = "1";
    # Terminal
    TERMINAL = "kitty";
  };

  # Additional user-space Wayland utilities
  home.packages = with pkgs; [
    libnotify
    wl-clipboard
  ];
}
