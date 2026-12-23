//! Dynamic QML Canvas & Live Hot-Reload Aesthetics Engine (Phase 2).
//!
//! Enables the Ship's Computer to synthesize, validate, hot-load, and instantaneously
//! revert native Wayland Quickshell QML panels, live schematics, dashboards,
//! screensavers, and live visual themes in under 2 seconds.

pub mod templates;

use crate::error::{Result, SensorError};
use crate::hyprland::HyprlandClient;
use crate::timeline::now_epoch_secs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum permitted size for a generated QML source file (128 KiB).
pub const MAX_QML_BYTES: usize = 131_072;

/// Maximum permitted size for a panel's bound `canvasData` JSON sidecar (256 KiB).
pub const MAX_PANEL_DATA_BYTES: usize = 262_144;

/// Maximum number of simultaneously pinned multi-panel canvas surfaces.
pub const MAX_PINNED_PANELS: usize = 3;

/// Declarative live visual theme and compositor aesthetic settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThemeConfig {
    /// Theme preset or custom name (e.g. `"abyssal_cyan"`, `"warp_amber"`, `"nebula_violet"`).
    pub name: String,
    /// Primary background color (`#RRGGBB`).
    pub bg: String,
    /// Secondary dark canvas backdrop (`#RRGGBB`).
    pub bg_dark: String,
    /// Elevated panel surface color (`#RRGGBB`).
    pub surface: String,
    /// Subtle structural border color (`#RRGGBB`).
    pub border: String,
    /// Primary interactive accent color (`#RRGGBB`).
    pub accent: String,
    /// Secondary accent color (`#RRGGBB`).
    pub accent_alt: String,
    /// Reasoning / subspace accent color (`#RRGGBB`).
    pub purple: String,
    /// Primary foreground text color (`#RRGGBB`).
    pub text: String,
    /// Muted metadata text color (`#RRGGBB`).
    pub muted: String,
    /// Desktop backdrop wallpaper style (`"grid"`, `"starfield"`, `"orbital"`, `"minimal"`).
    pub wallpaper_style: String,
    /// Active screensaver style (`"starfield"`, `"orbital_clock"`, `"telemetry_matrix"`, `"minimal"`, `"custom"`).
    pub screensaver_style: String,
    /// Hyprland window corner rounding in pixels (`0..=24`).
    pub rounding: u32,
    /// Hyprland inner gaps in pixels (`0..=32`).
    pub gaps_in: u32,
    /// Hyprland outer gaps in pixels (`0..=48`).
    pub gaps_out: u32,
    /// Whether compositor blur is enabled.
    pub blur_enabled: bool,
    /// Monotonic revision counter used for QML cache-busting reloads.
    #[serde(default)]
    pub revision: u64,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self::preset("abyssal_cyan")
    }
}

impl ThemeConfig {
    /// Constructs a curated `ISOLinear` visual theme preset.
    #[must_use]
    pub fn preset(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "warp_amber" | "amber" | "lcars" | "warm" => Self {
                name: "warp_amber".to_string(),
                bg: "#0e0b08".to_string(),
                bg_dark: "#080604".to_string(),
                surface: "#1a140e".to_string(),
                border: "#2e2217".to_string(),
                accent: "#f5a623".to_string(),
                accent_alt: "#ff7b54".to_string(),
                purple: "#d48cff".to_string(),
                text: "#f3ece4".to_string(),
                muted: "#9e8f7e".to_string(),
                wallpaper_style: "orbital".to_string(),
                screensaver_style: "orbital_clock".to_string(),
                rounding: 8,
                gaps_in: 4,
                gaps_out: 8,
                blur_enabled: true,
                revision: 1,
            },
            "nebula_violet" | "violet" | "purple" | "subspace" => Self {
                name: "nebula_violet".to_string(),
                bg: "#0c0a14".to_string(),
                bg_dark: "#07050c".to_string(),
                surface: "#161224".to_string(),
                border: "#282140".to_string(),
                accent: "#a371f7".to_string(),
                accent_alt: "#58a6ff".to_string(),
                purple: "#d2a8ff".to_string(),
                text: "#ece8f6".to_string(),
                muted: "#8f85a8".to_string(),
                wallpaper_style: "starfield".to_string(),
                screensaver_style: "starfield".to_string(),
                rounding: 8,
                gaps_in: 5,
                gaps_out: 10,
                blur_enabled: true,
                revision: 1,
            },
            "emerald_matrix" | "emerald" | "green" | "matrix" => Self {
                name: "emerald_matrix".to_string(),
                bg: "#070d0a".to_string(),
                bg_dark: "#040806".to_string(),
                surface: "#0f1c15".to_string(),
                border: "#1b3326".to_string(),
                accent: "#3fb950".to_string(),
                accent_alt: "#00e5a0".to_string(),
                purple: "#7ee787".to_string(),
                text: "#e6f4ea".to_string(),
                muted: "#7c9a87".to_string(),
                wallpaper_style: "grid".to_string(),
                screensaver_style: "telemetry_matrix".to_string(),
                rounding: 4,
                gaps_in: 4,
                gaps_out: 8,
                blur_enabled: true,
                revision: 1,
            },
            "minimal_mono" | "minimal" | "mono" | "stealth" => Self {
                name: "minimal_mono".to_string(),
                bg: "#0a0a0c".to_string(),
                bg_dark: "#050507".to_string(),
                surface: "#141418".to_string(),
                border: "#26262e".to_string(),
                accent: "#e6edf3".to_string(),
                accent_alt: "#8b949e".to_string(),
                purple: "#b1bac4".to_string(),
                text: "#f0f6fc".to_string(),
                muted: "#7d8590".to_string(),
                wallpaper_style: "minimal".to_string(),
                screensaver_style: "minimal".to_string(),
                rounding: 2,
                gaps_in: 3,
                gaps_out: 6,
                blur_enabled: false,
                revision: 1,
            },
            _ => Self {
                name: "abyssal_cyan".to_string(),
                bg: "#0a0b10".to_string(),
                bg_dark: "#06070a".to_string(),
                surface: "#12151f".to_string(),
                border: "#1c2132".to_string(),
                accent: "#00e5ff".to_string(),
                accent_alt: "#00b4d8".to_string(),
                purple: "#a371f7".to_string(),
                text: "#e6edf3".to_string(),
                muted: "#8b949e".to_string(),
                wallpaper_style: "grid".to_string(),
                screensaver_style: "starfield".to_string(),
                rounding: 6,
                gaps_in: 4,
                gaps_out: 8,
                blur_enabled: true,
                revision: 1,
            },
        }
    }
}

/// Partial theme mutation request passed to `theme_set`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThemePatch {
    /// Optional curated preset base (`"abyssal_cyan"`, `"warp_amber"`, `"nebula_violet"`, `"emerald_matrix"`, `"minimal_mono"`).
    pub preset: Option<String>,
    /// Optional primary accent hex (`#RRGGBB`).
    pub accent: Option<String>,
    /// Optional primary background hex (`#RRGGBB`).
    pub bg: Option<String>,
    /// Optional desktop wallpaper style (`"grid"`, `"starfield"`, `"orbital"`, `"minimal"`).
    pub wallpaper_style: Option<String>,
    /// Optional screensaver style (`"starfield"`, `"orbital_clock"`, `"telemetry_matrix"`, `"minimal"`).
    pub screensaver_style: Option<String>,
    /// Optional Hyprland corner rounding (`0..=24`).
    pub rounding: Option<u32>,
    /// Optional Hyprland inner gaps (`0..=32`).
    pub gaps_in: Option<u32>,
    /// Optional Hyprland outer gaps (`0..=48`).
    pub gaps_out: Option<u32>,
    /// Optional compositor blur toggle.
    pub blur_enabled: Option<bool>,
    /// Whether to open a live screensaver preview after updating.
    #[serde(default)]
    pub preview_screensaver: bool,
}

