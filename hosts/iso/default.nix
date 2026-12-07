# ISOLinear — bootable installer image.
#
# A minimal live environment whose only job is to lay down a workstation using
# the declarative disk layout. It deliberately does NOT import modules/core:
# there is no cryptroot in the live environment and no ephemeral root to wipe.
#
# Build:
#   nix build .#iso
# Then write to USB:
#   dd if=result/iso/*.iso of=/dev/sdX bs=4M status=progress oflag=sync
{
  config,
  lib,
  pkgs,
  modulesPath,
  inputs,
  ...
}:
let
  userName = config.isolinear.user.name or "iso";
  isolinearInstall = pkgs.writeShellApplication {
    name = "isolinear-install";
    runtimeInputs = with pkgs; [
      coreutils
      disko
      git
      openssl
      util-linux
    ];
    text = builtins.readFile ../../scripts/install-isolinear.sh;
  };
in
{
  imports = [
    "${modulesPath}/installer/cd-dvd/installation-cd-minimal.nix"
    ../../modules/isolinear.nix
  ];

  # Make the ISOLinear flake, guided installer, and disko reachable from the live
  # environment so an operator (or an agent) can partition and install cleanly.
  environment.systemPackages = with pkgs; [
    disko
    git
    isolinearInstall
    jq
    nvme-cli
    parted
    vim
  ];

  # The live user's password is intentionally a plaintext, well-known value:
  # the trust boundary is physical access to the installer (and root SSH for
  # nixos-anywhere). This is deliberately NOT the durable-password pattern
  # used by the workstation (hashedPasswordFile on /persist).
  users.users.${userName} = {
    isNormalUser = true;
    extraGroups = [ "wheel" ];
    initialPassword = "isolinear";
  };

  # Auto-login the defined operator user (upstream defaults to `nixos`).
  services.getty.autologinUser = lib.mkForce userName;

  services.openssh.settings.PermitRootLogin = lib.mkForce "prohibit-password";

  # Mirror the installer console to the first serial port. This is what makes
  # the image drivable headlessly by an agent (and testable in CI/QEMU) rather
  # than only through a physical keyboard and monitor. systemd will spawn a
  # getty on ttyS0 automatically.
  boot.kernelParams = [
    "console=tty0"
    "console=ttyS0,115200"
  ];

  # Silence NixOS 26.11 evaluation warning regarding ZFS force import default
  boot.zfs.forceImportRoot = false;

  # The installer needs a writable root; installation-cd already runs from a
  # tmpfs-backed squashfs overlay.
  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    trusted-users = [
      "root"
      "@wheel"
    ];
  };

  networking.hostName = "isolinear-installer";
  system.stateVersion = "26.05";
}
