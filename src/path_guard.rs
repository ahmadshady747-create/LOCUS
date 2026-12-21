//! Workspace Path Confinement & Atomic File Write Utilities.
//!
//! Enforces that all MCP/transaction filesystem reads and writes remain strictly
//! within the configured workspace root (`LOCUS_WORKSPACE_ROOT` env var if set,
//! otherwise the process current working directory).

#![forbid(unsafe_code)]

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SYMLINK_DEPTH: usize = 16;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Returns the canonicalized workspace root directory.
///
/// Uses `LOCUS_WORKSPACE_ROOT` if set and non-empty; otherwise falls back to
/// `std::env::current_dir()`. Fails closed if the root cannot be canonicalized.
pub fn workspace_root() -> io::Result<PathBuf> {
    let base = match std::env::var_os("LOCUS_WORKSPACE_ROOT") {
        Some(val) if !val.is_empty() => PathBuf::from(val),
        _ => std::env::current_dir()?,
    };
    fs::canonicalize(&base)
}

/// Validates and resolves an existing file or directory path strictly inside the
/// active workspace root.
pub fn resolve_existing(raw: &str) -> Result<PathBuf, String> {
    let root =
        workspace_root().map_err(|e| format!("Failed to determine workspace root: {}", e))?;
    resolve_existing_in_root(&root, raw)
}

/// Validates and resolves an existing file or directory path strictly inside `root`.
///
/// Rejects empty paths, NUL bytes, parent-directory (`..`) components, absolute
/// paths outside `root`, and symlinks resolving outside `root`.
pub fn resolve_existing_in_root(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Invalid workspace root '{}': {}", root.display(), e))?;
    let candidate = validate_and_join(&canon_root, raw)?;

    let canon = fs::canonicalize(&candidate)
        .map_err(|e| format!("Failed to resolve path '{}': {}", raw, e))?;

    if !canon.starts_with(&canon_root) {
        return Err(format!(
            "Path '{}' escapes workspace root '{}'",
            raw,
            canon_root.display()
        ));
    }

    Ok(canon)
}

/// Validates and resolves a write target path (existing or not-yet-existing)
/// strictly inside the active workspace root.
pub fn resolve_write_target(raw: &str) -> Result<PathBuf, String> {
    let root =
        workspace_root().map_err(|e| format!("Failed to determine workspace root: {}", e))?;
    resolve_write_target_in_root(&root, raw)
}

/// Validates and resolves a write target path (existing or not-yet-existing)
/// strictly inside `root`.
///
/// Rejects empty paths, NUL bytes, parent-directory (`..`) components, absolute
/// paths outside `root`, symlinks (including dangling symlinks and parent
/// directory symlinks) resolving outside `root`, and paths whose existing
/// ancestor is not a directory.
pub fn resolve_write_target_in_root(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Invalid workspace root '{}': {}", root.display(), e))?;
    let candidate = validate_and_join(&canon_root, raw)?;
    resolve_write_candidate(&canon_root, &candidate, raw, 0)
}

fn validate_and_join(canon_root: &Path, raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("Path must not be empty".to_string());
    }
    if raw.contains('\0') {
        return Err("Path must not contain NUL bytes".to_string());
    }

    let raw_path = Path::new(raw);
    if raw_path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(format!(
            "Path '{}' must not contain parent-directory ('..') traversal",
            raw
        ));
    }

    if raw_path.is_absolute() {
        Ok(raw_path.to_path_buf())
    } else {
        Ok(canon_root.join(raw_path))
    }
}

