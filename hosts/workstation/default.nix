# ISOLinear — primary target hardware configuration.
#
# This is the bare-metal workstation host: immutable core + disko disk layout
# + Home Manager. Phase 2 (Hyprland) and later layers get added here as
# modules.
{
  config,
  lib,
  inputs,
  ...
}:
{
  imports = [
    ../../modules/core
    ../../modules/desktop
    ../../modules/hardware
    ../../modules/sensor-array
    ../../modules/holodeck
    ../../modules/adaptive
    ../../home
  ];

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
          # Never bind bare /tmp into the sandbox (would override --tmpfs /tmp and expose host sockets);
          # pass explicit project subdirectories via --workspace instead.
          allowedDirectories = [ ];
        };
      };
    };
  };

  networking.hostName = "workstation";

  # The disk layout (../../disko.nix) is applied with a concrete device in
  # flake.nix's nixosConfigurations.workstation, not imported here: importing
  # the parameterized function as a module would demand a `disk` module
  # argument and break config.disko.* evaluation.
  #
  # On real hardware, run `nixos-generate-config` and import the generated
  # ./hardware-configuration.nix here; it carries the host's initrd storage
  # modules (nvme/ahci/etc.), fileSystems and kernel modules. Until then,
  # include virtio storage drivers so the QEMU install target (and
  # virtio-based VM deployments) can boot — verified by the Phase 1
  # QEMU install test:
  # imports = [ ./hardware-configuration.nix ];
  boot.initrd.availableKernelModules = [
    # Standard storage controllers for bare metal:
    "nvme"
    "ahci"
    "xhci_pci"
    "usb_storage"
    "sd_mod"
    # VirtIO drivers for QEMU / MicroVMs:
    "virtio_blk"
    "virtio_pci"
    "virtio_scsi"
    "virtio_net"
    "virtio_gpu"
  ];

  # QEMU / KVM virtualization specialisation.
  # Selectable from the bootloader menu for virtualized environments.
  # Addresses virtualized display quirks under QEMU virtio-vga / OVMF GOP:
  # 1. simpledrm claims /dev/dri/card0 ahead of virtio_gpu in QEMU; blacklisting
  #    simpledrm's initcall allows virtio_gpu to claim card0. On bare metal,
  #    simpledrm is preserved for the early initrd console and LUKS passphrase prompt.
  # 2. virtio_gpu lacks DRM modifier support in Aquamarine, requiring AQ_NO_MODIFIERS=1.
  specialisation.vm.configuration = {
    boot.kernelParams = [ "initcall_blacklist=simpledrm_platform_driver_init" ];
    environment.sessionVariables = {
      AQ_NO_MODIFIERS = "1";
    };
  };

  virtualisation.vmVariant.virtualisation = {
    memorySize = 4096;
    cores = 2;
  };
}
