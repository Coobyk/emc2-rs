use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use emc2_store::electron_import::IMPORT_STORAGE_INVARIANT;
use emc2_store::{
    ApplicationIdentity, ArtifactState, CurrentKeyRecordAssessment, ElectronCipherFormat,
    ElectronCiphertextAssessment, ElectronImportPlatform, ElectronImportVerdict, ElectronKeyError,
    ImportBlocker, ImportWarning, ImportableArtifact, KeySourceArtifact,
    KeychainIdentityAssessment, LinuxSecretBackend, RequiredImportArtifact,
    WindowsDpapiUnprotector, ciphertext_prefix, decrypt_linux_v11, decrypt_linux_v11_data_key,
    decrypt_macos_v10, decrypt_macos_v10_data_key, decrypt_windows_v10_data_key,
    derive_linux_v10_basic_text_key, derive_linux_v11_key, inspect_electron_mail_dir,
    inspect_electron_user_data_root, parse_windows_local_state, recover_windows_master_key,
    validate_generated_secret_shape,
};
use uuid::Uuid;

const DATA_KEY_B64: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const WINDOWS_MASTER_KEY_HEX: &str =
    "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f";
const WINDOWS_DATA_KEY_CIPHERTEXT_HEX: &str = "763130404142434445464748494a4b8315f8c21101944d10553361c61b3e3e57cfadccb138e68c2b96d95526b8965a8d51747f71a4d64205ff05b957a15976ae833c29e42eb3e33586d681";
const MACOS_UPSTREAM_CIPHERTEXT_HEX: &str = "763130bf086d2056861a80de825fc935868630644f2ca187450213ae6681b4d643d19b2581c85c8878c1bc97e726a10e51ea77";
const LINUX_UPSTREAM_CIPHERTEXT_HEX: &str = "763131772100608709e894de634f803640b7dd80e12c6f9ab66bba93afecb589e61228f085a2bbf9303087f8d1104e97e17573";
const MACOS_SECRET: &str = "oKGio6SlpqeoqaqrrK2urw==";
const LINUX_SECRET: &str = "sLGys7S1tre4ubq7vL2+vw==";
const MACOS_DATA_KEY_CIPHERTEXT_HEX: &str = "763130afde409f33efccb7373f56c679a6d699143f021f789ed869be8663ec458c2fcccb60e36e44e132158d53abb38808f4be";
const LINUX_DATA_KEY_CIPHERTEXT_HEX: &str = "7631311867cf8464861434a41541999db59907702ef52562632a0b753cb5675df9043a407a3787140823cee7aa896ad6c7b896";
const MACOS_INVALID_BASE64_PLAINTEXT_HEX: &str = "76313049ce01a4df5f714ecd79997ce7c2f2af";
const MACOS_SHORT_BASE64_PLAINTEXT_HEX: &str = "763130fa5f2b645f24f863f32a816fcbc153ab";

fn hex_bytes(value: &str) -> Vec<u8> {
    assert!(value.len().is_multiple_of(2));
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).unwrap())
        .collect()
}

fn bytes32(value: &str) -> [u8; 32] {
    hex_bytes(value).try_into().unwrap()
}

fn bytes16(value: &str) -> [u8; 16] {
    hex_bytes(value).try_into().unwrap()
}

struct TempProfile {
    path: PathBuf,
}

