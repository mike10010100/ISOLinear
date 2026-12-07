# ISOLinear — Kitty terminal configuration (Phase 2).
#
# GPU-accelerated Wayland terminal configured with JetBrains Mono and
# the ISOLinear sci-fi dark palette.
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
  programs.kitty = {
    enable = true;
    font = {
      name = theme.fonts.mono;
      size = theme.fonts.size.terminal;
    };
    settings = {
      # Visuals & padding
      window_padding_width = 10;
      background_opacity = "0.95";
      dynamic_background_opacity = true;
      confirm_os_window_close = 0;
      enable_audio_bell = false;

      # Local Unix-socket remote control for Layer 5 failure scrollback capture
      allow_remote_control = "socket-only";
      listen_on = "unix:/tmp/kitty-isolinear";

      # Cursor
      cursor = theme.colors.accent;
      cursor_text_color = theme.colors.bg;
      cursor_shape = "beam";
      cursor_blink_interval = "0.5";

      # Palette
      background = theme.colors.bg;
      foreground = theme.colors.fg;
      selection_background = theme.colors.surfaceHover;
      selection_foreground = theme.colors.fg;

      # Black
      color0 = theme.colors.bgDark;
      color8 = theme.colors.surfaceBorder;

      # Red
      color1 = theme.colors.red;
      color9 = "#ff6e6e";

      # Green
      color2 = theme.colors.green;
      color10 = "#56d364";

      # Yellow / Amber
      color3 = theme.colors.amber;
      color11 = "#e3b341";

      # Blue / Warp Teal
      color4 = theme.colors.accentAlt;
      color12 = "#388bfd";

      # Magenta / Violet
      color5 = theme.colors.purple;
      color13 = "#bc8cff";

      # Cyan / Isolinear
      color6 = theme.colors.accent;
      color14 = "#79c0ff";

      # White
      color7 = theme.colors.fg;
      color15 = "#ffffff";
    };
  };
}
