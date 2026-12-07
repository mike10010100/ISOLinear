# ISOLinear — Self-Modifying Declarative Adaptive Modules Auto-Importer (Phase 4).
#
# Automatically discovers and imports every `*.nix` module placed inside
# `modules/adaptive/` (excluding `default.nix`). This allows the Ship's Computer
# to add, update, or remove OS capabilities declaratively without brittle AST
# edits to `hosts/workstation/default.nix`.
{ lib, ... }:
let
  entries = builtins.readDir ./.;
  nixFiles = lib.filterAttrs (
    name: type:
    type == "regular" && lib.hasSuffix ".nix" name && name != "default.nix"
  ) entries;
  adaptiveImports = map (name: ./. + "/${name}") (builtins.attrNames nixFiles);
in
{
  imports = adaptiveImports;
}
