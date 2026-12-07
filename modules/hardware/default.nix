# ISOLinear — Declarative Bare-Metal Hardware Profiles (Phase 5).
#
# Provides single-knob hardware profiles so bare-metal workstations, laptops,
# and ARM consoles configure GPU acceleration (Intel / AMD / Nvidia / auto),
# CUPS + Avahi printing, and sleep/suspend behavior declaratively.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.isolinear.hardware;
  isX86 = pkgs.stdenv.hostPlatform.isx86_64;
in
{
  options.isolinear.hardware = {
    gpu = lib.mkOption {
      type = lib.types.enum [
        "auto"
        "intel"
        "amd"
        "nvidia"
      ];
      default = "auto";
      description = ''
        GPU driver profile:
        - "auto": standard open-source Mesa / DRM KMS drivers (works for Intel, AMD, VirtIO, and Raspberry Pi VC4/V3D).
        - "intel": adds Intel VA-API / Media Driver & oneVPL GPU runtime packages.
        - "amd": enables AMD RADV / Mesa open-source stack and early amdgpu KMS.
        - "nvidia": configures proprietary/open-kernel Nvidia DRM modesetting and Wayland environment variables.
      '';
    };

    printing.enable = lib.mkEnableOption "CUPS printing and Avahi network printer discovery";

    suspend.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Whether system sleep, suspend, and hibernate targets are enabled.";
    };
  };

  config = lib.mkMerge [
    {
      hardware.enableRedistributableFirmware = lib.mkDefault true;
      hardware.graphics = {
        enable = lib.mkDefault true;
        enable32Bit = lib.mkDefault isX86;
      };
    }

    (lib.mkIf (cfg.gpu == "intel" && isX86) {
      hardware.graphics.extraPackages = with pkgs; [
        intel-media-driver
        vpl-gpu-rt
      ];
      environment.sessionVariables = {
        LIBVA_DRIVER_NAME = "iHD";
      };
    })

    (lib.mkIf (cfg.gpu == "amd") {
      boot.initrd.kernelModules = [ "amdgpu" ];
      services.xserver.videoDrivers = [ "amdgpu" ];
    })

    (lib.mkIf (cfg.gpu == "nvidia") {
      services.xserver.videoDrivers = [ "nvidia" ];
      hardware.nvidia = {
        modesetting.enable = true;
        open = lib.mkDefault true;
        powerManagement.enable = lib.mkDefault false;
        nvidiaSettings = true;
      };
      environment.sessionVariables = {
        GBM_BACKEND = "nvidia-drm";
        __GLX_VENDOR_LIBRARY_NAME = "nvidia";
        NVD_BACKEND = "direct";
      };
    })

    (lib.mkIf cfg.printing.enable {
      services.printing.enable = true;
      services.avahi = {
        enable = true;
        nssmdns4 = true;
        openFirewall = true;
      };
    })

    (lib.mkIf (!cfg.suspend.enable) {
      systemd.targets.sleep.enable = false;
      systemd.targets.suspend.enable = false;
      systemd.targets.hibernate.enable = false;
      systemd.targets.hybrid-sleep.enable = false;
    })
  ];
}