/// Metadata for a synthesized dynamic QML panel or screensaver.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CanvasPanelMeta {
    /// Safe slug identifier (e.g. `"network-schematic"`, `"screensaver"`).
    pub id: String,
    /// Display title shown in the Wayland canvas header.
    pub title: String,
    /// Panel classification (`"panel"`, `"schematic"`, `"dashboard"`, `"screensaver"`).
    pub kind: String,
    /// Absolute filesystem path to the persisted `.qml` file.
    pub qml_path: String,
    /// Monotonic revision used for Quickshell hot-reload cache busting.
    pub revision: u64,
    /// Unix epoch timestamp when updated.
    pub updated_at: u64,
    /// Whether this panel is pinned in the multi-panel Quickshell dock.
    #[serde(default)]
    pub pinned: bool,
    /// Optional absolute path to this panel's bound `canvasData` JSON sidecar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_path: Option<String>,
    /// Optional cache-busted staged `live/panel_<rev>/Panel.qml` path for Quickshell hot-reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_qml_path: Option<String>,
}

/// Snapshot persisted before any canvas or theme mutation for instant LIFO rollback.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CanvasSnapshot {
    /// Unique snapshot identifier.
    pub snapshot_id: String,
    /// Category of mutation (`"theme"`, `"panel"`, or `"screensaver"`).
    pub kind: String,
    /// Target filesystem path that was modified.
    pub target_path: String,
    /// Previous file content (`None` if newly created).
    pub previous_content: Option<String>,
    /// Optional companion metadata file path and prior content.
    pub companion_meta: Option<(String, Option<String>)>,
    /// Optional previous `active.json` content.
    pub previous_active: Option<String>,
    /// Unix epoch timestamp when recorded.
    pub recorded_at: u64,
}

/// Maximum number of simultaneous on-screen visual annotations.
pub const MAX_ANNOTATIONS: usize = 16;

/// A single live visual callout rendered on top of the Wayland desktop.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScreenAnnotation {
    /// Annotation geometry kind: `"box"`, `"callout"`, `"arrow"`, or `"spotlight"`.
    pub kind: String,
    /// Left X coordinate in logical pixels.
    pub x: i32,
    /// Top Y coordinate in logical pixels.
    pub y: i32,
    /// Width in pixels (for `"box"`, `"callout"`, `"spotlight"`).
    #[serde(default)]
    pub width: u32,
    /// Height in pixels (for `"box"`, `"callout"`, `"spotlight"`).
    #[serde(default)]
    pub height: u32,
    /// Arrow target X coordinate (for `"arrow"`).
    #[serde(default)]
    pub to_x: Option<i32>,
    /// Arrow target Y coordinate (for `"arrow"`).
    #[serde(default)]
    pub to_y: Option<i32>,
    /// Optional short callout label displayed next to the annotation.
    #[serde(default)]
    pub label: String,
    /// Optional hex color override (`#RRGGBB`); defaults to the active theme accent.
    #[serde(default)]
    pub color: Option<String>,
}

/// Persisted state read by Quickshell's click-through annotation overlay.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AnnotationOverlayState {
    /// Active on-screen annotations.
    pub annotations: Vec<ScreenAnnotation>,
    /// Optional operator-facing summary banner shown at the bottom of the overlay.
    #[serde(default)]
    pub summary: String,
    /// Auto-dismiss TTL in seconds (`1..=120`).
    #[serde(default)]
    pub ttl_secs: u64,
    /// Monotonic revision counter.
    #[serde(default)]
    pub revision: u64,
    /// Unix epoch timestamp when this overlay expires (`0` if empty).
    #[serde(default)]
    pub expires_at: u64,
}

/// Summary returned by `canvas_list_panels`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CanvasStateSummary {
    /// Root directory storing dynamic canvas QML panels.
    pub canvas_dir: String,
    /// Currently displayed active/focused panel metadata, if any.
    pub active_panel: Option<CanvasPanelMeta>,
    /// Ordered list of simultaneously visible pinned panels (up to `MAX_PINNED_PANELS`).
    #[serde(default)]
    pub pinned_panels: Vec<CanvasPanelMeta>,
    /// All saved panels on disk.
    pub panels: Vec<CanvasPanelMeta>,
    /// Inline `canvasData` JSON payloads keyed by panel `id` for zero-subprocess QML binding.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub panel_data: std::collections::BTreeMap<String, serde_json::Value>,
    /// Path to the live `screensaver.qml`, if materialized.
    pub screensaver_path: Option<String>,
    /// Number of reversible snapshots available in history.
    pub undo_depth: usize,
}

/// Manages the Dynamic QML Canvas, live `theme.json`, LIFO undo history, and Quickshell/Hyprland live sync.
#[derive(Debug, Clone)]
pub struct CanvasManager {
    canvas_dir: PathBuf,
    theme_path: PathBuf,
    disable_ipc: bool,
}

impl Default for CanvasManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasManager {
    /// Resolves default canvas and theme locations from environment variables or XDG directories.
    #[must_use]
    pub fn new() -> Self {
        let canvas_dir = std::env::var("ISOLINEAR_CANVAS_DIR").map_or_else(
            |_| default_xdg_state_dir().join("isolinear/canvas"),
            PathBuf::from,
        );
        let theme_path = std::env::var("ISOLINEAR_THEME_FILE").map_or_else(
            |_| default_xdg_config_dir().join("isolinear/theme.json"),
            PathBuf::from,
        );
        let disable_ipc = std::env::var("ISOLINEAR_NO_QUICKSHELL_IPC")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        Self {
            canvas_dir,
            theme_path,
            disable_ipc,
        }
    }

    /// Creates a `CanvasManager` anchored at explicit directories (ideal for hermetic tests,
    /// with live Quickshell IPC disabled).
    #[must_use]
    pub const fn with_paths(canvas_dir: PathBuf, theme_path: PathBuf) -> Self {
        Self {
            canvas_dir,
            theme_path,
            disable_ipc: true,
        }
    }

    /// Returns the root canvas directory.
    #[must_use]
    pub fn canvas_dir(&self) -> &Path {
        &self.canvas_dir
    }

    /// Returns the live theme file path.
    #[must_use]
    pub fn theme_path(&self) -> &Path {
        &self.theme_path
    }

    /// Loads the current live `ThemeConfig` (or default Abyssal Cyan if unset).
    #[must_use]
    pub fn get_theme(&self) -> ThemeConfig {
        std::fs::read(&self.theme_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<ThemeConfig>(&b).ok())
            .unwrap_or_default()
    }

