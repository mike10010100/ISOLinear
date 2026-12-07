# ISOLinear — Lockscreen, Idle Manager & Wayland Polkit Auth Agent.
#
# Provides:
# - `services.hyprpolkitagent`: native Wayland Polkit GUI prompt so `pkexec`
#   (e.g., transactional NixOS generation switches from the HUD) works cleanly.
# - `programs.hyprlock`: Abyssal Void / Isolinear Cyan lockscreen (`SUPER + SHIFT + L`).
# - `services.hypridle`: automatic screen dim, session lock, and DPMS sleep.
{
  pkgs,
  ...
}:
let
  theme = import ./theme.nix;
in
{
  # Native Wayland Polkit graphical authentication agent
  services.hyprpolkitagent.enable = true;

  # ISOLinear lockscreen
  programs.hyprlock = {
    enable = true;
    settings = {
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
          color = "rgb(0a0b10)";
        }
      ];

      input-field = [
        {
          size = "280, 46";
          outline_thickness = 2;
          dots_size = 0.25;
          dots_spacing = 0.2;
          dots_center = true;
          outer_color = "rgb(00e5ff)";
          inner_color = "rgb(12151f)";
          font_color = "rgb(e6edf3)";
          fade_on_empty = false;
          placeholder_text = "<i>ISOLINEAR // AUTHORIZATION REQUIRED</i>";
          check_color = "rgb(a371f7)";
          fail_color = "rgb(ff4b4b)";
          position = "0, -60";
          halign = "center";
          valign = "center";
        }
      ];

      label = [
        {
          text = "$TIME";
          color = "rgb(00e5ff)";
          font_size = 56;
          font_family = theme.fonts.mono;
          position = "0, 90";
          halign = "center";
          valign = "center";
        }
        {
          text = "ISOLINEAR CORE // LOCKED";
          color = "rgb(8b949e)";
          font_size = 13;
          font_family = theme.fonts.mono;
          position = "0, 20";
          halign = "center";
          valign = "center";
        }
      ];
    };
  };

  # Idle power & lock lifecycle
  services.hypridle = {
    enable = true;
    settings = {
      general = {
        lock_cmd = "pidof hyprlock || ${pkgs.hyprlock}/bin/hyprlock";
        before_sleep_cmd = "loginctl lock-session";
        after_sleep_cmd = "hyprctl dispatch dpms on";
      };

      listener = [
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
          on-timeout = "hyprctl dispatch dpms off";
          on-resume = "hyprctl dispatch dpms on";
        }
      ];
    };
  };
}
