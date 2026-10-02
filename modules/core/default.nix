# ISOLinear — immutable core.
#
# This module defines the non-negotiably declarative base of the system:
# bootloader + generational history, the Nix daemon policy, networking and
# audio prerequisites the Sensor Array depends on, and the primary user.
#
# The ephemeral root and durable subvolumes are provided by ../../disko.nix;
# which directories survive a reboot is declared in ./impermanence.nix.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  imports = [
    ./impermanence.nix
  ];

  # --- Bootloader & generational timeline (the "Linearity" pillar) ----------
  boot.loader.systemd-boot.enable = true;
  boot.loader.efi.canTouchEfiVariables = true;
  # Keep a deep history of immutable generations; rollback is a reboot away.
  boot.loader.systemd-boot.configurationLimit = 50;

  boot.kernelPackages = lib.mkDefault pkgs.linuxPackages_latest;
  boot.tmp.cleanOnBoot = true;

  # --- Nix daemon ----------------------------------------------------------
  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    auto-optimise-store = true;
    trusted-users = [
      "root"
      "@wheel"
    ];
    # Deterministic, reproducible evaluation for an agent-native system.
    warn-dirty = false;
  };

  nix.gc = {
    automatic = true;
    dates = "weekly";
    options = "--delete-older-than 14d";
  };

  nixpkgs.config.allowUnfree = true;

  # --- Memory pressure relief (root is tmpfs, so swap matters) -------------
  zramSwap = {
    enable = true;
    algorithm = "zstd";
  };

  # --- Networking (Sensor Array: NetworkManager over D-Bus) ----------------
  networking.networkmanager.enable = true;
  networking.hostName = lib.mkDefault "isolinear";
  networking.firewall.enable = true;

  # --- Audio & media (Sensor Array: PipeWire) ------------------------------
  security.rtkit.enable = true;
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = true;
    pulse.enable = true;
    jack.enable = true;
  };

  # --- Locale --------------------------------------------------------------
  time.timeZone = lib.mkDefault "UTC";
  i18n.defaultLocale = "en_US.UTF-8";
  console.keyMap = "us";

  # --- Primary operator ----------------------------------------------------
  users.mutableUsers = false;
  users.users.iso = {
    isNormalUser = true;
    description = "ISOLinear operator";
    extraGroups = [
      "wheel"
      "networkmanager"
      "audio"
      "video"
    ];
    # Replace with `initialHashedPassword` after first login, or provision an
    # SSH key for unattended installs (nixos-anywhere).
    initialPassword = "changeme";
  };
  security.sudo.wheelNeedsPassword = true;

  # --- Remote install / administration -------------------------------------
  services.openssh = {
    enable = true;
    settings = {
      PermitRootLogin = "no";
      PasswordAuthentication = true;
    };
  };

  # --- Baseline toolchain --------------------------------------------------
  environment.systemPackages = with pkgs; [
    curl
    git
    htop
    jq
    ripgrep
    vim
    wget
  ];

  # --- Release compatibility ----------------------------------------------
  # Bump only deliberately; controls stateful migrations.
  system.stateVersion = "26.05";
}