    /// Applies a `ThemePatch`, records an undo snapshot, writes `theme.json`, updates
    /// `screensaver.qml` if requested, and notifies Quickshell + Hyprland live.
    pub async fn set_theme(&self, patch: &ThemePatch) -> Result<ThemeConfig> {
        let prior_theme_text = std::fs::read_to_string(&self.theme_path).ok();
        let current = self.get_theme();
        let mut next = patch
            .preset
            .as_deref()
            .map_or_else(|| current.clone(), ThemeConfig::preset);

        if let Some(ref accent) = patch.accent {
            validate_hex_color(accent)?;
            next.accent = accent.trim().to_ascii_lowercase();
        }
        if let Some(ref bg) = patch.bg {
            validate_hex_color(bg)?;
            next.bg = bg.trim().to_ascii_lowercase();
        }
        if let Some(ref wp) = patch.wallpaper_style {
            next.wallpaper_style = validate_wallpaper_style(wp)?;
        }
        if let Some(ref ss) = patch.screensaver_style {
            next.screensaver_style = validate_screensaver_style(ss)?;
        }
        if let Some(r) = patch.rounding {
            next.rounding = r.min(24);
        }
        if let Some(gi) = patch.gaps_in {
            next.gaps_in = gi.min(32);
        }
        if let Some(go) = patch.gaps_out {
            next.gaps_out = go.min(48);
        }
        if let Some(blur) = patch.blur_enabled {
            next.blur_enabled = blur;
        }
        next.revision = current.revision.saturating_add(1);

        if let Some(parent) = self.theme_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Snapshot previous state before mutating disk
        let saver_path = self.canvas_dir.join("screensaver.qml");
        let prior_saver_text = std::fs::read_to_string(&saver_path).ok();
        let companion = if patch.screensaver_style.is_some() || patch.preset.is_some() {
            Some((saver_path.to_string_lossy().to_string(), prior_saver_text))
        } else {
            None
        };
        self.record_snapshot(&CanvasSnapshot {
            snapshot_id: next_snapshot_id("theme"),
            kind: "theme".to_string(),
            target_path: self.theme_path.to_string_lossy().to_string(),
            previous_content: prior_theme_text,
            companion_meta: companion,
            previous_active: None,
            recorded_at: now_epoch_secs(),
        })?;

        let serialized = serde_json::to_vec_pretty(&next)?;
        std::fs::write(&self.theme_path, serialized)?;
        self.sync_hyprlock_theme_file(&next);

        // Regenerate live screensaver.qml whenever screensaver style or preset changes
        if patch.screensaver_style.is_some() || patch.preset.is_some() {
            std::fs::create_dir_all(&self.canvas_dir)?;
            let qml = templates::render_screensaver_qml(
                &next.screensaver_style,
                &next.accent,
                &next.bg_dark,
            );
            std::fs::write(&saver_path, &qml)?;
            let _ = self.stage_live_screensaver(&qml);
        }

        // Live sync to Hyprland compositor & Quickshell (best-effort if headless)
        if !self.disable_ipc {
            let _ = HyprlandClient::new()
                .apply_live_aesthetics(
                    &next.accent,
                    &next.border,
                    next.rounding,
                    next.gaps_in,
                    next.gaps_out,
                    next.blur_enabled,
                )
                .await;
            self.notify_quickshell(&["reloadTheme"]).await;
            if patch.preview_screensaver {
                self.notify_quickshell(&["previewScreensaver", "true"])
                    .await;
            }
        }

        Ok(next)
    }

    /// Validates, snapshots, persists, and hot-loads a dynamic QML panel or screensaver.
    pub async fn render_qml(
        &self,
        id: &str,
        title: &str,
        kind: &str,
        qml_source: &str,
    ) -> Result<CanvasPanelMeta> {
        self.render_qml_with_options(id, title, kind, qml_source, None, None)
            .await
    }

    /// Validates, snapshots, persists, and hot-loads a dynamic QML panel with optional
    /// structured `canvasData` JSON binding and multi-panel `pin` state.
    #[allow(clippy::too_many_lines)]
    pub async fn render_qml_with_options(
        &self,
        id: &str,
        title: &str,
        kind: &str,
        qml_source: &str,
        data: Option<&serde_json::Value>,
        pin: Option<bool>,
    ) -> Result<CanvasPanelMeta> {
        let slug = validate_panel_id(id)?;
        let normalized_kind = validate_panel_kind(kind)?;
        validate_qml_source(qml_source)?;

        let panels_dir = self.canvas_dir.join("panels");
        std::fs::create_dir_all(&panels_dir)?;

        let rev = next_revision();
        let active_path = self.canvas_dir.join("active.json");
        let prior_active = std::fs::read_to_string(&active_path).ok();

        if normalized_kind == "screensaver" {
            let saver_path = self.canvas_dir.join("screensaver.qml");
            let prior_saver = std::fs::read_to_string(&saver_path).ok();
            self.record_snapshot(&CanvasSnapshot {
                snapshot_id: next_snapshot_id("screensaver"),
                kind: "screensaver".to_string(),
                target_path: saver_path.to_string_lossy().to_string(),
                previous_content: prior_saver,
                companion_meta: None,
                previous_active: prior_active,
                recorded_at: now_epoch_secs(),
            })?;

            std::fs::write(&saver_path, qml_source)?;
            let _ = self.stage_live_screensaver(qml_source);
            self.notify_quickshell(&["reloadTheme"]).await;
            self.notify_quickshell(&["previewScreensaver", "true"])
                .await;

            return Ok(CanvasPanelMeta {
                id: slug,
                title: title.trim().to_string(),
                kind: normalized_kind,
                qml_path: saver_path.to_string_lossy().to_string(),
                revision: rev,
                updated_at: now_epoch_secs(),
                pinned: false,
                data_path: None,
                live_qml_path: None,
            });
        }

        let qml_path = panels_dir.join(format!("{slug}.qml"));
        let meta_path = panels_dir.join(format!("{slug}.json"));
        let data_file = panels_dir.join(format!("{slug}.data.json"));
        let prior_qml = std::fs::read_to_string(&qml_path).ok();
        let prior_meta = std::fs::read_to_string(&meta_path).ok();

        let existing_pinned_ids = self.read_pinned_ids();
        let was_pinned = existing_pinned_ids.iter().any(|p| p == &slug);
        let effective_pinned = pin.unwrap_or(was_pinned);

        let data_path = if let Some(val) = data {
            let encoded = serde_json::to_vec_pretty(val)?;
            if encoded.len() > MAX_PANEL_DATA_BYTES {
                return Err(SensorError::InvalidRequest(format!(
                    "Panel data payload exceeds maximum size of {MAX_PANEL_DATA_BYTES} bytes"
                )));
            }
            std::fs::write(&data_file, encoded)?;
            Some(data_file.to_string_lossy().to_string())
        } else if data_file.is_file() {
            Some(data_file.to_string_lossy().to_string())
        } else {
            None
        };

        self.record_snapshot(&CanvasSnapshot {
            snapshot_id: next_snapshot_id(&slug),
            kind: "panel".to_string(),
            target_path: qml_path.to_string_lossy().to_string(),
            previous_content: prior_qml,
            companion_meta: Some((meta_path.to_string_lossy().to_string(), prior_meta)),
            previous_active: prior_active,
            recorded_at: now_epoch_secs(),
        })?;

        std::fs::write(&qml_path, qml_source)?;
        let live_path = self
            .stage_live_qml("panel", rev, "Panel.qml", qml_source)
            .unwrap_or_else(|_| qml_path.clone());
        let live_path_str = live_path.to_string_lossy().to_string();

        let meta = CanvasPanelMeta {
            id: slug.clone(),
            title: title.trim().to_string(),
            kind: normalized_kind,
            qml_path: qml_path.to_string_lossy().to_string(),
            revision: rev,
            updated_at: now_epoch_secs(),
            pinned: effective_pinned,
            data_path,
            live_qml_path: Some(live_path_str.clone()),
        };

        let meta_bytes = serde_json::to_vec_pretty(&meta)?;
        std::fs::write(&meta_path, &meta_bytes)?;
        std::fs::write(&active_path, &meta_bytes)?;

        if pin.is_some() {
            self.update_pinned_list(&slug, effective_pinned)?;
        }

        let rev_str = rev.to_string();
        self.notify_quickshell(&["reloadCanvas", &live_path_str, &meta.title, &rev_str])
            .await;

        Ok(meta)
    }

