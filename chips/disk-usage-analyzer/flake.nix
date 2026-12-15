{
  description = "ISOLinear Chip (disk-usage-analyzer) — Verifier-gated dynamic MCP tool inspecting mounted filesystem capacity inside an offline Bubblewrap Holodeck sandbox.";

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
        id = "disk-usage-analyzer";
        name = "Disk Usage Analyzer MCP Tool";
        version = "1.0.0";
        kind = "mcp_tool";
        entrypoint = "tool.sh";
      };
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.runCommand "isolinear-chip-disk-usage-analyzer-1.0.0" { } ''
            mkdir -p "$out/share/isolinear/chips/disk-usage-analyzer"
            cp -r ${self}/* "$out/share/isolinear/chips/disk-usage-analyzer/"
          '';
        }
      );
    };
}
