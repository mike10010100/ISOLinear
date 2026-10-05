//! Shared domain primitives, error models, and path security for ISOLinear.

pub mod error;
pub mod path;
pub mod types;

pub use error::{IsolinearError, Result};
pub use path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path,
    validate_workspace_path_str,
};
