use std::fs;
use std::path::{Path, PathBuf};

use migration::{
    CARRIED_ENTRIES, LEGACY_APP_NAME, MIGRATION_MARKER, MigrationError, MigrationOutcome,
    MigrationSkipReason, migrate_legacy_user_data,
};
use uuid::Uuid;

#[path = "../src/migration.rs"]
mod migration;

struct MigrationSandbox {
    root: PathBuf,
    legacy: PathBuf,
    target: PathBuf,
}

impl MigrationSandbox {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("emc2-migration-test-{name}-{}", Uuid::new_v4()));
        let app_data = root.join("appData");
        let legacy = app_data.join(LEGACY_APP_NAME);
        let target = app_data.join("Emc²");
        fs::create_dir_all(&legacy).unwrap();
        Self {
            root,
            legacy,
            target,
        }
    }

    fn app_data(&self) -> PathBuf {
        self.root.join("appData")
    }
}

impl Drop for MigrationSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn filesystem_entry_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

#[test]
fn carries_exact_entries_and_leaves_unrelated_legacy_entries_behind() {
    let sandbox = MigrationSandbox::new("exact-entries");
    fs::create_dir(sandbox.legacy.join("mail")).unwrap();
    fs::write(sandbox.legacy.join("mail").join("mail.sqlite"), b"store").unwrap();
    fs::write(
        sandbox.legacy.join("settings.env"),
        b"MAIL_USER=owner@example.com\n",
    )
    .unwrap();
    fs::write(
        sandbox.legacy.join("Local State"),
        br#"{"os_crypt":{"encrypted_key":"blob"}}"#,
    )
    .unwrap();
    fs::create_dir(sandbox.legacy.join("ShaderCache")).unwrap();

    let result = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::Migrated {
            carried: CARRIED_ENTRIES.to_vec(),
            legacy: sandbox.legacy.clone(),
        }
    );
    assert_eq!(
        fs::read(sandbox.target.join("mail").join("mail.sqlite")).unwrap(),
        b"store"
    );
    assert_eq!(
        fs::read(sandbox.target.join("settings.env")).unwrap(),
        b"MAIL_USER=owner@example.com\n"
    );
    assert_eq!(
        fs::read(sandbox.target.join("Local State")).unwrap(),
        br#"{"os_crypt":{"encrypted_key":"blob"}}"#
    );
    assert_eq!(
        fs::read_to_string(sandbox.target.join(MIGRATION_MARKER)).unwrap(),
        format!("{}\n", sandbox.legacy.display())
    );
    assert!(!filesystem_entry_exists(&sandbox.legacy.join("mail")));
    assert!(!filesystem_entry_exists(
        &sandbox.legacy.join("settings.env")
    ));
    assert!(!filesystem_entry_exists(
        &sandbox.legacy.join("Local State")
    ));
    assert!(filesystem_entry_exists(&sandbox.legacy.join("ShaderCache")));
    assert_eq!(fs::read_dir(&sandbox.legacy).unwrap().count(), 1);
}

#[test]
fn does_not_replace_data_the_target_already_holds() {
    let sandbox = MigrationSandbox::new("no-overwrite");
    fs::create_dir(sandbox.legacy.join("mail")).unwrap();
    fs::write(sandbox.legacy.join("mail").join("mail.sqlite"), b"old").unwrap();
    fs::create_dir_all(sandbox.target.join("mail")).unwrap();
    fs::write(sandbox.target.join("mail").join("mail.sqlite"), b"current").unwrap();

    let result = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::Migrated {
            carried: Vec::new(),
            legacy: sandbox.legacy.clone(),
        }
    );
    assert_eq!(
        fs::read(sandbox.target.join("mail").join("mail.sqlite")).unwrap(),
        b"current"
    );
    assert_eq!(
        fs::read(sandbox.legacy.join("mail").join("mail.sqlite")).unwrap(),
        b"old"
    );
    assert!(filesystem_entry_exists(
        &sandbox.target.join(MIGRATION_MARKER)
    ));
}

