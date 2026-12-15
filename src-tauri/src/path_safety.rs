use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub(crate) enum PathSafetyError {
    #[error("Path must be absolute and must not contain parent-directory traversal.")]
    InvalidInput,
    #[error("Path does not exist: {0}")]
    Missing(PathBuf),
    #[error("Approved path is not a directory: {0}")]
    InvalidRoot(PathBuf),
    #[error("Path contains a symbolic link or reparse point: {0}")]
    ReparsePoint(PathBuf),
    #[error("Path is outside the approved directories.")]
    OutsideApprovedRoots,
    #[error("Path access failed: {0}")]
    Io(#[from] io::Error),
}

pub(crate) fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(raw) = path.to_str() {
            if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = raw.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

pub(crate) fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x0000_0400 != 0
    }

    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(crate) fn canonicalize_approved_path(
    target: &Path,
    approved_roots: &[PathBuf],
) -> Result<PathBuf, PathSafetyError> {
    let canonical_target = canonicalize_existing_path(target)?;
    for root in approved_roots {
        let Some(canonical_root) = canonicalize_root(root)? else {
            continue;
        };
        if canonical_target.starts_with(canonical_root) {
            return Ok(canonical_target);
        }
    }
    Err(PathSafetyError::OutsideApprovedRoots)
}

pub(crate) fn canonicalize_existing_path(target: &Path) -> Result<PathBuf, PathSafetyError> {
    if !target.is_absolute()
        || target
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(PathSafetyError::InvalidInput);
    }
    reject_reparse_ancestors(target)?;
    let target_metadata = fs::symlink_metadata(target)?;
    if !target_metadata.is_file() && !target_metadata.is_dir() {
        return Err(PathSafetyError::InvalidInput);
    }
    fs::canonicalize(target).map_err(PathSafetyError::Io)
}

fn canonicalize_root(root: &Path) -> Result<Option<PathBuf>, PathSafetyError> {
    if !root.is_absolute()
        || root
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(PathSafetyError::InvalidInput);
    }
    match fs::symlink_metadata(root) {
        Ok(metadata) if is_reparse_point(&metadata) => {
            return Err(PathSafetyError::ReparsePoint(root.to_path_buf()));
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(PathSafetyError::InvalidRoot(root.to_path_buf()));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    reject_reparse_ancestors(root)?;
    fs::canonicalize(root)
        .map(Some)
        .map_err(PathSafetyError::Io)
}

fn reject_reparse_ancestors(path: &Path) -> Result<(), PathSafetyError> {
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) if is_reparse_point(&metadata) => {
                return Err(PathSafetyError::ReparsePoint(ancestor.to_path_buf()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(PathSafetyError::Missing(ancestor.to_path_buf()));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn create() -> Self {
            let path = std::env::temp_dir().join(format!(
                "kirea-path-safety-test-{}-{}",
                std::process::id(),
                NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).expect("create isolated path fixture");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn canonicalizes_paths_contained_by_an_approved_root() {
        let root = TempDir::create();
        let target = root.0.join("asset.png");
        fs::write(&target, b"fixture").expect("write fixture");

        assert_eq!(
            canonicalize_approved_path(&target, std::slice::from_ref(&root.0))
                .expect("approved path"),
            fs::canonicalize(&target).expect("canonical fixture path")
        );
    }

    #[test]
    fn canonicalizes_an_existing_file_for_explicit_user_approval() {
        let root = TempDir::create();
        let target = root.0.join("selected.png");
        fs::write(&target, b"fixture").expect("write fixture");

        assert_eq!(
            canonicalize_existing_path(&target).expect("canonical selected file"),
            fs::canonicalize(&target).expect("canonical fixture path")
        );
    }

    #[test]
    fn rejects_paths_outside_approved_roots() {
        let root = TempDir::create();
        let outside = TempDir::create();
        let target = outside.0.join("asset.png");
        fs::write(&target, b"fixture").expect("write fixture");

        assert!(matches!(
            canonicalize_approved_path(&target, std::slice::from_ref(&root.0)),
            Err(PathSafetyError::OutsideApprovedRoots)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_ancestors_inside_approved_roots() {
        let root = TempDir::create();
        let outside = TempDir::create();
        let target = outside.0.join("asset.png");
        fs::write(&target, b"fixture").expect("write fixture");
        std::os::unix::fs::symlink(&outside.0, root.0.join("link"))
            .expect("create isolated directory symlink");

        assert!(matches!(
            canonicalize_approved_path(&root.0.join("link").join("asset.png"), &[root.0.clone()]),
            Err(PathSafetyError::ReparsePoint(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn strips_windows_verbatim_prefix_for_cli_arguments() {
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\C:\Users\Harris\cache\inputs")),
            PathBuf::from(r"C:\Users\Harris\cache\inputs")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share\dir")),
            PathBuf::from(r"\\server\share\dir")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"C:\already\normal")),
            PathBuf::from(r"C:\already\normal")
        );
    }

    #[cfg(windows)]
    #[test]
    fn rejects_junction_ancestors_inside_approved_roots() {
        use std::process::Command;

        let root = TempDir::create();
        let outside = TempDir::create();
        let target = outside.0.join("asset.png");
        fs::write(&target, b"fixture").expect("write fixture");
        let junction = root.0.join("link");
        let quote_path = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', "''"));
        let script = format!(
            "$ErrorActionPreference = 'Stop'; New-Item -ItemType Junction -Path {} -Target {} | Out-Null",
            quote_path(&junction),
            quote_path(&outside.0)
        );
        let result = Command::new("powershell.exe")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(script)
            .output()
            .expect("run PowerShell to create an isolated junction");
        assert!(
            result.status.success(),
            "failed to create isolated junction: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        assert!(matches!(
            canonicalize_approved_path(&junction.join("asset.png"), std::slice::from_ref(&root.0)),
            Err(PathSafetyError::ReparsePoint(_))
        ));
        fs::remove_dir(&junction).expect("remove isolated directory junction");
    }
}