    /// Pins or unpins a saved dynamic QML panel so up to `MAX_PINNED_PANELS` panels stay visible
    /// simultaneously in the Quickshell multi-panel dock.
    pub async fn pin_panel(&self, id: &str, pinned: bool) -> Result<CanvasStateSummary> {
        let slug = validate_panel_id(id)?;
        let panels_dir = self.canvas_dir.join("panels");
        let meta_path = panels_dir.join(format!("{slug}.json"));
        let bytes = std::fs::read(&meta_path).map_err(|_| {
            SensorError::InvalidRequest(format!("Canvas panel '{slug}' does not exist"))
        })?;
        let mut meta: CanvasPanelMeta = serde_json::from_slice(&bytes)?;
        meta.pinned = pinned;

        // Ensure staged live QML exists for pinned rendering
        let needs_stage = meta
            .live_qml_path
            .as_deref()
            .is_none_or(|p| !Path::new(p).is_file());
        if needs_stage {
            if let Ok(src) = std::fs::read_to_string(&meta.qml_path) {
                let rev = next_revision();
                if let Ok(staged) = self.stage_live_qml("panel", rev, "Panel.qml", &src) {
                    meta.revision = rev;
                    meta.live_qml_path = Some(staged.to_string_lossy().to_string());
                }
            }
        }

        let updated_bytes = serde_json::to_vec_pretty(&meta)?;
        std::fs::write(&meta_path, &updated_bytes)?;

        let active_path = self.canvas_dir.join("active.json");
        if let Ok(active_bytes) = std::fs::read(&active_path) {
            if let Ok(active_meta) = serde_json::from_slice::<CanvasPanelMeta>(&active_bytes) {
                if active_meta.id == slug {
                    let _ = std::fs::write(&active_path, &updated_bytes);
                }
            }
        }

        self.update_pinned_list(&slug, pinned)?;
        self.notify_quickshell(&["reloadCanvasLayout"]).await;
        Ok(self.list_panels())
    }

    /// Focuses an existing saved dynamic QML panel as the active canvas surface.
    pub async fn focus_panel(&self, id: &str) -> Result<CanvasPanelMeta> {
        let slug = validate_panel_id(id)?;
        let panels_dir = self.canvas_dir.join("panels");
        let meta_path = panels_dir.join(format!("{slug}.json"));
        let bytes = std::fs::read(&meta_path).map_err(|_| {
            SensorError::InvalidRequest(format!("Canvas panel '{slug}' does not exist"))
        })?;
        let mut meta: CanvasPanelMeta = serde_json::from_slice(&bytes)?;

        let live_path_str = match meta.live_qml_path.as_deref() {
            Some(existing) if Path::new(existing).is_file() => existing.to_string(),
            _ => {
                let src = std::fs::read_to_string(&meta.qml_path)?;
                let rev = next_revision();
                meta.revision = rev;
                let staged = self
                    .stage_live_qml("panel", rev, "Panel.qml", &src)
                    .unwrap_or_else(|_| PathBuf::from(&meta.qml_path));
                let s = staged.to_string_lossy().to_string();
                meta.live_qml_path = Some(s.clone());
                s
            }
        };

        meta.updated_at = now_epoch_secs();
        let meta_bytes = serde_json::to_vec_pretty(&meta)?;
        std::fs::write(&meta_path, &meta_bytes)?;
        std::fs::write(self.canvas_dir.join("active.json"), &meta_bytes)?;

        let rev_str = meta.revision.to_string();
        self.notify_quickshell(&["reloadCanvas", &live_path_str, &meta.title, &rev_str])
            .await;
        Ok(meta)
    }

