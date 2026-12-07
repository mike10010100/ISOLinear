use crate::error::{IsolinearError, Result};
use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};

const ALLOWED_SUBDIRS: &[&str] = &[
    // Developer & project workspaces
    "workspace",
    "src",
    "git",
    "projects",
    "dev",
    "code",
    // Everyday operator user directories (Ship's Computer Freedom Through Reversibility)
    "Downloads",
    "Documents",
    "Desktop",
    "Pictures",
    "Videos",
    "Music",
    "Public",
    "Templates",
];
const MAX_SYMLINK_HOPS: usize = 40;

/// Checks if a path touches forbidden host system roots.
#[must_use]
pub fn is_forbidden_root(p: &Path) -> bool {
    p == Path::new("/")
        || p == Path::new("/root")
        || p == Path::new("/boot")
        || p == Path::new("/etc")
        || p == Path::new("/sys")
        || p == Path::new("/proc")
        || p == Path::new("/dev")
        || p == Path::new("/run")
        || p == Path::new("/persist")
        || p == Path::new("/nix")
        || p.starts_with("/persist")
        || p.starts_with("/etc")
        || p.starts_with("/root")
        || p.starts_with("/sys")
        || p.starts_with("/proc")
        || p.starts_with("/dev")
        || p.starts_with("/boot")
        || p.starts_with("/run")
        || p.starts_with("/nix")
}