impl TempProfile {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "emc2-electron-import-test-{name}-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_fixture_file(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn file_tree(root: &Path) -> Vec<String> {
    fn walk(base: &Path, path: &Path, output: &mut Vec<String>) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, output);
            } else {
                output.push(
                    path.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    let mut output = Vec::new();
    walk(root, root, &mut output);
    output.sort();
    output
}

fn local_state_blob(blob: &[u8]) -> Vec<u8> {
    let mut wrapped = b"DPAPI".to_vec();
    wrapped.extend_from_slice(blob);
    format!(
        r#"{{"os_crypt":{{"encrypted_key":"{}"}},"unrelated":{{"preference":true}}}}"#,
        BASE64.encode(wrapped)
    )
    .into_bytes()
}

#[test]
fn windows_v10_data_key_vector_decrypts_and_tampering_fails_closed() {
    let ciphertext = hex_bytes(WINDOWS_DATA_KEY_CIPHERTEXT_HEX);
    assert_eq!(ciphertext.len(), 75);
    let master_key = bytes32(WINDOWS_MASTER_KEY_HEX);
    let key = decrypt_windows_v10_data_key(&ciphertext, &master_key).unwrap();
    assert_eq!(key.to_base64(), DATA_KEY_B64);

    let mut tag_tampered = ciphertext.clone();
    let last = tag_tampered.len() - 1;
    tag_tampered[last] ^= 1;
    assert!(decrypt_windows_v10_data_key(&tag_tampered, &master_key).is_err());
    assert_eq!(
        decrypt_windows_v10_data_key(&ciphertext[..ciphertext.len() - 1], &master_key),
        Err(ElectronKeyError::InvalidCiphertext)
    );
    let mut wrong_master = master_key;
    wrong_master[0] ^= 1;
    assert!(decrypt_windows_v10_data_key(&ciphertext, &wrong_master).is_err());

    let mut wrong_prefix = ciphertext.clone();
    wrong_prefix[1] = b'1';
    assert_eq!(
        decrypt_windows_v10_data_key(&wrong_prefix, &master_key),
        Err(ElectronKeyError::UnsupportedPrefix)
    );
}

#[test]
fn macos_upstream_known_answer_and_data_key_vector_match_documented_format() {
    let upstream = hex_bytes(MACOS_UPSTREAM_CIPHERTEXT_HEX);
    let plaintext = decrypt_macos_v10(&upstream, b"mock_password").unwrap();
    let expected: Vec<u8> = (0u8..32).collect();
    assert_eq!(plaintext, expected);

    let ciphertext = hex_bytes(MACOS_DATA_KEY_CIPHERTEXT_HEX);
    assert_eq!(ciphertext.len(), 51);
    validate_generated_secret_shape(MACOS_SECRET.as_bytes()).unwrap();
    let key = decrypt_macos_v10_data_key(&ciphertext, MACOS_SECRET.as_bytes()).unwrap();
    assert_eq!(key.to_base64(), DATA_KEY_B64);

    let invalid_base64 = hex_bytes(MACOS_INVALID_BASE64_PLAINTEXT_HEX);
    assert_eq!(
        decrypt_macos_v10_data_key(&invalid_base64, MACOS_SECRET.as_bytes()),
        Err(ElectronKeyError::InvalidDataKey)
    );
    let short_base64 = hex_bytes(MACOS_SHORT_BASE64_PLAINTEXT_HEX);
    assert_eq!(
        decrypt_macos_v10_data_key(&short_base64, MACOS_SECRET.as_bytes()),
        Err(ElectronKeyError::InvalidDataKey)
    );

    let mut padding_tampered = ciphertext.clone();
    let index = padding_tampered.len() - 17;
    padding_tampered[index] ^= 1;
    assert_eq!(
        decrypt_macos_v10_data_key(&padding_tampered, MACOS_SECRET.as_bytes()),
        Err(ElectronKeyError::InvalidPadding)
    );
    assert_eq!(
        decrypt_macos_v10_data_key(&ciphertext[..ciphertext.len() - 1], MACOS_SECRET.as_bytes()),
        Err(ElectronKeyError::InvalidCiphertext)
    );
}

#[test]
fn linux_upstream_known_answers_and_data_key_vector_match_documented_format() {
    assert_eq!(
        derive_linux_v10_basic_text_key(),
        bytes16("fd621fe5a2b402539dfa147ca9272778")
    );
    assert_eq!(
        derive_linux_v11_key(b""),
        bytes16("d0d0ec9c7d77d43ac54187fa4818d17f")
    );
    assert_eq!(
        derive_linux_v11_key(b"zxqfb"),
        bytes16("b756307474b00da355f773f02f861ae4")
    );

    let upstream = hex_bytes(LINUX_UPSTREAM_CIPHERTEXT_HEX);
    let plaintext = decrypt_linux_v11(&upstream, b"zxqfb").unwrap();
    assert_eq!(
        plaintext.as_slice(),
        b"Hello, World! This is a longer string.".as_slice()
    );

    let ciphertext = hex_bytes(LINUX_DATA_KEY_CIPHERTEXT_HEX);
    assert_eq!(ciphertext.len(), 51);
    validate_generated_secret_shape(LINUX_SECRET.as_bytes()).unwrap();
    let key = decrypt_linux_v11_data_key(&ciphertext, LINUX_SECRET.as_bytes()).unwrap();
    assert_eq!(key.to_base64(), DATA_KEY_B64);

    let mut padding_tampered = ciphertext.clone();
    let index = padding_tampered.len() - 17;
    padding_tampered[index] ^= 1;
    assert_eq!(
        decrypt_linux_v11_data_key(&padding_tampered, LINUX_SECRET.as_bytes()),
        Err(ElectronKeyError::InvalidPadding)
    );
}

struct FakeDpapi {
    expected_blob: Vec<u8>,
    plaintext: Vec<u8>,
}

impl WindowsDpapiUnprotector for FakeDpapi {
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, ElectronKeyError> {
        if blob == self.expected_blob {
            Ok(self.plaintext.clone())
        } else {
            Err(ElectronKeyError::BackendUnavailable)
        }
    }
}

#[test]
fn windows_local_state_uses_explicit_dpapi_seam_and_rejects_bad_layouts() {
    let blob = b"synthetic-user-dpapi-blob";
    let local_state_bytes = local_state_blob(blob);
    let local_state = parse_windows_local_state(&local_state_bytes).unwrap();
    assert_eq!(local_state.dpapi_blob(), blob);
    let master_key = bytes32(WINDOWS_MASTER_KEY_HEX);
    let recovered = recover_windows_master_key(
        &local_state,
        &FakeDpapi {
            expected_blob: blob.to_vec(),
            plaintext: master_key.to_vec(),
        },
    )
    .unwrap();
    assert_eq!(recovered, master_key);
    let data_key =
        decrypt_windows_v10_data_key(&hex_bytes(WINDOWS_DATA_KEY_CIPHERTEXT_HEX), &recovered)
            .unwrap();
    assert_eq!(data_key.to_base64(), DATA_KEY_B64);

    assert_eq!(
        recover_windows_master_key(
            &local_state,
            &FakeDpapi {
                expected_blob: blob.to_vec(),
                plaintext: b"short".to_vec(),
            },
        ),
        Err(ElectronKeyError::MasterKeyRecoveryFailed)
    );
    assert!(parse_windows_local_state(br#"{"os_crypt":{"encrypted_key":"AAAA"}}"#).is_err());
    assert!(parse_windows_local_state(b"not-json").is_err());
}

fn windows_fixture() -> TempProfile {
    let profile = TempProfile::new("windows-ready");
    write_fixture_file(&profile.path, "mail/mail.sqlite", b"synthetic sqlite bytes");
    write_fixture_file(
        &profile.path,
        "mail/key.protected",
        &hex_bytes(WINDOWS_DATA_KEY_CIPHERTEXT_HEX),
    );
    write_fixture_file(
        &profile.path,
        "Local State",
        &local_state_blob(b"synthetic-user-dpapi-blob"),
    );
    profile
}

#[test]
fn windows_fixture_plan_reports_required_dpapi_inputs_without_mutating_source() {
    let profile = windows_fixture();
    let before_tree = file_tree(&profile.path);
    let before_key = fs::read(profile.path.join("mail/key.protected")).unwrap();
    let before_state = fs::read(profile.path.join("Local State")).unwrap();

    let plan = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::Windows);
    assert_eq!(
        plan.verdict,
        ElectronImportVerdict::ReadyWhenMasterSecretSupplied
    );
    assert_eq!(plan.selected_key_source, KeySourceArtifact::ProtectedKey);
    assert_eq!(
        plan.ciphertext,
        ElectronCiphertextAssessment::ValidExpectedShape(ElectronCipherFormat::WindowsV10Gcm)
    );
    assert!(plan.blockers.is_empty());
    assert!(
        plan.importable_artifacts
            .contains(&ImportableArtifact::EncryptedMailDatabase)
    );
    assert!(
        plan.importable_artifacts
            .contains(&ImportableArtifact::RecoverableMailDataKey)
    );
    assert!(
        plan.required_artifacts
            .contains(&RequiredImportArtifact::WindowsLocalStateFile)
    );
    assert!(
        plan.required_artifacts
            .contains(&RequiredImportArtifact::WindowsDpapiUserContext)
    );
    assert!(plan.storage_invariant.contains("without weakening storage"));
    assert!(plan.storage_invariant.contains("never rewrites"));

    assert_eq!(
        fs::read(profile.path.join("mail/key.protected")).unwrap(),
        before_key
    );
    assert_eq!(
        fs::read(profile.path.join("Local State")).unwrap(),
        before_state
    );
    assert_eq!(file_tree(&profile.path), before_tree);
}

#[test]
fn missing_windows_local_state_is_blocking_and_explains_fail_closed_boundary() {
    let profile = windows_fixture();
    fs::remove_file(profile.path.join("Local State")).unwrap();
    let plan = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::Windows);
    assert_eq!(plan.verdict, ElectronImportVerdict::Blocked);
    assert!(
        plan.blockers
            .contains(&ImportBlocker::WindowsLocalStateMissing)
    );
    assert!(
        ImportBlocker::WindowsLocalStateMissing
            .explanation()
            .contains("random master key")
    );
}

#[test]
fn windows_mail_directory_only_inspection_cannot_be_ready_without_local_state() {
    let profile = windows_fixture();
    let plan =
        inspect_electron_mail_dir(&profile.path.join("mail"), ElectronImportPlatform::Windows);
    assert_eq!(plan.verdict, ElectronImportVerdict::Blocked);
    assert!(
        plan.blockers
            .contains(&ImportBlocker::WindowsLocalStateMissing)
    );
}

#[cfg(unix)]
#[test]
fn symlinked_mail_directory_fails_closed_before_reading_child_artifacts() {
    let profile = TempProfile::new("symlinked-mail-root");
    let outside = TempProfile::new("symlinked-mail-outside");
    write_fixture_file(&outside.path, "mail.sqlite", b"synthetic sqlite bytes");
    write_fixture_file(
        &outside.path,
        "key.protected",
        &hex_bytes(WINDOWS_DATA_KEY_CIPHERTEXT_HEX),
    );
    std::os::unix::fs::symlink(&outside.path, profile.path.join("mail")).unwrap();

    let plan = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::Windows);
    assert_eq!(plan.verdict, ElectronImportVerdict::Blocked);
    assert!(plan.blockers.contains(&ImportBlocker::MailDirectoryInvalid));
    assert_eq!(plan.database.state, ArtifactState::NotApplicable);
    assert_eq!(plan.protected_key.state, ArtifactState::NotApplicable);
    assert_eq!(plan.ciphertext, ElectronCiphertextAssessment::NotApplicable);
    assert!(plan.importable_artifacts.is_empty());
    assert!(plan.required_artifacts.is_empty());
}