    /// Lists all saved QML panels, active panel state, pinned panels, bound `canvasData`,
    /// screensaver presence, and undo depth.
    #[must_use]
    pub fn list_panels(&self) -> CanvasStateSummary {
        let pinned_ids = self.read_pinned_ids();
        let mut active_panel = std::fs::read(self.canvas_dir.join("active.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<CanvasPanelMeta>(&b).ok());

        let mut panels = Vec::new();
        let mut panel_data = std::collections::BTreeMap::new();
        if let Ok(entries) = std::fs::read_dir(self.canvas_dir.join("panels")) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_meta_json = path.extension().and_then(|e| e.to_str()) == Some("json")
                    && !path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".data.json"));
                if is_meta_json {
                    if let Ok(bytes) = std::fs::read(&path) {
                        if let Ok(mut meta) = serde_json::from_slice::<CanvasPanelMeta>(&bytes) {
                            meta.pinned = pinned_ids.iter().any(|p| p == &meta.id);
                            if let Some(ref dp) = meta.data_path {
                                if let Ok(data_bytes) = std::fs::read(dp) {
                                    if let Ok(val) =
                                        serde_json::from_slice::<serde_json::Value>(&data_bytes)
                                    {
                                        panel_data.insert(meta.id.clone(), val);
                                    }
                                }
                            }
                            panels.push(meta);
                        }
                    }
                }
            }
        }
        panels.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });

        if let Some(ref mut act) = active_panel {
            act.pinned = pinned_ids.iter().any(|p| p == &act.id);
        }

        let pinned_panels: Vec<CanvasPanelMeta> = pinned_ids
            .iter()
            .filter_map(|pid| panels.iter().find(|p| p.id == *pid).cloned())
            .collect();

        let saver_path = self.canvas_dir.join("screensaver.qml");
        let live_saver_ptr = self.canvas_dir.join("live_screensaver.path");
        let screensaver_path = if saver_path.is_file() {
            let live_candidate = std::fs::read_to_string(&live_saver_ptr)
                .ok()
                .map(|s| PathBuf::from(s.trim()))
                .filter(|p| p.is_file());
            Some(
                live_candidate
                    .unwrap_or(saver_path)
                    .to_string_lossy()
                    .to_string(),
            )
        } else {
            None
        };

        let undo_depth = self.list_snapshot_files().len();

        CanvasStateSummary {
            canvas_dir: self.canvas_dir.to_string_lossy().to_string(),
            active_panel,
            pinned_panels,
            panels,
            panel_data,
            screensaver_path,
            undo_depth,
        }
    }

    /// Dismisses the active dynamic panel (and optionally deletes a saved panel by `id`).
    pub async fn dismiss(&self, remove_id: Option<&str>) -> Result<serde_json::Value> {
        let active_path = self.canvas_dir.join("active.json");
        let pinned_path = self.canvas_dir.join("pinned.json");

        let removed = if let Some(raw_id) = remove_id {
            let slug = validate_panel_id(raw_id)?;
            let panels_dir = self.canvas_dir.join("panels");
            for suffix in ["qml", "json", "data.json"] {
                let target = panels_dir.join(format!("{slug}.{suffix}"));
                if target.exists() {
                    let _ = std::fs::remove_file(&target);
                }
            }
            let _ = self.update_pinned_list(&slug, false);

            // If the deleted panel was active, clear active.json (or fall back to first pinned)
            if let Ok(active_bytes) = std::fs::read(&active_path) {
                if let Ok(active_meta) = serde_json::from_slice::<CanvasPanelMeta>(&active_bytes) {
                    if active_meta.id == slug {
                        let _ = std::fs::remove_file(&active_path);
                    }
                }
            }
            Some(slug)
        } else {
            if active_path.exists() {
                let _ = std::fs::remove_file(&active_path);
            }
            if pinned_path.exists() {
                let _ = std::fs::remove_file(&pinned_path);
            }
            None
        };

        if removed.is_some() {
            self.notify_quickshell(&["reloadCanvasLayout"]).await;
        } else {
            self.notify_quickshell(&["dismissCanvas"]).await;
        }
        self.notify_quickshell(&["previewScreensaver", "false"])
            .await;
        let _ = self.clear_annotations().await;

        Ok(serde_json::json!({
            "dismissed": true,
            "removed_panel": removed,
        }))
    }

    /// Reverts the most recent live canvas or theme mutation in LIFO order.
    pub async fn undo_last(&self) -> Result<CanvasSnapshot> {
        let files = self.list_snapshot_files();
        let latest_file = files.into_iter().next().ok_or_else(|| {
            SensorError::InvalidRequest(
                "No live canvas or theme snapshots available to undo".to_string(),
            )
        })?;

        let bytes = std::fs::read(&latest_file)?;
        let snapshot: CanvasSnapshot = serde_json::from_slice(&bytes)?;

        restore_file_snapshot(
            Path::new(&snapshot.target_path),
            snapshot.previous_content.as_deref(),
        )?;
        if let Some((ref comp_path, ref comp_content)) = snapshot.companion_meta {
            restore_file_snapshot(Path::new(comp_path), comp_content.as_deref())?;
        }
        let active_path = self.canvas_dir.join("active.json");
        if snapshot.kind == "panel" {
            restore_file_snapshot(&active_path, snapshot.previous_active.as_deref())?;
        }

        let _ = std::fs::remove_file(&latest_file);

        // Re-sync live visuals to Quickshell & Hyprland
        if snapshot.kind == "theme" {
            let restored = self.get_theme();
            self.sync_hyprlock_theme_file(&restored);
            let saver_path = self.canvas_dir.join("screensaver.qml");
            if let Ok(restored_saver) = std::fs::read_to_string(&saver_path) {
                let _ = self.stage_live_screensaver(&restored_saver);
            }
            if !self.disable_ipc {
                let _ = HyprlandClient::new()
                    .apply_live_aesthetics(
                        &restored.accent,
                        &restored.border,
                        restored.rounding,
                        restored.gaps_in,
                        restored.gaps_out,
                        restored.blur_enabled,
                    )
                    .await;
            }
            self.notify_quickshell(&["previewScreensaver", "false"])
                .await;
            self.notify_quickshell(&["reloadTheme"]).await;
        } else if snapshot.kind == "screensaver" {
            let saver_path = self.canvas_dir.join("screensaver.qml");
            if let Ok(restored_saver) = std::fs::read_to_string(&saver_path) {
                let _ = self.stage_live_screensaver(&restored_saver);
            }
            self.notify_quickshell(&["previewScreensaver", "false"])
                .await;
            self.notify_quickshell(&["reloadTheme"]).await;
        } else if let Some(ref prev_active) = snapshot.previous_active {
            if let Ok(meta) = serde_json::from_str::<CanvasPanelMeta>(prev_active) {
                let rev = next_revision();
                let live_str = std::fs::read_to_string(&meta.qml_path)
                    .ok()
                    .and_then(|src| self.stage_live_qml("panel", rev, "Panel.qml", &src).ok())
                    .map_or_else(
                        || meta.qml_path.clone(),
                        |p| p.to_string_lossy().to_string(),
                    );
                let rev_str = rev.to_string();
                self.notify_quickshell(&["reloadCanvas", &live_str, &meta.title, &rev_str])
                    .await;
            }
        } else {
            self.notify_quickshell(&["dismissCanvas"]).await;
        }

        Ok(snapshot)
    }

    /// Validates and persists live on-screen LCARS annotations, notifying Quickshell's
    /// click-through overlay layer to render them immediately.
    pub async fn set_annotations(
        &self,
        mut annotations: Vec<ScreenAnnotation>,
        summary: &str,
        ttl_secs: u64,
    ) -> Result<AnnotationOverlayState> {
        if annotations.is_empty() {
            return Err(SensorError::InvalidRequest(
                "At least one annotation is required (use canvas_clear_annotations to dismiss)"
                    .to_string(),
            ));
        }
        if annotations.len() > MAX_ANNOTATIONS {
            return Err(SensorError::InvalidRequest(format!(
                "Too many annotations ({} > max {MAX_ANNOTATIONS})",
                annotations.len()
            )));
        }

        let default_accent = self.get_theme().accent;
        for ann in &mut annotations {
            let kind_lc = ann.kind.trim().to_ascii_lowercase();
            if !matches!(kind_lc.as_str(), "box" | "callout" | "arrow" | "spotlight") {
                return Err(SensorError::InvalidRequest(format!(
                    "Unsupported annotation kind '{}' (expected box, callout, arrow, or spotlight)",
                    ann.kind
                )));
            }
            ann.kind = kind_lc;
            if !(0..=16_384).contains(&ann.x) || !(0..=16_384).contains(&ann.y) {
                return Err(SensorError::InvalidRequest(format!(
                    "Annotation origin ({}, {}) out of bounds 0..=16384",
                    ann.x, ann.y
                )));
            }
            if ann.kind == "arrow" {
                let (Some(tx), Some(ty)) = (ann.to_x, ann.to_y) else {
                    return Err(SensorError::InvalidRequest(
                        "Arrow annotations require both to_x and to_y coordinates".to_string(),
                    ));
                };
                if !(0..=16_384).contains(&tx) || !(0..=16_384).contains(&ty) {
                    return Err(SensorError::InvalidRequest(format!(
                        "Arrow target ({tx}, {ty}) out of bounds 0..=16384"
                    )));
                }
            } else {
                if ann.width == 0 {
                    ann.width = 180;
                }
                if ann.height == 0 {
                    ann.height = 44;
                }
                if ann.width > 16_384 || ann.height > 16_384 {
                    return Err(SensorError::InvalidRequest(format!(
                        "Annotation dimensions {}x{} out of bounds",
                        ann.width, ann.height
                    )));
                }
            }
            if ann.label.chars().count() > 160 {
                ann.label = ann.label.chars().take(160).collect();
            }
            if let Some(ref raw_color) = ann.color {
                validate_hex_color(raw_color)?;
                ann.color = Some(raw_color.trim().to_string());
            } else {
                ann.color = Some(default_accent.clone());
            }
        }

        std::fs::create_dir_all(&self.canvas_dir)?;
        let clamped_ttl = ttl_secs.clamp(2, 120);
        let now = now_epoch_secs();
        let state = AnnotationOverlayState {
            annotations,
            summary: summary.chars().take(200).collect(),
            ttl_secs: clamped_ttl,
            revision: next_revision(),
            expires_at: now.saturating_add(clamped_ttl),
        };
        let path = self.canvas_dir.join("annotations.json");
        std::fs::write(&path, serde_json::to_vec_pretty(&state)?)?;
        self.notify_quickshell(&["reloadAnnotations"]).await;
        Ok(state)
    }

    /// Reads the currently active on-screen annotation overlay state, returning empty if expired.
    #[must_use]
    pub fn get_annotations(&self) -> AnnotationOverlayState {
        let path = self.canvas_dir.join("annotations.json");
        let Ok(bytes) = std::fs::read(&path) else {
            return AnnotationOverlayState::default();
        };
        let Ok(state) = serde_json::from_slice::<AnnotationOverlayState>(&bytes) else {
            return AnnotationOverlayState::default();
        };
        if state.expires_at > 0 && now_epoch_secs() > state.expires_at {
            return AnnotationOverlayState::default();
        }
        state
    }

    /// Clears any active on-screen visual annotations immediately.
    pub async fn clear_annotations(&self) -> Result<bool> {
        let path = self.canvas_dir.join("annotations.json");
        let existed = if path.exists() {
            let _ = std::fs::remove_file(&path);
            true
        } else {
            false
        };
        self.notify_quickshell(&["clearAnnotations"]).await;
        Ok(existed)
    }

    fn stage_live_screensaver(&self, qml_source: &str) -> Result<PathBuf> {
        let rev = next_revision();
        let path = self.stage_live_qml("saver", rev, "Screensaver.qml", qml_source)?;
        let _ = std::fs::write(
            self.canvas_dir.join("live_screensaver.path"),
            path.to_string_lossy().as_bytes(),
        );
        Ok(path)
    }

    /// Writes a QML payload into a fresh revision subdirectory (`live/<prefix>_<rev>/<filename>`)
    /// so Qt6's `QQmlTypeLoader` directory cache never emits stale "File name case mismatch" errors
    /// when hot-loading new dynamic panels or screensavers in the same running Quickshell process.
    fn stage_live_qml(
        &self,
        prefix: &str,
        rev: u64,
        filename: &str,
        qml_source: &str,
    ) -> Result<PathBuf> {
        let live_root = self.canvas_dir.join("live");
        let dir = live_root.join(format!("{prefix}_{rev}"));
        std::fs::create_dir_all(&dir)?;
        let target = dir.join(filename);
        std::fs::write(&target, qml_source)?;

        // Keep at most 12 recent revision directories per prefix, never pruning active/pinned dirs
        let protected_dirs = self.protected_live_dirs();
        if let Ok(entries) = std::fs::read_dir(&live_root) {
            let match_prefix = format!("{prefix}_");
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with(&match_prefix))
                })
                .collect();
            dirs.sort();
            if dirs.len() > 12 {
                for stale in &dirs[..dirs.len() - 12] {
                    if !protected_dirs.contains(stale) {
                        let _ = std::fs::remove_dir_all(stale);
                    }
                }
            }
        }

        Ok(target)
    }

    fn read_pinned_ids(&self) -> Vec<String> {
        std::fs::read(self.canvas_dir.join("pinned.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
            .unwrap_or_default()
    }

    fn update_pinned_list(&self, slug: &str, pinned: bool) -> Result<()> {
        let mut ids = self.read_pinned_ids();
        ids.retain(|existing| existing != slug);
        if pinned {
            ids.push(slug.to_string());
            while ids.len() > MAX_PINNED_PANELS {
                let evicted = ids.remove(0);
                let evicted_meta_path = self
                    .canvas_dir
                    .join("panels")
                    .join(format!("{evicted}.json"));
                if let Ok(bytes) = std::fs::read(&evicted_meta_path) {
                    if let Ok(mut meta) = serde_json::from_slice::<CanvasPanelMeta>(&bytes) {
                        meta.pinned = false;
                        if let Ok(out) = serde_json::to_vec_pretty(&meta) {
                            let _ = std::fs::write(&evicted_meta_path, out);
                        }
                    }
                }
            }
        }
        std::fs::create_dir_all(&self.canvas_dir)?;
        std::fs::write(
            self.canvas_dir.join("pinned.json"),
            serde_json::to_vec_pretty(&ids)?,
        )?;
        Ok(())
    }

    fn protected_live_dirs(&self) -> std::collections::HashSet<PathBuf> {
        let mut set = std::collections::HashSet::new();
        for pid in self.read_pinned_ids() {
            let meta_path = self.canvas_dir.join("panels").join(format!("{pid}.json"));
            if let Ok(bytes) = std::fs::read(&meta_path) {
                if let Ok(meta) = serde_json::from_slice::<CanvasPanelMeta>(&bytes) {
                    if let Some(ref lp) = meta.live_qml_path {
                        if let Some(parent) = Path::new(lp).parent() {
                            set.insert(parent.to_path_buf());
                        }
                    }
                }
            }
        }
        if let Ok(bytes) = std::fs::read(self.canvas_dir.join("active.json")) {
            if let Ok(meta) = serde_json::from_slice::<CanvasPanelMeta>(&bytes) {
                if let Some(ref lp) = meta.live_qml_path {
                    if let Some(parent) = Path::new(lp).parent() {
                        set.insert(parent.to_path_buf());
                    }
                }
            }
        }
        set
    }

    fn sync_hyprlock_theme_file(&self, theme: &ThemeConfig) {
        if let Some(parent) = self.theme_path.parent() {
            let hl_path = parent.join("hyprlock-theme.conf");
            let accent = theme.accent.trim_start_matches('#');
            let bg = theme.bg.trim_start_matches('#');
            let surface = theme.surface.trim_start_matches('#');
            let text = theme.text.trim_start_matches('#');
            let muted = theme.muted.trim_start_matches('#');
            let purple = theme.purple.trim_start_matches('#');
            let conf = format!(
                "# Auto-synced live theme variables for hyprlock ({})\n\
                 $iso_accent = rgb({accent})\n\
                 $iso_bg = rgb({bg})\n\
                 $iso_surface = rgb({surface})\n\
                 $iso_text = rgb({text})\n\
                 $iso_muted = rgb({muted})\n\
                 $iso_purple = rgb({purple})\n",
                theme.name
            );
            let _ = std::fs::write(hl_path, conf);
        }
    }

    async fn notify_quickshell(&self, args: &[&str]) {
        if self.disable_ipc
            || std::env::var("ISOLINEAR_NO_QUICKSHELL_IPC")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        {
            return;
        }
        let mut cmd_args = vec!["ipc", "--any-display", "call", "hud"];
        cmd_args.extend_from_slice(args);
        let _ = tokio::process::Command::new("quickshell")
            .args(&cmd_args)
            .output()
            .await;
    }

    fn record_snapshot(&self, snapshot: &CanvasSnapshot) -> Result<()> {
        let history_dir = self.canvas_dir.join("history");
        std::fs::create_dir_all(&history_dir)?;
        let file_path = history_dir.join(format!("{}.json", snapshot.snapshot_id));
        let bytes = serde_json::to_vec_pretty(snapshot)?;
        std::fs::write(file_path, bytes)?;
        Ok(())
    }

    fn list_snapshot_files(&self) -> Vec<PathBuf> {
        let history_dir = self.canvas_dir.join("history");
        let Ok(entries) = std::fs::read_dir(&history_dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
        files
    }
}

fn restore_file_snapshot(path: &Path, prior: Option<&str>) -> Result<()> {
    match prior {
        Some(content) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, content)?;
        }
        None => {
            if path.exists() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Ok(())
}

/// Validates a dynamic panel identifier slug (`[a-z0-9][a-z0-9_-]{0,63}`).
pub fn validate_panel_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(SensorError::InvalidRequest(format!(
            "Panel id '{raw}' must be 1..=64 characters"
        )));
    }
    let mut chars = trimmed.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        return Err(SensorError::InvalidRequest(format!(
            "Panel id '{raw}' must start with an alphanumeric character"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) {
        return Err(SensorError::InvalidRequest(format!(
            "Panel id '{raw}' may only contain lowercase letters, digits, '-' and '_'"
        )));
    }
    Ok(trimmed)
}

fn validate_panel_kind(raw: &str) -> Result<String> {
    let normalized = raw.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "panel" | "schematic" | "dashboard" | "screensaver" => Ok(normalized),
        "" => Ok("panel".to_string()),
        other => Err(SensorError::InvalidRequest(format!(
            "Unsupported panel kind '{other}': expected panel, schematic, dashboard, or screensaver"
        ))),
    }
}

/// Validates a `#RRGGBB` hex color literal.
pub fn validate_hex_color(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    let Some(hex) = trimmed.strip_prefix('#') else {
        return Err(SensorError::InvalidRequest(format!(
            "Invalid color '{raw}': expected #RRGGBB hex format"
        )));
    };
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(SensorError::InvalidRequest(format!(
            "Invalid color '{raw}': expected exactly 6 hex digits after '#'"
        )));
    }
    Ok(())
}

