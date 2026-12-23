//! Smart Intent Opener & On-Demand Capability Resolver (Phase 3).
//!
//! Detects file types via magic bytes and extensions, classifies untrusted
//! download risk (`~/Downloads`, `/tmp`), resolves installed native handlers
//! or binary-cached `nixpkgs#<pkg>` capabilities, and generates declarative
//! Nix promotion snippets without hardcoding brittle OS assumptions.

use crate::error::{IsolinearError, Result};
use crate::path::validate_workspace_path;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Detected file type metadata from magic bytes, extension, or content heuristics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DetectedFileType {
    /// Standard IANA/XDG MIME type (e.g. `application/pdf`, `model/stl`).
    pub mime_type: String,
    /// Broad semantic capability category (`document`, `3d_model`, `packet_capture`, etc.).
    pub category: String,
    /// Lowercase file extension without leading dot, if present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension: Option<String>,
    /// How the type was determined (`"magic_bytes"`, `"extension"`, or `"content_heuristic"`).
    pub detection_source: String,
}

/// Complete, auditable execution plan for opening or inspecting a file by user intent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenPlan {
    /// Canonicalized, security-validated absolute filesystem path.
    pub resolved_path: String,
    /// Detected file type metadata.
    pub file_type: DetectedFileType,
    /// Whether the file resides in an untrusted download/temporary location (`~/Downloads`, `/tmp`).
    pub untrusted_download: bool,
    /// Execution strategy: `"native_installed"`, `"on_demand_nix"`, `"holodeck_sandboxed"`,
    /// or `"holodeck_sandboxed_nix"`.
    pub strategy: String,
    /// Preferred handler executable name (e.g. `libreoffice`, `zathura`, `wireshark`, `nvim`).
    pub handler_binary: String,
    /// Whether `handler_binary` is currently present on the host `PATH`.
    pub handler_installed: bool,
    /// Whether the preferred handler is a terminal UI app (`nvim`, `hexyl`, `7z`) rather than GUI.
    #[serde(default)]
    pub terminal_ui: bool,
    /// Binary-cached Nixpkgs package attribute that provides this capability.
    pub nixpkgs_package: String,
    /// Resolved host or `nix run` launch command (`argv`).
    pub launch_command: Vec<String>,
    /// Safe headless command to inspect/preview the file inside a Bubblewrap Holodeck container.
    pub sandbox_inspect_command: Vec<String>,
    /// Declarative NixOS module snippet to promote this capability permanently via `ProposalStore`.
    pub promotion_nix_snippet: String,
}

/// Normalizes a raw CLI path or `file://` XDG URI (including `%XX` percent-encoding) into a filesystem path.
#[must_use]
pub fn normalize_file_uri(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("file://localhost")
        .or_else(|| trimmed.strip_prefix("file://"))
        .unwrap_or(trimmed);

    if !stripped.contains('%') {
        return stripped.to_string();
    }

    let bytes = stripped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Returns `true` when `path` resides in an untrusted download or temporary staging zone
/// (`~/Downloads`, `/tmp`, `/var/tmp`, or `$TMPDIR`).
#[must_use]
pub fn is_untrusted_download_path(path: &Path) -> bool {
    if crate::path::is_temp_path(path) {
        return true;
    }
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("Downloads"))
}