fn macos_fixture() -> TempProfile {
    let profile = TempProfile::new("macos-ready");
    write_fixture_file(&profile.path, "mail/mail.sqlite", b"synthetic sqlite bytes");
    write_fixture_file(
        &profile.path,
        "mail/key.protected",
        &hex_bytes(MACOS_DATA_KEY_CIPHERTEXT_HEX),
    );
    profile
}

#[test]
fn macos_fixture_plan_models_identity_fallback_and_confirmed_legacy_identity() {
    let profile = macos_fixture();
    let unknown = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::MacOS);
    assert_eq!(
        unknown.verdict,
        ElectronImportVerdict::ReadyWhenMasterSecretSupplied
    );
    assert_eq!(
        unknown.macos_keychain_identities.as_slice(),
        &[ApplicationIdentity::Current, ApplicationIdentity::Legacy][..]
    );
    assert!(
        unknown
            .warnings
            .contains(&ImportWarning::MacOsIdentityNotConfirmed)
    );
    let required_services = unknown
        .required_artifacts
        .iter()
        .filter_map(|artifact| match artifact {
            RequiredImportArtifact::MacOsKeychainSecret {
                identity,
                service,
                account_candidates,
            } => Some((*identity, *service, *account_candidates)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(required_services.len(), 2);
    assert!(
        required_services
            .iter()
            .any(|(identity, service, accounts)| {
                *identity == ApplicationIdentity::Legacy
                    && *service == "Aggregate Mail Safe Storage"
                    && accounts[0] == "Aggregate Mail Key"
            })
    );

    let digest = unknown.protected_key_sha256.clone().unwrap();
    write_fixture_file(
        &profile.path,
        "mail/keychain-identity.json",
        format!(r#"{{"name":"Aggregate Mail","protectedKeySha256":"{digest}"}}"#).as_bytes(),
    );
    let confirmed = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::MacOS);
    assert_eq!(
        confirmed.keychain_identity_assessment,
        KeychainIdentityAssessment::Confirmed(ApplicationIdentity::Legacy)
    );
    assert_eq!(
        confirmed.macos_keychain_identities.as_slice(),
        &[ApplicationIdentity::Legacy][..]
    );
    assert!(
        !confirmed
            .warnings
            .contains(&ImportWarning::MacOsIdentityNotConfirmed)
    );
}

#[test]
fn macos_valid_current_record_is_authoritative_and_digest_mismatch_fails_closed() {
    let profile = macos_fixture();
    let initial = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::MacOS);
    let digest = initial.protected_key_sha256.clone().unwrap();
    let wrapped = BASE64.encode(hex_bytes(MACOS_DATA_KEY_CIPHERTEXT_HEX));
    write_fixture_file(
        &profile.path,
        "mail/key.current.json",
        format!(
            r#"{{"version":1,"name":"Emc²","sourceProtectedKeySha256":"{digest}","wrappedKey":"{wrapped}"}}"#
        )
        .as_bytes(),
    );
    let plan = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::MacOS);
    assert_eq!(
        plan.current_key_record_assessment,
        CurrentKeyRecordAssessment::Valid
    );
    assert_eq!(
        plan.selected_key_source,
        KeySourceArtifact::CurrentKeyRecord
    );
    assert_eq!(
        plan.macos_keychain_identities.as_slice(),
        &[ApplicationIdentity::Current][..]
    );
    assert_eq!(
        plan.verdict,
        ElectronImportVerdict::ReadyWhenMasterSecretSupplied
    );

    write_fixture_file(
        &profile.path,
        "mail/key.current.json",
        format!(
            r#"{{"version":1,"name":"Emc²","sourceProtectedKeySha256":"{}","wrappedKey":"{wrapped}"}}"#,
            "0".repeat(64)
        )
        .as_bytes(),
    );
    let invalid = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::MacOS);
    assert_eq!(
        invalid.current_key_record_assessment,
        CurrentKeyRecordAssessment::Invalid
    );
    assert!(
        invalid
            .blockers
            .contains(&ImportBlocker::CurrentKeyRecordInvalid)
    );
    assert_eq!(invalid.verdict, ElectronImportVerdict::Blocked);
}