fn validate_wallpaper_style(raw: &str) -> Result<String> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "grid" | "starfield" | "orbital" | "minimal" => Ok(s),
        other => Err(SensorError::InvalidRequest(format!(
            "Unsupported wallpaper_style '{other}': expected grid, starfield, orbital, or minimal"
        ))),
    }
}

fn validate_screensaver_style(raw: &str) -> Result<String> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "starfield" | "orbital_clock" | "telemetry_matrix" | "minimal" => Ok(s),
        other => Err(SensorError::InvalidRequest(format!(
            "Unsupported screensaver_style '{other}': expected starfield, orbital_clock, telemetry_matrix, or minimal"
        ))),
    }
}

/// Validates synthesized QML source for syntax structure and canvas safety boundaries.
///
/// Generated QML renders natively via `QtQuick` bound to read-only telemetry and must not
/// spawn arbitrary host processes (`Quickshell.Io` / `Process`) or exfiltrate host secrets.
pub fn validate_qml_source(source: &str) -> Result<()> {
    if source.trim().is_empty() {
        return Err(SensorError::InvalidRequest(
            "QML source cannot be empty".to_string(),
        ));
    }
    if source.len() > MAX_QML_BYTES {
        return Err(SensorError::InvalidRequest(format!(
            "QML source exceeds maximum size of {MAX_QML_BYTES} bytes"
        )));
    }
    if source.contains('\0') {
        return Err(SensorError::InvalidRequest(
            "QML source cannot contain NUL bytes".to_string(),
        ));
    }
    if !source.contains("import QtQuick") {
        return Err(SensorError::InvalidRequest(
            "QML source must include an `import QtQuick` declaration".to_string(),
        ));
    }

    let forbidden_patterns = [
        "Quickshell.Io",
        "Process {",
        "Process{",
        "Qt.openUrlExternally",
        "XMLHttpRequest",
        "file:///etc",
        "file:///root",
        "file:///persist",
        ".ssh/",
        ".gnupg/",
    ];
    for pat in forbidden_patterns {
        if source.contains(pat) {
            return Err(SensorError::InvalidRequest(format!(
                "QML source contains blocked construct '{pat}'; dynamic canvas panels must remain pure declarative QtQuick UI"
            )));
        }
    }

    // Verify balanced `{` and `}` outside quotes and single-line comments
    let mut depth: i32 = 0;
    let mut in_double_quote = false;
    let mut in_single_quote = false;
    let mut escape = false;

    for line in source.lines() {
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if escape {
                escape = false;
                continue;
            }
            if (in_double_quote || in_single_quote) && ch == '\\' {
                escape = true;
                continue;
            }
            if !in_single_quote && ch == '"' {
                in_double_quote = !in_double_quote;
                continue;
            }
            if !in_double_quote && ch == '\'' {
                in_single_quote = !in_single_quote;
                continue;
            }
            if in_double_quote || in_single_quote {
                continue;
            }
            if ch == '/' && chars.peek() == Some(&'/') {
                break;
            }
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth < 0 {
                    return Err(SensorError::InvalidRequest(
                        "QML source has unmatched closing brace '}'".to_string(),
                    ));
                }
            }
        }
    }

    if depth != 0 {
        return Err(SensorError::InvalidRequest(format!(
            "QML source has unbalanced braces (net depth: {depth})"
        )));
    }

    Ok(())
}