#[test]
fn migration_marker_is_idempotent() {
    let sandbox = MigrationSandbox::new("marker-idempotent");
    fs::write(sandbox.legacy.join("settings.env"), b"first").unwrap();
    assert!(matches!(
        migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap(),
        MigrationOutcome::Migrated { .. }
    ));

    fs::write(sandbox.legacy.join("settings.env"), b"second").unwrap();
    let second = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert_eq!(
        second,
        MigrationOutcome::NotMigrated {
            reason: MigrationSkipReason::AlreadyMigrated,
            legacy: sandbox.legacy.clone(),
        }
    );
    assert_eq!(
        fs::read(sandbox.target.join("settings.env")).unwrap(),
        b"first"
    );
    assert_eq!(
        fs::read(sandbox.legacy.join("settings.env")).unwrap(),
        b"second"
    );
}

#[test]
fn does_nothing_without_a_legacy_directory() {
    let sandbox = MigrationSandbox::new("legacy-missing");
    fs::remove_dir(&sandbox.legacy).unwrap();

    let result = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::NotMigrated {
            reason: MigrationSkipReason::LegacyMissing,
            legacy: sandbox.legacy.clone(),
        }
    );
    assert!(!filesystem_entry_exists(&sandbox.target));
}

#[test]
fn treats_lexically_equal_paths_as_the_same_directory() {
    let sandbox = MigrationSandbox::new("same-directory");
    let target_with_dotdot = sandbox
        .app_data()
        .join("child")
        .join("..")
        .join(LEGACY_APP_NAME);

    let result = migrate_legacy_user_data(sandbox.app_data(), target_with_dotdot).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::NotMigrated {
            reason: MigrationSkipReason::SameDirectory,
            legacy: sandbox.legacy.clone(),
        }
    );
}

#[test]
fn normalizes_the_legacy_join_before_filesystem_lookup() {
    let sandbox = MigrationSandbox::new("normalized-legacy");
    fs::write(sandbox.legacy.join("settings.env"), b"first").unwrap();
    let dotted_app_data = sandbox.app_data().join("child").join("..");

    let result = migrate_legacy_user_data(dotted_app_data, &sandbox.target).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::Migrated {
            carried: vec!["settings.env"],
            legacy: sandbox.legacy.clone(),
        }
    );
    assert_eq!(
        fs::read(sandbox.target.join("settings.env")).unwrap(),
        b"first"
    );
}