fn linux_fixture() -> TempProfile {
    let profile = TempProfile::new("linux-ready");
    write_fixture_file(&profile.path, "mail/mail.sqlite", b"synthetic sqlite bytes");
    write_fixture_file(
        &profile.path,
        "mail/key.protected",
        &hex_bytes(LINUX_DATA_KEY_CIPHERTEXT_HEX),
    );
    profile
}

#[test]
fn linux_v11_fixture_plan_reports_secret_store_backends_and_rename_identities() {
    let profile = linux_fixture();
    let before_tree = file_tree(&profile.path);
    let plan = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::Linux);
    assert_eq!(
        plan.verdict,
        ElectronImportVerdict::ReadyWhenMasterSecretSupplied
    );
    assert_eq!(
        plan.ciphertext,
        ElectronCiphertextAssessment::ValidExpectedShape(ElectronCipherFormat::LinuxV11Cbc)
    );
    let linux_requirement = plan
        .required_artifacts
        .iter()
        .find_map(|artifact| match artifact {
            RequiredImportArtifact::LinuxSecretStorePassword {
                applications,
                backends,
            } => Some((applications, backends)),
            _ => None,
        })
        .unwrap();
    assert_eq!(linux_requirement.0.len(), 2);
    assert_eq!(linux_requirement.0[0], "Emc²");
    assert_eq!(linux_requirement.0[1], "Aggregate Mail");
    assert!(linux_requirement.1.contains(&LinuxSecretBackend::Libsecret));
    assert!(linux_requirement.1.contains(&LinuxSecretBackend::Kwallet5));
    assert!(linux_requirement.1.contains(&LinuxSecretBackend::Kwallet6));
    assert_eq!(file_tree(&profile.path), before_tree);
}