fn next_revision() -> u64 {
    static REV_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = REV_SEQ.fetch_add(1, Ordering::Relaxed);
    now_epoch_secs()
        .saturating_mul(1000)
        .saturating_add(seq % 1000)
}

fn next_snapshot_id(tag: &str) -> String {
    static SNAP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SNAP_SEQ.fetch_add(1, Ordering::Relaxed) % 10_000;
    format!("snap-{:012}-{seq:04}-{tag}", now_epoch_secs())
}

fn default_xdg_state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty() && v != "/homeless-shelter")
                .map(|h| PathBuf::from(h).join(".local/state"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

fn default_xdg_config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty() && v != "/homeless-shelter")
                .map(|h| PathBuf::from(h).join(".config"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_qml_validator_accepts_templates_and_blocks_escapes() {
        for style in ["starfield", "orbital_clock", "telemetry_matrix", "minimal"] {
            let qml = templates::render_screensaver_qml(style, "#00e5ff", "#06070a");
            assert!(
                validate_qml_source(&qml).is_ok(),
                "Built-in screensaver template '{style}' must pass validator"
            );
        }

        let schematic =
            templates::render_schematic_qml("system_schematic", "Core Schematic", "#00e5ff");
        assert!(validate_qml_source(&schematic).is_ok());

        // Block dangerous constructs
        assert!(validate_qml_source("import QtQuick\nimport Quickshell.Io\nItem {}").is_err());
        assert!(
            validate_qml_source("import QtQuick\nItem { Process { command: [\"id\"] } }").is_err()
        );
        assert!(validate_qml_source("import QtQuick\nItem { Component.onCompleted: Qt.openUrlExternally(\"file:///etc/passwd\") }").is_err());
        assert!(
            validate_qml_source("import QtQuick\nItem { Text { text: \"unbalanced\" }").is_err()
        );
        assert!(validate_qml_source("Item {}").is_err());
    }

    #[tokio::test]
    async fn test_canvas_and_theme_lifecycle_with_lifo_undo(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let mgr =
            CanvasManager::with_paths(tmp.path().join("canvas"), tmp.path().join("theme.json"));

        // 1. Apply warm amber theme + orbital screensaver
        let updated = mgr
            .set_theme(&ThemePatch {
                preset: Some("warp_amber".to_string()),
                ..Default::default()
            })
            .await?;
        assert_eq!(updated.name, "warp_amber");
        assert_eq!(updated.accent, "#f5a623");
        assert!(tmp.path().join("canvas/screensaver.qml").is_file());

        // 2. Render dynamic schematic panel
        let qml =
            templates::render_schematic_qml("system_schematic", "Warp Core Status", "#f5a623");
        let meta = mgr
            .render_qml("warp-core", "Warp Core Status", "schematic", &qml)
            .await?;
        assert_eq!(meta.id, "warp-core");
        assert!(Path::new(&meta.qml_path).is_file());

        let summary = mgr.list_panels();
        assert_eq!(summary.panels.len(), 1);
        assert_eq!(summary.undo_depth, 2);

        // 3. LIFO Undo #1 -> reverts dynamic panel
        let snap1 = mgr.undo_last().await?;
        assert_eq!(snap1.kind, "panel");
        assert!(!Path::new(&meta.qml_path).is_file());

        // 4. LIFO Undo #2 -> reverts theme.json back to default
        let snap2 = mgr.undo_last().await?;
        assert_eq!(snap2.kind, "theme");
        assert_eq!(mgr.get_theme().name, "abyssal_cyan");
        assert!(!tmp.path().join("canvas/screensaver.qml").is_file());

        Ok(())
    }

    #[tokio::test]
    async fn test_screen_annotations_lifecycle(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let mgr =
            CanvasManager::with_paths(tmp.path().join("canvas"), tmp.path().join("theme.json"));

        let state = mgr
            .set_annotations(
                vec![
                    ScreenAnnotation {
                        kind: "box".to_string(),
                        x: 20,
                        y: 6,
                        width: 160,
                        height: 28,
                        to_x: None,
                        to_y: None,
                        label: "AMBIENT HUD".to_string(),
                        color: None,
                    },
                    ScreenAnnotation {
                        kind: "arrow".to_string(),
                        x: 400,
                        y: 300,
                        width: 0,
                        height: 0,
                        to_x: Some(120),
                        to_y: Some(24),
                        label: "CLICK HERE".to_string(),
                        color: Some("#f5a623".to_string()),
                    },
                ],
                "Highlighting Ambient HUD launcher",
                15,
            )
            .await?;

        assert_eq!(state.annotations.len(), 2);
        assert_eq!(state.annotations[0].color.as_deref(), Some("#00e5ff"));
        assert_eq!(state.annotations[1].color.as_deref(), Some("#f5a623"));
        assert_eq!(mgr.get_annotations().annotations.len(), 2);

        let cleared = mgr.clear_annotations().await?;
        assert!(cleared);
        assert_eq!(mgr.get_annotations().annotations.len(), 0);
        Ok(())
    }

    #[test]
    fn test_interactive_barkley_hmi_templates_pass_qml_validation() {
        let control =
            templates::render_schematic_qml("control_console", "Barkley Console", "#00e5ff");
        assert!(validate_qml_source(&control).is_ok());
        assert!(control.contains("property var hmiBridge"));
        assert!(control.contains("hmiBridge.setVolume"));
        assert!(control.contains("hmiBridge.setTheme"));

        let streaming =
            templates::render_schematic_qml("streaming_console", "Studio Console", "#f5a623");
        assert!(validate_qml_source(&streaming).is_ok());
        assert!(streaming.contains("property var hmiBridge"));
        assert!(streaming.contains("hmiBridge.setBrightness"));
        assert!(streaming.contains("hmiBridge.media"));

        let inspector =
            templates::render_schematic_qml("data_inspector", "Warp Telemetry", "#00e5ff");
        assert!(validate_qml_source(&inspector).is_ok());
        assert!(inspector.contains("property var canvasData"));
        assert!(inspector.contains("property var hmiBridge"));
        assert!(inspector.contains("canvas_pin"));
    }

    #[tokio::test]
    async fn test_multipanel_pin_focus_and_canvas_data_binding(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let mgr =
            CanvasManager::with_paths(tmp.path().join("canvas"), tmp.path().join("theme.json"));

        let core_qml = templates::render_schematic_qml("system_schematic", "Ship Core", "#00e5ff");
        let core = mgr
            .render_qml_with_options(
                "ship-core",
                "Ship Core",
                "dashboard",
                &core_qml,
                None,
                Some(true),
            )
            .await?;
        assert!(core.pinned);
        assert!(core
            .live_qml_path
            .as_deref()
            .is_some_and(|p| Path::new(p).is_file()));

        let insp_qml =
            templates::render_schematic_qml("data_inspector", "Telemetry CSV", "#00e5ff");
        let csv_data = serde_json::json!({
            "panel_id": "telemetry-csv",
            "file_name": "warp.csv",
            "format": "csv",
            "columns": ["sector", "warp"],
            "rows": [["Alpha", "8.4"]],
        });
        let csv_panel = mgr
            .render_qml_with_options(
                "telemetry-csv",
                "Telemetry CSV",
                "panel",
                &insp_qml,
                Some(&csv_data),
                Some(true),
            )
            .await?;
        assert!(csv_panel.pinned);
        assert!(csv_panel.data_path.is_some());

        let summary = mgr.list_panels();
        assert_eq!(summary.pinned_panels.len(), 2);
        assert_eq!(summary.pinned_panels[0].id, "ship-core");
        assert_eq!(summary.pinned_panels[1].id, "telemetry-csv");
        assert_eq!(
            summary
                .panel_data
                .get("telemetry-csv")
                .and_then(|v| v.get("file_name"))
                .and_then(serde_json::Value::as_str),
            Some("warp.csv")
        );

        // Focus first panel without unpinning second
        let focused = mgr.focus_panel("ship-core").await?;
        assert_eq!(focused.id, "ship-core");
        assert_eq!(
            mgr.list_panels()
                .active_panel
                .as_ref()
                .map(|p| p.id.as_str()),
            Some("ship-core")
        );

        // Pin up to MAX_PINNED_PANELS + 1 and verify oldest is evicted cleanly
        for idx in 1..=2 {
            let pid = format!("extra-{idx}");
            mgr.render_qml_with_options(&pid, &pid, "panel", &core_qml, None, Some(true))
                .await?;
        }
        let after_evict = mgr.list_panels();
        assert_eq!(after_evict.pinned_panels.len(), MAX_PINNED_PANELS);
        assert!(after_evict
            .pinned_panels
            .iter()
            .all(|p| p.id != "ship-core"));

        // Unpin one panel explicitly
        let after_unpin = mgr.pin_panel("telemetry-csv", false).await?;
        assert_eq!(after_unpin.pinned_panels.len(), MAX_PINNED_PANELS - 1);

        Ok(())
    }
}
