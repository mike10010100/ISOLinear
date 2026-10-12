{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.programs.holodeck;
  holodeckPkg = pkgs.holodeck or (pkgs.callPackage ../../pkgs/holodeck { });
in
{
  options.programs.holodeck = {
    enable = lib.mkEnableOption "ISOLinear Holodeck Agent Execution Engine";

    package = lib.mkOption {
      type = lib.types.package;
      default = holodeckPkg;
      description = "The holodeck package to install.";
    };
  };

  config = lib.mkIf cfg.enable {
    # Ensure unprivileged user namespaces are active for rootless containerization
    boot.kernel.sysctl."user.max_user_namespaces" = lib.mkDefault 31256;

    # Expose holodeck CLI in system environment
    environment.systemPackages = [
      cfg.package
      pkgs.bubblewrap
    ];
  };
}
