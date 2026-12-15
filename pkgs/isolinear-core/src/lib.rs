//! Shared domain primitives, error models, and path security for `ISOLinear`.

#![forbid(unsafe_code)]
#![deny(clippy::all)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::missing_errors_doc)]

pub mod chips;
pub mod error;
pub mod opener;
pub mod path;
pub mod types;

pub use chips::{
    filter_registry_index, format_integrity, parse_chip_toml, parse_remote_chip_ref,
    render_chip_flake_nix, render_chip_toml, sha256_hex, validate_chip_asset,
    validate_chip_entrypoint, validate_chip_id, validate_manifest, validate_mcp_tool_descriptor,
    validate_mcp_tool_name, ChipIndexEntry, ChipKind, ChipManager, ChipManifest, ChipRecord,
    ChipRegistryIndex, McpToolDescriptor, RemoteChipSpec, VerifierMark, MCP_TOOL_DESCRIPTOR_FILE,
    RESERVED_MCP_TOOL_PREFIXES, VERIFIER_MARK_FILE,
};
pub use error::{IsolinearError, Result};
pub use opener::{
    detect_file_type, is_untrusted_download_path, normalize_file_uri, resolve_open_plan,
    DetectedFileType, OpenPlan,
};
pub use path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path,
    validate_workspace_path_str,
};
