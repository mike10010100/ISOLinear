# ISOLinear — erase-your-darlings impermanence.
#
# The root subvolume is wiped and recreated on every boot, so no stray file,
# rogue package, or zombie configuration can survive a reboot. Only what is
# explicitly declared below (bind-mounted from /persist) is durable.
#
# Depends on the disk layout in ../../disko.nix: subvolume "/root" mounted at
# "/" and "/persist" mounted at "/persist", behind a LUKS2 volume named
# "cryptroot".
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # systemd stage 1 (the default initrd) mounts the real root at /sysroot.
  # This unit runs after the LUKS volume is unlocked but before /sysroot is
  # mounted, recreating the ephemeral root subvolume in place.
  eraseRoot = pkgs.writeShellScript "isolinear-erase-root" ''
    set -eu

    mkdir -p /btrfs_tmp
    mount -o subvol=/ /dev/mapper/cryptroot /btrfs_tmp

    if [ -e /btrfs_tmp/root ]; then
      mkdir -p /btrfs_tmp/old_roots
      timestamp="$(date -d "@$(stat -c %Y /btrfs_tmp/root)" '+%Y-%m-%d_%H:%M:%S')"
      mv /btrfs_tmp/root "/btrfs_tmp/old_roots/$timestamp"
    fi

    delete_subvolume_recursively() {
      IFS=$'\n'
      for i in $(btrfs subvolume list -o "$1" | cut -f 9- -d ' '); do
        delete_subvolume_recursively "/btrfs_tmp/$i"
      done
      btrfs subvolume delete "$1"
    }

    # Keep two weeks of pre-wipe roots for crash forensics, then reclaim them.
    for i in $(find /btrfs_tmp/old_roots/ -maxdepth 1 -mtime +14); do
      delete_subvolume_recursively "$i"
    done

    btrfs subvolume create /btrfs_tmp/root
    umount /btrfs_tmp
  '';
in
{
  boot.initrd.systemd = {
    # Ensure the tools the erase script needs are present in the initrd.
    initrdBin = with pkgs; [
      btrfs-progs
      findutils
    ];

    services.erase-root = {
      description = "ISOLinear: recreate the ephemeral btrfs root subvolume";
      wantedBy = [ "initrd.target" ];
      requires = [ "systemd-cryptsetup@cryptroot.service" ];
      after = [
        "systemd-cryptsetup@cryptroot.service"
        "dev-mapper-cryptroot.device"
      ];
      before = [ "sysroot.mount" ];
      unitConfig.DefaultDependencies = "no";
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = eraseRoot;
      };
      path = with pkgs; [
        btrfs-progs
        coreutils
        findutils
        util-linux
      ];
    };
  };

  # --- Durable system state ------------------------------------------------
  environment.persistence."/persist" = {
    hideMounts = true;
    directories = [
      "/var/lib/nixos"
      "/var/lib/bluetooth"
      "/var/lib/NetworkManager"
      "/var/lib/systemd/coredump"
      "/var/log"
      "/etc/NetworkManager/system-connections"
      "/etc/nixos"
    ];
    files = [
      "/etc/machine-id"
      "/etc/ssh/ssh_host_ed25519_key"
      "/etc/ssh/ssh_host_ed25519_key.pub"
      "/etc/ssh/ssh_host_rsa_key"
      "/etc/ssh/ssh_host_rsa_key.pub"
    ];

    # --- Durable operator state --------------------------------------------
    users.iso = {
      directories = [
        "Documents"
        "Downloads"
        "Music"
        "Pictures"
        "Videos"
        "Desktop"
        "Templates"
        "Public"
        ".local/share"
        ".config/direnv"
        ".config/gh"
        {
          directory = ".ssh";
          mode = "0700";
        }
        {
          directory = ".gnupg";
          mode = "0700";
        }
        {
          directory = ".local/share/keyrings";
          mode = "0700";
        }
      ];
      files = [
        ".bash_history"
        ".gitconfig"
      ];
    };
  };
}
