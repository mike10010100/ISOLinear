# ISOLinear — Turnkey UEFI Persistent KVM / Libvirt QCOW2 Appliance Image (v1.5.0).
#
# Builds a ready-to-boot, persistent UEFI GPT QCOW2 disk image (`nix build .#vm-image`)
# for libvirt, virt-manager, Proxmox, or QEMU without requiring an interactive installer ISO.
#
# Features:
# - Persistent ext4 root (`LABEL=nixos`) with automatic partition expansion on boot
#   (`boot.growPartition = true` + `autoResize = true`) — resize the qcow2 to 32G+ freely.
# - `systemd-boot` EFI boot (`LABEL=ESP`), VirtIO GPU/storage/network drivers, and
#   `services.qemuGuest.enable = true` so `virsh domifaddr --source agent` reports the LAN IP.
# - Auto-login graphical Hyprland + Quickshell Ambient HUD desktop (`iso` / `isolinear`),
#   52-tool Sensor Array, Interactive Barkley HMI, Offline Voice/TTS, Holodeck, and Starter Chips.
{
  config,
  lib,
  pkgs,
  modulesPath,
  ...
}:
let
  userName = config.isolinear.user.name or "iso";
  userDesc = config.isolinear.user.description or "ISOLinear Operator";
in
{
  imports = [
    "${modulesPath}/virtualisation/disk-image.nix"
    "${modulesPath}/profiles/qemu-guest.nix"
    ../../modules/isolinear.nix
    ../../modules/desktop
    ../../modules/hardware
    ../../modules/adaptive
    ../../home
  ];

  # --- UEFI QCOW2 Disk Image Parameters -----------------------------------
  image = {
    format = lib.mkDefault "qcow2";
    efiSupport = lib.mkDefault true;
    baseName = lib.mkDefault "isolinear-vm";
  };

  virtualisation.diskSize = lib.mkDefault "auto";
  boot.growPartition = lib.mkDefault true;

  # --- Full ISOLinear Ship's Computer Stack -------------------------------
  isolinear = {
    enable = true;
    services.sensor-array.enable = true;
    services.agent-bridge = {
      enable = true;
      speech = {
        enable = true;
        ttsEnable = lib.mkDefault true;
      };
    };
    hardware = {
      gpu = "auto";
      suspend.enable = false;
    };
    programs.holodeck = {
      enable = true;
      profiles = {
        default = {
          network = false;
          timeoutSecs = 120;
          allowedDirectories = [ ];
        };
        dev = {
          network = true;
          timeoutSecs = 300;
          allowedDirectories = [ ];
        };
      };
    };
  };

  # --- Boot, VirtIO Wayland Smoothness & QEMU Guest Agent -----------------
  networking.hostName = lib.mkDefault "isolinear-vm";
  networking.networkmanager.enable = true;
  networking.firewall.enable = true;

  boot = {
    kernelParams = [
      "console=tty0"
      "console=ttyS0,115200"
      "initcall_blacklist=simpledrm_platform_driver_init"
    ];
    initrd.availableKernelModules = [
      "virtio_blk"
      "virtio_pci"
      "virtio_scsi"
      "virtio_net"
      "virtio_gpu"
    ];
    tmp.cleanOnBoot = true;
    zfs.forceImportRoot = false;
  };

  environment.sessionVariables = {
    AQ_NO_MODIFIERS = "1";
  };

  services.qemuGuest.enable = true;

  # Boot straight into Hyprland + Quickshell Ambient HUD on VNC/SPICE displays
  services.greetd.settings.initial_session = {
    command = "${pkgs.uwsm}/bin/uwsm start -e -D Hyprland hyprland.desktop";
    user = userName;
  };

  # --- Audio (PipeWire) & Power Telemetry ---------------------------------
  security.rtkit.enable = true;
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = true;
    pulse.enable = true;
    jack.enable = true;
  };
  services.upower.enable = true;

  # --- Remote Access (SSH + VirtIO Guest Agent) ---------------------------
  services.openssh = {
    enable = true;
    openFirewall = true;
    settings = {
      PermitRootLogin = lib.mkDefault "no";
      PasswordAuthentication = lib.mkDefault true;
      KbdInteractiveAuthentication = lib.mkDefault false;
    };
  };

  # --- Nix Flakes & Self-Modifying Safe Git Ownership ---------------------
  nix = {
    settings = {
      experimental-features = [
        "nix-command"
        "flakes"
      ];
      auto-optimise-store = true;
      sandbox = true;
      trusted-users = [
        "root"
        "@wheel"
      ];
      warn-dirty = false;
    };
    gc = {
      automatic = true;
      dates = "weekly";
      options = "--delete-older-than 14d";
    };
  };

  nixpkgs.config.allowUnfree = true;

  environment.etc."gitconfig".text = ''
    [safe]
      directory = /home/${userName}/git/ISOLinear
      directory = /etc/nixos
  '';

  # --- Locale & Operator Account ------------------------------------------
  time.timeZone = lib.mkDefault "UTC";
  i18n.defaultLocale = "en_US.UTF-8";
  console.keyMap = "us";

  systemd.tmpfiles.rules = [
    "d /var/lib/isolinear 0750 ${userName} users -"
    "z /var/lib/isolinear 0750 ${userName} users -"
  ];

  users.users.${userName} = {
    isNormalUser = true;
    description = userDesc;
    extraGroups = [
      "wheel"
      "networkmanager"
      "audio"
      "video"
      "ydotool"
    ];
    # Change on first login with `passwd` or authorize SSH keys in modules/adaptive/
    initialPassword = lib.mkDefault "isolinear";
  };
  security.sudo.wheelNeedsPassword = true;

  environment.systemPackages = with pkgs; [
    curl
    git
    htop
    jq
    ripgrep
    vim
    wget
  ];

  system.stateVersion = "26.05";
}
