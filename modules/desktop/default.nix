# ISOLinear — desktop compositor & display subsystem (Phase 2).
#
# Provides the system-level foundation for Wayland and Hyprland:
# graphics drivers, greetd login manager, XDG desktop portals,
# Polkit authentication, and system typography.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  # --- Wayland & Hyprland system integration -------------------------------
  programs.hyprland = {
    enable = true;
    # withUWSM enables `programs.uwsm`, binding the compositor into the
    # systemd user session (graphical-session.target etc.). This is what lets
    # the agent manage the graphical session through systemd. The Hyprland
    # package already ships a `hyprland-uwsm.desktop` entry, so no
    # `programs.uwsm.waylandCompositors` entry is needed (adding one would
    # collide on the same filename).
    withUWSM = true;
  };

  environment.sessionVariables = {
    NIXOS_OZONE_WL = "1";
  };

  # Graphics / Mesa hardware acceleration
  hardware.graphics = {
    enable = lib.mkDefault true;
    enable32Bit = lib.mkDefault pkgs.stdenv.hostPlatform.isx86_64;
  };

  # XDG Desktop Portal (Hyprland + GTK fallback for file pickers)
  xdg.portal = {
    enable = true;
    extraPortals = [
      pkgs.xdg-desktop-portal-gtk
    ];
  };

  # Polkit authentication & PAM rules
  security.polkit.enable = true;
  security.pam.services.hyprlock = { };

  # Opt-in Wayland GUI input fallback daemon (used strictly when no native D-Bus/MCP API exists)
  programs.ydotool.enable = true;
  users.users.${config.isolinear.user.name or "iso"}.extraGroups = [ "ydotool" ];

  # --- Display / Login Manager (greetd + tuigreet) -------------------------
  # Lightweight, console-based greetd session launcher that runs cleanly on
  # Wayland/KMS without pulling in heavy display manager stacks (GDM/SDDM).
  # Launch through UWSM so the compositor is bound to the systemd user session;
  # `Hyprland` also works directly if UWSM is ever disabled.
  services.greetd = {
    enable = true;
    useTextGreeter = true;
    settings = {
      default_session = {
        command = "${pkgs.tuigreet}/bin/tuigreet --time --remember --remember-user-session --cmd '${pkgs.uwsm}/bin/uwsm start -e -D Hyprland hyprland.desktop'";
        user = "greeter";
      };
    };
  };

  # --- Typography (JetBrains Mono + Inter) ---------------------------------
  fonts = {
    enableDefaultPackages = true;
    packages = with pkgs; [
      inter
      jetbrains-mono
      nerd-fonts.jetbrains-mono
    ];
    fontconfig = {
      defaultFonts = {
        monospace = [
          "JetBrains Mono"
          "JetBrainsMono Nerd Font"
        ];
        sansSerif = [
          "Inter"
        ];
        serif = [
          "Inter"
        ];
      };
    };
  };

  # --- System-level Wayland & Living Desktop essentials --------------------
  environment.systemPackages = with pkgs; [
    bluez
    brightnessctl
    firefox
    grim
    hypridle
    hyprlock
    hyprpolkitagent
    libnotify
    neovim
    networkmanagerapplet
    pavucontrol
    slurp
    wl-clipboard
    wtype
    xdg-utils
    ydotool
  ];
}
