//! One-time migration of pre-rename user data.
//!
//! This ports `desktop/migrate.ts` with conservative filesystem behavior.
//! Target existence checks deliberately strengthen Node's `existsSync`
//! semantics by using symlink metadata, so even a dangling symlink counts as
//! an existing entry.
//! Copy destinations are created without overwriting existing entries,
//! symlinks are recreated rather than followed, with relative targets resolved
//! lexically as `cpSync` does. Unsupported non-regular entries fail the copy,
//! and a partial copy is removed before an error is returned. Permission bits
//! are reapplied after copying. Ownership, ACLs and extended attributes are
//! not copied because the standard library exposes no portable API for them;
//! timestamps are not copied, matching `cpSync`'s default behavior. Rust's
//! standard library has no cross-platform no-overwrite rename operation, so
//! the initial rename still has the same small replacement race as the
//! TypeScript implementation if another process creates the destination first.
//! All copy fallback writes fail instead of overwriting, and the marker is
//! created without replacing a concurrently created marker. On Windows, copying
//! a dangling symlink fails closed because the standard symlink API requires
//! knowing whether the target is a file or directory.

use std::error::Error;
use std::fmt;
use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

pub const LEGACY_APP_NAME: &str = "Aggregate Mail";
pub const MIGRATION_MARKER: &str = ".renamed-to-emc2";
pub const CARRIED_ENTRIES: [&str; 3] = ["mail", "settings.env", "Local State"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationOutcome {
    Migrated {
        carried: Vec<&'static str>,
        legacy: PathBuf,
    },
    NotMigrated {
        reason: MigrationSkipReason,
        legacy: PathBuf,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationSkipReason {
    SameDirectory,
    LegacyMissing,
    AlreadyMigrated,
}

#[derive(Debug)]
pub enum MigrationError {
    Io {
        operation: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    UnsupportedFileType {
        path: PathBuf,
    },
    TargetAlreadyExists {
        path: PathBuf,
    },
    CopyAfterRename {
        path: PathBuf,
        rename: io::Error,
        copy: Box<MigrationError>,
    },
    CopyCleanup {
        copy: Box<MigrationError>,
        cleanup: Box<MigrationError>,
    },
}

impl fmt::Display for MigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                operation,
                path,
                source,
            } => write!(
                formatter,
                "failed to {operation} at {}: {source}",
                path.display()
            ),
            Self::UnsupportedFileType { path } => write!(
                formatter,
                "cannot copy unsupported non-regular entry at {}",
                path.display()
            ),
            Self::TargetAlreadyExists { path } => write!(
                formatter,
                "target entry {} already exists; refusing to overwrite it",
                path.display()
            ),
            Self::CopyAfterRename { path, rename, copy } => write!(
                formatter,
                "rename of {} failed ({rename}); fallback copy also failed: {copy}",
                path.display()
            ),
            Self::CopyCleanup { copy, cleanup } => write!(
                formatter,
                "copy failed and the partial copy could not be removed; copy error: {copy}; cleanup error: {cleanup}"
            ),
        }
    }
}

impl Error for MigrationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::CopyAfterRename { copy, .. } => Some(copy.as_ref()),
            Self::CopyCleanup { copy, .. } => Some(copy.as_ref()),
            _ => None,
        }
    }
}

impl MigrationError {
    fn io(operation: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            operation,
            path: path.to_path_buf(),
            source,
        }
    }
}

