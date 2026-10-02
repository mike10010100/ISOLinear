# ISOLinear — Home Manager entrypoint.
#
# Wires the operator's declarative user environment into the NixOS config and
# activates the Home Manager impermanence module so per-user dotfiles living
# under /persist are linked on login.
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
