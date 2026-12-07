# ISOLinear — operator environment (Home Manager).
#
# Phase 1 keeps this intentionally minimal: shell, git, and the persistence
# declarations for the user's durable dotfiles. Neovim, Quickshell, and the
# agent tooling land in later phases.
{
  config,
  lib,
  osConfig ? null,
  pkgs,
  ...
}:
let
  userName = if osConfig != null then (osConfig.isolinear.user.name or "iso") else "iso";
  userDesc =
    if osConfig != null then
      (osConfig.isolinear.user.description or "ISOLinear Operator")
    else
      "ISOLinear Operator";
in
{
  imports = [
    ./desktop
  ];

  home.username = userName;
  home.homeDirectory = "/home/${userName}";

  home.packages = with pkgs; [
    jq
    ripgrep
  ];

  programs.bash = {
    enable = true;
    historySize = 100000;
    historyFileSize = 100000;
    initExtra = ''
      # ISOLinear Layer 5: Ambient Shell Failure Telemetry Hook
      # Automatically records failed interactive terminal commands (exit != 0, excluding 130 SIGINT)
      # into Universal Memory (`timeline.db`) unless ISOLINEAR_NO_RECORD=1 is set.
      __isolinear_last_hist_num=""
      __isolinear_prompt_hook() {
        local exit_code=$?
        if [ "$exit_code" -ne 0 ] && [ "$exit_code" -ne 130 ] && [ "''${ISOLINEAR_NO_RECORD:-0}" != "1" ]; then
          local hist_entry
          hist_entry=$(HISTTIMEFORMAT="" history 1)
          local hist_num
          hist_num=$(printf '%s' "$hist_entry" | awk '{print $1}')
          if [ -n "$hist_num" ] && [ "$hist_num" != "$__isolinear_last_hist_num" ]; then
            __isolinear_last_hist_num="$hist_num"
            local last_cmd
            last_cmd=$(printf '%s' "$hist_entry" | sed 's/^[[:space:]]*[0-9]*[[:space:]]*//')
            if [ -n "$last_cmd" ] && command -v isolinear-agent >/dev/null 2>&1; then
              local stderr_excerpt=""
              if [ -n "''${KITTY_LISTEN_ON:-}" ] && command -v kitten >/dev/null 2>&1; then
                stderr_excerpt=$(kitten @ get-text --extent=last_cmd_output 2>/dev/null | tail -c 2048 || true)
              fi
              if [ -n "$stderr_excerpt" ]; then
                (isolinear-agent record-shell-failure --command "$last_cmd" --exit-code "$exit_code" --cwd "$PWD" --stderr-excerpt "$stderr_excerpt" --quiet >/dev/null 2>&1 &)
              else
                (isolinear-agent record-shell-failure --command "$last_cmd" --exit-code "$exit_code" --cwd "$PWD" --quiet >/dev/null 2>&1 &)
              fi
            fi
          fi
        fi
        return "$exit_code"
      }
      if [[ ";''${PROMPT_COMMAND:-};" != *";__isolinear_prompt_hook;"* ]]; then
        PROMPT_COMMAND="__isolinear_prompt_hook''${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
      fi
    '';
  };

  programs.git = {
    enable = true;
    settings = {
      user = {
        name = userDesc;
        email = "${userName}@isolinear.local";
      };
      init.defaultBranch = "main";
      pull.rebase = true;
    };
  };
}
