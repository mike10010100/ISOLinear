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
let
  userName = config.isolinear.user.name or "iso";
  userDesc = config.isolinear.user.description or "ISOLinear Operator";
in
{
  imports = [
    ./impermanence.nix
    ../isolinear.nix
  ];

  # --- Bootloader & generational timeline (the "Linearity" pillar) ----------
  boot.loader.systemd-boot.enable = true;
  boot.loader.efi.canTouchEfiVariables = true;
  boot.loader.timeout = lib.mkDefault 5;
  # Keep a safe history of immutable generations without exhausting the 2GB ESP.
  boot.loader.systemd-boot.configurationLimit = 10;

  boot.kernelPackages = lib.mkDefault pkgs.linuxPackages_latest;
  boot.tmp.cleanOnBoot = true;

  # ISOLinear does not use ZFS (Btrfs on LUKS2). Set NixOS 26.11's recommended
  # value explicitly to silence the evaluation warning about the legacy default.
  boot.zfs.forceImportRoot = false;

  # Mirror the console to the serial port so headless agents (and CI/QEMU)
  # can drive the machine while ensuring the primary active console (/dev/console)
  # remains tty0 (the physical/virtual display). In the Linux kernel, the LAST
  # console= argument becomes /dev/console and receives interactive initrd
  # prompts (such as the LUKS passphrase). Listing tty0 last ensures the prompt
  # Listing tty0 last ensures the prompt is visible on the screen, while ttyS0
  # still receives kernel logs and spawns serial-getty@ttyS0.
  # Note: QEMU/KVM guests blacklist simpledrm via specialisation.vm / .#vm so
  # virtio_gpu claims /dev/dri/card0, while bare metal preserves simpledrm for
  # early initrd LUKS passphrase entry.
  boot.kernelParams = [
    "console=ttyS0,115200"
    "console=tty0"
  ];

  # --- Nix daemon ----------------------------------------------------------
  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    auto-optimise-store = true;
    sandbox = true;
    # Keep trusted-users restricted to root (trusted-users is root-equivalent on NixOS);
    # @wheel operators use the daemon through allowed-users without bypassing build sandboxing.
    trusted-users = lib.mkForce [
      "root"
    ];
    allowed-users = [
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

  # --- Memory pressure relief (root is an ephemeral btrfs subvolume, so
  # swap complements zram for spiky workloads) ----------------------------
  zramSwap = {
    enable = true;
    algorithm = "zstd";
  };

  # --- Networking & Bluetooth (Sensor Array: NetworkManager + BlueZ) -------
  networking.networkmanager.enable = true;
  networking.hostName = lib.mkDefault "isolinear";
  networking.firewall.enable = true;
  hardware.bluetooth = {
    enable = true;
    powerOnBoot = true;
  };

  # --- Audio & media (Sensor Array: PipeWire) ------------------------------
  security.rtkit.enable = true;
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = true;
    pulse.enable = true;
    jack.enable = true;
  };

  # --- Power & thermal (Sensor Array: UPower over D-Bus) -------------------
  services.upower.enable = true;

  # --- Locale --------------------------------------------------------------
  time.timeZone = lib.mkDefault "UTC";
  i18n.defaultLocale = "en_US.UTF-8";
  console.keyMap = "us";

  # --- Primary operator ----------------------------------------------------
  # NOTE on passwords + ephemeral root: /etc is wiped on every boot and
  # mutableUsers = false, so `passwd` changes cannot survive a reboot and
  # activation re-applies this value each boot. With initialPassword the
  # password would be unchangeable (and stored in world-readable source).
  # Instead, the hash lives on the durable /persist volume and is edited by
  # writing a new hash (mkpasswd) to that file.
  #
  # To avoid first-boot lockouts if /persist/secrets/iso-password.hash was not
  # provisioned during installation, the activation script below generates a secure
  # random initial password if the file does not already exist.
  system.activationScripts."${userName}-password-bootstrap" = {
    deps = [ "specialfs" ];
    text = ''
      if [ ! -f /persist/secrets/${userName}-password.hash ]; then
        mkdir -p /persist/secrets
        chmod 700 /persist/secrets
        RANDOM_PW=$(head -c 16 /dev/urandom | base64 | tr -dc 'a-zA-Z0-9' | head -c 16)
        ${pkgs.openssl}/bin/openssl passwd -6 "$RANDOM_PW" > /persist/secrets/${userName}-password.hash
        chmod 600 /persist/secrets/${userName}-password.hash
        echo "=================================================================" >&2
        echo "GENERATED INITIAL OPERATOR PASSWORD: $RANDOM_PW" >&2
        echo "Hash written to /persist/secrets/${userName}-password.hash (plaintext not persisted)" >&2
        echo "=================================================================" >&2
      fi
    '';
  };
  system.activationScripts.users.deps = [ "${userName}-password-bootstrap" ];

  users.mutableUsers = false;
  users.users.${userName} = {
    isNormalUser = true;
    description = userDesc;
    extraGroups = [
      "wheel"
      "networkmanager"
      "audio"
      "video"
    ];
    hashedPasswordFile = "/persist/secrets/${userName}-password.hash";
  };
  security.sudo.wheelNeedsPassword = true;

  # --- Remote install / administration -------------------------------------
  services.openssh = {
    enable = true;
    openFirewall = true;
    settings = {
      PermitRootLogin = "no";
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
    };
  };

  # --- Git safe directories for root/pkexec NixOS flake rebuilds -----------
  # When `pkexec nixos-rebuild switch --flake /home/iso/git/ISOLinear#...`
  # runs as root against an operator-owned checkout, Nix's libgit2 requires
  # matching `safe.directory` entries in /etc/gitconfig (otherwise error 7).
  programs.git = {
    enable = true;
    config = {
      safe.directory = [
        "/home/${userName}/git/ISOLinear"
        "/home/${userName}/projects/ISOLinear"
        "/home/${userName}/workspace/ISOLinear"
        "/etc/isolinear"
        "/etc/nixos"
      ];
    };
  };

  # --- Baseline toolchain --------------------------------------------------
  environment.systemPackages = with pkgs; [
    curl
    git
    htop
    jq
    python3
    ripgrep
    vim
    wget
  ];

  # --- Release compatibility ----------------------------------------------
  # Bump only deliberately; controls stateful migrations.
  system.stateVersion = "26.05";
}