/// Validates a single path component against sensitive credential stores and hidden dotfiles.
fn validate_component_name(name: &str, is_tmp: bool) -> Result<()> {
    if matches!(
        name,
        ".ssh"
            | ".gnupg"
            | ".aws"
            | ".kube"
            | ".docker"
            | ".mozilla"
            | ".password-store"
            | "keyrings"
            | "secrets"
    ) {
        return Err(IsolinearError::SecurityViolation(format!(
            "Workspace path contains sensitive/credential component '{name}'; access denied"
        )));
    }
    if name.starts_with('.') {
        if is_tmp && name.starts_with(".tmp") {
            return Ok(());
        }
        return Err(IsolinearError::SecurityViolation(format!(
            "Workspace path contains sensitive/hidden component '{name}'; access denied"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResolvedStep {
    RootDir,
    ParentDir,
    Normal(std::ffi::OsString),
}

fn path_to_steps(p: &Path) -> Vec<ResolvedStep> {
    p.components()
        .filter_map(|c| match c {
            Component::RootDir => Some(ResolvedStep::RootDir),
            Component::CurDir => None,
            Component::ParentDir => Some(ResolvedStep::ParentDir),
            Component::Normal(s) => Some(ResolvedStep::Normal(s.to_os_string())),
            Component::Prefix(pr) => Some(ResolvedStep::Normal(pr.as_os_str().to_os_string())),
        })
        .collect()
}

fn is_filesystem_loop(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(40)
        || e.to_string()
            .to_lowercase()
            .contains("too many levels of symbolic links")
        || e.to_string().to_lowercase().contains("loop")
}

/// Validates that a host workspace path strictly resides within allowed workspace roots.
///
/// Resolves symlinks via `canonicalize()` and recursive inspection to prevent boundary bypass,
/// and rejects sensitive host state, dangling symlinks, symlink loops, or hidden files.
#[allow(clippy::too_many_lines)]
pub fn validate_workspace_path(path: &Path) -> Result<PathBuf> {
    let raw_str = path.as_os_str().to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err(IsolinearError::SecurityViolation(
            "Workspace path cannot be empty".to_string(),
        ));
    }

    // 1. Direct forbidden root check on input path
    if is_forbidden_root(path) {
        return Err(IsolinearError::SecurityViolation(format!(
            "Workspace path '{}' is a protected host system path; access denied",
            path.display()
        )));
    }

    // 2. Initial syntactic inspection of input path components
    let is_input_tmp = is_temp_path(path);
    for comp in path.components() {
        if let Component::Normal(c) = comp {
            validate_component_name(&c.to_string_lossy(), is_input_tmp)?;
        }
    }

    // 2. Component-by-component traversal and symlink resolution
    let mut hops = 0;
    let mut current_path = if path.is_absolute() {
        PathBuf::from("/")
    } else {
        std::env::current_dir().map_err(|e| {
            IsolinearError::SecurityViolation(format!("Failed to get current directory: {e}"))
        })?
    };

    let mut queue: VecDeque<ResolvedStep> = path_to_steps(path).into();

    while let Some(step) = queue.pop_front() {
        match step {
            ResolvedStep::RootDir => {
                current_path = PathBuf::from("/");
            }
            ResolvedStep::ParentDir => {
                if current_path != Path::new("/") {
                    current_path.pop();
                    if current_path.as_os_str().is_empty() {
                        current_path = PathBuf::from("/");
                    }
                }
            }
            ResolvedStep::Normal(c) => {
                let c_str = c.to_string_lossy();
                let is_tmp = is_temp_path(&current_path);
                validate_component_name(&c_str, is_tmp)?;

                let next = if current_path == Path::new("/") {
                    PathBuf::from(format!("/{}", c.to_string_lossy()))
                } else {
                    current_path.join(&c)
                };

                // Check if next component touches forbidden system roots
                if is_forbidden_root(&next) {
                    return Err(IsolinearError::SecurityViolation(format!(
                        "Workspace path '{}' is a protected host system path; access denied",
                        next.display()
                    )));
                }

                // Check symlink metadata on next
                match std::fs::symlink_metadata(&next) {
                    Ok(meta) if meta.is_symlink() => {
                        hops += 1;
                        if hops > MAX_SYMLINK_HOPS {
                            return Err(IsolinearError::SecurityViolation(
                                "Symlink loop detected".to_string(),
                            ));
                        }

                        let target = std::fs::read_link(&next).map_err(|e| {
                            if is_filesystem_loop(&e) {
                                IsolinearError::SecurityViolation(
                                    "Symlink loop detected".to_string(),
                                )
                            } else {
                                IsolinearError::SecurityViolation(format!(
                                    "Failed to read symlink '{}': {e}",
                                    next.display()
                                ))
                            }
                        })?;

                        // Check if raw symlink target is a forbidden root
                        if is_forbidden_root(&target) {
                            return Err(IsolinearError::SecurityViolation(format!(
                                "Workspace path '{}' resolves to protected host system path '{}'; access denied",
                                next.display(),
                                target.display()
                            )));
                        }

                        // Determine full target path
                        let full_target = if target.is_relative() {
                            current_path.join(&target)
                        } else {
                            target.clone()
                        };

                        if is_forbidden_root(&full_target) {
                            return Err(IsolinearError::SecurityViolation(format!(
                                "Workspace path '{}' resolves to protected host system path '{}'; access denied",
                                next.display(),
                                full_target.display()
                            )));
                        }

                        // Check if symlink target exists or is another symlink
                        let target_exists =
                            full_target.exists() || std::fs::symlink_metadata(&full_target).is_ok();
                        if !target_exists {
                            return Err(IsolinearError::SecurityViolation(format!(
                                "Workspace path contains dangling symlink '{}'; access denied",
                                next.display()
                            )));
                        }

                        // Target exists and is not forbidden; push components to queue to traverse
                        let target_steps = path_to_steps(&target);
                        for target_step in target_steps.into_iter().rev() {
                            queue.push_front(target_step);
                        }
                    }
                    Ok(_) => {
                        current_path = next;
                    }
                    Err(e) => {
                        if is_filesystem_loop(&e) {
                            return Err(IsolinearError::SecurityViolation(
                                "Symlink loop detected".to_string(),
                            ));
                        } else if e.kind() == std::io::ErrorKind::NotFound {
                            // Non-existent path component (not a symlink)
                            current_path = next;
                        } else {
                            return Err(IsolinearError::SecurityViolation(format!(
                                "Failed to inspect path component '{}': {e}",
                                next.display()
                            )));
                        }
                    }
                }
            }
        }
    }

    // 3. Post-resolution canonicalization if path exists
    let canonical = if current_path.exists() {
        current_path.canonicalize().map_err(|e| {
            if is_filesystem_loop(&e) {
                IsolinearError::SecurityViolation("Symlink loop detected".to_string())
            } else {
                IsolinearError::SecurityViolation(format!(
                    "Failed to canonicalize workspace path '{}': {e}",
                    current_path.display()
                ))
            }
        })?
    } else {
        current_path
    };

    // 4. Reject forbidden host roots
    if canonical == Path::new("/") || is_forbidden_root(&canonical) {
        return Err(IsolinearError::SecurityViolation(format!(
            "Workspace path '{}' is a protected host system path; access denied",
            canonical.display()
        )));
    }

    // 5. Final check for sensitive credentials or hidden dotfiles
    let is_tmp = is_temp_path(&canonical);
    for component in canonical.components() {
        if let Component::Normal(c) = component {
            validate_component_name(&c.to_string_lossy(), is_tmp)?;
        }
    }

    // 6. Strict allowlist validation
    let is_allowed_project = is_within_allowed_project_dir(&canonical);
    if !is_tmp && !is_allowed_project {
        return Err(IsolinearError::SecurityViolation(format!(
            "Workspace path '{}' is outside allowed user/workspace directories. Paths must reside under /tmp or ~/{{Downloads, Documents, Desktop, Pictures, Videos, Music, Public, Templates, workspace, src, git, projects, dev, code}}",
            canonical.display()
        )));
    }

    Ok(canonical)
}

/// Convenience function to validate a workspace path given as a string slice.
pub fn validate_workspace_path_str(ws: &str) -> Result<PathBuf> {
    validate_workspace_path(Path::new(ws))
}

/// Checks if a path is located in a standard temporary directory.
#[must_use]
pub fn is_temp_path(path: &Path) -> bool {
    if path.starts_with("/tmp") || path.starts_with("/var/tmp") || path.starts_with("/build") {
        return true;
    }
    let system_temp = std::env::temp_dir();
    if system_temp != Path::new("/") && path.starts_with(&system_temp) {
        return true;
    }
    if let Some(tmpdir) = std::env::var_os("TMPDIR") {
        let p = Path::new(&tmpdir);
        if p != Path::new("/") && path.starts_with(p) {
            return true;
        }
    }
    false
}

/// Checks if a path is within allowed user development project directories.
///
/// Permits subdirectories under `$HOME/{workspace,src,git,projects,dev,code}` or the
/// canonical `ISOLinear` operator home `/home/iso/{workspace,src,git,projects,dev,code}`
/// (never arbitrary other users' `/home/<other>` trees).
#[must_use]
pub fn is_within_allowed_project_dir(path: &Path) -> bool {
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        if let Ok(rel) = path.strip_prefix(&home_path) {
            if let Some(first) = rel.components().next() {
                let first_str = first.as_os_str().to_string_lossy();
                if ALLOWED_SUBDIRS.iter().any(|&d| d == first_str) {
                    return true;
                }
            }
        }
    }

    if let Ok(rel) = path.strip_prefix("/home/iso") {
        if let Some(project_root) = rel.components().next() {
            let root_str = project_root.as_os_str().to_string_lossy();
            if ALLOWED_SUBDIRS.iter().any(|&d| d == root_str) {
                return true;
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_empty_path_rejected() {
        let res = validate_workspace_path(Path::new(""));
        assert!(matches!(res, Err(IsolinearError::SecurityViolation(_))));
    }

    #[test]
    fn test_forbidden_system_roots_rejected() {
        for forbidden in [
            "/", "/root", "/boot", "/etc", "/sys", "/proc", "/dev", "/run", "/persist",
        ] {
            let res = validate_workspace_path(Path::new(forbidden));
            assert!(
                res.is_err(),
                "Expected forbidden path {forbidden} to be rejected"
            );
        }
    }

    #[test]
    fn test_sensitive_components_rejected() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let temp = tempdir()?;
        let ssh_dir = temp.path().join(".ssh");
        let _ = std::fs::create_dir_all(&ssh_dir);
        let res = validate_workspace_path(&ssh_dir);
        assert!(res.is_err());

        let hidden_file = temp.path().join(".secret");
        let _ = std::fs::write(&hidden_file, "secret");
        let res = validate_workspace_path(&hidden_file);
        assert!(res.is_err());
        Ok(())
    }

    #[test]
    fn test_tmp_path_allowed() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let temp = tempdir()?;
        let valid_dir = temp.path().join("my_workspace");
        std::fs::create_dir_all(&valid_dir)?;
        let res = validate_workspace_path(&valid_dir);
        assert!(res.is_ok(), "Failed for valid temp dir: {:?}", res.err());
        Ok(())
    }

    #[test]
    fn test_tmp_dot_tmp_allowed() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let temp = tempdir()?;
        let dot_tmp_dir = temp.path().join(".tmp-sandbox-1234");
        std::fs::create_dir_all(&dot_tmp_dir)?;
        let res = validate_workspace_path(&dot_tmp_dir);
        assert!(
            res.is_ok(),
            "Expected .tmp prefix in tmpfs to be allowed: {:?}",
            res.err()
        );
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn test_symlink_bypass_prevention() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let temp = tempdir()?;
        let symlink_path = temp.path().join("symlink_to_etc");
        let _ = std::os::unix::fs::symlink("/etc", &symlink_path);
        let res = validate_workspace_path(&symlink_path);
        assert!(res.is_err(), "Symlink pointing to /etc must be rejected");
        Ok(())
    }
}
