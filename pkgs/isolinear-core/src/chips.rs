//! Isolinear Chips — Shareable, Content-Addressed Capability Bundles (Phase 5).
//!
//! An **Isolinear Chip** is a small, reproducible Nix flake + `chip.toml` manifest
//! packaging a synthesized Quickshell QML panel, screensaver, visual theme,
//! declarative NixOS adaptive module, verifier-gated dynamic MCP tool (`mcp_tool`),
//! or multi-asset bundle so capabilities created by one operator's Ship's Computer
//! can be verified by SHA-256 digest and shared cleanly across machines and users.

use crate::error::{IsolinearError, Result};
use crate::path::validate_workspace_path;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

/// Maximum allowed byte size for a chip entrypoint asset (128 KiB).
pub const MAX_CHIP_ASSET_BYTES: usize = 131_072;

/// Maximum allowed byte size for a `chip.toml` manifest (16 KiB).
pub const MAX_MANIFEST_BYTES: usize = 16_384;

/// Filename of the JSON sidecar descriptor for `mcp_tool` chips.
pub const MCP_TOOL_DESCRIPTOR_FILE: &str = "tool.json";

/// Filename of the cryptographic verifier mark stamped by `sensor-array`'s Holodeck verifier.
pub const VERIFIER_MARK_FILE: &str = "verifier_mark.json";

/// Default official community chip registry JSON index URL (`chips/index.json`).
pub const DEFAULT_COMMUNITY_CHIP_INDEX_URL: &str =
    "https://raw.githubusercontent.com/mike10010100/ISOLinear/main/chips/index.json";

/// Built-in MCP tool prefixes that dynamic `mcp_tool` chips are forbidden from shadowing.
pub const RESERVED_MCP_TOOL_PREFIXES: &[&str] = &[
    "systemd_",
    "network_",
    "bluetooth_",
    "power_",
    "display_",
    "system_",
    "audio_",
    "media_",
    "notify_",
    "clipboard_",
    "canvas_",
    "theme_",
    "hyprland_",
    "holodeck_",
    "intent_",
    "fs_",
    "nix_",
    "os_",
    "chip_",
    "screen_",
    "input_",
    "timeline_",
    "orders_",
];

/// Supported Isolinear Chip payload categories.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ChipKind {
    /// Declarative `QtQuick` panel, schematic, or live dashboard loaded into the Dynamic Canvas.
    QmlPanel,
    /// Fullscreen `QtQuick` screensaver loaded into the Quickshell screensaver host.
    Screensaver,
    /// Live visual theme preset JSON (`ThemeConfig` compatible).
    Theme,
    /// Declarative NixOS module drop-in for `modules/adaptive/<id>.nix`.
    AdaptiveModule,
    /// Verifier-gated dynamic MCP tool executed inside a Bubblewrap Holodeck sandbox.
    McpTool,
    /// Multi-asset capability bundle.
    Bundle,
}

impl ChipKind {
    /// Returns the canonical snake-case string identifier for this chip kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::QmlPanel => "qml_panel",
            Self::Screensaver => "screensaver",
            Self::Theme => "theme",
            Self::AdaptiveModule => "adaptive_module",
            Self::McpTool => "mcp_tool",
            Self::Bundle => "bundle",
        }
    }

    /// Parses a string into a [`ChipKind`].
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "qml_panel" | "panel" | "schematic" | "dashboard" => Ok(Self::QmlPanel),
            "screensaver" | "saver" => Ok(Self::Screensaver),
            "theme" => Ok(Self::Theme),
            "adaptive_module" | "nixos_module" | "module" => Ok(Self::AdaptiveModule),
            "mcp_tool" | "tool" | "mcp" => Ok(Self::McpTool),
            "bundle" => Ok(Self::Bundle),
            other => Err(IsolinearError::InvalidConfig(format!(
                "Unsupported chip kind '{other}': expected qml_panel, screensaver, theme, adaptive_module, mcp_tool, or bundle"
            ))),
        }
    }

    /// Returns the default entrypoint filename for this chip kind.
    #[must_use]
    pub const fn default_entrypoint(self) -> &'static str {
        match self {
            Self::QmlPanel => "panel.qml",
            Self::Screensaver => "screensaver.qml",
            Self::Theme => "theme.json",
            Self::AdaptiveModule => "module.nix",
            Self::McpTool => "tool.sh",
            Self::Bundle => "README.md",
        }
    }
}

fn default_mcp_input_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {}
    })
}

fn default_mcp_runtime() -> String {
    "sh".to_string()
}

const fn default_mcp_timeout_secs() -> u64 {
    20
}

fn default_verifier_args() -> serde_json::Value {
    serde_json::json!({})
}

/// Sidecar `tool.json` descriptor defining a dynamic `mcp_tool` Isolinear Chip.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpToolDescriptor {
    /// Dynamic MCP tool name registered in `sensor-array` (must not shadow built-in prefixes).
    pub tool_name: String,
    /// Concise description exposed to the LLM in `tools/list`.
    pub description: String,
    /// JSON Schema (`"type": "object"`) describing tool input parameters.
    #[serde(default = "default_mcp_input_schema")]
    pub input_schema: serde_json::Value,
    /// Execution runtime inside the Bubblewrap Holodeck sandbox (`"sh"` or `"python3"`).
    #[serde(default = "default_mcp_runtime")]
    pub runtime: String,
    /// Whether outbound network access is granted inside Bubblewrap (default: `false`, offline).
    #[serde(default)]
    pub allow_network: bool,
    /// Maximum execution duration per invocation in seconds (`5..=60`, default: `20`).
    #[serde(default = "default_mcp_timeout_secs")]
    pub timeout_secs: u64,
    /// Deterministic JSON arguments passed as `ISOLINEAR_TOOL_ARGS` during `chip_verify`.
    #[serde(default = "default_verifier_args")]
    pub verifier_args: serde_json::Value,
    /// Optional substring that must appear in stdout during `chip_verify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verifier_expect_substring: Option<String>,
    /// If true, stdout during `chip_verify` must parse as valid JSON.
    #[serde(default)]
    pub verifier_expect_json: bool,
}

/// Cryptographic verifier mark (`verifier_mark.json`) stamped strictly by `sensor-array`'s
/// deterministic Holodeck verifier after a dynamic `mcp_tool` passes its verification run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifierMark {
    /// Chip manifest slug id that was verified.
    pub chip_id: String,
    /// Dynamic MCP tool name bound to this mark.
    pub tool_name: String,
    /// SHA-256 integrity digest (`sha256:<64-hex>`) of the entrypoint script.
    pub entrypoint_integrity: String,
    /// SHA-256 integrity digest (`sha256:<64-hex>`) of `tool.json`.
    pub descriptor_integrity: String,
    /// Exit code observed during deterministic Holodeck verification (must be `0`).
    pub verifier_exit_code: i32,
    /// Unix epoch seconds when verification completed.
    pub verified_at: u64,
    /// Canonical SHA-256 digest binding all fields of this verifier mark together.
    pub mark_digest: String,
}

impl VerifierMark {
    /// Computes the canonical SHA-256 binding digest for a [`VerifierMark`].
    #[must_use]
    pub fn compute_digest(
        chip_id: &str,
        tool_name: &str,
        entrypoint_integrity: &str,
        descriptor_integrity: &str,
        verifier_exit_code: i32,
        verified_at: u64,
    ) -> String {
        let preimage = format!(
            "isolinear-verifier-mark-v1\n{chip_id}\n{tool_name}\n{entrypoint_integrity}\n{descriptor_integrity}\n{verifier_exit_code}\n{verified_at}\n"
        );
        format_integrity(preimage.as_bytes())
    }

    /// Constructs a newly stamped [`VerifierMark`] with a freshly computed `mark_digest`.
    #[must_use]
    pub fn new(
        chip_id: String,
        tool_name: String,
        entrypoint_integrity: String,
        descriptor_integrity: String,
        verifier_exit_code: i32,
        verified_at: u64,
    ) -> Self {
        let mark_digest = Self::compute_digest(
            &chip_id,
            &tool_name,
            &entrypoint_integrity,
            &descriptor_integrity,
            verifier_exit_code,
            verified_at,
        );
        Self {
            chip_id,
            tool_name,
            entrypoint_integrity,
            descriptor_integrity,
            verifier_exit_code,
            verified_at,
            mark_digest,
        }
    }

    /// Verifies that this mark binds to the live chip id, tool name, entrypoint digest,
    /// descriptor digest, clean exit code (`0`), and intact canonical `mark_digest`.
    #[must_use]
    pub fn verify(
        &self,
        chip_id: &str,
        tool_name: &str,
        current_entrypoint_integrity: &str,
        current_descriptor_integrity: &str,
    ) -> bool {
        if self.verifier_exit_code != 0
            || self.chip_id != chip_id
            || self.tool_name != tool_name
            || self.entrypoint_integrity != current_entrypoint_integrity
            || self.descriptor_integrity != current_descriptor_integrity
        {
            return false;
        }
        let expected = Self::compute_digest(
            &self.chip_id,
            &self.tool_name,
            &self.entrypoint_integrity,
            &self.descriptor_integrity,
            self.verifier_exit_code,
            self.verified_at,
        );
        self.mark_digest == expected
    }
}

/// Declarative `chip.toml` manifest describing an Isolinear Chip.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChipManifest {
    /// Unique lowercase slug identifier (`[a-z0-9][a-z0-9_-]{0,63}`).
    pub id: String,
    /// Human-readable title displayed in the HUD and registry listings.
    pub name: String,
    /// Semantic version string (`major.minor.patch`).
    pub version: String,
    /// Chip payload category.
    pub kind: ChipKind,
    /// Concise summary of what this chip provides.
    pub description: String,
    /// Author name or handle.
    pub author: String,
    /// Searchable tags for chip discovery.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Safe relative entrypoint file inside the chip directory.
    pub entrypoint: String,
    /// Optional nixpkgs attribute names referenced or installed by this chip.
    #[serde(default)]
    pub nixpkgs_packages: Vec<String>,
    /// Optional content-addressed integrity digest (`sha256:<64-lowercase-hex>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
}

