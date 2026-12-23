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
pub mod llm_config;
pub mod opener;
pub mod path;
pub mod types;

pub use chips::{
    default_chip_index_cache_path, filter_registry_index, format_integrity, load_cached_chip_index,
    merge_chip_gallery, parse_chip_toml, parse_remote_chip_ref, render_chip_flake_nix,
    render_chip_toml, save_cached_chip_index, sha256_hex, validate_chip_asset,
    validate_chip_entrypoint, validate_chip_id, validate_manifest, validate_mcp_tool_descriptor,
    validate_mcp_tool_name, ChipGalleryEntry, ChipIndexEntry, ChipKind, ChipManager, ChipManifest,
    ChipRecord, ChipRegistryIndex, McpToolDescriptor, RemoteChipSpec, VerifierMark,
    DEFAULT_COMMUNITY_CHIP_INDEX_URL, MCP_TOOL_DESCRIPTOR_FILE, RESERVED_MCP_TOOL_PREFIXES,
    VERIFIER_MARK_FILE,
};
pub use error::{IsolinearError, Result};
pub use llm_config::{
    default_endpoint_for_provider, default_llm_config_path, default_model_for_provider,
    load_default_llm_config, load_llm_config_from, load_provider_api_key, normalize_llm_provider,
    reset_llm_config_at, save_llm_config_to, save_provider_api_key, secret_path_for_config,
    validate_llm_endpoint, validate_llm_model, validate_persisted_llm_config, PersistedLlmConfig,
    VALID_LLM_PROVIDERS,
};
pub use opener::{
    detect_file_type, is_untrusted_download_path, normalize_file_uri, resolve_open_plan,
    DetectedFileType, OpenPlan,
};
pub use path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path,
    validate_workspace_path_str,
};
