# ISOLinear — operator environment (Home Manager).
#
# Phase 1 keeps this intentionally minimal: shell, git, and the persistence
# declarations for the user's durable dotfiles. Neovim, Quickshell, and the
# agent tooling land in later phases.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  imports = [
    ./desktop
  ];

  home.username = "iso";
  home.homeDirectory = "/home/iso";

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
        name = "ISOLinear Operator";
        email = "iso@isolinear.local";
      };
      init.defaultBranch = "main";
      pull.rebase = true;
    };
  };
}
