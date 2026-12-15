# ISOLinear — Hyprland compositor configuration (Phase 2).
#
# Provides the Wayland-native dynamic tiling environment, high-contrast
# window borders, responsive animations, and ergonomic keybindings.
# Exposes JSON-RPC over Wayland IPC (`hyprctl -j`) for agent orchestration.
#
# This uses Home Manager's native Lua schema (configType = "lua", the default
# on stateVersion >= 26.05). Each settings attribute below maps to one
# `hl.<name>(...)` call; `_var` declares a Lua local, `_args` a multi-argument
# call, and `lib.generators.mkLuaInline` splices raw Lua (e.g. dispatchers).
#
# Keybindings are generated as raw Lua because `hl.bind` needs a key string, a
# dispatcher expression, and an optional options table -- a shape the generic
# attrset -> call mapping cannot express.
# See https://wiki.hypr.land/Configuring/Start/
{
  config,
  lib,
  pkgs,
  ...
}:
let
  mod = "SUPER";

  # A single keybinding as a settings value. Home Manager renders each `bind`
  # list element as `hl.bind(<args>)`, so this emits the argument list only
  # (`_args`), never a full `hl.bind(...)` call (that would double-wrap).
  # `dispatcher` is raw Lua, e.g. "hl.dsp.window.close()".
  bind =
    {
      keys,
      dispatcher,
      opts ? { },
    }:
    {
      _args = [
        keys
        (lib.generators.mkLuaInline dispatcher)
      ]
      ++ lib.optional (opts != { }) opts;
    };

  # A binding whose keys are prefixed with the main modifier.
  modBind =
    {
      key,
      dispatcher,
      opts ? { },
    }:
    bind {
      keys = "${mod} + ${key}";
      inherit dispatcher opts;
    };