/// Inspects a file's magic header bytes, extension, and UTF-8 content to classify its MIME type.
#[allow(clippy::too_many_lines)]
pub fn detect_file_type(path: &Path) -> Result<DetectedFileType> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    let mut header = [0u8; 512];
    let bytes_read = match std::fs::File::open(path) {
        Ok(mut f) => f.read(&mut header).unwrap_or(0),
        Err(e) => return Err(IsolinearError::Io(e)),
    };
    let slice = &header[..bytes_read];

    // 1. Magic-byte detection (authoritative against spoofed extensions)
    if slice.starts_with(b"%PDF-") {
        return Ok(DetectedFileType {
            mime_type: "application/pdf".to_string(),
            category: "pdf".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(DetectedFileType {
            mime_type: "image/png".to_string(),
            category: "image".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(b"\xFF\xD8\xFF") {
        return Ok(DetectedFileType {
            mime_type: "image/jpeg".to_string(),
            category: "image".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(b"GIF87a") || slice.starts_with(b"GIF89a") {
        return Ok(DetectedFileType {
            mime_type: "image/gif".to_string(),
            category: "image".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.len() >= 12 && &slice[0..4] == b"RIFF" && &slice[8..12] == b"WEBP" {
        return Ok(DetectedFileType {
            mime_type: "image/webp".to_string(),
            category: "image".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(b"SQLite format 3\0") {
        return Ok(DetectedFileType {
            mime_type: "application/vnd.sqlite3".to_string(),
            category: "database".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(&[0xD4, 0xC3, 0xB2, 0xA1])
        || slice.starts_with(&[0xA1, 0xB2, 0xC3, 0xD4])
        || slice.starts_with(&[0x0A, 0x0D, 0x0D, 0x0A])
    {
        return Ok(DetectedFileType {
            mime_type: "application/vnd.tcpdump.pcap".to_string(),
            category: "packet_capture".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(b"\x7FELF") {
        return Ok(DetectedFileType {
            mime_type: "application/x-executable".to_string(),
            category: "binary".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(&[0x1F, 0x8B]) {
        return Ok(DetectedFileType {
            mime_type: "application/gzip".to_string(),
            category: "archive".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Ok(DetectedFileType {
            mime_type: "application/zstd".to_string(),
            category: "archive".to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }
    if slice.starts_with(b"PK\x03\x04") {
        let (mime, cat) = match ext.as_deref() {
            Some("docx") => (
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "document",
            ),
            Some("xlsx") => (
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                "spreadsheet",
            ),
            Some("pptx") => (
                "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                "presentation",
            ),
            Some("odt") => ("application/vnd.oasis.opendocument.text", "document"),
            Some("ods") => (
                "application/vnd.oasis.opendocument.spreadsheet",
                "spreadsheet",
            ),
            Some("epub") => ("application/epub+zip", "ebook"),
            _ => ("application/zip", "archive"),
        };
        return Ok(DetectedFileType {
            mime_type: mime.to_string(),
            category: cat.to_string(),
            extension: ext,
            detection_source: "magic_bytes".to_string(),
        });
    }

    // 2. Extension classification
    if let Some(ref e) = ext {
        if let Some((mime, cat)) = classify_extension(e) {
            return Ok(DetectedFileType {
                mime_type: mime.to_string(),
                category: cat.to_string(),
                extension: Some(e.clone()),
                detection_source: "extension".to_string(),
            });
        }
    }

    // 3. UTF-8 text heuristic fallback
    let looks_text = !slice.contains(&0) && std::str::from_utf8(slice).is_ok();
    if looks_text {
        Ok(DetectedFileType {
            mime_type: "text/plain".to_string(),
            category: "text".to_string(),
            extension: ext,
            detection_source: "content_heuristic".to_string(),
        })
    } else {
        Ok(DetectedFileType {
            mime_type: "application/octet-stream".to_string(),
            category: "binary".to_string(),
            extension: ext,
            detection_source: "content_heuristic".to_string(),
        })
    }
}

fn classify_extension(ext: &str) -> Option<(&'static str, &'static str)> {
    match ext {
        "docx" => Some((
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "document",
        )),
        "doc" | "rtf" => Some(("application/msword", "document")),
        "odt" => Some(("application/vnd.oasis.opendocument.text", "document")),
        "xlsx" => Some((
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "spreadsheet",
        )),
        "ods" => Some((
            "application/vnd.oasis.opendocument.spreadsheet",
            "spreadsheet",
        )),
        "csv" => Some(("text/csv", "spreadsheet")),
        "tsv" => Some(("text/tab-separated-values", "spreadsheet")),
        "pptx" => Some((
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "presentation",
        )),
        "odp" => Some((
            "application/vnd.oasis.opendocument.presentation",
            "presentation",
        )),
        "pdf" => Some(("application/pdf", "pdf")),
        "epub" => Some(("application/epub+zip", "ebook")),
        "stl" => Some(("model/stl", "3d_model")),
        "obj" | "3mf" | "blend" => Some(("model/obj", "3d_model")),
        "pcap" | "pcapng" => Some(("application/vnd.tcpdump.pcap", "packet_capture")),
        "sqlite" | "sqlite3" | "db" => Some(("application/vnd.sqlite3", "database")),
        "svg" => Some(("image/svg+xml", "image")),
        "png" => Some(("image/png", "image")),
        "jpg" | "jpeg" => Some(("image/jpeg", "image")),
        "webp" => Some(("image/webp", "image")),
        "gif" => Some(("image/gif", "image")),
        "mp4" | "mkv" | "webm" | "mov" => Some(("video/mp4", "video")),
        "mp3" | "flac" | "ogg" | "wav" => Some(("audio/mpeg", "audio")),
        "md" | "markdown" => Some(("text/markdown", "text")),
        "json" | "jsonl" => Some(("application/json", "code")),
        "yaml" | "yml" | "toml" | "xml" => Some(("text/plain", "code")),
        "html" | "htm" => Some(("text/html", "document")),
        "rs" | "py" | "nix" | "js" | "ts" | "c" | "cpp" | "h" | "go" | "sh" | "qml" => {
            Some(("text/x-source", "code"))
        }
        "txt" | "log" => Some(("text/plain", "text")),
        "zip" | "tar" | "gz" | "xz" | "zst" => Some(("application/zip", "archive")),
        _ => None,
    }
}

struct CapabilitySpec {
    preferred_bins: &'static [&'static str],
    nixpkgs_package: &'static str,
    primary_bin: &'static str,
    terminal_ui: bool,
}

fn capability_for_file(ft: &DetectedFileType) -> CapabilitySpec {
    match (ft.category.as_str(), ft.mime_type.as_str()) {
        (_, "text/html") => CapabilitySpec {
            preferred_bins: &["firefox", "chromium"],
            nixpkgs_package: "firefox",
            primary_bin: "firefox",
            terminal_ui: false,
        },
        ("document" | "spreadsheet" | "presentation", _) => CapabilitySpec {
            preferred_bins: &["libreoffice", "soffice", "abiword"],
            nixpkgs_package: "libreoffice",
            primary_bin: "libreoffice",
            terminal_ui: false,
        },
        ("pdf" | "ebook", _) => CapabilitySpec {
            preferred_bins: &["zathura", "evince", "okular", "firefox"],
            nixpkgs_package: "zathura",
            primary_bin: "zathura",
            terminal_ui: false,
        },
        ("3d_model", _) => CapabilitySpec {
            preferred_bins: &["f3d", "prusa-slicer", "blender"],
            nixpkgs_package: "f3d",
            primary_bin: "f3d",
            terminal_ui: false,
        },
        ("packet_capture", _) => CapabilitySpec {
            preferred_bins: &["wireshark", "tshark"],
            nixpkgs_package: "wireshark",
            primary_bin: "wireshark",
            terminal_ui: false,
        },
        ("database", _) => CapabilitySpec {
            preferred_bins: &["sqlitebrowser", "sqlite3"],
            nixpkgs_package: "sqlitebrowser",
            primary_bin: "sqlitebrowser",
            terminal_ui: false,
        },
        ("image", _) => CapabilitySpec {
            preferred_bins: &["imv", "swayimg", "loupe", "firefox"],
            nixpkgs_package: "imv",
            primary_bin: "imv",
            terminal_ui: false,
        },
        ("video" | "audio", _) => CapabilitySpec {
            preferred_bins: &["mpv", "vlc"],
            nixpkgs_package: "mpv",
            primary_bin: "mpv",
            terminal_ui: false,
        },
        ("archive", _) => CapabilitySpec {
            preferred_bins: &["file-roller", "ark", "tar"],
            nixpkgs_package: "p7zip",
            primary_bin: "7z",
            terminal_ui: true,
        },
        ("code" | "text", _) => CapabilitySpec {
            preferred_bins: &["nvim", "neovim", "hx", "less"],
            nixpkgs_package: "neovim",
            primary_bin: "nvim",
            terminal_ui: true,
        },
        _ => CapabilitySpec {
            preferred_bins: &["hexdump", "xxd", "file"],
            nixpkgs_package: "hexyl",
            primary_bin: "hexyl",
            terminal_ui: true,
        },
    }
}

fn find_installed_binary(candidates: &[&str]) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for &bin in candidates {
        for dir in std::env::split_paths(&path_var) {
            let full = dir.join(bin);
            if full.is_file() {
                return Some(bin.to_string());
            }
        }
    }
    None
}

fn sandbox_inspect_argv(ft: &DetectedFileType, sandbox_path: &str) -> Vec<String> {
    match ft.category.as_str() {
        "text" | "code" => vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            format!("head -n 60 '{sandbox_path}'"),
        ],
        "archive" => vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            format!(
                "if command -v tar >/dev/null 2>&1; then tar -tzf '{sandbox_path}' 2>/dev/null | head -n 40 || ls -lh '{sandbox_path}'; else ls -lh '{sandbox_path}'; fi"
            ),
        ],
        _ => vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            format!(
                "ls -lh '{sandbox_path}'; if command -v file >/dev/null 2>&1; then file '{sandbox_path}'; fi"
            ),
        ],
    }
}

/// Resolves an intent-driven opening plan for any validated user file path or `file://` URI.
///
/// Enforces `isolinear_core::path::validate_workspace_path` so credentials (`~/.ssh`, `~/.gnupg`,
/// `/persist/secrets`, `/etc/shadow`) can never be opened or inspected through this engine.
pub fn resolve_open_plan(
    raw_input: &str,
    force_sandbox: bool,
    trust_override: bool,
) -> Result<OpenPlan> {
    let normalized = normalize_file_uri(raw_input);
    let candidate = PathBuf::from(&normalized);
    let validated = validate_workspace_path(&candidate)?;

    if !validated.exists() {
        return Err(IsolinearError::NotFound(format!(
            "Target file does not exist: {}",
            validated.display()
        )));
    }
    if !validated.is_file() {
        return Err(IsolinearError::InvalidConfig(format!(
            "Target path is not a regular file: {}",
            validated.display()
        )));
    }

    let file_type = detect_file_type(&validated)?;
    let untrusted_download = is_untrusted_download_path(&validated);
    let use_sandbox = force_sandbox || (untrusted_download && !trust_override);

    let spec = capability_for_file(&file_type);
    let installed_bin = find_installed_binary(spec.preferred_bins);
    let handler_installed = installed_bin.is_some();
    let handler_binary = installed_bin.unwrap_or_else(|| spec.primary_bin.to_string());
    let path_str = validated.to_string_lossy().to_string();

    let strategy = match (use_sandbox, handler_installed) {
        (true, true) => "holodeck_sandboxed",
        (true, false) => "holodeck_sandboxed_nix",
        (false, true) => "native_installed",
        (false, false) => "on_demand_nix",
    }
    .to_string();

    let launch_command = if handler_installed {
        if spec.terminal_ui && find_installed_binary(&["kitty"]).is_some() {
            vec![
                "kitty".to_string(),
                "-e".to_string(),
                handler_binary.clone(),
                path_str.clone(),
            ]
        } else {
            vec![handler_binary.clone(), path_str.clone()]
        }
    } else {
        vec![
            "nix".to_string(),
            "--extra-experimental-features".to_string(),
            "nix-command flakes".to_string(),
            "run".to_string(),
            format!("nixpkgs#{}", spec.nixpkgs_package),
            "--".to_string(),
            path_str.clone(),
        ]
    };

    let file_name = validated
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("payload");
    let safe_basename: String = file_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let sandbox_target = format!("/workspace/{safe_basename}");
    let sandbox_inspect_command = sandbox_inspect_argv(&file_type, &sandbox_target);

    let pkg = spec.nixpkgs_package;
    let promotion_nix_snippet = format!(
        "+  # modules/adaptive/pkg-{pkg}.nix\n\
         +  environment.systemPackages = with pkgs; [ {pkg} ];"
    );

    Ok(OpenPlan {
        resolved_path: path_str,
        file_type,
        untrusted_download,
        strategy,
        handler_binary,
        handler_installed,
        terminal_ui: spec.terminal_ui,
        nixpkgs_package: pkg.to_string(),
        launch_command,
        sandbox_inspect_command,
        promotion_nix_snippet,
    })
}

/// Maximum number of bytes read by the pure-Rust structured file inspector (256 KiB).
pub const MAX_STRUCTURED_INSPECT_BYTES: usize = 262_144;

/// Builds a safe canvas panel slug (`file-<name>`) derived from a file path.
#[must_use]
pub fn panel_slug_for_file(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_ascii_lowercase();
    let mut slug = String::from("file-");
    let mut last_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 56 {
            break;
        }
    }
    let trimmed = slug.trim_end_matches('-').to_string();
    if trimmed == "file" || trimmed.is_empty() {
        "file-inspector".to_string()
    } else {
        trimmed
    }
}

/// Safely inspects a validated user file in pure Rust (bounded to 256 KiB, zero execution).
///
/// Produces a structured JSON payload suitable for binding as `canvasData` inside a live
/// Dynamic QML Canvas `data_inspector` panel.
pub fn inspect_structured_file(raw_input: &str) -> Result<serde_json::Value> {
    let plan = resolve_open_plan(raw_input, false, false)?;
    let path = PathBuf::from(&plan.resolved_path);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let meta = std::fs::metadata(&path)?;
    let size_bytes = meta.len();

    let mut file = std::fs::File::open(&path)?;
    let mut buf = Vec::new();
    let mut limited = file
        .by_ref()
        .take((MAX_STRUCTURED_INSPECT_BYTES + 1) as u64);
    limited.read_to_end(&mut buf)?;
    let truncated = buf.len() > MAX_STRUCTURED_INSPECT_BYTES;
    if truncated {
        buf.truncate(MAX_STRUCTURED_INSPECT_BYTES);
    }

    let ext = plan.file_type.extension.as_deref().unwrap_or("");
    let panel_id = panel_slug_for_file(&path);
    let is_utf8 = !buf.contains(&0) && std::str::from_utf8(&buf).is_ok();

    let mut payload = if is_utf8 {
        let text = String::from_utf8_lossy(&buf);
        if matches!(ext, "csv" | "tsv") || plan.file_type.mime_type == "text/csv" {
            let delimiter = if ext == "tsv" { '\t' } else { ',' };
            build_delimited_payload(&text, delimiter)
        } else if matches!(ext, "json" | "jsonl") || plan.file_type.mime_type == "application/json"
        {
            build_json_payload(&text, ext == "jsonl")
        } else {
            build_text_payload(&text, ext)
        }
    } else {
        build_binary_payload(&buf, &plan)
    };

    if let Some(obj) = payload.as_object_mut() {
        obj.insert("panel_id".to_string(), serde_json::json!(panel_id));
        obj.insert("file_name".to_string(), serde_json::json!(file_name));
        obj.insert(
            "resolved_path".to_string(),
            serde_json::json!(plan.resolved_path),
        );
        obj.insert(
            "mime_type".to_string(),
            serde_json::json!(plan.file_type.mime_type),
        );
        obj.insert(
            "category".to_string(),
            serde_json::json!(plan.file_type.category),
        );
        obj.insert("size_bytes".to_string(), serde_json::json!(size_bytes));
        obj.insert("truncated".to_string(), serde_json::json!(truncated));
        obj.insert(
            "untrusted_download".to_string(),
            serde_json::json!(plan.untrusted_download),
        );
        obj.insert(
            "nixpkgs_package".to_string(),
            serde_json::json!(plan.nixpkgs_package),
        );
        obj.insert(
            "handler_binary".to_string(),
            serde_json::json!(plan.handler_binary),
        );
    }

    Ok(payload)
}

fn parse_delimited_line(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                let _ = chars.next();
                current.push('"');
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == delimiter && !in_quotes {
            fields.push(current.trim().to_string());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    fields.push(current.trim().to_string());
    fields
}

fn build_delimited_payload(text: &str, delimiter: char) -> serde_json::Value {
    let raw_lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let preview_lines: Vec<String> = raw_lines
        .iter()
        .take(24)
        .map(|l| l.chars().take(160).collect())
        .collect();

    if raw_lines.is_empty() {
        return serde_json::json!({
            "format": "csv",
            "summary": "Empty delimited dataset (0 rows)",
            "columns": [],
            "rows": [],
            "stats": [{ "label": "ROWS", "value": "0" }],
            "preview_lines": preview_lines,
        });
    }

    let columns: Vec<String> = parse_delimited_line(raw_lines[0], delimiter)
        .into_iter()
        .take(12)
        .collect();
    let col_count = columns.len();
    let total_rows = raw_lines.len().saturating_sub(1);

    let mut all_parsed: Vec<Vec<String>> = Vec::with_capacity(total_rows.min(500));
    for line in raw_lines.iter().skip(1).take(500) {
        let mut row = parse_delimited_line(line, delimiter);
        row.truncate(col_count);
        while row.len() < col_count {
            row.push(String::new());
        }
        all_parsed.push(row);
    }

    let mut stats = vec![
        serde_json::json!({ "label": "ROWS", "value": total_rows.to_string() }),
        serde_json::json!({ "label": "COLUMNS", "value": col_count.to_string() }),
    ];

    let mut numeric_cols = 0usize;
    for (idx, col_name) in columns.iter().enumerate() {
        let nums: Vec<f64> = all_parsed
            .iter()
            .filter_map(|r| r.get(idx).and_then(|v| v.parse::<f64>().ok()))
            .filter(|n| n.is_finite())
            .collect();
        if !nums.is_empty() && nums.len() * 2 >= all_parsed.len().max(1) {
            numeric_cols += 1;
            if stats.len() < 5 {
                let mut min_v = f64::INFINITY;
                let mut max_v = f64::NEG_INFINITY;
                let mut sum = 0.0;
                for &v in &nums {
                    if v < min_v {
                        min_v = v;
                    }
                    if v > max_v {
                        max_v = v;
                    }
                    sum += v;
                }
                #[allow(clippy::cast_precision_loss)]
                let avg = sum / (nums.len() as f64);
                let label: String = col_name.chars().take(16).collect();
                stats.push(serde_json::json!({
                    "label": label.to_ascii_uppercase(),
                    "value": format!("{min_v:.1} .. {max_v:.1} (avg {avg:.1})")
                }));
            }
        }
    }

    let rows: Vec<Vec<String>> = all_parsed
        .into_iter()
        .take(40)
        .map(|r| {
            r.into_iter()
                .map(|c| c.chars().take(64).collect())
                .collect()
        })
        .collect();

    let fmt_name = if delimiter == '\t' { "tsv" } else { "csv" };
    serde_json::json!({
        "format": fmt_name,
        "summary": format!("{total_rows} rows × {col_count} columns ({numeric_cols} numeric metrics)"),
        "columns": columns,
        "rows": rows,
        "stats": stats,
        "preview_lines": preview_lines,
    })
}

fn compact_json_cell(val: &serde_json::Value) -> String {
    let raw = match val {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    raw.chars().take(64).collect()
}

#[allow(clippy::too_many_lines)]
fn build_json_payload(text: &str, is_jsonl: bool) -> serde_json::Value {
    let parsed: Option<serde_json::Value> = if is_jsonl {
        let items: Vec<serde_json::Value> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(100)
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .collect();
        if items.is_empty() {
            None
        } else {
            Some(serde_json::Value::Array(items))
        }
    } else {
        serde_json::from_str::<serde_json::Value>(text).ok()
    };

    let Some(val) = parsed else {
        return build_text_payload(text, "json");
    };

    let pretty = serde_json::to_string_pretty(&val).unwrap_or_else(|_| text.to_string());
    let preview_lines: Vec<String> = pretty
        .lines()
        .take(36)
        .map(|l| l.chars().take(160).collect())
        .collect();

    match val {
        serde_json::Value::Array(arr) => {
            let mut columns: Vec<String> = Vec::new();
            for item in arr.iter().take(40) {
                if let Some(map) = item.as_object() {
                    for key in map.keys() {
                        if !columns.contains(key) && columns.len() < 10 {
                            columns.push(key.clone());
                        }
                    }
                }
            }
            let (cols, rows): (Vec<String>, Vec<Vec<String>>) = if columns.is_empty() {
                (
                    vec!["INDEX".to_string(), "VALUE".to_string()],
                    arr.iter()
                        .take(40)
                        .enumerate()
                        .map(|(i, v)| vec![i.to_string(), compact_json_cell(v)])
                        .collect(),
                )
            } else {
                let r = arr
                    .iter()
                    .take(40)
                    .map(|item| {
                        columns
                            .iter()
                            .map(|k| item.get(k).map_or_else(String::new, compact_json_cell))
                            .collect()
                    })
                    .collect();
                (columns, r)
            };
            let stats = vec![
                serde_json::json!({ "label": "RECORDS", "value": arr.len().to_string() }),
                serde_json::json!({ "label": "FIELDS", "value": cols.len().to_string() }),
                serde_json::json!({ "label": "STRUCTURE", "value": if is_jsonl { "JSONL STREAM" } else { "JSON ARRAY" } }),
            ];
            serde_json::json!({
                "format": if is_jsonl { "jsonl" } else { "json" },
                "summary": format!("{} JSON records across {} fields", arr.len(), cols.len()),
                "columns": cols,
                "rows": rows,
                "stats": stats,
                "preview_lines": preview_lines,
            })
        }
        serde_json::Value::Object(map) => {
            let rows: Vec<Vec<String>> = map
                .iter()
                .take(40)
                .map(|(k, v)| {
                    let kind = match v {
                        serde_json::Value::Null => "null",
                        serde_json::Value::Bool(_) => "bool",
                        serde_json::Value::Number(_) => "number",
                        serde_json::Value::String(_) => "string",
                        serde_json::Value::Array(_) => "array",
                        serde_json::Value::Object(_) => "object",
                    };
                    vec![k.clone(), kind.to_string(), compact_json_cell(v)]
                })
                .collect();
            let stats = vec![
                serde_json::json!({ "label": "KEYS", "value": map.len().to_string() }),
                serde_json::json!({ "label": "STRUCTURE", "value": "JSON OBJECT" }),
            ];
            serde_json::json!({
                "format": "json",
                "summary": format!("JSON object with {} top-level keys", map.len()),
                "columns": ["KEY", "TYPE", "VALUE"],
                "rows": rows,
                "stats": stats,
                "preview_lines": preview_lines,
            })
        }
        other => serde_json::json!({
            "format": "json",
            "summary": "JSON scalar value",
            "columns": ["VALUE"],
            "rows": [[compact_json_cell(&other)]],
            "stats": [{ "label": "STRUCTURE", "value": "SCALAR" }],
            "preview_lines": preview_lines,
        }),
    }
}

fn build_text_payload(text: &str, ext: &str) -> serde_json::Value {
    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let word_count = text.split_whitespace().count();
    let preview_lines: Vec<String> = lines
        .iter()
        .take(40)
        .map(|l| l.chars().take(160).collect())
        .collect();

    let mut stats = vec![
        serde_json::json!({ "label": "LINES", "value": total_lines.to_string() }),
        serde_json::json!({ "label": "WORDS", "value": word_count.to_string() }),
    ];

    let format = match ext {
        "md" | "markdown" => {
            let headings = lines
                .iter()
                .filter(|l| l.trim_start().starts_with('#'))
                .count();
            stats.push(serde_json::json!({ "label": "HEADINGS", "value": headings.to_string() }));
            "markdown"
        }
        "log" => {
            let errs = lines
                .iter()
                .filter(|l| {
                    let up = l.to_ascii_uppercase();
                    up.contains("ERROR") || up.contains("FATAL") || up.contains("PANIC")
                })
                .count();
            let warns = lines
                .iter()
                .filter(|l| l.to_ascii_uppercase().contains("WARN"))
                .count();
            stats.push(serde_json::json!({ "label": "ERRORS", "value": errs.to_string() }));
            stats.push(serde_json::json!({ "label": "WARNINGS", "value": warns.to_string() }));
            "log"
        }
        "" => "text",
        other => other,
    };

    let rows: Vec<Vec<String>> = lines
        .iter()
        .take(40)
        .enumerate()
        .map(|(i, l)| vec![(i + 1).to_string(), l.chars().take(120).collect()])
        .collect();

    serde_json::json!({
        "format": format,
        "summary": format!("{total_lines} lines · {word_count} words ({format})"),
        "columns": ["LINE", "CONTENT"],
        "rows": rows,
        "stats": stats,
        "preview_lines": preview_lines,
    })
}

fn build_binary_payload(buf: &[u8], plan: &OpenPlan) -> serde_json::Value {
    let mut hex_lines = Vec::new();
    for (idx, chunk) in buf
        .iter()
        .take(128)
        .collect::<Vec<_>>()
        .chunks(16)
        .enumerate()
    {
        let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
        let ascii: String = chunk
            .iter()
            .map(|&&b| {
                if b.is_ascii_graphic() || b == b' ' {
                    char::from(b)
                } else {
                    '.'
                }
            })
            .collect();
        hex_lines.push(format!("{:04x}: {:<47}  {ascii}", idx * 16, hex.join(" ")));
    }

    serde_json::json!({
        "format": "binary",
        "summary": format!(
            "Binary {} ({}) — handler `{}` via nixpkgs#{}",
            plan.file_type.category, plan.file_type.mime_type, plan.handler_binary, plan.nixpkgs_package
        ),
        "columns": ["PROPERTY", "VALUE"],
        "rows": [
            ["MIME TYPE", &plan.file_type.mime_type],
            ["CATEGORY", &plan.file_type.category],
            ["DETECTION", &plan.file_type.detection_source],
            ["STRATEGY", &plan.strategy],
            ["HANDLER", &plan.handler_binary],
            ["NIXPKGS", &format!("nixpkgs#{}", plan.nixpkgs_package)],
        ],
        "stats": [
            { "label": "CATEGORY", "value": plan.file_type.category.to_ascii_uppercase() },
            { "label": "HANDLER", "value": plan.handler_binary },
            { "label": "NIXPKGS", "value": plan.nixpkgs_package },
        ],
        "preview_lines": hex_lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_file_uri_and_percent_decoding() {
        assert_eq!(
            normalize_file_uri("file:///home/iso/Downloads/Q4%20Report.docx"),
            "/home/iso/Downloads/Q4 Report.docx"
        );
        assert_eq!(normalize_file_uri("/tmp/sample.stl"), "/tmp/sample.stl");
    }

    #[test]
    fn test_magic_byte_and_extension_detection(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;

        let pdf = tmp.path().join("schematic.bin");
        std::fs::write(&pdf, b"%PDF-1.7\n1 0 obj\n")?;
        let pdf_ft = detect_file_type(&pdf)?;
        assert_eq!(pdf_ft.mime_type, "application/pdf");
        assert_eq!(pdf_ft.detection_source, "magic_bytes");

        let docx = tmp.path().join("briefing.docx");
        std::fs::write(&docx, b"PK\x03\x04fake-ooxml")?;
        let docx_ft = detect_file_type(&docx)?;
        assert_eq!(
            docx_ft.mime_type,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        );
        assert_eq!(docx_ft.category, "document");

        let pcap = tmp.path().join("capture.pcap");
        std::fs::write(&pcap, [0xD4, 0xC3, 0xB2, 0xA1, 0x02, 0x00])?;
        let pcap_ft = detect_file_type(&pcap)?;
        assert_eq!(pcap_ft.category, "packet_capture");

        let stl = tmp.path().join("nacelle.stl");
        std::fs::write(&stl, b"solid nacelle\nendsolid nacelle\n")?;
        let stl_ft = detect_file_type(&stl)?;
        assert_eq!(stl_ft.mime_type, "model/stl");
        assert_eq!(stl_ft.category, "3d_model");

        Ok(())
    }

    #[test]
    fn test_resolve_open_plan_classifies_downloads_and_blocks_secrets(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let stl = tmp.path().join("warp_coil.stl");
        std::fs::write(&stl, b"solid coil\nendsolid coil\n")?;

        let plan = resolve_open_plan(&stl.to_string_lossy(), false, false)?;
        assert!(plan.untrusted_download);
        assert!(plan.strategy.starts_with("holodeck_sandboxed"));
        assert_eq!(plan.nixpkgs_package, "f3d");
        assert!(plan.promotion_nix_snippet.contains("pkg-f3d.nix"));

        // Protected credential paths must always fail closed
        assert!(resolve_open_plan("/etc/passwd", false, true).is_err());
        assert!(resolve_open_plan("/home/iso/.ssh/id_ed25519", false, true).is_err());
        Ok(())
    }

    #[test]
    fn test_inspect_structured_file_csv_json_log_and_binary(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;

        // 1. CSV with numeric metrics and quoted values
        let csv_path = tmp.path().join("warp-telemetry.csv");
        std::fs::write(
            &csv_path,
            "sector,warp_factor,core_temp_c,notes\n\
             Alpha,8.4,342,\"Nominal, steady\"\n\
             Beta,9.2,410,High output\n\
             Gamma,4.0,295,Cruise\n",
        )?;
        let csv_data = inspect_structured_file(&csv_path.to_string_lossy())?;
        assert_eq!(csv_data["format"], "csv");
        assert_eq!(csv_data["columns"][0], "sector");
        assert_eq!(csv_data["rows"].as_array().map(Vec::len), Some(3));
        assert_eq!(csv_data["rows"][0][3], "Nominal, steady");
        assert!(csv_data["summary"]
            .as_str()
            .is_some_and(|s| s.contains("3 rows") && s.contains("2 numeric")));
        assert_eq!(csv_data["panel_id"], "file-warp-telemetry-csv");

        // 2. JSON array of records
        let json_path = tmp.path().join("sensors.json");
        std::fs::write(
            &json_path,
            r#"[{"node":"bridge","temp":42.5},{"node":"eng","temp":58.0}]"#,
        )?;
        let json_data = inspect_structured_file(&json_path.to_string_lossy())?;
        assert_eq!(json_data["format"], "json");
        assert_eq!(json_data["rows"].as_array().map(Vec::len), Some(2));

        // 3. Log file with ERROR / WARN detection
        let log_path = tmp.path().join("reactor.log");
        std::fs::write(
            &log_path,
            "INFO boot ok\nWARN coolant low\nERROR injector fault\n",
        )?;
        let log_data = inspect_structured_file(&log_path.to_string_lossy())?;
        assert_eq!(log_data["format"], "log");
        assert!(log_data["stats"]
            .to_string()
            .contains("\"label\":\"ERRORS\",\"value\":\"1\""));

        // 4. Binary file falls back to safe hex header dump + Nixpkgs metadata
        let pdf_path = tmp.path().join("manual.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.7\n\x00\x01\x02binary")?;
        let bin_data = inspect_structured_file(&pdf_path.to_string_lossy())?;
        assert_eq!(bin_data["format"], "binary");
        assert_eq!(bin_data["mime_type"], "application/pdf");
        assert_eq!(bin_data["nixpkgs_package"], "zathura");

        // 5. Protected paths still fail closed
        assert!(inspect_structured_file("/etc/shadow").is_err());
        Ok(())
    }
}