pub fn migrate_legacy_user_data(
    app_data: impl AsRef<Path>,
    target: impl AsRef<Path>,
) -> Result<MigrationOutcome, MigrationError> {
    let app_data = app_data.as_ref();
    let target = target.as_ref();
    let legacy = normalize_lexically(&app_data.join(LEGACY_APP_NAME));

    if resolve_lexically(&legacy)? == resolve_lexically(target)? {
        return Ok(MigrationOutcome::NotMigrated {
            reason: MigrationSkipReason::SameDirectory,
            legacy,
        });
    }
    if !exists_following(&legacy, "inspect the legacy directory")? {
        return Ok(MigrationOutcome::NotMigrated {
            reason: MigrationSkipReason::LegacyMissing,
            legacy,
        });
    }

    let marker = target.join(MIGRATION_MARKER);
    if entry_exists(&marker, "inspect the migration marker")? {
        return Ok(MigrationOutcome::NotMigrated {
            reason: MigrationSkipReason::AlreadyMigrated,
            legacy,
        });
    }

    fs::create_dir_all(target)
        .map_err(|error| MigrationError::io("create the target directory", target, error))?;

    let mut carried = Vec::new();
    for entry in CARRIED_ENTRIES {
        let from = legacy.join(entry);
        let to = target.join(entry);
        if !exists_following(&from, "inspect a legacy entry")? {
            continue;
        }
        if entry_exists(&to, "inspect a target entry")? {
            continue;
        }

        match fs::rename(&from, &to) {
            Ok(()) => {}
            Err(rename_error) => {
                if entry_exists(&to, "reinspect a target entry")? {
                    return Err(MigrationError::TargetAlreadyExists { path: to });
                }
                if let Err(copy_error) = copy_entry_no_overwrite(&from, &to) {
                    return Err(MigrationError::CopyAfterRename {
                        path: from,
                        rename: rename_error,
                        copy: Box::new(copy_error),
                    });
                }
            }
        }
        carried.push(entry);
    }

    write_marker(&marker, &legacy)?;
    Ok(MigrationOutcome::Migrated { carried, legacy })
}

fn write_marker(marker: &Path, legacy: &Path) -> Result<(), MigrationError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)
        .map_err(|error| MigrationError::io("create the migration marker", marker, error))?;
    file.write_all(format!("{}\n", legacy.display()).as_bytes())
        .map_err(|error| MigrationError::io("write the migration marker", marker, error))
}

fn exists_following(path: &Path, operation: &'static str) -> Result<bool, MigrationError> {
    path.try_exists()
        .map_err(|error| MigrationError::io(operation, path, error))
}

fn entry_exists(path: &Path, operation: &'static str) -> Result<bool, MigrationError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(MigrationError::io(operation, path, error)),
    }
}

fn resolve_lexically(path: &Path) -> Result<PathBuf, MigrationError> {
    let absolute = std::path::absolute(path)
        .map_err(|error| MigrationError::io("resolve a migration path", path, error))?;
    Ok(normalize_lexically(&absolute))
}

fn normalize_lexically(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() && !path.is_absolute() {
                    normalized.push("..");
                }
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

pub(crate) fn copy_entry_no_overwrite(from: &Path, to: &Path) -> Result<(), MigrationError> {
    if entry_exists(to, "inspect the copy destination")? {
        return Err(MigrationError::TargetAlreadyExists {
            path: to.to_path_buf(),
        });
    }
    let metadata = fs::symlink_metadata(from)
        .map_err(|error| MigrationError::io("inspect the copy source", from, error))?;

    let mut created = false;
    let mut directories = Vec::new();
    let copy_result = copy_entry_contents(from, to, &metadata, &mut created, &mut directories)
        .and_then(|()| apply_directory_permissions(&directories));
    if let Err(copy_error) = copy_result {
        if created {
            relax_copied_directories(&directories);
            if let Err(cleanup_error) = cleanup_created_entry(to) {
                return Err(MigrationError::CopyCleanup {
                    copy: Box::new(copy_error),
                    cleanup: Box::new(cleanup_error),
                });
            }
        }
        return Err(copy_error);
    }
    Ok(())
}

#[cfg(unix)]
fn prepare_directory_for_copy(path: &Path, metadata: &Metadata) -> Result<(), MigrationError> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = metadata.permissions();
    permissions.set_mode(permissions.mode() | 0o700);
    fs::set_permissions(path, permissions).map_err(|error| {
        MigrationError::io("set interim copied directory permissions", path, error)
    })
}

#[cfg(not(unix))]
fn prepare_directory_for_copy(_path: &Path, _metadata: &Metadata) -> Result<(), MigrationError> {
    Ok(())
}