in
{
  wayland.windowManager.hyprland = {
    enable = true;
    # Modern Lua config (default for stateVersion >= 26.05); pin explicitly so
    # the format is stable regardless of stateVersion.
    configType = "lua";

    # UWSM manages the systemd session lifecycle, environment export, and
    # XDG autostart applications. Disabling Home Manager's hyprland-session.target
    # prevents duplicate/conflicting target teardown.
    systemd.enable = false;

    extraConfig = ''
      hl.on("hyprland.start", function()
        hl.exec_cmd("${pkgs.uwsm}/bin/uwsm finalize")
      end)
    '';

    settings = {
      # --- Variables -------------------------------------------------------
      mod = {
        _var = mod;
      };
      terminal = {
        _var = "kitty";
      };

      # --- Monitor layout --------------------------------------------------
      monitor = [
        {
          output = "Virtual-1";
          mode = "1920x1080@60";
          position = "auto";
          scale = 1;
        }
        {
          output = "";
          mode = "preferred";
          position = "auto";
          scale = "auto";
        }
      ];

      # --- General aesthetics & layout ------------------------------------
      config = {
        general = {
          gaps_in = 4;
          gaps_out = 8;
          border_size = 2;
          # Isolinear dual cyan-teal gradient border for active windows
          col = {
            active_border = {
              colors = [
                "rgb(00e5ff)"
                "rgb(00b4d8)"
              ];
              angle = 45;
            };
            inactive_border = "rgb(1c2132)";
          };
          layout = "dwindle";
          allow_tearing = false;
        };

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

        animations = {
          enabled = true;
        };

        dwindle = {
          preserve_split = true;
        };

        misc = {
          disable_hyprland_logo = true;
          disable_splash_rendering = true;
          background_color = "rgb(06070a)";
        };

        input = {
          kb_layout = "us";
          follow_mouse = 1;
          sensitivity = 0;
          touchpad = {
            natural_scroll = true;
            tap_to_click = true;
          };
        };
      };

      # --- Diegetic animations --------------------------------------------
      # Swift, snappy physics tuned for sub-second developer responsiveness
      curve = [
        {
          _args = [
            "isolinear"
            {
              type = "bezier";
              points = [
                [
                  0.05
                  0.9
                ]
                [
                  0.1
                  1.05
                ]
              ];
            }
          ];
        }
      ];

      animation = [
        {
          leaf = "windows";
          enabled = true;
          speed = 3;
          bezier = "isolinear";
        }
        {
          leaf = "windowsOut";
          enabled = true;
          speed = 3;
          bezier = "default";
          style = "popin 80%";
        }
        {
          leaf = "border";
          enabled = true;
          speed = 4;
          bezier = "default";
        }
        {
          leaf = "fade";
          enabled = true;
          speed = 3;
          bezier = "default";
        }
        {
          leaf = "workspaces";
          enabled = true;
          speed = 3;
          bezier = "isolinear";
        }
      ];

      # --- Keybindings -----------------------------------------------------
      bind = [
        # Primary actions
        (modBind {
          key = "Return";
          dispatcher = "hl.dsp.exec_cmd(terminal)";
        })
        (modBind {
          key = "Q";
          dispatcher = "hl.dsp.window.close()";
        })
        (modBind {
          key = "M";
          dispatcher = "hl.dsp.exit()";
        })
        (modBind {
          key = "V";
          dispatcher = "hl.dsp.window.float({ action = \"toggle\" })";
        })
        (modBind {
          key = "F";
          dispatcher = "hl.dsp.window.fullscreen({ action = \"toggle\" })";
        })
        (modBind {
          key = "P";
          dispatcher = "hl.dsp.window.pseudo({ action = \"toggle\" })";
        })
        (modBind {
          key = "SHIFT + J";
          dispatcher = "hl.dsp.layout(\"togglesplit\")";
        })

        # Ambient HUD overlay toggle (Phase 5)
        (modBind {
          key = "Space";
          dispatcher = "hl.dsp.exec_cmd(\"${pkgs.quickshell}/bin/quickshell ipc --any-display call hud toggle\")";
        })

        # Ambient voice push-to-talk pipeline
        (modBind {
          key = "C";
          dispatcher = "hl.dsp.exec_cmd(\"isolinear-agent voice\")";
        })

        # Lock session (hyprlock)
        (modBind {
          key = "SHIFT + L";
          dispatcher = "hl.dsp.exec_cmd(\"${pkgs.hyprlock}/bin/hyprlock\")";
        })

        # Focus navigation (arrows & vim keys)
        (modBind {
          key = "left";
          dispatcher = "hl.dsp.focus({ direction = \"left\" })";
        })
        (modBind {
          key = "right";
          dispatcher = "hl.dsp.focus({ direction = \"right\" })";
        })
        (modBind {
          key = "up";
          dispatcher = "hl.dsp.focus({ direction = \"up\" })";
        })
        (modBind {
          key = "down";
          dispatcher = "hl.dsp.focus({ direction = \"down\" })";
        })
        (modBind {
          key = "h";
          dispatcher = "hl.dsp.focus({ direction = \"left\" })";
        })
        (modBind {
          key = "l";
          dispatcher = "hl.dsp.focus({ direction = \"right\" })";
        })
        (modBind {
          key = "k";
          dispatcher = "hl.dsp.focus({ direction = \"up\" })";
        })
        (modBind {
          key = "j";
          dispatcher = "hl.dsp.focus({ direction = \"down\" })";
        })

        # Screenshots (grim + slurp to clipboard)
        (bind {
          keys = "PRINT";
          dispatcher = "hl.dsp.exec_cmd(\"grim -g \\\"$(slurp)\\\" - | wl-copy\")";
        })
        (bind {
          keys = "SHIFT + PRINT";
          dispatcher = "hl.dsp.exec_cmd(\"grim - | wl-copy\")";
        })
      ]
      ++
        # Workspace switching (1-9) and moving windows to workspaces
        (lib.concatMap (
          n:
          let
            k = builtins.toString n;
          in
          [
            (modBind {
              key = k;
              dispatcher = "hl.dsp.focus({ workspace = ${k} })";
            })
            (modBind {
              key = "SHIFT + ${k}";
              dispatcher = "hl.dsp.window.move({ workspace = ${k} })";
            })
          ]
        ) (lib.range 1 9))
      ++ [
        # Workspace scroll
        (modBind {
          key = "mouse_down";
          dispatcher = "hl.dsp.focus({ workspace = \"e+1\" })";
        })
        (modBind {
          key = "mouse_up";
          dispatcher = "hl.dsp.focus({ workspace = \"e-1\" })";
        })

        # Mouse window moving/resizing
        (modBind {
          key = "mouse:272";
          dispatcher = "hl.dsp.window.drag()";
          opts.mouse = true;
        })
        (modBind {
          key = "mouse:273";
          dispatcher = "hl.dsp.window.resize()";
          opts.mouse = true;
        })

        # Hardware media keys (volume & brightness; no modifier)
        (bind {
          keys = "SUPER + SHIFT + Escape";
          dispatcher = "hl.dsp.exec_cmd(\"isolinear-agent input-abort --reason 'Operator SUPER+SHIFT+ESC kill-switch'\")";
        })
        (bind {
          keys = "XF86AudioRaiseVolume";
          dispatcher = "hl.dsp.exec_cmd(\"wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+\")";
          opts.locked = true;
          opts.repeating = true;
        })
        (bind {
          keys = "XF86AudioLowerVolume";
          dispatcher = "hl.dsp.exec_cmd(\"wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-\")";
          opts.locked = true;
          opts.repeating = true;
        })
        (bind {
          keys = "XF86AudioMute";
          dispatcher = "hl.dsp.exec_cmd(\"wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle\")";
          opts.locked = true;
          opts.repeating = true;
        })
        (bind {
          keys = "XF86AudioMicMute";
          dispatcher = "hl.dsp.exec_cmd(\"wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle\")";
          opts.locked = true;
          opts.repeating = true;
        })
        (bind {
          keys = "XF86MonBrightnessUp";
          dispatcher = "hl.dsp.exec_cmd(\"brightnessctl set 5%+\")";
          opts.locked = true;
          opts.repeating = true;
        })
        (bind {
          keys = "XF86MonBrightnessDown";
          dispatcher = "hl.dsp.exec_cmd(\"brightnessctl set 5%-\")";
          opts.locked = true;
          opts.repeating = true;
        })
      ];

      # --- Window rules ----------------------------------------------------
      window_rule = [
        {
          name = "suppress-maximize-events";
          match.class = ".*";
          suppress_event = "maximize";
        }
        {
          name = "float-pavucontrol";
          match.class = "^(pavucontrol)$";
          float = true;
        }
        {
          name = "float-nm-connection-editor";
          match.class = "^(nm-connection-editor)$";
          float = true;
        }
      ];
    };
  };
}
