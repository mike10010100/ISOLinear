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
  luksMapper = config.isolinear.storage.luksMapperName or "cryptroot";
  persistPath = config.isolinear.storage.persistPath or "/persist";
  retentionDays = toString (config.isolinear.storage.retentionDays or 14);
  btrfsDevice = "/dev/disk/by-label/ISOLinear";
  userName = config.isolinear.user.name or "iso";
in
{
  boot.initrd.systemd.services.erase-root = {
    description = "ISOLinear: recreate the ephemeral btrfs root subvolume";
    wantedBy = [ "initrd.target" ];
    requires = [ "systemd-cryptsetup@${luksMapper}.service" ];
    after = [
      "systemd-cryptsetup@${luksMapper}.service"
      "dev-mapper-${luksMapper}.device"
    ];
    before = [ "sysroot.mount" ];
    unitConfig.DefaultDependencies = "no";
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    # IMPORTANT: use the `script` option, not `serviceConfig.ExecStart`. The
    # module system only auto-includes `script`-based service binaries in the
    # initrd (via unit.jobScripts -> storePaths). A raw ExecStart referencing
    # a store path would NOT be copied into the initrd image, and the unit
    # would silently fail with ENOENT on every boot.
    script = ''
      set -eu

      mkdir -p /btrfs_tmp
      mount -o subvol=/ ${btrfsDevice} /btrfs_tmp

      if [ -e /btrfs_tmp/root ]; then
        mkdir -p /btrfs_tmp/old_roots
        timestamp="$(date -d "@$(stat -c %Y /btrfs_tmp/root)" '+%Y-%m-%d_%H-%M-%S')"
        mv /btrfs_tmp/root "/btrfs_tmp/old_roots/$timestamp"
      fi

      delete_subvolume_recursively() {
        IFS=$'\n'
        for i in $(btrfs subvolume list -o "$1" | cut -f 9- -d ' '); do
          delete_subvolume_recursively "/btrfs_tmp/$i"
        done
        btrfs subvolume delete "$1"
      }

      # Keep configured days of pre-wipe roots for crash forensics, then reclaim them.
      # -mindepth 1 ensures the search root itself (/btrfs_tmp/old_roots) is not
      # evaluated, preventing btrfs subvolume delete from failing on a regular directory.
      if [ -d /btrfs_tmp/old_roots ]; then
        for i in $(find /btrfs_tmp/old_roots/ -mindepth 1 -maxdepth 1 -mtime +${retentionDays}); do
          delete_subvolume_recursively "$i"
        done
      fi

      btrfs subvolume create /btrfs_tmp/root
      umount /btrfs_tmp
    '';
    path = with pkgs; [
      btrfs-progs
      coreutils
      findutils
      util-linux
    ];
  };

  # Ensure durable Universal Memory directory is owned by the operator user
  systemd.tmpfiles.rules = [
    "d ${persistPath}/var/lib/isolinear 0750 ${userName} users -"
    "z ${persistPath}/var/lib/isolinear 0750 ${userName} users -"
    "d /var/lib/isolinear 0750 ${userName} users -"
    "z /var/lib/isolinear 0750 ${userName} users -"
  ];

  # --- Durable system state ------------------------------------------------
  environment.persistence.${persistPath} = {
    hideMounts = true;
    directories = [
      "/var/lib/nixos"
      "/var/lib/bluetooth"
      "/var/lib/NetworkManager"
      "/var/lib/systemd/coredump"
      {
        directory = "/var/lib/isolinear";
        user = userName;
        group = "users";
        mode = "0750";
      }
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
    users.${userName} = {
      directories = [
        "Documents"
        "Downloads"
        "Music"
        "Pictures"
        "Videos"
        "Desktop"
        "Templates"
        "Public"
        "workspace"
        "src"
        "git"
        "projects"
        "dev"
        "code"
        ".local/share"
        ".local/state"
        ".local/bin"
        ".cache/nix"
        ".config/isolinear"
        ".config/nix"
        ".config/git"
        ".config/direnv"
        ".config/gh"
        ".config/nvim"
        ".mozilla"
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
