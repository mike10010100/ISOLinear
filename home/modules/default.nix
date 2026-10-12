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
