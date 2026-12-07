{
  description = "ISOLinear Chip (media-studio-module) — Declarative NixOS adaptive module adding OBS Studio, FFmpeg, Audacity, and MPV for media creation and playback.";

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
        id = "media-studio-module";
        name = "Media & Audio Studio Adaptive Module";
        version = "1.0.0";
        kind = "adaptive_module";
        entrypoint = "media-studio.nix";
      };
      nixosModules.default = ./media-studio.nix;
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.runCommand "isolinear-chip-media-studio-module-1.0.0" { } ''
            mkdir -p "$out/share/isolinear/chips/media-studio-module"
            cp -r ${self}/* "$out/share/isolinear/chips/media-studio-module/"
          '';
        }
      );
    };
}