/// Resolved chip metadata returned by search, inspect, create, install, and export operations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChipRecord {
    /// Validated chip manifest.
    pub manifest: ChipManifest,
    /// Directory containing `chip.toml`, `flake.nix`, and the entrypoint asset.
    pub chip_dir: String,
    /// Absolute path to the validated entrypoint file.
    pub entrypoint_path: String,
    /// Whether this chip is currently installed in the operator's local chip library.
    pub installed: bool,
    /// Computed SHA-256 digest of the entrypoint file (`sha256:<64-hex>`).
    pub computed_integrity: String,
    /// Whether the manifest's declared integrity (if present) matches `computed_integrity`.
    pub integrity_verified: bool,
    /// Validated `tool.json` descriptor when `manifest.kind == ChipKind::McpTool`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_tool: Option<McpToolDescriptor>,
    /// Optional cryptographic verifier mark stamped by `sensor-array`'s Holodeck verifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verifier_mark: Option<VerifierMark>,
    /// True only when an installed `mcp_tool` chip carries an intact, matching [`VerifierMark`].
    #[serde(default)]
    pub runtime_verified: bool,
}

/// Parsed remote Git/GitHub/flake chip reference (e.g. `github:owner/repo#chip-id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteChipSpec {
    /// Canonical `git clone` URL (`https://...` or `file://...`).
    pub clone_url: String,
    /// Optional subpath or chip slug inside the cloned repository.
    pub subpath: Option<String>,
}

/// Entry in a shareable JSON chip registry index (`chips/index.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChipIndexEntry {
    /// Unique chip slug identifier.
    pub id: String,
    /// Human-readable title.
    pub name: String,
    /// Semantic version string.
    pub version: String,
    /// Chip payload category.
    pub kind: ChipKind,
    /// Concise summary of the chip.
    pub description: String,
    /// Author name or handle.
    pub author: String,
    /// Searchable tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Remote install reference (`github:owner/repo#id` or `https://...`).
    pub source: String,
    /// Optional expected SHA-256 digest (`sha256:<64-hex>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
}

/// Shareable JSON registry index listing community or organization Isolinear Chips.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChipRegistryIndex {
    /// Index schema version (currently `1`).
    pub schema_version: u32,
    /// Registry display name.
    pub registry: String,
    /// Available chips in this registry.
    pub chips: Vec<ChipIndexEntry>,
}

/// Unified gallery entry merging local installed chips, local registries, and remote community indexes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChipGalleryEntry {
    /// Unique chip slug identifier.
    pub id: String,
    /// Human-readable display title.
    pub name: String,
    /// Semantic version string.
    pub version: String,
    /// Chip payload category.
    pub kind: ChipKind,
    /// Concise summary of what this chip provides.
    pub description: String,
    /// Author name or handle.
    pub author: String,
    /// Searchable tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Whether this chip is currently installed in the local chip library.
    pub installed: bool,
    /// Whether SHA-256 content integrity verified cleanly.
    pub integrity_verified: bool,
    /// True when an installed `mcp_tool` chip carries a valid Holodeck `VerifierMark`.
    pub runtime_verified: bool,
    /// Optional content-addressed SHA-256 digest (`sha256:<64-hex>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
    /// Registered dynamic MCP tool name (for `mcp_tool` chips).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Install target (local slug, directory path, or remote `github:owner/repo#id` ref).
    pub source: String,
    /// Discovery origin (`"installed"`, `"local_registry"`, or `"community_index"`).
    pub origin: String,
}

/// Returns the default XDG cache path for the community chip registry index (`chip-index.json`).
#[must_use]
pub fn default_chip_index_cache_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("ISOLINEAR_CHIP_INDEX_CACHE") {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit);
        }
    }
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty() && v != "/homeless-shelter")
                .map(|h| PathBuf::from(h).join(".cache"))
        })
        .unwrap_or_else(std::env::temp_dir)
        .join("isolinear/chip-index.json")
}

/// Loads a previously cached community [`ChipRegistryIndex`] from disk, returning `None` if absent or malformed.
#[must_use]
pub fn load_cached_chip_index(cache_path: &Path) -> Option<ChipRegistryIndex> {
    let text = std::fs::read_to_string(cache_path).ok()?;
    serde_json::from_str::<ChipRegistryIndex>(&text).ok()
}

/// Persists a fetched community [`ChipRegistryIndex`] atomically to `cache_path`.
pub fn save_cached_chip_index(cache_path: &Path, index: &ChipRegistryIndex) -> Result<()> {
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(index).map_err(|e| {
        IsolinearError::InvalidConfig(format!("Failed serializing chip index: {e}"))
    })?;
    let tmp = cache_path.with_extension("json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, cache_path)?;
    Ok(())
}

/// Merges local installed/registry [`ChipRecord`]s with an optional remote [`ChipRegistryIndex`].
///
/// Produces a deduplicated, sorted list of [`ChipGalleryEntry`] items for the HUD and CLI.
#[must_use]
pub fn merge_chip_gallery(
    local_records: &[ChipRecord],
    remote_index: Option<&ChipRegistryIndex>,
    query: Option<&str>,
    kind_filter: Option<ChipKind>,
) -> Vec<ChipGalleryEntry> {
    let mut by_id: std::collections::BTreeMap<String, ChipGalleryEntry> =
        std::collections::BTreeMap::new();

    for rec in local_records {
        by_id.insert(
            rec.manifest.id.clone(),
            ChipGalleryEntry {
                id: rec.manifest.id.clone(),
                name: rec.manifest.name.clone(),
                version: rec.manifest.version.clone(),
                kind: rec.manifest.kind,
                description: rec.manifest.description.clone(),
                author: rec.manifest.author.clone(),
                tags: rec.manifest.tags.clone(),
                installed: rec.installed,
                integrity_verified: rec.integrity_verified,
                runtime_verified: rec.runtime_verified,
                integrity: Some(rec.computed_integrity.clone()),
                tool_name: rec.mcp_tool.as_ref().map(|d| d.tool_name.clone()),
                source: rec.manifest.id.clone(),
                origin: if rec.installed {
                    "installed".to_string()
                } else {
                    "local_registry".to_string()
                },
            },
        );
    }

    if let Some(idx) = remote_index {
        for entry in filter_registry_index(idx, query, kind_filter) {
            by_id
                .entry(entry.id.clone())
                .or_insert_with(|| ChipGalleryEntry {
                    id: entry.id,
                    name: entry.name,
                    version: entry.version,
                    kind: entry.kind,
                    description: entry.description,
                    author: entry.author,
                    tags: entry.tags,
                    installed: false,
                    integrity_verified: entry.integrity.is_some(),
                    runtime_verified: false,
                    integrity: entry.integrity,
                    tool_name: None,
                    source: entry.source,
                    origin: "community_index".to_string(),
                });
        }
    }

    let mut out: Vec<ChipGalleryEntry> = by_id.into_values().collect();
    out.sort_by(|a, b| b.installed.cmp(&a.installed).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Parses and validates a remote Git/GitHub/flake chip reference.
///
/// Supported formats:
/// - `github:<owner>/<repo>`
/// - `github:<owner>/<repo>/<subdir>`
/// - `github:<owner>/<repo>#<chip-id-or-subdir>`
/// - `https://<host>/<path>` (with optional `#<chip-id-or-subdir>`)
/// - `git+file://<local-repo-path>` (with optional `#<chip-id-or-subdir>`)
pub fn parse_remote_chip_ref(raw: &str) -> Result<Option<RemoteChipSpec>> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("github:") {
        let (path_part, frag) = rest
            .split_once('#')
            .map_or((rest, None), |(p, f)| (p, Some(f)));
        let segments: Vec<&str> = path_part.split('/').filter(|s| !s.is_empty()).collect();
        if segments.len() < 2 {
            return Err(IsolinearError::InvalidConfig(format!(
                "Invalid GitHub chip ref '{raw}': expected github:<owner>/<repo>[/<subpath>][#<chip>]"
            )));
        }
        let owner = validate_git_segment(segments[0], "owner")?;
        let repo = validate_git_segment(segments[1], "repo")?;
        let subpath = if let Some(f) = frag {
            Some(validate_chip_entrypoint(f)?)
        } else if segments.len() > 2 {
            Some(validate_chip_entrypoint(&segments[2..].join("/"))?)
        } else {
            None
        };
        return Ok(Some(RemoteChipSpec {
            clone_url: format!("https://github.com/{owner}/{repo}.git"),
            subpath,
        }));
    }

    if trimmed.starts_with("https://") {
        let (url_part, frag) = trimmed
            .split_once('#')
            .map_or((trimmed, None), |(u, f)| (u, Some(f)));
        if url_part.len() <= "https://".len()
            || url_part.contains(char::is_whitespace)
            || url_part.contains('\0')
            || url_part.starts_with('-')
        {
            return Err(IsolinearError::InvalidConfig(format!(
                "Invalid HTTPS chip URL '{raw}'"
            )));
        }
        let subpath = match frag {
            Some(f) if !f.trim().is_empty() => Some(validate_chip_entrypoint(f)?),
            _ => None,
        };
        return Ok(Some(RemoteChipSpec {
            clone_url: url_part.to_string(),
            subpath,
        }));
    }

    if let Some(file_part) = trimmed.strip_prefix("git+file://") {
        let (path_part, frag) = file_part
            .split_once('#')
            .map_or((file_part, None), |(p, f)| (p, Some(f)));
        let valid_repo = validate_workspace_path(Path::new(path_part))?;
        let subpath = match frag {
            Some(f) if !f.trim().is_empty() => Some(validate_chip_entrypoint(f)?),
            _ => None,
        };
        return Ok(Some(RemoteChipSpec {
            clone_url: format!("file://{}", valid_repo.display()),
            subpath,
        }));
    }

    Ok(None)
}

fn validate_git_segment<'a>(raw: &'a str, field: &str) -> Result<&'a str> {
    if raw.is_empty()
        || raw.len() > 100
        || raw.starts_with('-')
        || raw.contains("..")
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Invalid GitHub {field} segment '{raw}'"
        )));
    }
    Ok(raw)
}

/// Parses and filters a JSON [`ChipRegistryIndex`] document by optional query and kind.
#[must_use]
pub fn filter_registry_index(
    index: &ChipRegistryIndex,
    query: Option<&str>,
    kind_filter: Option<ChipKind>,
) -> Vec<ChipIndexEntry> {
    let q = query
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let mut matches: Vec<ChipIndexEntry> = index
        .chips
        .iter()
        .filter(|entry| {
            if let Some(k) = kind_filter {
                if entry.kind != k {
                    return false;
                }
            }
            if let Some(ref needle) = q {
                let hay = format!(
                    "{} {} {} {} {}",
                    entry.id,
                    entry.name,
                    entry.description,
                    entry.author,
                    entry.tags.join(" ")
                )
                .to_ascii_lowercase();
                return needle.split_whitespace().all(|tok| hay.contains(tok));
            }
            true
        })
        .cloned()
        .collect();
    matches.sort_by(|a, b| a.id.cmp(&b.id));
    matches
}

