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

pub mod error;
pub mod path;
pub mod types;

pub use error::{IsolinearError, Result};
pub use path::{
    is_temp_path, is_within_allowed_project_dir, validate_workspace_path,
    validate_workspace_path_str,
};
