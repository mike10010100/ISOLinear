# ISOLinear — centralized theme definitions (Phase 2).
#
# High-contrast, sleek sci-fi color palette diegetic to deep-space computing.
# Replaces retro neon-orange tropes with an abyssal void base and sharp
# isolinear cyan / warp teal accents.
{
  colors = {
    # Backgrounds & surfaces
    bg = "#0a0b10";          # Abyssal void
    bgDark = "#06070a";      # Pitch void
    surface = "#12151f";     # Card / panel surface
    surfaceBorder = "#1c2132"; # Subtle separator border
    surfaceHover = "#1e2438";  # Hover highlight

    # Foreground & text
    fg = "#e6edf3";          # Crisp foreground text
    fgMuted = "#8b949e";     # Subdued metadata text
    fgSubtle = "#484f58";    # Dim / inactive elements

    # Functional & brand accents
    accent = "#00e5ff";       # Isolinear cyan (primary active)
    accentAlt = "#00b4d8";    # Warp teal (secondary gradient)
    accentMuted = "#005f73";  # Inactive cyan highlight
    amber = "#f5a623";        # Starfleet alert amber (warnings)
    red = "#ff4b4b";          # Breach / emergency red (errors)
    green = "#2ea043";        # Nominal / online green (success)
    purple = "#a371f7";       # Subspace violet (agent thoughts)
  };

  fonts = {
    mono = "JetBrains Mono";
    sans = "Inter";
    size = {
      terminal = 11.5;
      ui = 10.5;
      hud = 12.0;
    };
  };
}
