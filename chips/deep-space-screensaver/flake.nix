{
  description = "ISOLinear Chip (deep-space-screensaver) — Minimal dark drifting starfield screensaver with a subtle cyan orbital chronometer for Quickshell.";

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
        id = "deep-space-screensaver";
        name = "Deep Space Orbital Chronometer";
        version = "1.0.0";
        kind = "screensaver";
        entrypoint = "screensaver.qml";
      };
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.runCommand "isolinear-chip-deep-space-screensaver-1.0.0" { } ''
            mkdir -p "$out/share/isolinear/chips/deep-space-screensaver"
            cp -r ${self}/* "$out/share/isolinear/chips/deep-space-screensaver/"
          '';
        }
      );
    };
}
