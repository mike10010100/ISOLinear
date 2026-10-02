# ISOLinear — Home Manager entrypoint.
#
# Wires the operator's declarative user environment into the NixOS config.
# Per-user durable directories and files are bound at the system level in
# modules/core/impermanence.nix (environment.persistence."/persist".users.iso).
{ config, inputs, ... }:
{
  home-manager = {
    useGlobalPkgs = true;
    useUserPackages = true;
    backupFileExtension = "hm-backup";
    extraSpecialArgs = { inherit inputs; };
    users.iso = {
      imports = [ ./modules ];
      home.stateVersion = config.system.stateVersion;
    };
  };
}
