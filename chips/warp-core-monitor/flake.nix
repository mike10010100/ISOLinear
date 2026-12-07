{
  description = "ISOLinear Chip (warp-core-monitor) — Live animated Warp Core M/ARA-IV harmonic schematic and telemetry panel for the ISOLinear Dynamic QML Canvas.";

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
        id = "warp-core-monitor";
        name = "Warp Core Monitor";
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
          default = pkgs.runCommand "isolinear-chip-warp-core-monitor-1.0.0" { } ''
            mkdir -p "$out/share/isolinear/chips/warp-core-monitor"
            cp -r ${self}/* "$out/share/isolinear/chips/warp-core-monitor/"
          '';
        }
      );
    };
}
