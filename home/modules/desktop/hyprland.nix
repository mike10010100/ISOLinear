# ISOLinear — Hyprland compositor configuration (Phase 2).
#
# Provides the Wayland-native dynamic tiling environment, high-contrast
# window borders, responsive animations, and ergonomic keybindings.
# Exposes JSON-RPC over Wayland IPC (`hyprctl -j`) for agent orchestration.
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
  wayland.windowManager.hyprland = {
    enable = true;
    # The settings below are written in Hyprland's hyprlang syntax. Home
    # Manager >= 26.05 defaults `configType` to "lua" when home.stateVersion is
    # 26.05+, which would render these as `hl.<key>(...)` Lua calls and produce
    # an unparseable hyprland.lua (e.g. `hl.$mod(...)`, invalid Lua identifiers).
    # Pin the legacy format explicitly until the config is ported to the Lua
    # schema (see the upstream Hyprland 0.56 Lua config migration).
    configType = "hyprlang";
    settings = {
      "$mod" = "SUPER";
      "$terminal" = "kitty";
      "$hudNotice" =
        "notify-send -a 'ISOLinear' -i dialog-information 'Ambient HUD' 'Quickshell HUD overlay connects here (Phase 5). Use SUPER+Return for terminal.'";

      # --- Monitor layout --------------------------------------------------
      monitor = [
        ",preferred,auto,1"
      ];

      # --- Input & navigation ----------------------------------------------
      input = {
        kb_layout = "us";
        follow_mouse = 1;
        touchpad = {
          natural_scroll = true;
          tap-to-click = true;
        };
        sensitivity = 0;
      };

      # --- General aesthetics & layout -------------------------------------
      general = {
        gaps_in = 4;
        gaps_out = 8;
        border_size = 2;
        # Isolinear dual cyan-teal gradient border for active windows
        "col.active_border" = "rgb(00e5ff) rgb(00b4d8) 45deg";
        "col.inactive_border" = "rgb(1c2132)";
        layout = "dwindle";
        allow_tearing = false;
      };

      # --- Window decoration & blurring ------------------------------------
      decoration = {
        rounding = 6;
        active_opacity = 0.98;
        inactive_opacity = 0.90;
        blur = {
          enabled = true;
          size = 5;
          passes = 2;
          vibrancy = 0.1696;
        };
        shadow = {
          enabled = true;
          range = 12;
          render_power = 3;
          color = "rgba(00000055)";
        };
      };

      # --- Diegetic animations ---------------------------------------------
      # Swift, snappy physics tuned for sub-second developer responsiveness
      animations = {
        enabled = true;
        bezier = [
          "isolinear, 0.05, 0.9, 0.1, 1.05"
          "linear, 0.0, 0.0, 1.0, 1.0"
        ];
        animation = [
          "windows, 1, 3, isolinear"
          "windowsOut, 1, 3, default, popin 80%"
          "border, 1, 4, default"
          "fade, 1, 3, default"
          "workspaces, 1, 3, isolinear"
        ];
      };

      # --- Dwindle layout options ------------------------------------------
      dwindle = {
        pseudotile = true;
        preserve_split = true;
      };

      # --- Keybindings -----------------------------------------------------
      bind = [
        # Primary actions
        "$mod, Return, exec, $terminal"
        "$mod, Space, exec, $hudNotice"
        "$mod, Q, killactive,"
        "$mod, M, exit,"
        "$mod, V, togglefloating,"
        "$mod, F, fullscreen, 0"
        "$mod, P, pseudo,"
        "$mod, J, togglesplit,"

        # Focus navigation (arrows & vim keys)
        "$mod, left, movefocus, l"
        "$mod, right, movefocus, r"
        "$mod, up, movefocus, u"
        "$mod, down, movefocus, d"
        "$mod, h, movefocus, l"
        "$mod, l, movefocus, r"
        "$mod, k, movefocus, u"
        "$mod, j, movefocus, d"

        # Workspace switching (1-9)
        "$mod, 1, workspace, 1"
        "$mod, 2, workspace, 2"
        "$mod, 3, workspace, 3"
        "$mod, 4, workspace, 4"
        "$mod, 5, workspace, 5"
        "$mod, 6, workspace, 6"
        "$mod, 7, workspace, 7"
        "$mod, 8, workspace, 8"
        "$mod, 9, workspace, 9"

        # Move active window to workspace (1-9)
        "$mod SHIFT, 1, movetoworkspace, 1"
        "$mod SHIFT, 2, movetoworkspace, 2"
        "$mod SHIFT, 3, movetoworkspace, 3"
        "$mod SHIFT, 4, movetoworkspace, 4"
        "$mod SHIFT, 5, movetoworkspace, 5"
        "$mod SHIFT, 6, movetoworkspace, 6"
        "$mod SHIFT, 7, movetoworkspace, 7"
        "$mod SHIFT, 8, movetoworkspace, 8"
        "$mod SHIFT, 9, movetoworkspace, 9"

        # Workspace scroll
        "$mod, mouse_down, workspace, e+1"
        "$mod, mouse_up, workspace, e-1"

        # Screenshots (grim + slurp to clipboard)
        ", Print, exec, grim -g \"$(slurp)\" - | wl-copy"
        "SHIFT, Print, exec, grim - | wl-copy"
      ];

      # Mouse window moving/resizing
      bindm = [
        "$mod, mouse:272, movewindow"
        "$mod, mouse:273, resizewindow"
      ];

      # Hardware media keys (volume & brightness)
      binde = [
        ", XF86AudioRaiseVolume, exec, wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+"
        ", XF86AudioLowerVolume, exec, wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-"
        ", XF86MonBrightnessUp, exec, brightnessctl set 5%+"
        ", XF86MonBrightnessDown, exec, brightnessctl set 5%-"
      ];

      bindl = [
        ", XF86AudioMute, exec, wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"
        ", XF86AudioMicMute, exec, wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"
      ];

      # --- Window rules ----------------------------------------------------
      windowrulev2 = [
        "suppressevent maximize, class:.*"
        "float, class:^(pavucontrol)$"
        "float, class:^(nm-connection-editor)$"
      ];
    };
  };
}
