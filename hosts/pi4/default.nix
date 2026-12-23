# ISOLinear — Raspberry Pi 4 (4 GB RAM, aarch64-linux) "Bridge Console" target (Phase 5).
#
# Tailored for bare-metal Raspberry Pi 4 Model B deployments:
# - Uses the RPi4 kernel + generic extlinux boot for microSD / USB SSD roots (`NIXOS_SD`).
# - Tuned for 4 GB RAM: zstd zramSwap (50%), bounded local Nix build jobs, and
#   `nix.distributedBuilds = true` so heavy builds can offload to an x86_64/aarch64 builder.
# - Runs the full Ship's Computer stack (Hyprland, Quickshell HUD, Dynamic QML Canvas,
#   Sensor Array, Holodeck, Isolinear Chips, and Agent Bridge) backed by remote/API LLMs
#   (Anthropic, Gemini, OpenAI, or a LAN Ollama host) instead of local 7B weights.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  userName = config.isolinear.user.name or "iso";
  userDesc = config.isolinear.user.description or "ISOLinear Bridge Operator";
in
{
  imports = [
    ../../modules/isolinear.nix
    ../../modules/desktop
    ../../modules/hardware
    ../../modules/adaptive
    ../../home
  ];

  # --- ISOLinear Ship's Computer stack tuned for 4 GB Pi 4 ----------------
  isolinear = {
    enable = true;
    services.sensor-array.enable = true;
    services.agent-bridge = {
      enable = true;
      # Remote/API LLM by default so the 4 GB Pi 4 stays snappy and responsive.
      # Export ANTHROPIC_API_KEY (or switch provider to "gemini", "openai", or LAN "ollama").
      llm = {
        provider = lib.mkDefault "anthropic";
        endpoint = lib.mkDefault "https://api.anthropic.com";
        model = lib.mkDefault "claude-sonnet-4-20250514";
        heuristicFallback = true;
      };
      # Keep local whisper weights disabled by default on 4 GB RAM; flip to true if using a USB mic.
      speech = {
        enable = lib.mkDefault false;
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

  # --- Raspberry Pi 4 Boot, Firmware & VC4/V3D KMS ------------------------
  networking.hostName = lib.mkDefault "pi4-bridge";

  boot = {
    loader = {
      grub.enable = false;
      systemd-boot.enable = false;
      generic-extlinux-compatible.enable = true;
    };
    # Upstream mainline ARM64 kernel (supports Pi 4 VC4/V3D DRM KMS, Wi-Fi, BT, and extlinux).
    # For vendor-specific Raspberry Pi overlays, import nixos-hardware's raspberry-pi-4 module.
    kernelPackages = lib.mkDefault pkgs.linuxPackages;
    # Allocate 256M CMA for smooth Wayland/Hyprland/Quickshell GPU surfaces on VC4/V3D.
    kernelParams = [
      "console=ttyS1,115200n8"
      "console=tty0"
      "cma=256M"
    ];
    tmp.cleanOnBoot = true;
    zfs.forceImportRoot = false;
  };

  hardware = {
    enableRedistributableFirmware = true;
    bluetooth = {
      enable = true;
      powerOnBoot = true;
    };
  };

  # Standard NixOS aarch64 SD/SSD root filesystem label (override in local hardware config if needed)
  fileSystems."/" = {
    device = lib.mkDefault "/dev/disk/by-label/NIXOS_SD";
    fsType = lib.mkDefault "ext4";
    options = [ "noatime" ];
  };

  # --- 4 GB RAM Tuning & Remote Builder Readiness -------------------------
  zramSwap = {
    enable = true;
    algorithm = "zstd";
    memoryPercent = 50;
  };

  nix = {
    distributedBuilds = true;
    settings = {
      experimental-features = [
        "nix-command"
        "flakes"
      ];
      auto-optimise-store = true;
      sandbox = true;
      max-jobs = lib.mkDefault 2;
      cores = lib.mkDefault 2;
      trusted-users = lib.mkForce [ "root" ];
      allowed-users = [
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

  # Wayland cursor fallback for Raspberry Pi VC4 KMS
  environment.sessionVariables = {
    WLR_NO_HARDWARE_CURSORS = "1";
  };

  # Boot straight into Hyprland + Quickshell Ambient HUD on HDMI for turnkey Bridge Console UX
  services.greetd.settings.initial_session = {
    command = "${pkgs.uwsm}/bin/uwsm start -e -D Hyprland hyprland.desktop";
    user = userName;
  };

  # --- Networking, PipeWire (64-bit ARM), UPower, SSH ---------------------
  networking.networkmanager.enable = true;
  networking.firewall.enable = true;

  security.rtkit.enable = true;
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = false;
    pulse.enable = true;
    jack.enable = true;
  };

  services.upower.enable = true;

  services.openssh = {
    enable = true;
    openFirewall = true;
    settings = {
      PermitRootLogin = "no";
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
    };
  };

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
      "dialout"
      "ydotool"
    ];
    # Change on first login with `passwd` or set `openssh.authorizedKeys.keys` in modules/adaptive/
    initialPassword = lib.mkDefault "isolinear";
  };
  security.sudo.wheelNeedsPassword = true;

  environment.systemPackages = with pkgs; [
    curl
    git
    htop
    jq
    libraspberrypi
    ripgrep
    vim
    wget
  ];

  system.stateVersion = "26.05";
}