#[test]
fn copy_fallback_copies_recursively_preserves_permissions_and_never_overwrites() {
    let sandbox = MigrationSandbox::new("copy-fallback");
    let source = sandbox.legacy.join("mail");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("nested")).unwrap();
    fs::write(source.join("nested").join("mail.sqlite"), b"store").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            source.join("nested").join("mail.sqlite"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        fs::set_permissions(source.join("nested"), fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::create_dir_all(&sandbox.target).unwrap();
    let destination = sandbox.target.join("mail");

    migration::copy_entry_no_overwrite(&source, &destination).unwrap();

    assert_eq!(
        fs::read(destination.join("nested").join("mail.sqlite")).unwrap(),
        b"store"
    );
    assert_eq!(
        fs::read(source.join("nested").join("mail.sqlite")).unwrap(),
        b"store"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(destination.join("nested").join("mail.sqlite"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let directory_mode = fs::metadata(destination.join("nested"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700);
    }

    let existing = sandbox.target.join("settings.env");
    fs::write(&existing, b"current").unwrap();
    fs::write(sandbox.legacy.join("settings.env"), b"old").unwrap();
    let overwrite = migration::copy_entry_no_overwrite(
        &sandbox.legacy.join("settings.env"),
        &sandbox.target.join("settings.env"),
    );
    assert!(matches!(
        overwrite,
        Err(MigrationError::TargetAlreadyExists { .. })
    ));
    assert_eq!(fs::read(&existing).unwrap(), b"current");
}

#[cfg(unix)]
#[test]
fn copy_fallback_recreates_symlinks_without_following_them() {
    use std::os::unix::fs::symlink;

    let sandbox = MigrationSandbox::new("copy-symlink");
    let outside = sandbox.legacy.join("outside.secret");
    fs::write(&outside, b"outside").unwrap();
    let source = sandbox.legacy.join("mail");
    fs::create_dir(&source).unwrap();
    symlink("../outside.secret", source.join("secret-link")).unwrap();
    fs::create_dir_all(&sandbox.target).unwrap();
    let destination = sandbox.target.join("mail");

    migration::copy_entry_no_overwrite(&source, &destination).unwrap();

    let copied_link = destination.join("secret-link");
    assert!(
        fs::symlink_metadata(&copied_link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&copied_link).unwrap(), outside);
    assert_eq!(fs::read(&outside).unwrap(), b"outside");
}

#[cfg(unix)]
#[test]
fn rename_carries_a_symlink_entry_without_moving_its_target() {
    use std::os::unix::fs::symlink;

    let sandbox = MigrationSandbox::new("rename-symlink");
    let outside = sandbox.root.join("outside-mail");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("mail.sqlite"), b"outside").unwrap();
    symlink(&outside, sandbox.legacy.join("mail")).unwrap();

    let result = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::Migrated {
            carried: vec!["mail"],
            legacy: sandbox.legacy.clone(),
        }
    );
    let moved_link = sandbox.target.join("mail");
    assert!(
        fs::symlink_metadata(&moved_link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&moved_link).unwrap(), outside);
    assert_eq!(fs::read(outside.join("mail.sqlite")).unwrap(), b"outside");
    assert!(!filesystem_entry_exists(&sandbox.legacy.join("mail")));
}

#[cfg(unix)]
#[test]
fn dangling_target_symlink_counts_as_existing_and_is_not_replaced() {
    use std::os::unix::fs::symlink;

    let sandbox = MigrationSandbox::new("dangling-target");
    fs::write(sandbox.legacy.join("settings.env"), b"old").unwrap();
    fs::create_dir_all(&sandbox.target).unwrap();
    let broken_target = sandbox.root.join("broken-target");
    symlink(&broken_target, sandbox.target.join("settings.env")).unwrap();

    let result = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert_eq!(
        result,
        MigrationOutcome::Migrated {
            carried: Vec::new(),
            legacy: sandbox.legacy.clone(),
        }
    );
    assert_eq!(
        fs::read_link(sandbox.target.join("settings.env")).unwrap(),
        broken_target
    );
    assert_eq!(
        fs::read(sandbox.legacy.join("settings.env")).unwrap(),
        b"old"
    );
}

#[cfg(unix)]
#[test]
fn copy_fallback_rejects_nonregular_entries_and_removes_partial_copy() {
    use std::os::unix::net::UnixListener;

    // Unix socket paths are limited to SUN_LEN (108 bytes on Linux including
    // the terminator), which the deep MigrationSandbox layout exceeds even
    // under `/tmp`, so this test copies a shallow tree instead.
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = std::env::temp_dir().join(format!("emc2m-{}", Uuid::new_v4()));
    let _cleanup = Cleanup(root.clone());
    let source = root.join("s");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("mail.sqlite"), b"store").unwrap();
    let socket_path = source.join("control.sock");
    let listener = UnixListener::bind(&socket_path).unwrap();
    let destination = root.join("d");

    let result = migration::copy_entry_no_overwrite(&source, &destination);

    assert!(matches!(
        result,
        Err(MigrationError::UnsupportedFileType { .. })
    ));
    assert!(!filesystem_entry_exists(&destination));
    assert!(filesystem_entry_exists(&socket_path));
    drop(listener);
}

#[test]
fn migration_uses_supplied_directories_instead_of_home_defaults() {
    let sandbox = MigrationSandbox::new("supplied-directories");
    fs::write(sandbox.legacy.join("settings.env"), b"first").unwrap();

    let result = migrate_legacy_user_data(sandbox.app_data(), &sandbox.target).unwrap();

    assert!(matches!(result, MigrationOutcome::Migrated { .. }));
    assert!(sandbox.legacy.starts_with(&sandbox.root));
    assert!(sandbox.target.starts_with(&sandbox.root));
    assert!(
        sandbox
            .target
            .join(MIGRATION_MARKER)
            .starts_with(&sandbox.root)
    );
    assert_eq!(
        fs::read_dir(&sandbox.root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>(),
        vec![std::ffi::OsString::from("appData")]
    );
}