fn copy_entry_contents(
    from: &Path,
    to: &Path,
    metadata: &Metadata,
    created: &mut bool,
    directories: &mut Vec<(PathBuf, fs::Permissions)>,
) -> Result<(), MigrationError> {
    let file_type = metadata.file_type();
    if file_type.is_dir() {
        fs::create_dir(to)
            .map_err(|error| MigrationError::io("create a copied directory", to, error))?;
        *created = true;
        prepare_directory_for_copy(to, metadata)?;
        for entry in fs::read_dir(from)
            .map_err(|error| MigrationError::io("read a copied directory", from, error))?
        {
            let entry = entry.map_err(|error| {
                MigrationError::io("read a copied directory entry", from, error)
            })?;
            let child_from = entry.path();
            let child_to = to.join(entry.file_name());
            let child_metadata = fs::symlink_metadata(&child_from).map_err(|error| {
                MigrationError::io("inspect a copied directory entry", &child_from, error)
            })?;
            copy_entry_contents(
                &child_from,
                &child_to,
                &child_metadata,
                created,
                directories,
            )?;
        }
        directories.push((to.to_path_buf(), metadata.permissions()));
    } else if file_type.is_file() {
        copy_file_contents(from, to, metadata, created)?;
    } else if file_type.is_symlink() {
        let link_target = fs::read_link(from)
            .map_err(|error| MigrationError::io("read a copied symlink", from, error))?;
        let link_target = if link_target.is_absolute() {
            link_target
        } else {
            let parent = from.parent().unwrap_or_else(|| Path::new(""));
            resolve_lexically(&parent.join(&link_target))?
        };
        create_symlink_for_target(from, &link_target, to)
            .map_err(|error| MigrationError::io("create a copied symlink", to, error))?;
        *created = true;
    } else {
        return Err(MigrationError::UnsupportedFileType {
            path: from.to_path_buf(),
        });
    }
    Ok(())
}

fn copy_file_contents(
    from: &Path,
    to: &Path,
    metadata: &Metadata,
    created: &mut bool,
) -> Result<(), MigrationError> {
    let mut input = fs::File::open(from)
        .map_err(|error| MigrationError::io("open a copied file", from, error))?;
    let mut output = create_new_file(to, metadata)?;
    *created = true;
    io::copy(&mut input, &mut output)
        .map_err(|error| MigrationError::io("copy file contents", to, error))?;
    fs::set_permissions(to, metadata.permissions())
        .map_err(|error| MigrationError::io("set copied file permissions", to, error))?;
    Ok(())
}

fn apply_directory_permissions(
    directories: &[(PathBuf, fs::Permissions)],
) -> Result<(), MigrationError> {
    for entry in directories {
        fs::set_permissions(&entry.0, entry.1.clone()).map_err(|error| {
            MigrationError::io("set copied directory permissions", &entry.0, error)
        })?;
    }
    Ok(())
}

fn relax_copied_directories(directories: &[(PathBuf, fs::Permissions)]) {
    for entry in directories.iter().rev() {
        relax_copied_directory(&entry.0);
    }
}

fn relax_copied_directory(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if !metadata.file_type().is_dir() {
        return;
    }
    let mut permissions = metadata.permissions();
    #[cfg(not(unix))]
    permissions.set_readonly(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(permissions.mode() | 0o700);
    }
    let _ = fs::set_permissions(path, permissions);
}

fn create_new_file(path: &Path, metadata: &Metadata) -> Result<fs::File, MigrationError> {
    #[cfg(not(unix))]
    let _ = metadata;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(metadata.permissions().mode() & 0o777);
    }
    options
        .open(path)
        .map_err(|error| MigrationError::io("create a copied file", path, error))
}

#[cfg(unix)]
fn create_symlink_for_target(_from: &Path, target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn create_symlink_for_target(from: &Path, target: &Path, link: &Path) -> io::Result<()> {
    let metadata = fs::metadata(from)?;
    if metadata.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(not(any(unix, windows)))]
fn create_symlink_for_target(_from: &Path, _target: &Path, _link: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "symlink copying is unsupported on this platform",
    ))
}

fn cleanup_created_entry(path: &Path) -> Result<(), MigrationError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(MigrationError::io("inspect a partial copy", path, error));
        }
    };
    if metadata.file_type().is_dir() {
        fs::remove_dir_all(path)
            .map_err(|error| MigrationError::io("remove a partial copied directory", path, error))
    } else {
        fs::remove_file(path)
            .map_err(|error| MigrationError::io("remove a partial copied entry", path, error))
    }
}