/// Validates a chip slug identifier (`[a-z0-9][a-z0-9_-]{0,63}`).
pub fn validate_chip_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip id '{raw}' must be 1..=64 characters"
        )));
    }
    let mut chars = trimmed.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip id '{raw}' must start with an ASCII letter or digit"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip id '{raw}' may only contain lowercase ASCII letters, digits, '-' and '_'"
        )));
    }
    Ok(trimmed)
}

/// Validates a semantic version (`MAJOR.MINOR.PATCH`).
pub fn validate_chip_version(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() != 3
        || !parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip version '{raw}' must be a valid SemVer string (e.g. '1.0.0')"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates that a chip entrypoint is a safe relative path without traversal components.
pub fn validate_chip_entrypoint(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip entrypoint '{raw}' must be 1..=128 characters"
        )));
    }
    if trimmed.contains('\0') || trimmed.contains('\\') || trimmed.starts_with('/') {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip entrypoint '{raw}' must be a safe relative POSIX path"
        )));
    }
    let rel = Path::new(trimmed);
    let mut has_normal = false;
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.starts_with('.') {
                    return Err(IsolinearError::InvalidConfig(format!(
                        "Chip entrypoint '{raw}' may not reference hidden dotfiles"
                    )));
                }
                has_normal = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(IsolinearError::InvalidConfig(format!(
                    "Chip entrypoint '{raw}' contains forbidden path traversal component"
                )));
            }
        }
    }
    if !has_normal {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip entrypoint '{raw}' must point to a file"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates a nixpkgs package attribute identifier.
pub fn validate_nixpkgs_attr(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(IsolinearError::InvalidConfig(format!(
            "Nixpkgs attribute '{raw}' must be 1..=128 characters"
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
        || trimmed.starts_with('-')
        || trimmed.contains("..")
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Invalid nixpkgs package attribute '{raw}'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates a dynamic `mcp_tool` name (`[a-z][a-z0-9_]{2,47}`), rejecting reserved built-in
/// prefixes so dynamic chips can never shadow native OS tools.
pub fn validate_mcp_tool_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() < 3 || trimmed.len() > 48 {
        return Err(IsolinearError::InvalidConfig(format!(
            "Dynamic MCP tool name '{raw}' must be 3..=48 characters"
        )));
    }
    let mut chars = trimmed.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_lowercase()) {
        return Err(IsolinearError::InvalidConfig(format!(
            "Dynamic MCP tool name '{raw}' must start with a lowercase ASCII letter"
        )));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        || trimmed.ends_with('_')
        || trimmed.contains("__")
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Dynamic MCP tool name '{raw}' may only contain lowercase letters, digits, and single '_' separators"
        )));
    }
    if matches!(trimmed.as_str(), "propose_action_card" | "undo_last_action")
        || RESERVED_MCP_TOOL_PREFIXES
            .iter()
            .any(|prefix| trimmed.starts_with(prefix))
    {
        return Err(IsolinearError::InvalidConfig(format!(
            "Dynamic MCP tool name '{trimmed}' uses a reserved built-in tool prefix and cannot shadow native Sensor Array tools"
        )));
    }
    Ok(trimmed)
}

/// Validates and normalizes a [`McpToolDescriptor`] (`tool.json`).
pub fn validate_mcp_tool_descriptor(desc: &McpToolDescriptor) -> Result<McpToolDescriptor> {
    let tool_name = validate_mcp_tool_name(&desc.tool_name)?;
    let description = desc.description.trim().to_string();
    if description.is_empty() || description.len() > 512 {
        return Err(IsolinearError::InvalidConfig(
            "MCP tool descriptor 'description' must be 1..=512 characters".to_string(),
        ));
    }
    if !desc.input_schema.is_object() {
        return Err(IsolinearError::InvalidConfig(
            "MCP tool descriptor 'input_schema' must be a JSON object".to_string(),
        ));
    }
    if let Some(schema_type) = desc
        .input_schema
        .get("type")
        .and_then(serde_json::Value::as_str)
    {
        if schema_type != "object" {
            return Err(IsolinearError::InvalidConfig(format!(
                "MCP tool descriptor input_schema.type must be 'object', got '{schema_type}'"
            )));
        }
    }
    let runtime = desc.runtime.trim().to_ascii_lowercase();
    if !matches!(runtime.as_str(), "sh" | "python3") {
        return Err(IsolinearError::InvalidConfig(format!(
            "Unsupported MCP tool runtime '{runtime}': expected 'sh' or 'python3'"
        )));
    }
    if !desc.verifier_args.is_object() {
        return Err(IsolinearError::InvalidConfig(
            "MCP tool descriptor 'verifier_args' must be a JSON object".to_string(),
        ));
    }
    let verifier_expect_substring = match &desc.verifier_expect_substring {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else if trimmed.len() > 256 || trimmed.contains('\0') {
                return Err(IsolinearError::InvalidConfig(
                    "MCP tool descriptor 'verifier_expect_substring' must be <= 256 characters without NUL bytes".to_string(),
                ));
            } else {
                Some(trimmed.to_string())
            }
        }
        None => None,
    };
    let timeout_secs = if desc.timeout_secs == 0 {
        default_mcp_timeout_secs()
    } else {
        desc.timeout_secs.clamp(5, 60)
    };

    Ok(McpToolDescriptor {
        tool_name,
        description,
        input_schema: desc.input_schema.clone(),
        runtime,
        allow_network: desc.allow_network,
        timeout_secs,
        verifier_args: desc.verifier_args.clone(),
        verifier_expect_substring,
        verifier_expect_json: desc.verifier_expect_json,
    })
}

/// Validates all fields of a [`ChipManifest`], returning a normalized copy.
pub fn validate_manifest(manifest: &ChipManifest) -> Result<ChipManifest> {
    let id = validate_chip_id(&manifest.id)?;
    let version = validate_chip_version(&manifest.version)?;
    let entrypoint = validate_chip_entrypoint(&manifest.entrypoint)?;

    let name = manifest.name.trim().to_string();
    if name.is_empty() || name.len() > 120 {
        return Err(IsolinearError::InvalidConfig(
            "Chip name must be 1..=120 characters".to_string(),
        ));
    }
    let description = manifest.description.trim().to_string();
    if description.is_empty() || description.len() > 512 {
        return Err(IsolinearError::InvalidConfig(
            "Chip description must be 1..=512 characters".to_string(),
        ));
    }
    let author = manifest.author.trim().to_string();
    if author.is_empty() || author.len() > 120 {
        return Err(IsolinearError::InvalidConfig(
            "Chip author must be 1..=120 characters".to_string(),
        ));
    }

    let mut tags = Vec::new();
    for t in &manifest.tags {
        let cleaned = t.trim().to_ascii_lowercase();
        if !cleaned.is_empty() {
            if cleaned.len() > 48
                || !cleaned
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            {
                return Err(IsolinearError::InvalidConfig(format!(
                    "Invalid chip tag '{t}'"
                )));
            }
            if !tags.contains(&cleaned) {
                tags.push(cleaned);
            }
        }
    }

    let mut nixpkgs_packages = Vec::new();
    for pkg in &manifest.nixpkgs_packages {
        let valid = validate_nixpkgs_attr(pkg)?;
        if !nixpkgs_packages.contains(&valid) {
            nixpkgs_packages.push(valid);
        }
    }

    let integrity = match &manifest.integrity {
        Some(raw) if !raw.trim().is_empty() => {
            let trimmed = raw.trim().to_ascii_lowercase();
            let Some(hex) = trimmed.strip_prefix("sha256:") else {
                return Err(IsolinearError::InvalidConfig(format!(
                    "Unsupported integrity format '{raw}': expected 'sha256:<64-hex>'"
                )));
            };
            if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(IsolinearError::InvalidConfig(format!(
                    "Invalid sha256 integrity digest '{raw}'"
                )));
            }
            Some(trimmed)
        }
        _ => None,
    };

    Ok(ChipManifest {
        id,
        name,
        version,
        kind: manifest.kind,
        description,
        author,
        tags,
        entrypoint,
        nixpkgs_packages,
        integrity,
    })
}

/// Validates chip entrypoint asset contents against kind-specific safety boundaries.
pub fn validate_chip_asset(kind: ChipKind, content: &str) -> Result<()> {
    if content.trim().is_empty() {
        return Err(IsolinearError::InvalidConfig(
            "Chip entrypoint content cannot be empty".to_string(),
        ));
    }
    if content.len() > MAX_CHIP_ASSET_BYTES {
        return Err(IsolinearError::InvalidConfig(format!(
            "Chip entrypoint exceeds maximum size of {MAX_CHIP_ASSET_BYTES} bytes"
        )));
    }
    if content.contains('\0') {
        return Err(IsolinearError::InvalidConfig(
            "Chip entrypoint cannot contain NUL bytes".to_string(),
        ));
    }

    match kind {
        ChipKind::QmlPanel | ChipKind::Screensaver => validate_safe_qml(content),
        ChipKind::Theme => {
            let val: serde_json::Value = serde_json::from_str(content).map_err(|e| {
                IsolinearError::InvalidConfig(format!("Invalid theme JSON payload: {e}"))
            })?;
            if !val.is_object() {
                return Err(IsolinearError::InvalidConfig(
                    "Theme chip payload must be a JSON object".to_string(),
                ));
            }
            Ok(())
        }
        ChipKind::AdaptiveModule => {
            if !content.contains('{') || !content.contains('}') {
                return Err(IsolinearError::InvalidConfig(
                    "Adaptive NixOS module chip must contain a Nix attribute set ('{ ... }')"
                        .to_string(),
                ));
            }
            for blocked in ["/persist/secrets", ".ssh/", ".gnupg/", "shadow"] {
                if content.contains(blocked) {
                    return Err(IsolinearError::InvalidConfig(format!(
                        "Adaptive module chip contains blocked credential reference '{blocked}'"
                    )));
                }
            }
            Ok(())
        }
        ChipKind::McpTool => {
            for blocked in [
                "/persist/secrets",
                ".ssh/",
                ".gnupg/",
                ".aws/",
                "/etc/shadow",
            ] {
                if content.contains(blocked) {
                    return Err(IsolinearError::InvalidConfig(format!(
                        "MCP tool chip contains blocked credential reference '{blocked}'"
                    )));
                }
            }
            Ok(())
        }
        ChipKind::Bundle => Ok(()),
    }
}

