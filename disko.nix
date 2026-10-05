# ISOLinear — declarative workstation disk layout.
#
# Layering (outermost -> innermost):
#   whole disk
#     └─ GPT
#          ├─ ESP   -> /boot  (vfat, unencrypted, required by firmware)
#          └─ LUKS2 -> btrfs -> subvolumes
#
# The root subvolume ("/root") is mounted at `/` and is wiped on every boot by
# the erase-your-darlings logic in modules/core/impermanence.nix. Durable state
# lives in the "/persist" subvolume mounted at /persist and is re-bound by
# impermanence.
#
# Parameters:
#   disk         - target block device path (default: "/dev/nvme0n1").
#   passwordFile - optional path to a LUKS passphrase file for non-interactive
#                  provisioning (default: null, prompts interactively).
# Override with e.g. (note --argstr, not --arg: requires strings):
#   nix run github:nix-community/disko -- \
#     --mode destroy,format,mount --flake .#workstation \
#     --argstr disk /dev/nvme0n1 --argstr passwordFile /tmp/luks-password
{
  disk ? "/dev/nvme0n1",
  passwordFile ? null,
  luksMapperName ? "cryptroot",
  ...
}:
let
  btrfsMountOptions = [
    "compress=zstd"
    "noatime"
  ];
in
{
  disko.devices = {
    disk.main = {
      type = "disk";
      device = disk;
      content = {
        type = "gpt";
        partitions = {
          ESP = {
            name = "ESP";
            size = "2G";
            type = "EF00";
            content = {
              type = "filesystem";
              format = "vfat";
              mountpoint = "/boot";
              mountOptions = [
                "umask=0077"
              ];
            };
          };

          luks = {
            name = "luks";
            size = "100%";
            content = {
              type = "luks";
              name = luksMapperName;
              inherit passwordFile;
              # Prompt for the passphrase interactively at install time if passwordFile is null.
              # To add a keyfile / FIDO2 / TPM unlock, set `settings` and/or
              # `enrollFido2` here; disko will wire up initrd unlock.
              settings = {
                allowDiscards = true;
              };
              content = {
                type = "btrfs";
                extraArgs = [
                  "-f"
                  "-L"
                  "ISOLinear"
                ];
                subvolumes = {
                  # Ephemeral root: erased and recreated on every boot.
                  "/root" = {
                    mountpoint = "/";
                    mountOptions = btrfsMountOptions;
                  };

                  # Durable state. Everything in environment.persistence is
                  # bind-mounted from here. Mounted early (needed at boot) so
                  # bind mounts resolve before services start.
                  "/persist" = {
                    mountpoint = "/persist";
                    mountOptions = btrfsMountOptions;
                  };

                  # The Nix store is durable across generations and never
                  # wiped, so prior generations remain bootable.
                  "/nix" = {
                    mountpoint = "/nix";
                    mountOptions = btrfsMountOptions;
                  };

                  # Swapfile, used for hibernation-free swap on the encrypted
                  # volume. Btrfs requires creating it via mkswapfile.
                  "/swap" = {
                    mountpoint = "/.swap";
                    swap.swapfile.size = "16G";
                  };
                };
              };
            };
          };
        };
      };
    };
  };

  # /persist must be available in stage 1 so impermanence can bind from it.
  fileSystems."/persist".neededForBoot = true;

  # Ephemeral root needs to exist and be writable at stage 1.
  fileSystems."/".neededForBoot = true;
}
