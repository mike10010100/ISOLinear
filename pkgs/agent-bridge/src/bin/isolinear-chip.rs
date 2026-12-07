//! `isolinear-chip`: CLI for discovering, inspecting, creating, installing, and exporting
//! content-addressed **Isolinear Chips** (Phase 5).

#![forbid(unsafe_code)]
#![deny(clippy::all)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::missing_errors_doc)]

use clap::{Parser, Subcommand};
use isolinear_core::chips::{ChipKind, ChipManager, ChipManifest, ChipRecord};
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "isolinear-chip", author, version)]
#[command(
    about = "Manage content-addressed ISOLinear Chips (QML panels, screensavers, themes, NixOS modules)"
)]
struct Cli {
    /// Additional chip registry directory to search (may be repeated).
    #[arg(long = "registry", global = true)]
    registries: Vec<PathBuf>,

    /// Override local chip installation library directory.
    #[arg(long = "chips-dir", global = true)]
    chips_dir: Option<PathBuf>,

    /// Emit machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Search available and installed Isolinear Chips by keyword and/or kind.
    Search {
        /// Optional keyword query (matches id, name, description, author, tags, packages).
        query: Option<String>,
        /// Filter by chip kind (`qml_panel`, `screensaver`, `theme`, `adaptive_module`, `bundle`).
        #[arg(long)]
        kind: Option<String>,
    },
    /// List all Isolinear Chips currently installed in the local chip library.
    List,
    /// Inspect and verify SHA-256 integrity of a chip by path or registry id.
    Inspect {
        /// Chip directory path or registry identifier.
        target: String,
    },
    /// Create a new content-addressed Isolinear Chip flake from a file or inline content.
    Create {
        /// Unique lowercase slug identifier.
        #[arg(long)]
        id: String,
        /// Human-readable title.
        #[arg(long)]
        name: String,
        /// Chip kind (`qml_panel`, `screensaver`, `theme`, `adaptive_module`, `bundle`).
        #[arg(long)]
        kind: String,
        /// Concise description of what this chip provides.
        #[arg(long)]
        description: String,
        /// Destination directory where chip.toml, flake.nix, and entrypoint will be written.
        #[arg(long)]
        dest: PathBuf,
        /// Author name or handle.
        #[arg(long, default_value = "isolinear-operator")]
        author: String,
        /// Semantic version string.
        #[arg(long, default_value = "1.0.0")]
        version: String,
        /// Optional relative entrypoint filename (defaults based on kind).
        #[arg(long)]
        entrypoint: Option<String>,
        /// Path to a source file providing the entrypoint content.
        #[arg(long, conflicts_with = "content")]
        file: Option<PathBuf>,
        /// Inline entrypoint content string.
        #[arg(long, conflicts_with = "file")]
        content: Option<String>,
        /// Searchable tags (may be repeated).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Nixpkgs package attribute names (may be repeated).
        #[arg(long = "pkg")]
        nixpkgs_packages: Vec<String>,
    },
    /// Verify and install an Isolinear Chip into the local chip library.
    Install {
        /// Chip directory path or registry identifier.
        target: String,
    },
    /// Export an existing live QML panel, screensaver, theme, or Nix module as a shareable chip.
    Export {
        /// Existing asset file path (workspace, canvas panel, screensaver, or adaptive module).
        #[arg(long)]
        source: PathBuf,
        /// Destination directory for the generated Isolinear Chip flake.
        #[arg(long)]
        dest: PathBuf,
        /// Unique lowercase slug identifier.
        #[arg(long)]
        id: String,
        /// Human-readable title.
        #[arg(long)]
        name: String,
        /// Chip kind (`qml_panel`, `screensaver`, `theme`, `adaptive_module`, `bundle`).
        #[arg(long)]
        kind: String,
        /// Concise description of what this chip provides.
        #[arg(long)]
        description: String,
        /// Author name or handle.
        #[arg(long, default_value = "isolinear-operator")]
        author: String,
        /// Semantic version string.
        #[arg(long, default_value = "1.0.0")]
        version: String,
        /// Searchable tags (may be repeated).
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
}

fn safe_println(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{s}");
    let _ = stdout.flush();
}

fn safe_eprintln(s: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{s}");
    let _ = stderr.flush();
}

fn build_manager(cli: &Cli) -> ChipManager {
    let default_mgr = ChipManager::new();
    let install_dir = cli
        .chips_dir
        .clone()
        .unwrap_or_else(|| default_mgr.install_dir().to_path_buf());
    let mut registries = cli.registries.clone();
    for dir in default_mgr.registry_dirs() {
        if !registries.contains(dir) {
            registries.push(dir.clone());
        }
    }
    ChipManager::with_paths(install_dir, registries)
}

fn print_record_list(records: &[ChipRecord], json_out: bool) -> Result<(), String> {
    if json_out {
        let text = serde_json::to_string_pretty(records).map_err(|e| e.to_string())?;
        safe_println(&text);
        return Ok(());
    }
    if records.is_empty() {
        safe_println("No Isolinear Chips found.");
        return Ok(());
    }
    for rec in records {
        let status = if rec.installed {
            "installed"
        } else {
            "registry"
        };
        let integrity = if rec.integrity_verified {
            "sha256:ok"
        } else {
            "sha256:MISMATCH"
        };
        safe_println(&format!(
            "- {} v{} [{}] ({}, {}) — {}",
            rec.manifest.id,
            rec.manifest.version,
            rec.manifest.kind.as_str(),
            status,
            integrity,
            rec.manifest.description
        ));
    }
    Ok(())
}

fn print_single_record(rec: &ChipRecord, json_out: bool, verb: &str) -> Result<(), String> {
    if json_out {
        let text = serde_json::to_string_pretty(rec).map_err(|e| e.to_string())?;
        safe_println(&text);
        return Ok(());
    }
    safe_println(&format!(
        "{verb} Isolinear Chip `{}` ({}) v{} [{}]",
        rec.manifest.id,
        rec.manifest.name,
        rec.manifest.version,
        rec.manifest.kind.as_str()
    ));
    safe_println(&format!("  Directory : {}", rec.chip_dir));
    safe_println(&format!("  Entrypoint: {}", rec.entrypoint_path));
    safe_println(&format!(
        "  Integrity : {} (verified={})",
        rec.computed_integrity, rec.integrity_verified
    ));
    if !rec.manifest.tags.is_empty() {
        safe_println(&format!("  Tags      : {}", rec.manifest.tags.join(", ")));
    }
    Ok(())
}

fn run(cli: Cli) -> Result<(), String> {
    let mgr = build_manager(&cli);
    let json_out = cli.json;

    match cli.command {
        Commands::Search { query, kind } => {
            let parsed_kind = match kind {
                Some(ref raw) => Some(ChipKind::parse(raw).map_err(|e| e.to_string())?),
                None => None,
            };
            let results = mgr.search_chips(query.as_deref(), parsed_kind);
            print_record_list(&results, json_out)
        }
        Commands::List => {
            let installed = mgr.list_installed();
            print_record_list(&installed, json_out)
        }
        Commands::Inspect { target } => {
            let rec = mgr.resolve_chip(&target).map_err(|e| e.to_string())?;
            print_single_record(&rec, json_out, "Inspected")
        }
        Commands::Create {
            id,
            name,
            kind,
            description,
            dest,
            author,
            version,
            entrypoint,
            file,
            content,
            tags,
            nixpkgs_packages,
        } => {
            let parsed_kind = ChipKind::parse(&kind).map_err(|e| e.to_string())?;
            let payload = if let Some(src_path) = file {
                std::fs::read_to_string(&src_path)
                    .map_err(|e| format!("Failed reading '{}': {e}", src_path.display()))?
            } else if let Some(inline) = content {
                inline
            } else {
                return Err("Provide either --file <path> or --content <text>".to_string());
            };
            let manifest = ChipManifest {
                id,
                name,
                version,
                kind: parsed_kind,
                description,
                author,
                tags,
                entrypoint: entrypoint
                    .unwrap_or_else(|| parsed_kind.default_entrypoint().to_string()),
                nixpkgs_packages,
                integrity: None,
            };
            let created = mgr
                .create_chip(&dest, &manifest, &payload)
                .map_err(|e| e.to_string())?;
            print_single_record(&created, json_out, "Created")
        }
        Commands::Install { target } => {
            let installed = mgr.install_chip(&target).map_err(|e| e.to_string())?;
            print_single_record(&installed, json_out, "Installed")
        }
        Commands::Export {
            source,
            dest,
            id,
            name,
            kind,
            description,
            author,
            version,
            tags,
        } => {
            let parsed_kind = ChipKind::parse(&kind).map_err(|e| e.to_string())?;
            let manifest = ChipManifest {
                id,
                name,
                version,
                kind: parsed_kind,
                description,
                author,
                tags,
                entrypoint: parsed_kind.default_entrypoint().to_string(),
                nixpkgs_packages: Vec::new(),
                integrity: None,
            };
            let exported = mgr
                .export_asset_as_chip(&source, &dest, &manifest)
                .map_err(|e| e.to_string())?;
            print_single_record(&exported, json_out, "Exported")
        }
    }
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        safe_eprintln(&format!("isolinear-chip error: {err}"));
        std::process::exit(1);
    }
}