fn validate_safe_qml(source: &str) -> Result<()> {
    if !source.contains("import QtQuick") {
        return Err(IsolinearError::InvalidConfig(
            "QML chip must include an `import QtQuick` declaration".to_string(),
        ));
    }
    let forbidden = [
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
    for pat in forbidden {
        if source.contains(pat) {
            return Err(IsolinearError::InvalidConfig(format!(
                "QML chip contains blocked construct '{pat}'; QML chips must remain pure declarative QtQuick"
            )));
        }
    }

    let mut depth: i32 = 0;
    let mut in_double = false;
    let mut in_single = false;
    let mut escape = false;
    for line in source.lines() {
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if escape {
                escape = false;
                continue;
            }
            if (in_double || in_single) && ch == '\\' {
                escape = true;
                continue;
            }
            if !in_single && ch == '"' {
                in_double = !in_double;
                continue;
            }
            if !in_double && ch == '\'' {
                in_single = !in_single;
                continue;
            }
            if in_double || in_single {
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
                    return Err(IsolinearError::InvalidConfig(
                        "QML chip has unmatched closing brace '}'".to_string(),
                    ));
                }
            }
        }
    }
    if depth != 0 {
        return Err(IsolinearError::InvalidConfig(format!(
            "QML chip has unbalanced braces (net depth: {depth})"
        )));
    }
    Ok(())
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Computes a standard FIPS 180-4 SHA-256 digest in lowercase hexadecimal (`64` chars).
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        let mut sched = [0u32; 64];
        for (idx, word) in block.as_chunks::<4>().0.iter().enumerate() {
            sched[idx] = u32::from_be_bytes(*word);
        }
        for idx in 16..64 {
            let s0 = sched[idx - 15].rotate_right(7)
                ^ sched[idx - 15].rotate_right(18)
                ^ (sched[idx - 15] >> 3);
            let s1 = sched[idx - 2].rotate_right(17)
                ^ sched[idx - 2].rotate_right(19)
                ^ (sched[idx - 2] >> 10);
            sched[idx] = sched[idx - 16]
                .wrapping_add(s0)
                .wrapping_add(sched[idx - 7])
                .wrapping_add(s1);
        }

        let [mut v0, mut v1, mut v2, mut v3, mut v4, mut v5, mut v6, mut v7] = state;
        for idx in 0..64 {
            let s1 = v4.rotate_right(6) ^ v4.rotate_right(11) ^ v4.rotate_right(25);
            let ch = (v4 & v5) ^ ((!v4) & v6);
            let temp1 = v7
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[idx])
                .wrapping_add(sched[idx]);
            let s0 = v0.rotate_right(2) ^ v0.rotate_right(13) ^ v0.rotate_right(22);
            let maj = (v0 & v1) ^ (v0 & v2) ^ (v1 & v2);
            let temp2 = s0.wrapping_add(maj);

            v7 = v6;
            v6 = v5;
            v5 = v4;
            v4 = v3.wrapping_add(temp1);
            v3 = v2;
            v2 = v1;
            v1 = v0;
            v0 = temp1.wrapping_add(temp2);
        }

        for (slot, delta) in state.iter_mut().zip([v0, v1, v2, v3, v4, v5, v6, v7]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    let mut out = String::with_capacity(64);
    for word in state {
        let _ = write!(out, "{word:08x}");
    }
    out
}

/// Formats an integrity string (`sha256:<64-hex>`) for the given payload bytes.
#[must_use]
pub fn format_integrity(data: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(data))
}

/// Parses a `chip.toml` manifest document into a validated [`ChipManifest`].
pub fn parse_chip_toml(input: &str) -> Result<ChipManifest> {
    if input.len() > MAX_MANIFEST_BYTES {
        return Err(IsolinearError::InvalidConfig(format!(
            "chip.toml exceeds maximum size of {MAX_MANIFEST_BYTES} bytes"
        )));
    }

    let mut id = None;
    let mut name = None;
    let mut version = None;
    let mut kind = None;
    let mut description = None;
    let mut author = None;
    let mut entrypoint = None;
    let mut integrity = None;
    let mut tags: Vec<String> = Vec::new();
    let mut nixpkgs_packages: Vec<String> = Vec::new();

    let mut lines = input.lines();
    while let Some(raw_line) = lines.next() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() || line == "[chip]" {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            return Err(IsolinearError::InvalidConfig(format!(
                "Unsupported TOML table header '{line}' in chip.toml (expected [chip])"
            )));
        }
        let Some((key_raw, val_start)) = line.split_once('=') else {
            return Err(IsolinearError::InvalidConfig(format!(
                "Malformed line in chip.toml: '{line}'"
            )));
        };
        let key = key_raw.trim();
        let mut val_buf = val_start.trim().to_string();

        // Accumulate multi-line string arrays when `[` is not yet closed on the same line.
        if val_buf.starts_with('[') && !val_buf.ends_with(']') {
            for next_line in lines.by_ref() {
                let cleaned = strip_toml_comment(next_line).trim();
                if cleaned.is_empty() {
                    continue;
                }
                val_buf.push(' ');
                val_buf.push_str(cleaned);
                if cleaned.ends_with(']') {
                    break;
                }
            }
        }

        match key {
            "id" => id = Some(parse_toml_string(&val_buf)?),
            "name" => name = Some(parse_toml_string(&val_buf)?),
            "version" => version = Some(parse_toml_string(&val_buf)?),
            "kind" => kind = Some(ChipKind::parse(&parse_toml_string(&val_buf)?)?),
            "description" => description = Some(parse_toml_string(&val_buf)?),
            "author" => author = Some(parse_toml_string(&val_buf)?),
            "entrypoint" => entrypoint = Some(parse_toml_string(&val_buf)?),
            "integrity" => integrity = Some(parse_toml_string(&val_buf)?),
            "tags" => tags = parse_toml_string_array(&val_buf)?,
            "nixpkgs_packages" => nixpkgs_packages = parse_toml_string_array(&val_buf)?,
            _ => {}
        }
    }

    let resolved_kind = kind.ok_or_else(|| {
        IsolinearError::InvalidConfig("Missing required 'kind' field in chip.toml".to_string())
    })?;
    let manifest = ChipManifest {
        id: id.ok_or_else(|| {
            IsolinearError::InvalidConfig("Missing required 'id' field in chip.toml".to_string())
        })?,
        name: name.ok_or_else(|| {
            IsolinearError::InvalidConfig("Missing required 'name' field in chip.toml".to_string())
        })?,
        version: version.unwrap_or_else(|| "1.0.0".to_string()),
        kind: resolved_kind,
        description: description.ok_or_else(|| {
            IsolinearError::InvalidConfig(
                "Missing required 'description' field in chip.toml".to_string(),
            )
        })?,
        author: author.unwrap_or_else(|| "isolinear-community".to_string()),
        tags,
        entrypoint: entrypoint.unwrap_or_else(|| resolved_kind.default_entrypoint().to_string()),
        nixpkgs_packages,
        integrity,
    };

    validate_manifest(&manifest)
}

/// Renders a validated [`ChipManifest`] into canonical `chip.toml` text.
#[must_use]
pub fn render_chip_toml(manifest: &ChipManifest) -> String {
    let mut out = String::new();
    out.push_str("[chip]\n");
    let _ = writeln!(out, "id = {}", format_toml_string(&manifest.id));
    let _ = writeln!(out, "name = {}", format_toml_string(&manifest.name));
    let _ = writeln!(out, "version = {}", format_toml_string(&manifest.version));
    let _ = writeln!(out, "kind = {}", format_toml_string(manifest.kind.as_str()));
    let _ = writeln!(
        out,
        "description = {}",
        format_toml_string(&manifest.description)
    );
    let _ = writeln!(out, "author = {}", format_toml_string(&manifest.author));
    let _ = writeln!(
        out,
        "entrypoint = {}",
        format_toml_string(&manifest.entrypoint)
    );
    let _ = writeln!(out, "tags = {}", format_toml_array(&manifest.tags));
    if !manifest.nixpkgs_packages.is_empty() {
        let _ = writeln!(
            out,
            "nixpkgs_packages = {}",
            format_toml_array(&manifest.nixpkgs_packages)
        );
    }
    if let Some(ref integrity) = manifest.integrity {
        let _ = writeln!(out, "integrity = {}", format_toml_string(integrity));
    }
    out
}

