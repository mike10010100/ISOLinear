# ISOLinear Starter Chip: Declarative Media & Audio Studio Adaptive Module
#
# Copy into `modules/adaptive/media-studio.nix` (or install via `isolinear-chip`)
# and validate with `os_validate_adaptive_module` before switching generations.
{ pkgs, ... }:
{
  environment.systemPackages = with pkgs; [
    audacity
    ffmpeg
    mpv
    obs-studio
  ];
}