fn resolve_write_candidate(
    canon_root: &Path,
    candidate: &Path,
    display_raw: &str,
    depth: usize,
) -> Result<PathBuf, String> {
    if depth > MAX_SYMLINK_DEPTH {
        return Err(format!(
            "Path '{}' exceeded maximum symlink resolution depth",
            display_raw
        ));
    }

    let mut cur = candidate.to_path_buf();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();

    loop {
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    match fs::canonicalize(&cur) {
                        Ok(canon) => {
                            if !canon.starts_with(canon_root) {
                                return Err(format!(
                                    "Path '{}' escapes workspace root '{}' via symlink",
                                    display_raw,
                                    canon_root.display()
                                ));
                            }
                            if !suffix.is_empty() && !canon.is_dir() {
                                return Err(format!(
                                    "Parent path '{}' for '{}' is not a directory",
                                    cur.display(),
                                    display_raw
                                ));
                            }
                            return append_validated_suffix(
                                canon_root,
                                canon,
                                &suffix,
                                display_raw,
                            );
                        }
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {
                            // Dangling symlink: resolve its link target recursively so a dangling
                            // symlink pointing outside workspace root is rejected as well.
                            let link_target = fs::read_link(&cur).map_err(|le| {
                                format!("Failed to read symlink '{}': {}", cur.display(), le)
                            })?;
                            let next = if link_target.is_absolute() {
                                link_target
                            } else {
                                let parent = cur.parent().unwrap_or(canon_root);
                                parent.join(link_target)
                            };
                            if next.components().any(|c| matches!(c, Component::ParentDir)) {
                                return Err(format!(
                                    "Dangling symlink '{}' in '{}' contains '..' traversal",
                                    cur.display(),
                                    display_raw
                                ));
                            }
                            let resolved_link =
                                resolve_write_candidate(canon_root, &next, display_raw, depth + 1)?;
                            return append_validated_suffix(
                                canon_root,
                                resolved_link,
                                &suffix,
                                display_raw,
                            );
                        }
                        Err(e) => {
                            return Err(format!(
                                "Failed to resolve symlink '{}': {}",
                                cur.display(),
                                e
                            ));
                        }
                    }
                }

                let canon = fs::canonicalize(&cur)
                    .map_err(|e| format!("Failed to resolve path '{}': {}", cur.display(), e))?;
                if !canon.starts_with(canon_root) {
                    return Err(format!(
                        "Path '{}' escapes workspace root '{}'",
                        display_raw,
                        canon_root.display()
                    ));
                }
                if !suffix.is_empty() && !meta.is_dir() {
                    return Err(format!(
                        "Parent path '{}' for '{}' is not a directory",
                        cur.display(),
                        display_raw
                    ));
                }
                return append_validated_suffix(canon_root, canon, &suffix, display_raw);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let Some(name) = cur.file_name().map(|n| n.to_os_string()) else {
                    return Err(format!(
                        "Path '{}' escapes workspace root '{}'",
                        display_raw,
                        canon_root.display()
                    ));
                };
                suffix.push(name);
                if !cur.pop() {
                    return Err(format!(
                        "Path '{}' has no existing ancestor inside workspace root '{}'",
                        display_raw,
                        canon_root.display()
                    ));
                }
            }
            Err(e) => {
                return Err(format!("Failed to inspect path '{}': {}", cur.display(), e));
            }
        }
    }
}

fn append_validated_suffix(
    canon_root: &Path,
    mut base: PathBuf,
    suffix: &[std::ffi::OsString],
    display_raw: &str,
) -> Result<PathBuf, String> {
    for part in suffix.iter().rev() {
        let part_path = Path::new(part);
        let mut comps = part_path.components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(seg)), None) => base.push(seg),
            _ => {
                return Err(format!(
                    "Path '{}' contains invalid component in non-existent suffix",
                    display_raw
                ));
            }
        }
    }

    if !base.starts_with(canon_root) {
        return Err(format!(
            "Path '{}' escapes workspace root '{}'",
            display_raw,
            canon_root.display()
        ));
    }

    Ok(base)
}

/// Atomically writes `content` to `path` via a unique sibling temp file, fsync,
/// permission preservation, and atomic rename.
///
/// Refuses to overwrite a directory or write directly through a symlink. Cleans
/// up the temporary file on any error.
pub fn atomic_write(path: &Path, content: &[u8]) -> io::Result<()> {
    if path.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Target path must not be empty",
        ));
    }

    let existing_perms = match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("Refusing to write directly to symlink '{}'", path.display()),
                ));
            }
            if meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("Refusing to overwrite directory '{}'", path.display()),
                ));
            }
            Some(meta.permissions())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };

    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let (tmp_path, mut tmp_file) = create_unique_sibling_temp(parent)?;

    let write_result = (|| -> io::Result<()> {
        tmp_file.write_all(content)?;
        if let Some(perms) = existing_perms {
            tmp_file.set_permissions(perms)?;
        }
        tmp_file.sync_all()?;
        Ok(())
    })();

    drop(tmp_file);

    if let Err(e) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    #[cfg(unix)]
    if let Ok(dir) = fs::File::open(parent) {
        let _ = dir.sync_all();
    }

    Ok(())
}

fn create_unique_sibling_temp(parent: &Path) -> io::Result<(PathBuf, fs::File)> {
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = parent.join(format!(".locus_tmp_{}_{}_{}", pid, nanos, seq));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((tmp_path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "Failed to allocate unique temporary file in '{}'",
            parent.display()
        ),
    ))
}