/// Renders a reproducible Nix `flake.nix` wrapper exporting an Isolinear Chip.
#[must_use]
pub fn render_chip_flake_nix(manifest: &ChipManifest) -> String {
    let desc = manifest.description.replace('"', "'");
    let module_export = if manifest.kind == ChipKind::AdaptiveModule {
        format!(
            "\n      nixosModules.default = ./{};\n",
            manifest.entrypoint
        )
    } else {
        String::new()
    };

    format!(
        r#"{{
  description = "ISOLinear Chip ({id}) — {desc}";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    {{ self, nixpkgs }}:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {{
      isolinearChip = {{
        id = "{id}";
        name = "{name}";
        version = "{version}";
        kind = "{kind}";
        entrypoint = "{entrypoint}";
      }};{module_export}
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${{system}};
        in
        {{
          default = pkgs.runCommand "isolinear-chip-{id}-{version}" {{ }} ''
            mkdir -p "$out/share/isolinear/chips/{id}"
            cp -r ${{self}}/* "$out/share/isolinear/chips/{id}/"
          '';
        }}
      );
    }};
}}
"#,
        id = manifest.id,
        desc = desc,
        name = manifest.name.replace('"', "'"),
        version = manifest.version,
        kind = manifest.kind.as_str(),
        entrypoint = manifest.entrypoint,
        module_export = module_export,
    )
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escape = false;
    for (idx, ch) in line.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if in_quotes && ch == '\\' {
            escape = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if !in_quotes && ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn parse_toml_string(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 2 || !trimmed.starts_with('"') || !trimmed.ends_with('"') {
        return Err(IsolinearError::InvalidConfig(format!(
            "Expected quoted TOML string, got '{trimmed}'"
        )));
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => {
                    return Err(IsolinearError::InvalidConfig(
                        "Unterminated escape sequence in TOML string".to_string(),
                    ));
                }
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn parse_toml_string_array(raw: &str) -> Result<Vec<String>> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Err(IsolinearError::InvalidConfig(format!(
            "Expected TOML array '[...]', got '{trimmed}'"
        )));
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut escape = false;
    for ch in inner.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if in_quotes && ch == '\\' {
            cur.push(ch);
            escape = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            cur.push(ch);
        } else if !in_quotes && ch == ',' {
            let item = cur.trim();
            if !item.is_empty() {
                items.push(parse_toml_string(item)?);
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        items.push(parse_toml_string(tail)?);
    }
    Ok(items)
}

fn format_toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn format_toml_array(items: &[String]) -> String {
    let rendered: Vec<String> = items.iter().map(|s| format_toml_string(s)).collect();
    format!("[{}]", rendered.join(", "))
}

/// Manages local installation, discovery, creation, and export of Isolinear Chips.
#[derive(Debug, Clone)]
pub struct ChipManager {
    install_dir: PathBuf,
    registry_dirs: Vec<PathBuf>,
}

impl Default for ChipManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ChipManager {
    /// Resolves default chip library & registry search directories from environment / XDG paths.
    #[must_use]
    pub fn new() -> Self {
        let install_dir = std::env::var("ISOLINEAR_CHIPS_DIR").map_or_else(
            |_| default_xdg_data_dir().join("isolinear/chips"),
            PathBuf::from,
        );

        let mut registry_dirs = Vec::new();
        if let Ok(env_regs) = std::env::var("ISOLINEAR_CHIP_REGISTRY") {
            for entry in env_regs.split(':') {
                let trimmed = entry.trim();
                if !trimmed.is_empty() {
                    registry_dirs.push(PathBuf::from(trimmed));
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            let local_chips = cwd.join("chips");
            if local_chips.is_dir() && !registry_dirs.contains(&local_chips) {
                registry_dirs.push(local_chips);
            }
        }
        let system_chips = PathBuf::from("/etc/isolinear/chips");
        if system_chips.is_dir() && !registry_dirs.contains(&system_chips) {
            registry_dirs.push(system_chips);
        }

        Self {
            install_dir,
            registry_dirs,
        }
    }

    /// Creates a [`ChipManager`] with explicit install and registry directories (ideal for tests).
    #[must_use]
    pub const fn with_paths(install_dir: PathBuf, registry_dirs: Vec<PathBuf>) -> Self {
        Self {
            install_dir,
            registry_dirs,
        }
    }

    /// Returns the local chip installation directory.
    #[must_use]
    pub fn install_dir(&self) -> &Path {
        &self.install_dir
    }

    /// Returns the configured registry directories scanned during chip discovery.
    #[must_use]
    pub fn registry_dirs(&self) -> &[PathBuf] {
        &self.registry_dirs
    }

    /// Inspects and validates a single chip directory on disk, verifying entrypoint containment
    /// and content-addressed SHA-256 integrity.
    pub fn inspect_chip(&self, chip_dir: &Path) -> Result<ChipRecord> {
        let canon_dir = std::fs::canonicalize(chip_dir).map_err(|_| {
            IsolinearError::NotFound(format!("Chip directory '{}'", chip_dir.display()))
        })?;
        let manifest_path = canon_dir.join("chip.toml");
        let toml_text = std::fs::read_to_string(&manifest_path).map_err(|e| {
            IsolinearError::NotFound(format!(
                "Chip manifest '{}' unreadable: {e}",
                manifest_path.display()
            ))
        })?;
        let manifest = parse_chip_toml(&toml_text)?;

        let entry_candidate = canon_dir.join(&manifest.entrypoint);
        let canon_entry = std::fs::canonicalize(&entry_candidate).map_err(|_| {
            IsolinearError::NotFound(format!(
                "Chip entrypoint '{}' missing inside '{}'",
                manifest.entrypoint,
                canon_dir.display()
            ))
        })?;
        if !canon_entry.starts_with(&canon_dir) {
            return Err(IsolinearError::InvalidConfig(format!(
                "Chip entrypoint '{}' escapes chip directory '{}'",
                manifest.entrypoint,
                canon_dir.display()
            )));
        }

        let entry_bytes = std::fs::read(&canon_entry)?;
        let entry_text = std::str::from_utf8(&entry_bytes).map_err(|_| {
            IsolinearError::InvalidConfig(format!(
                "Chip entrypoint '{}' must be valid UTF-8 text",
                manifest.entrypoint
            ))
        })?;
        validate_chip_asset(manifest.kind, entry_text)?;

        let computed_integrity = format_integrity(&entry_bytes);
        let integrity_verified = manifest
            .integrity
            .as_deref()
            .is_none_or(|declared| declared == computed_integrity);

        let installed = self
            .install_dir
            .join(&manifest.id)
            .join("chip.toml")
            .is_file();

        let (mcp_tool, verifier_mark, runtime_verified) = if manifest.kind == ChipKind::McpTool {
            self.inspect_mcp_tool_metadata(
                &canon_dir,
                &manifest,
                &computed_integrity,
                integrity_verified,
            )?
        } else {
            (None, None, false)
        };

        Ok(ChipRecord {
            manifest,
            chip_dir: canon_dir.to_string_lossy().to_string(),
            entrypoint_path: canon_entry.to_string_lossy().to_string(),
            installed,
            computed_integrity,
            integrity_verified,
            mcp_tool,
            verifier_mark,
            runtime_verified,
        })
    }

    fn inspect_mcp_tool_metadata(
        &self,
        canon_dir: &Path,
        manifest: &ChipManifest,
        computed_integrity: &str,
        integrity_verified: bool,
    ) -> Result<(Option<McpToolDescriptor>, Option<VerifierMark>, bool)> {
        let desc_candidate = canon_dir.join(MCP_TOOL_DESCRIPTOR_FILE);
        let canon_desc = std::fs::canonicalize(&desc_candidate).map_err(|_| {
            IsolinearError::NotFound(format!(
                "MCP tool chip '{}' is missing required '{MCP_TOOL_DESCRIPTOR_FILE}' descriptor",
                manifest.id
            ))
        })?;
        if !canon_desc.starts_with(canon_dir) {
            return Err(IsolinearError::InvalidConfig(format!(
                "MCP tool descriptor '{MCP_TOOL_DESCRIPTOR_FILE}' escapes chip directory '{}'",
                canon_dir.display()
            )));
        }
        let desc_bytes = std::fs::read(&canon_desc)?;
        if desc_bytes.len() > MAX_MANIFEST_BYTES {
            return Err(IsolinearError::InvalidConfig(format!(
                "MCP tool descriptor '{MCP_TOOL_DESCRIPTOR_FILE}' exceeds maximum size of {MAX_MANIFEST_BYTES} bytes"
            )));
        }
        let parsed_desc: McpToolDescriptor = serde_json::from_slice(&desc_bytes).map_err(|e| {
            IsolinearError::InvalidConfig(format!(
                "Invalid '{MCP_TOOL_DESCRIPTOR_FILE}' in chip '{}': {e}",
                manifest.id
            ))
        })?;
        let valid_desc = validate_mcp_tool_descriptor(&parsed_desc)?;
        let desc_integrity = format_integrity(&desc_bytes);

        let mut verifier_mark = None;
        let mut runtime_verified = false;
        let is_inside_install_dir =
            std::fs::canonicalize(&self.install_dir).is_ok_and(|root| canon_dir.starts_with(&root));
        if is_inside_install_dir {
            let mark_candidate = canon_dir.join(VERIFIER_MARK_FILE);
            if let Ok(canon_mark) = std::fs::canonicalize(&mark_candidate) {
                if canon_mark.starts_with(canon_dir) {
                    if let Ok(mark_bytes) = std::fs::read(&canon_mark) {
                        if let Ok(mark) = serde_json::from_slice::<VerifierMark>(&mark_bytes) {
                            runtime_verified = integrity_verified
                                && mark.verify(
                                    &manifest.id,
                                    &valid_desc.tool_name,
                                    computed_integrity,
                                    &desc_integrity,
                                );
                            verifier_mark = Some(mark);
                        }
                    }
                }
            }
        }
        Ok((Some(valid_desc), verifier_mark, runtime_verified))
    }

    /// Creates a new content-addressed Isolinear Chip (`chip.toml`, `flake.nix`, and entrypoint)
    /// at `dest_dir` after validating manifest fields and payload safety.
    pub fn create_chip(
        &self,
        dest_dir: &Path,
        manifest: &ChipManifest,
        entrypoint_content: &str,
    ) -> Result<ChipRecord> {
        if manifest.kind == ChipKind::McpTool {
            return Err(IsolinearError::InvalidConfig(
                "Creating an 'mcp_tool' chip requires a validated tool.json descriptor via create_mcp_tool_chip()".to_string(),
            ));
        }
        let mut validated = validate_manifest(manifest)?;
        validate_chip_asset(validated.kind, entrypoint_content)?;

        validated.integrity = Some(format_integrity(entrypoint_content.as_bytes()));

        std::fs::create_dir_all(dest_dir)?;

        let entry_path = dest_dir.join(&validated.entrypoint);
        if let Some(parent) = entry_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Never preserve any stale verifier mark when creating or overwriting a chip.
        let _ = std::fs::remove_file(dest_dir.join(VERIFIER_MARK_FILE));

        std::fs::write(&entry_path, entrypoint_content)?;
        std::fs::write(dest_dir.join("chip.toml"), render_chip_toml(&validated))?;
        std::fs::write(
            dest_dir.join("flake.nix"),
            render_chip_flake_nix(&validated),
        )?;

        self.inspect_chip(dest_dir)
    }

    /// Creates a new dynamic `mcp_tool` Isolinear Chip (`chip.toml`, `flake.nix`, `tool.json`,
    /// and entrypoint script) at `dest_dir`.
    ///
    /// Never writes or preserves a [`VerifierMark`]; the chip remains unverified until
    /// `sensor-array`'s deterministic Holodeck verifier runs and stamps it.
    pub fn create_mcp_tool_chip(
        &self,
        dest_dir: &Path,
        manifest: &ChipManifest,
        entrypoint_content: &str,
        descriptor: &McpToolDescriptor,
    ) -> Result<ChipRecord> {
        let mut validated = validate_manifest(manifest)?;
        if validated.kind != ChipKind::McpTool {
            return Err(IsolinearError::InvalidConfig(format!(
                "create_mcp_tool_chip requires kind 'mcp_tool', got '{}'",
                validated.kind.as_str()
            )));
        }
        validate_chip_asset(ChipKind::McpTool, entrypoint_content)?;
        let valid_desc = validate_mcp_tool_descriptor(descriptor)?;

        validated.integrity = Some(format_integrity(entrypoint_content.as_bytes()));

        std::fs::create_dir_all(dest_dir)?;
        let entry_path = dest_dir.join(&validated.entrypoint);
        if let Some(parent) = entry_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Untrusted creation/updates must always clear any prior verifier mark.
        let _ = std::fs::remove_file(dest_dir.join(VERIFIER_MARK_FILE));

        let desc_json = serde_json::to_string_pretty(&valid_desc).map_err(|e| {
            IsolinearError::InvalidConfig(format!("Failed to serialize MCP tool descriptor: {e}"))
        })?;
        std::fs::write(&entry_path, entrypoint_content)?;
        std::fs::write(dest_dir.join(MCP_TOOL_DESCRIPTOR_FILE), desc_json)?;
        std::fs::write(dest_dir.join("chip.toml"), render_chip_toml(&validated))?;
        std::fs::write(
            dest_dir.join("flake.nix"),
            render_chip_flake_nix(&validated),
        )?;

        self.inspect_chip(dest_dir)
    }

    /// Stamps an installed `mcp_tool` chip with a cryptographic [`VerifierMark`] bound to the
    /// current SHA-256 digests of its entrypoint script and `tool.json` descriptor.
    ///
    /// This must only be called by the deterministic Holodeck verifier after exit code `0` and
    /// all output assertions succeed.
    pub fn stamp_verifier_mark(
        &self,
        chip_id: &str,
        verified_at: u64,
    ) -> Result<(ChipRecord, VerifierMark)> {
        let slug = validate_chip_id(chip_id)?;
        let installed_dir = self.install_dir.join(&slug);
        let current = self.inspect_chip(&installed_dir)?;
        if current.manifest.kind != ChipKind::McpTool {
            return Err(IsolinearError::InvalidConfig(format!(
                "Chip '{slug}' is kind '{}', not 'mcp_tool'",
                current.manifest.kind.as_str()
            )));
        }
        if !current.integrity_verified {
            return Err(IsolinearError::InvalidConfig(format!(
                "Refusing to stamp verifier mark on chip '{slug}': SHA-256 integrity mismatch"
            )));
        }
        let desc = current.mcp_tool.as_ref().ok_or_else(|| {
            IsolinearError::InvalidConfig(format!(
                "Chip '{slug}' is missing a validated '{MCP_TOOL_DESCRIPTOR_FILE}'"
            ))
        })?;
        let desc_bytes = std::fs::read(installed_dir.join(MCP_TOOL_DESCRIPTOR_FILE))?;
        let desc_integrity = format_integrity(&desc_bytes);

        let mark = VerifierMark::new(
            current.manifest.id.clone(),
            desc.tool_name.clone(),
            current.computed_integrity.clone(),
            desc_integrity,
            0,
            verified_at,
        );
        let mark_json = serde_json::to_string_pretty(&mark).map_err(|e| {
            IsolinearError::InvalidConfig(format!("Failed to serialize verifier mark: {e}"))
        })?;
        std::fs::write(installed_dir.join(VERIFIER_MARK_FILE), mark_json)?;

        let refreshed = self.inspect_chip(&installed_dir)?;
        if !refreshed.runtime_verified {
            return Err(IsolinearError::InvalidConfig(format!(
                "Failed to verify freshly stamped mark for chip '{slug}'"
            )));
        }
        Ok((refreshed, mark))
    }

    /// Uninstalls a chip from the local chip library by slug identifier.
    /// Returns `Ok(true)` if removed or `Ok(false)` if not currently installed.
    pub fn remove_installed_chip(&self, chip_id: &str) -> Result<bool> {
        let slug = validate_chip_id(chip_id)?;
        let target = self.install_dir.join(&slug);
        if !target.exists() {
            return Ok(false);
        }
        let canon_root = std::fs::canonicalize(&self.install_dir)?;
        let canon_target = std::fs::canonicalize(&target)?;
        if canon_target == canon_root || !canon_target.starts_with(&canon_root) {
            return Err(IsolinearError::SecurityViolation(format!(
                "Refusing to remove chip path outside install directory: '{}'",
                canon_target.display()
            )));
        }
        std::fs::remove_dir_all(&canon_target)?;
        Ok(true)
    }

    /// Returns all installed `mcp_tool` chips whose SHA-256 integrity and cryptographic
    /// [`VerifierMark`] are currently valid, deduplicated deterministically by `tool_name`.
    #[must_use]
    pub fn list_verified_mcp_tools(&self) -> Vec<ChipRecord> {
        let mut seen_tools = HashSet::new();
        let mut verified = Vec::new();
        for rec in self.list_installed() {
            if rec.manifest.kind == ChipKind::McpTool
                && rec.integrity_verified
                && rec.runtime_verified
            {
                if let Some(ref desc) = rec.mcp_tool {
                    if seen_tools.insert(desc.tool_name.clone()) {
                        verified.push(rec);
                    }
                }
            }
        }
        verified
    }

    /// Finds a single installed, currently verified `mcp_tool` chip matching `tool_name`.
    #[must_use]
    pub fn find_verified_mcp_tool(&self, tool_name: &str) -> Option<ChipRecord> {
        let normalized = validate_mcp_tool_name(tool_name).ok()?;
        self.list_verified_mcp_tools().into_iter().find(|rec| {
            rec.mcp_tool
                .as_ref()
                .is_some_and(|d| d.tool_name == normalized)
        })
    }

    /// Lists all valid chips installed in the local chip library.
    #[must_use]
    pub fn list_installed(&self) -> Vec<ChipRecord> {
        let mut records = self.scan_directory(&self.install_dir);
        records.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        records
    }

    /// Searches installed and registry chips matching optional keyword query and/or kind filter.
    #[must_use]
    pub fn search_chips(
        &self,
        query: Option<&str>,
        kind_filter: Option<ChipKind>,
    ) -> Vec<ChipRecord> {
        let mut seen = HashSet::new();
        let mut all = Vec::new();

        // Scan installed chips first, then configured registry directories
        let mut roots = vec![self.install_dir.clone()];
        roots.extend(self.registry_dirs.iter().cloned());

        for root in roots {
            for rec in self.scan_directory(&root) {
                if seen.insert(rec.manifest.id.clone()) {
                    all.push(rec);
                }
            }
        }

        let q = query
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        all.retain(|rec| {
            if let Some(k) = kind_filter {
                if rec.manifest.kind != k {
                    return false;
                }
            }
            if let Some(ref needle) = q {
                let m = &rec.manifest;
                let hay = format!(
                    "{} {} {} {} {} {}",
                    m.id,
                    m.name,
                    m.description,
                    m.author,
                    m.tags.join(" "),
                    m.nixpkgs_packages.join(" ")
                )
                .to_ascii_lowercase();
                return needle.split_whitespace().all(|tok| hay.contains(tok));
            }
            true
        });

        all.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        all
    }

    /// Resolves a chip by local directory path OR by chip `id` across registries/installed chips.
    pub fn resolve_chip(&self, path_or_id: &str) -> Result<ChipRecord> {
        let trimmed = path_or_id.trim();
        if trimmed.is_empty() {
            return Err(IsolinearError::InvalidConfig(
                "Chip identifier or path cannot be empty".to_string(),
            ));
        }

        let as_path = Path::new(trimmed);
        if as_path.join("chip.toml").is_file() {
            return self.inspect_chip(as_path);
        }

        // Look up by slug id across registries and installed chips
        let slug = validate_chip_id(trimmed)?;
        for rec in self.search_chips(None, None) {
            if rec.manifest.id == slug {
                return Ok(rec);
            }
        }

        Err(IsolinearError::NotFound(format!(
            "Isolinear Chip '{trimmed}' not found in local library or configured registries"
        )))
    }

    /// Installs a verified chip (by local directory path, registry id, or remote Git/GitHub ref
    /// such as `github:owner/repo#chip-id`) into the local chip library.
    ///
    /// Rejects chips with invalid manifests, blocked constructs, or mismatched SHA-256 digests.
    pub fn install_chip(&self, path_or_id: &str) -> Result<ChipRecord> {
        if let Some(remote) = parse_remote_chip_ref(path_or_id)? {
            return self.install_remote_chip(&remote);
        }

        let source = self.resolve_chip(path_or_id)?;
        if !source.integrity_verified {
            return Err(IsolinearError::InvalidConfig(format!(
                "Refusing to install chip '{}': SHA-256 integrity mismatch (declared: {}, computed: {})",
                source.manifest.id,
                source.manifest.integrity.as_deref().unwrap_or("none"),
                source.computed_integrity
            )));
        }

        let dest_dir = self.install_dir.join(&source.manifest.id);
        let entry_content = std::fs::read_to_string(&source.entrypoint_path)?;

        let mut install_manifest = source.manifest.clone();
        install_manifest.integrity = Some(source.computed_integrity);
        if install_manifest.kind == ChipKind::McpTool {
            let desc = source.mcp_tool.as_ref().ok_or_else(|| {
                IsolinearError::InvalidConfig(format!(
                    "MCP tool chip '{}' is missing validated '{MCP_TOOL_DESCRIPTOR_FILE}'",
                    source.manifest.id
                ))
            })?;
            self.create_mcp_tool_chip(&dest_dir, &install_manifest, &entry_content, desc)
        } else {
            self.create_chip(&dest_dir, &install_manifest, &entry_content)
        }
    }

    /// Shallow-clones a remote Git/GitHub chip repository into an isolated temporary staging
    /// directory, verifies manifest + payload safety + SHA-256 integrity, installs it locally,
    /// and cleans up the staging clone automatically.
    pub fn install_remote_chip(&self, spec: &RemoteChipSpec) -> Result<ChipRecord> {
        struct StagingCleanup(PathBuf);
        impl Drop for StagingCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let staging_dir =
            std::env::temp_dir().join(format!("isolinear-chip-remote-{}-{ts}", std::process::id()));
        let _cleanup = StagingCleanup(staging_dir.clone());

        let output = std::process::Command::new("git")
            .args([
                "clone",
                "--depth",
                "1",
                "--no-tags",
                "--",
                &spec.clone_url,
                &staging_dir.to_string_lossy(),
            ])
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(IsolinearError::InvalidConfig(format!(
                "Failed to fetch remote Isolinear Chip from '{}': {}",
                spec.clone_url,
                stderr.trim()
            )));
        }

        let chip_dir = locate_chip_in_clone(&staging_dir, spec.subpath.as_deref())?;
        let source = self.inspect_chip(&chip_dir)?;
        if !source.integrity_verified {
            return Err(IsolinearError::InvalidConfig(format!(
                "Refusing to install remote chip '{}': SHA-256 integrity mismatch (declared: {}, computed: {})",
                source.manifest.id,
                source.manifest.integrity.as_deref().unwrap_or("none"),
                source.computed_integrity
            )));
        }

        let dest_dir = self.install_dir.join(&source.manifest.id);
        let entry_content = std::fs::read_to_string(&source.entrypoint_path)?;
        let mut install_manifest = source.manifest.clone();
        install_manifest.integrity = Some(source.computed_integrity);
        if install_manifest.kind == ChipKind::McpTool {
            let desc = source.mcp_tool.as_ref().ok_or_else(|| {
                IsolinearError::InvalidConfig(format!(
                    "Remote MCP tool chip '{}' is missing validated '{MCP_TOOL_DESCRIPTOR_FILE}'",
                    source.manifest.id
                ))
            })?;
            self.create_mcp_tool_chip(&dest_dir, &install_manifest, &entry_content, desc)
        } else {
            self.create_chip(&dest_dir, &install_manifest, &entry_content)
        }
    }

    /// Exports an existing workspace or live `ISOLinear` canvas/config asset file (QML panel,
    /// screensaver, theme JSON, or adaptive NixOS module) into a shareable Isolinear Chip flake.
    pub fn export_asset_as_chip(
        &self,
        source_file: &Path,
        dest_dir: &Path,
        manifest: &ChipManifest,
    ) -> Result<ChipRecord> {
        let safe_src = validate_export_source_path(source_file)?;
        if !safe_src.is_file() {
            return Err(IsolinearError::NotFound(format!(
                "Source asset file '{}'",
                safe_src.display()
            )));
        }
        let content = std::fs::read_to_string(&safe_src)?;
        self.create_chip(dest_dir, manifest, &content)
    }

    fn scan_directory(&self, dir: &Path) -> Vec<ChipRecord> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("chip.toml").is_file() {
                if let Ok(rec) = self.inspect_chip(&path) {
                    found.push(rec);
                }
            }
        }
        found
    }
}

fn locate_chip_in_clone(staging_root: &Path, subpath: Option<&str>) -> Result<PathBuf> {
    let canon_root = std::fs::canonicalize(staging_root)?;
    let candidates: Vec<PathBuf> = subpath.map_or_else(
        || vec![canon_root.clone()],
        |sub| {
            vec![
                canon_root.join(sub),
                canon_root.join("chips").join(sub),
                canon_root.clone(),
            ]
        },
    );

    for cand in candidates {
        if cand.join("chip.toml").is_file() {
            let canon_cand = std::fs::canonicalize(&cand)?;
            if canon_cand.starts_with(&canon_root) {
                return Ok(canon_cand);
            }
        }
    }

    Err(IsolinearError::NotFound(format!(
        "No chip.toml found in cloned repository (subpath: {})",
        subpath.unwrap_or("<root>")
    )))
}

fn validate_export_source_path(source_file: &Path) -> Result<PathBuf> {
    if let Ok(valid) = validate_workspace_path(source_file) {
        return Ok(valid);
    }

    // Also allow exporting live generated assets from ISOLinear's own canvas/theme state dirs.
    let canon = std::fs::canonicalize(source_file).map_err(|_| {
        IsolinearError::SecurityViolation(format!(
            "Export source '{}' is outside allowed workspace or ISOLinear canvas directories",
            source_file.display()
        ))
    })?;

    let mut allowed_state_roots = Vec::new();
    if let Ok(canvas_dir) = std::env::var("ISOLINEAR_CANVAS_DIR") {
        if !canvas_dir.trim().is_empty() {
            allowed_state_roots.push(PathBuf::from(canvas_dir));
        }
    }
    if let Ok(theme_file) = std::env::var("ISOLINEAR_THEME_FILE") {
        if let Some(parent) = PathBuf::from(theme_file).parent() {
            allowed_state_roots.push(parent.to_path_buf());
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        allowed_state_roots.push(h.join(".local/state/isolinear/canvas"));
        allowed_state_roots.push(h.join(".config/isolinear"));
        allowed_state_roots.push(h.join(".local/share/isolinear/chips"));
    }

    for root in allowed_state_roots {
        if let Ok(canon_root) = std::fs::canonicalize(&root) {
            if canon.starts_with(&canon_root) {
                return Ok(canon);
            }
        }
    }

    Err(IsolinearError::SecurityViolation(format!(
        "Export source '{}' is outside allowed workspace or ISOLinear state directories",
        source_file.display()
    )))
}

fn default_xdg_data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".local/share");
        }
    }
    PathBuf::from("/tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn test_manifest_toml_roundtrip() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let manifest = ChipManifest {
            id: "warp-core-monitor".to_string(),
            name: "Warp Core Monitor".to_string(),
            version: "1.0.0".to_string(),
            kind: ChipKind::QmlPanel,
            description: "Live plasma telemetry schematic".to_string(),
            author: "starfleet-ops".to_string(),
            tags: vec!["schematic".to_string(), "telemetry".to_string()],
            entrypoint: "panel.qml".to_string(),
            nixpkgs_packages: vec!["quickshell".to_string()],
            integrity: Some(format_integrity(b"import QtQuick\nItem {}")),
        };

        let toml = render_chip_toml(&manifest);
        let parsed = parse_chip_toml(&toml)?;
        assert_eq!(parsed, manifest);
        Ok(())
    }

    #[test]
    fn test_chip_manager_create_search_install_and_tamper_rejection(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let registry_root = tmp.path().join("registry");
        let install_root = tmp.path().join("installed");
        let chip_src = registry_root.join("nebula-clock");

        let mgr = ChipManager::with_paths(install_root.clone(), vec![registry_root]);
        let manifest = ChipManifest {
            id: "nebula-clock".to_string(),
            name: "Nebula Clock".to_string(),
            version: "1.0.0".to_string(),
            kind: ChipKind::Screensaver,
            description: "Minimal cyan starfield clock".to_string(),
            author: "iso".to_string(),
            tags: vec!["screensaver".to_string(), "starfield".to_string()],
            entrypoint: "screensaver.qml".to_string(),
            nixpkgs_packages: Vec::new(),
            integrity: None,
        };
        let qml = "import QtQuick\nRectangle { color: \"#05070b\" }\n";
        let created = mgr.create_chip(&chip_src, &manifest, qml)?;
        assert!(created.integrity_verified);
        assert!(chip_src.join("flake.nix").is_file());

        let found = mgr.search_chips(Some("starfield"), Some(ChipKind::Screensaver));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].manifest.id, "nebula-clock");
        assert!(!found[0].installed);

        let installed = mgr.install_chip("nebula-clock")?;
        assert!(installed.installed);
        assert!(install_root.join("nebula-clock/chip.toml").is_file());

        // Tampering with the registry entrypoint must cause install to reject on SHA-256 mismatch
        let tampered_qml = "import QtQuick\nRectangle { color: \"#ff0000\" }\n";
        std::fs::write(chip_src.join("screensaver.qml"), tampered_qml)?;
        let tamper_res = mgr.install_chip(&chip_src.to_string_lossy());
        assert!(tamper_res.is_err());
        Ok(())
    }

    #[test]
    fn test_chip_blocks_path_traversal_and_hostile_qml() {
        assert!(validate_chip_entrypoint("../etc/passwd").is_err());
        assert!(validate_chip_entrypoint("/etc/shadow").is_err());
        assert!(validate_chip_entrypoint(".hidden.qml").is_err());
        assert!(validate_chip_id("../evil").is_err());
        assert!(validate_chip_asset(
            ChipKind::QmlPanel,
            "import QtQuick\nimport Quickshell.Io\nProcess { command: [\"id\"] }\n"
        )
        .is_err());
        assert!(validate_chip_asset(
            ChipKind::AdaptiveModule,
            "{ environment.etc.leak.source = /persist/secrets/iso-password.hash; }"
        )
        .is_err());
    }

    #[test]
    fn test_parse_remote_chip_ref_and_registry_index(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let gh = parse_remote_chip_ref("github:mike10010100/ISOLinear#warp-core-monitor")?;
        assert_eq!(
            gh,
            Some(RemoteChipSpec {
                clone_url: "https://github.com/mike10010100/ISOLinear.git".to_string(),
                subpath: Some("warp-core-monitor".to_string()),
            })
        );

        let gh_sub =
            parse_remote_chip_ref("github:mike10010100/ISOLinear/chips/warp-core-monitor")?;
        assert_eq!(
            gh_sub.as_ref().and_then(|s| s.subpath.as_deref()),
            Some("chips/warp-core-monitor")
        );

        // Local slug returns Ok(None)
        assert_eq!(parse_remote_chip_ref("warp-core-monitor")?, None);

        // Security checks: block flag injection and path traversal in remote refs
        assert!(parse_remote_chip_ref("github:-evil/repo").is_err());
        assert!(parse_remote_chip_ref("github:owner/repo#../etc/passwd").is_err());
        assert!(parse_remote_chip_ref("https://evil.test/repo.git#../escape").is_err());

        let idx = ChipRegistryIndex {
            schema_version: 1,
            registry: "test".to_string(),
            chips: vec![ChipIndexEntry {
                id: "warp-core-monitor".to_string(),
                name: "Warp Core Monitor".to_string(),
                version: "1.0.0".to_string(),
                kind: ChipKind::QmlPanel,
                description: "Live plasma telemetry".to_string(),
                author: "iso".to_string(),
                tags: vec!["schematic".to_string()],
                source: "github:mike10010100/ISOLinear#warp-core-monitor".to_string(),
                integrity: None,
            }],
        };
        let filtered = filter_registry_index(&idx, Some("plasma"), Some(ChipKind::QmlPanel));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "warp-core-monitor");
        assert_eq!(
            filter_registry_index(&idx, Some("nonexistent"), None).len(),
            0
        );
        Ok(())
    }

    #[test]
    fn test_install_remote_chip_via_git_file_repo(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return Ok(());
        }
        let tmp = tempfile::tempdir()?;
        let remote_repo = tmp.path().join("remote-chips-repo");
        let chip_dir = remote_repo.join("chips/remote-gauge");
        let install_dir = tmp.path().join("installed");

        let mgr = ChipManager::with_paths(install_dir.clone(), Vec::new());
        let manifest = ChipManifest {
            id: "remote-gauge".to_string(),
            name: "Remote Gauge".to_string(),
            version: "1.0.0".to_string(),
            kind: ChipKind::QmlPanel,
            description: "Fetched over git+file remote pipeline".to_string(),
            author: "starfleet".to_string(),
            tags: vec!["remote".to_string()],
            entrypoint: "panel.qml".to_string(),
            nixpkgs_packages: Vec::new(),
            integrity: None,
        };
        mgr.create_chip(
            &chip_dir,
            &manifest,
            "import QtQuick\nRectangle { width: 100; height: 100 }\n",
        )?;

        let run_git = |args: &[&str]| -> std::io::Result<std::process::ExitStatus> {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&remote_repo)
                .env("GIT_AUTHOR_NAME", "ISO")
                .env("GIT_AUTHOR_EMAIL", "iso@isolinear.local")
                .env("GIT_COMMITTER_NAME", "ISO")
                .env("GIT_COMMITTER_EMAIL", "iso@isolinear.local")
                .status()
        };
        assert!(run_git(&["init", "-q"])?.success());
        assert!(run_git(&["add", "."])?.success());
        assert!(run_git(&["commit", "-q", "-m", "add remote chip"])?.success());

        let remote_ref = format!("git+file://{}#remote-gauge", remote_repo.display());
        let installed = mgr.install_chip(&remote_ref)?;
        assert_eq!(installed.manifest.id, "remote-gauge");
        assert!(installed.installed);
        assert!(installed.integrity_verified);
        assert!(install_dir.join("remote-gauge/chip.toml").is_file());
        Ok(())
    }

    #[test]
    fn test_mcp_tool_name_and_descriptor_validation(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            validate_mcp_tool_name("disk_usage_analyzer")?,
            "disk_usage_analyzer"
        );
        assert_eq!(validate_mcp_tool_name("Warp_Flux_1")?, "warp_flux_1");

        for reserved in [
            "systemd_backdoor",
            "holodeck_escape",
            "chip_spoof",
            "orders_bypass",
            "canvas_hijack",
            "input_spoof",
            "propose_action_card",
            "undo_last_action",
        ] {
            assert!(
                validate_mcp_tool_name(reserved).is_err(),
                "Expected reserved tool name '{reserved}' to be rejected"
            );
        }
        assert!(validate_mcp_tool_name("ab").is_err());
        assert!(validate_mcp_tool_name("1tool").is_err());
        assert!(validate_mcp_tool_name("bad__name").is_err());
        assert!(validate_mcp_tool_name("bad-dash").is_err());

        let valid_desc = validate_mcp_tool_descriptor(&McpToolDescriptor {
            tool_name: "disk_usage_analyzer".to_string(),
            description: "Inspects disk usage inside sandbox".to_string(),
            input_schema: serde_json::json!({"type": "object", "properties": {}}),
            runtime: "sh".to_string(),
            allow_network: false,
            timeout_secs: 999,
            verifier_args: serde_json::json!({}),
            verifier_expect_substring: Some("ok".to_string()),
            verifier_expect_json: true,
        })?;
        assert_eq!(valid_desc.timeout_secs, 60);

        let bad_runtime = validate_mcp_tool_descriptor(&McpToolDescriptor {
            tool_name: "disk_usage_analyzer".to_string(),
            description: "Bad runtime".to_string(),
            input_schema: serde_json::json!({"type": "object"}),
            runtime: "perl".to_string(),
            allow_network: false,
            timeout_secs: 10,
            verifier_args: serde_json::json!({}),
            verifier_expect_substring: None,
            verifier_expect_json: false,
        });
        assert!(bad_runtime.is_err());
        Ok(())
    }

    #[test]
    fn test_mcp_tool_verifier_mark_lifecycle_and_tamper_invalidation(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let reg_dir = tmp.path().join("registry");
        let install_dir = tmp.path().join("installed");
        let src_dir = reg_dir.join("echo-probe");
        let mgr = ChipManager::with_paths(install_dir.clone(), vec![reg_dir]);

        let manifest = ChipManifest {
            id: "echo-probe".to_string(),
            name: "Echo Probe".to_string(),
            version: "1.0.0".to_string(),
            kind: ChipKind::McpTool,
            description: "Echoes a deterministic JSON payload".to_string(),
            author: "iso-core".to_string(),
            tags: vec!["probe".to_string()],
            entrypoint: "tool.sh".to_string(),
            nixpkgs_packages: Vec::new(),
            integrity: None,
        };
        let desc = McpToolDescriptor {
            tool_name: "echo_probe".to_string(),
            description: "Returns a deterministic JSON probe response".to_string(),
            input_schema: serde_json::json!({"type": "object", "properties": {}}),
            runtime: "sh".to_string(),
            allow_network: false,
            timeout_secs: 15,
            verifier_args: serde_json::json!({}),
            verifier_expect_substring: Some("echo_probe".to_string()),
            verifier_expect_json: true,
        };
        let script = "#!/bin/sh\nprintf '{\"tool\":\"echo_probe\",\"ok\":true}\\n'\n";
        let created = mgr.create_mcp_tool_chip(&src_dir, &manifest, script, &desc)?;
        assert!(created.integrity_verified);
        assert!(!created.runtime_verified);

        // Even if an attacker plants a valid-looking verifier_mark.json in the registry source,
        // inspect_chip outside install_dir refuses to mark it verified AND install_chip strips it!
        let desc_bytes = std::fs::read(src_dir.join(MCP_TOOL_DESCRIPTOR_FILE))?;
        let forged_src_mark = VerifierMark::new(
            "echo-probe".to_string(),
            "echo_probe".to_string(),
            created.computed_integrity,
            format_integrity(&desc_bytes),
            0,
            1_700_000_000,
        );
        std::fs::write(
            src_dir.join(VERIFIER_MARK_FILE),
            serde_json::to_string_pretty(&forged_src_mark)?,
        )?;
        assert!(!mgr.inspect_chip(&src_dir)?.runtime_verified);

        let installed = mgr.install_chip("echo-probe")?;
        assert!(installed.installed);
        assert!(!installed.runtime_verified);
        assert_eq!(mgr.list_verified_mcp_tools(), Vec::new());
        assert!(!install_dir
            .join("echo-probe")
            .join(VERIFIER_MARK_FILE)
            .exists());

        // Stamping the verifier mark activates the dynamic tool
        let (verified, mark) = mgr.stamp_verifier_mark("echo-probe", 1_700_000_123)?;
        assert!(verified.runtime_verified);
        assert_eq!(mark.verifier_exit_code, 0);
        assert_eq!(mgr.list_verified_mcp_tools().len(), 1);
        assert!(mgr.find_verified_mcp_tool("echo_probe").is_some());

        // Tampering with tool.json (e.g. trying to grant allow_network: true post-verify)
        // must immediately invalidate runtime_verified!
        let installed_dir = install_dir.join("echo-probe");
        let orig_desc_text = std::fs::read_to_string(installed_dir.join(MCP_TOOL_DESCRIPTOR_FILE))?;
        let tampered_desc =
            orig_desc_text.replace("\"allow_network\": false", "\"allow_network\": true");
        std::fs::write(installed_dir.join(MCP_TOOL_DESCRIPTOR_FILE), &tampered_desc)?;
        assert!(!mgr.inspect_chip(&installed_dir)?.runtime_verified);
        assert!(mgr.find_verified_mcp_tool("echo_probe").is_none());

        // Restore tool.json -> verified again; then tamper 1 byte of tool.sh -> invalidated!
        std::fs::write(
            installed_dir.join(MCP_TOOL_DESCRIPTOR_FILE),
            &orig_desc_text,
        )?;
        assert!(mgr.inspect_chip(&installed_dir)?.runtime_verified);
        std::fs::write(installed_dir.join("tool.sh"), format!("{script}\n"))?;
        assert!(!mgr.inspect_chip(&installed_dir)?.runtime_verified);
        assert_eq!(mgr.list_verified_mcp_tools(), Vec::new());

        // Forged mark_digest on a mark must also fail verification
        let mut forged = mark;
        forged.mark_digest =
            "sha256:0000000000000000000000000000000000000000000000000000000000000000".to_string();
        assert!(!forged.verify(
            "echo-probe",
            "echo_probe",
            &verified.computed_integrity,
            &format_integrity(orig_desc_text.as_bytes()),
        ));

        // Removal cleans up cleanly
        assert!(mgr.remove_installed_chip("echo-probe")?);
        assert!(!mgr.remove_installed_chip("echo-probe")?);
        Ok(())
    }

    #[test]
    fn test_chip_gallery_merge_and_index_cache_roundtrip(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let cache_path = tmp.path().join("chip-index.json");
        let idx = ChipRegistryIndex {
            schema_version: 1,
            registry: "test-community".to_string(),
            chips: vec![
                ChipIndexEntry {
                    id: "remote-only-chip".to_string(),
                    name: "Remote Telemetry".to_string(),
                    version: "1.2.0".to_string(),
                    kind: ChipKind::QmlPanel,
                    description: "Community dashboard".to_string(),
                    author: "starfleet".to_string(),
                    tags: vec!["telemetry".to_string()],
                    source: "github:example/chips#remote-only-chip".to_string(),
                    integrity: Some(
                        "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                            .to_string(),
                    ),
                },
                ChipIndexEntry {
                    id: "local-installed".to_string(),
                    name: "Older Remote Copy".to_string(),
                    version: "1.0.0".to_string(),
                    kind: ChipKind::QmlPanel,
                    description: "Should be shadowed by installed local copy".to_string(),
                    author: "starfleet".to_string(),
                    tags: vec!["telemetry".to_string()],
                    source: "github:example/chips#local-installed".to_string(),
                    integrity: None,
                },
            ],
        };
        save_cached_chip_index(&cache_path, &idx)?;
        let loaded = load_cached_chip_index(&cache_path).ok_or("Missing cached index")?;
        assert_eq!(loaded, idx);

        let local = vec![ChipRecord {
            manifest: ChipManifest {
                id: "local-installed".to_string(),
                name: "Installed Local Copy".to_string(),
                version: "2.0.0".to_string(),
                kind: ChipKind::QmlPanel,
                description: "Installed locally".to_string(),
                author: "iso".to_string(),
                tags: vec!["telemetry".to_string()],
                entrypoint: "panel.qml".to_string(),
                nixpkgs_packages: Vec::new(),
                integrity: None,
            },
            chip_dir: "/tmp/local".to_string(),
            entrypoint_path: "/tmp/local/panel.qml".to_string(),
            installed: true,
            computed_integrity: "sha256:abcdef".to_string(),
            integrity_verified: true,
            mcp_tool: None,
            verifier_mark: None,
            runtime_verified: false,
        }];

        let merged = merge_chip_gallery(&local, Some(&loaded), Some("telemetry"), None);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].id, "local-installed");
        assert!(merged[0].installed);
        assert_eq!(merged[0].origin, "installed");
        assert_eq!(merged[0].version, "2.0.0");
        assert_eq!(merged[1].id, "remote-only-chip");
        assert!(!merged[1].installed);
        assert_eq!(merged[1].origin, "community_index");
        assert_eq!(merged[1].source, "github:example/chips#remote-only-chip");
        Ok(())
    }
}