#[test]
fn linux_fallback_conflicts_and_basic_text_are_reported_without_weakening_policy() {
    let fallback = TempProfile::new("linux-local-fallback");
    write_fixture_file(
        &fallback.path,
        "mail/mail.sqlite",
        b"synthetic sqlite bytes",
    );
    write_fixture_file(&fallback.path, "mail/key.local", DATA_KEY_B64.as_bytes());
    let plan = inspect_electron_user_data_root(&fallback.path, ElectronImportPlatform::Linux);
    assert_eq!(plan.verdict, ElectronImportVerdict::RequiresWeakeningPolicy);
    assert_eq!(
        plan.selected_key_source,
        KeySourceArtifact::LinuxLocalFallbackKey
    );
    assert!(
        plan.required_artifacts
            .contains(&RequiredImportArtifact::LinuxLocalFallbackKey)
    );
    assert!(
        plan.warnings
            .contains(&ImportWarning::LinuxLocalKeyWeakensSourceAtRest)
    );
    assert!(!plan.blockers.contains(&ImportBlocker::ProtectedKeyMissing));

    write_fixture_file(
        &fallback.path,
        "mail/key.protected",
        &hex_bytes(LINUX_DATA_KEY_CIPHERTEXT_HEX),
    );
    let conflict = inspect_electron_user_data_root(&fallback.path, ElectronImportPlatform::Linux);
    assert!(
        conflict
            .blockers
            .contains(&ImportBlocker::ConflictingKeyArtifacts)
    );
    assert_eq!(conflict.verdict, ElectronImportVerdict::Blocked);

    let basic = TempProfile::new("linux-basic-text");
    write_fixture_file(&basic.path, "mail/mail.sqlite", b"synthetic sqlite bytes");
    write_fixture_file(
        &basic.path,
        "mail/key.protected",
        &hex_bytes(MACOS_DATA_KEY_CIPHERTEXT_HEX),
    );
    let plan = inspect_electron_user_data_root(&basic.path, ElectronImportPlatform::Linux);
    assert!(
        plan.blockers
            .contains(&ImportBlocker::UnsupportedLinuxBasicTextV10)
    );
    assert!(
        ImportBlocker::UnsupportedLinuxBasicTextV10
            .explanation()
            .contains("basic-text")
    );
}

