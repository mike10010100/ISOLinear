use crate::error::{IsolinearError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileConfig {
    #[serde(default)]
    pub network: bool,
    #[serde(
        default = "default_profile_timeout",
        alias = "timeout_secs",
        alias = "timeoutSecs"
    )]
    pub timeout_secs: u64,
    #[serde(default, alias = "allowed_directories", alias = "allowedDirectories")]
    pub allowed_directories: Vec<String>,
}

pub type SandboxProfile = ProfileConfig;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SandboxProfilesConfig {
    #[serde(flatten)]
    pub profiles: HashMap<String, ProfileConfig>,
}

const fn default_profile_timeout() -> u64 {
    120
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            network: false,
            timeout_secs: 120,
            allowed_directories: Vec::new(),
        }
    }
}

/// Loads a profile from a specific file path.
pub fn load_profile_from_file(path: &Path, name: &str) -> Result<ProfileConfig> {
    if !path.exists() {
        return Err(IsolinearError::InvalidConfig(format!(
            "Profiles file '{}' does not exist",
            path.display()
        )));
    }
    let data = std::fs::read_to_string(path)?;
    let profiles: HashMap<String, ProfileConfig> = serde_json::from_str(&data)?;
    profiles.get(name).cloned().ok_or_else(|| {
        IsolinearError::InvalidConfig(format!("Profile '{name}' not found in {}", path.display()))
    })
}

/// Loads a profile from the standard system configuration path `/etc/holodeck/profiles.json`.
pub fn load_profile(name: &str) -> Result<ProfileConfig> {
    load_profile_from_file(Path::new("/etc/holodeck/profiles.json"), name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_load_profile_from_file() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut file = NamedTempFile::new()?;
        let content = r#"{
            "dev": {
                "network": true,
                "timeout_secs": 300,
                "allowed_directories": ["/tmp/work"]
            }
        }"#;
        file.write_all(content.as_bytes())?;

        let profile = load_profile_from_file(file.path(), "dev")?;
        assert!(profile.network);
        assert_eq!(profile.timeout_secs, 300);
        assert_eq!(profile.allowed_directories, vec!["/tmp/work"]);

        let missing = load_profile_from_file(file.path(), "nonexistent");
        assert!(missing.is_err());
        Ok(())
    }

    #[test]
    fn test_load_nixos_camel_case_profile() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut file = NamedTempFile::new()?;
        let content = r#"{
            "dev": {
                "network": true,
                "timeoutSecs": 300,
                "allowedDirectories": ["/tmp"]
            }
        }"#;
        file.write_all(content.as_bytes())?;

        let profile = load_profile_from_file(file.path(), "dev")?;
        assert!(profile.network);
        assert_eq!(profile.timeout_secs, 300);
        assert_eq!(profile.allowed_directories, vec!["/tmp"]);
        Ok(())
    }
}
