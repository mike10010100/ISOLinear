{
  description = "ISOLinear Chip (bridge-control-console) — Interactive Barkley HMI Bridge Control Console with live PipeWire volume, theme switcher, media transport, and workspace controls.";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      isolinearChip = {
        id = "bridge-control-console";
        name = "Barkley Bridge Control Console";
        version = "1.0.0";
        kind = "qml_panel";
        entrypoint = "panel.qml";
      };
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.runCommand "isolinear-chip-bridge-control-console-1.0.0" { } ''
            mkdir -p "$out/share/isolinear/chips/bridge-control-console"
            cp -r ${self}/* "$out/share/isolinear/chips/bridge-control-console/"
          '';
        }
      );
    };
}