#[test]
fn missing_protected_key_cannot_be_replaced_without_weakening_storage() {
    let profile = TempProfile::new("missing-protected-key");
    write_fixture_file(&profile.path, "mail/mail.sqlite", b"synthetic sqlite bytes");
    let plan = inspect_electron_user_data_root(&profile.path, ElectronImportPlatform::Windows);
    assert_eq!(plan.verdict, ElectronImportVerdict::Blocked);
    assert!(plan.blockers.contains(&ImportBlocker::ProtectedKeyMissing));
    assert!(
        ImportBlocker::ProtectedKeyMissing
            .explanation()
            .contains("weaken storage")
    );
    assert_eq!(IMPORT_STORAGE_INVARIANT, plan.storage_invariant);
    assert!(plan.required_artifacts.is_empty());
}

#[test]
fn prefix_classification_is_exact() {
    assert_eq!(
        ciphertext_prefix(b"v10abcdef"),
        Some(emc2_store::ElectronCiphertextPrefix::V10)
    );
    assert_eq!(
        ciphertext_prefix(b"v11abcdef"),
        Some(emc2_store::ElectronCiphertextPrefix::V11)
    );
    assert_eq!(ciphertext_prefix(b"v1"), None);
    assert_eq!(ciphertext_prefix(b"V10abcdef"), None);
}
