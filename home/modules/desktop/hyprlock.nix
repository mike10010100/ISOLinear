# ISOLinear — Lockscreen, Idle Manager & Wayland Polkit Auth Agent.
#
# Provides:
# - `services.hyprpolkitagent`: native Wayland Polkit GUI prompt so `pkexec`
#   (e.g., transactional NixOS generation switches from the HUD) works cleanly.
# - `programs.hyprlock`: Abyssal Void / Isolinear Cyan lockscreen (`SUPER + SHIFT + L`).
# - `services.hypridle`: automatic screen dim, session lock, and DPMS sleep.
{
  lib,
  pkgs,
  ...
}:
let
  theme = import ./theme.nix;
in
{
  # Native Wayland Polkit graphical authentication agent
  services.hyprpolkitagent.enable = true;

  # Ensure mutable hyprlock live-theme variables exist on first boot before CanvasManager writes updates
  home.activation.ensureHyprlockTheme = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    mkdir -p "$HOME/.config/isolinear"
    if [ ! -f "$HOME/.config/isolinear/hyprlock-theme.conf" ]; then
      cat > "$HOME/.config/isolinear/hyprlock-theme.conf" <<'EOF'
# Default live theme variables for hyprlock (updated automatically by ISOLinear theme_set)
$iso_accent = rgb(00e5ff)
$iso_bg = rgb(0a0b10)
$iso_surface = rgb(12151f)
$iso_text = rgb(e6edf3)
$iso_muted = rgb(8b949e)
$iso_purple = rgb(a371f7)
EOF
    fi
  '';

  # ISOLinear lockscreen (dynamically inherits live theme colors via hyprlock-theme.conf)
  programs.hyprlock = {
    enable = true;
    settings = {
      source = "~/.config/isolinear/hyprlock-theme.conf";

      general = {
        disable_loading_bar = true;
        grace = 2;
        hide_cursor = true;
        no_fade_in = false;
      };

      background = [
        {
          path = "screenshot";
          blur_passes = 3;
          blur_size = 6;
          color = "$iso_bg";
        }
      ];

      input-field = [
        {
          size = "280, 46";
          outline_thickness = 2;
          dots_size = 0.25;
          dots_spacing = 0.2;
          dots_center = true;
          outer_color = "$iso_accent";
          inner_color = "$iso_surface";
          font_color = "$iso_text";
          fade_on_empty = false;
          placeholder_text = "<i>ISOLINEAR // AUTHORIZATION REQUIRED</i>";
          check_color = "$iso_purple";
          fail_color = "rgb(ff4b4b)";
          position = "0, -60";
          halign = "center";
          valign = "center";
        }
      ];

      label = [
        {
          text = "$TIME";
          color = "$iso_accent";
          font_size = 56;
          font_family = theme.fonts.mono;
          position = "0, 90";
          halign = "center";
          valign = "center";
        }
        {
          text = "ISOLINEAR CORE // LOCKED";
          color = "$iso_muted";
          font_size = 13;
          font_family = theme.fonts.mono;
          position = "0, 20";
          halign = "center";
          valign = "center";
        }
      ];
    };
  };

  # Idle screensaver, power & lock lifecycle (wired to live Quickshell screensaver)
  services.hypridle = {
    enable = true;
    settings = {
      general = {
        lock_cmd = "${pkgs.quickshell}/bin/quickshell ipc --any-display call hud previewScreensaver false; pidof hyprlock || ${pkgs.hyprlock}/bin/hyprlock";
        before_sleep_cmd = "loginctl lock-session";
        after_sleep_cmd = "hyprctl dispatch 'hl.dsp.dpms(\"on\")'";
      };

      listener = [
        {
          timeout = 180;
          on-timeout = "${pkgs.quickshell}/bin/quickshell ipc --any-display call hud previewScreensaver true";
          on-resume = "${pkgs.quickshell}/bin/quickshell ipc --any-display call hud previewScreensaver false";
        }
        {
          timeout = 300;
          on-timeout = "${pkgs.brightnessctl}/bin/brightnessctl -s set 20%";
          on-resume = "${pkgs.brightnessctl}/bin/brightnessctl -r";
        }
        {
          timeout = 600;
          on-timeout = "loginctl lock-session";
        }
        {
          timeout = 900;
          on-timeout = "hyprctl dispatch 'hl.dsp.dpms(\"off\")'";
          on-resume = "hyprctl dispatch 'hl.dsp.dpms(\"on\")'";
        }
      ];
    };
  };
}
