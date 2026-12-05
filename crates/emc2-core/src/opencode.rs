//! OpenCode client configuration for scoped local MCP grants.

use jsonc_parser::cst::{CstInputValue, CstObject, CstRootNode};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Fixed loopback MCP endpoint used by the desktop application.
pub const OPENCODE_ENDPOINT: &str = "http://127.0.0.1:32145/mcp";

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// Result of one-button OpenCode configuration. Paths and credentials are never exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenCodeSetupResult {
    Saved,
    ConfirmReplace,
    Cancelled,
    Manual,
    Failed,
}

/// A grant credential is 32 server-generated random bytes as lowercase hex.
pub fn is_open_code_credential(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn open_code_mcp_entry_value(credential: &str) -> serde_json::Value {
    json!({
        "type": "remote",
        "url": OPENCODE_ENDPOINT,
        "enabled": true,
        "oauth": false,
        "headers": {
            "Authorization": format!("Bearer {credential}"),
        },
    })
}

/// The complete user-config fragment, including the credential.
pub fn open_code_config(credential: &str, endpoint: &str) -> Option<String> {
    if !is_open_code_credential(credential) {
        return None;
    }
    let mut entry = open_code_mcp_entry_value(credential);
    if endpoint != OPENCODE_ENDPOINT {
        entry["url"] = json!(endpoint);
    }
    let config = json!({
        "$schema": "https://opencode.ai/config.json",
        "mcp": {
            "emc2": entry,
        },
    });
    serde_json::to_string_pretty(&config).ok()
}

/// The same fragment with the credential removed for on-screen display.
pub fn open_code_config_preview() -> String {
    open_code_config(&"0".repeat(64), OPENCODE_ENDPOINT)
        .expect("static OpenCode preview credential is valid")
        .replace(&"0".repeat(64), "YOUR_GRANT_CREDENTIAL")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Location,
    Config,
    Changed,
}

type Refused<T> = Result<T, Refusal>;

fn config_dir_from(env: &HashMap<String, String>, home: Option<PathBuf>) -> Option<PathBuf> {
    if env
        .get("OPENCODE_CONFIG")
        .is_some_and(|value| !value.trim().is_empty())
        || env
            .get("OPENCODE_CONFIG_CONTENT")
            .is_some_and(|value| !value.trim().is_empty())
    {
        return None;
    }
    if let Some(xdg) = env.get("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        let path = PathBuf::from(xdg);
        if !path.is_absolute() {
            return None;
        }
        return Some(path.join("opencode"));
    }
    home.map(|home| home.join(".config").join("opencode"))
}

fn present(path: &Path) -> Refused<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Refusal::Location),
    }
}

fn assert_safe_directory(path: &Path) -> Refused<()> {
    if !present(path)? {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| Refusal::Location)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(Refusal::Location);
    }
    Ok(())
}

fn target_file(dir: &Path) -> Refused<PathBuf> {
    let json = dir.join("opencode.json");
    let jsonc = dir.join("opencode.jsonc");
    if present(&json)? && present(&jsonc)? {
        return Err(Refusal::Location);
    }
    Ok(if present(&jsonc)? { jsonc } else { json })
}

fn parse_options() -> jsonc_parser::ParseOptions {
    jsonc_parser::ParseOptions {
        allow_comments: true,
        allow_loose_object_property_names: false,
        allow_trailing_commas: true,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    }
}

fn property_count(object: &CstObject, name: &str) -> usize {
    object
        .properties()
        .iter()
        .filter(|property| property.decoded_name().as_deref() == Some(name))
        .count()
}

enum Inspection {
    New,
    Unchanged,
    Edit {
        text: String,
        digest: [u8; 32],
        replace: bool,
    },
}

fn inspect_file(target: &Path, credential: &str) -> Refused<Inspection> {
    if !present(target).map_err(|_| Refusal::Config)? {
        return Ok(Inspection::New);
    }
    let metadata = fs::symlink_metadata(target).map_err(|_| Refusal::Config)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > MAX_CONFIG_BYTES
    {
        return Err(Refusal::Config);
    }
    let text = fs::read_to_string(target).map_err(|_| Refusal::Config)?;
    let root = CstRootNode::parse(&text, &parse_options()).map_err(|_| Refusal::Config)?;
    let Some(root_object) = root.object_value() else {
        return Err(Refusal::Config);
    };
    if property_count(&root_object, "mcp") > 1 {
        return Err(Refusal::Config);
    }
    let mcp = root_object.object_value("mcp");
    if root_object.get("mcp").is_some() && mcp.is_none() {
        return Err(Refusal::Config);
    }
    let existing = mcp.as_ref().and_then(|mcp| {
        if property_count(mcp, "emc2") > 1 {
            return Some(Err(Refusal::Config));
        }
        mcp.get("emc2").map(Ok)
    });
    let existing = match existing {
        Some(Err(error)) => return Err(error),
        Some(Ok(property)) => Some(property),
        None => None,
    };
    let had_existing = existing.is_some();
    if let Some(property) = existing {
        let same = property
            .value()
            .and_then(|value| value.to_serde_value())
            .is_some_and(|value| value == open_code_mcp_entry_value(credential));
        if same {
            return Ok(Inspection::Unchanged);
        }
    }
    Ok(Inspection::Edit {
        digest: Sha256::digest(text.as_bytes()).into(),
        replace: had_existing,
        text,
    })
}

fn cst_entry(credential: &str) -> CstInputValue {
    CstInputValue::Object(vec![
        ("type".into(), CstInputValue::String("remote".into())),
        (
            "url".into(),
            CstInputValue::String(OPENCODE_ENDPOINT.into()),
        ),
        ("enabled".into(), CstInputValue::Bool(true)),
        ("oauth".into(), CstInputValue::Bool(false)),
        (
            "headers".into(),
            CstInputValue::Object(vec![(
                "Authorization".into(),
                CstInputValue::String(format!("Bearer {credential}")),
            )]),
        ),
    ])
}

fn with_entry(text: &str, credential: &str) -> Refused<String> {
    let root = CstRootNode::parse(text, &parse_options()).map_err(|_| Refusal::Config)?;
    let Some(root_object) = root.object_value() else {
        return Err(Refusal::Config);
    };
    let entry = cst_entry(credential);
    if let Some(mcp) = root_object.object_value("mcp") {
        if let Some(existing) = mcp.get("emc2") {
            existing.set_value(entry);
        } else {
            mcp.append("emc2", entry);
        }
    } else {
        root_object.append("mcp", CstInputValue::Object(vec![("emc2".into(), entry)]));
    }
    Ok(root.to_string())
}

fn create_private_dir_all(dir: &Path) -> Refused<()> {
    let mut missing = Vec::new();
    let mut cursor = Some(dir);
    while let Some(path) = cursor {
        if present(path)? {
            break;
        }
        missing.push(path.to_path_buf());
        cursor = path.parent();
    }
    fs::create_dir_all(dir).map_err(|_| Refusal::Location)?;
    #[cfg(unix)]
    for path in missing {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| Refusal::Location)?;
    }
    Ok(())
}

fn write_private_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

fn write_config_file(
    dir: &Path,
    target: &Path,
    content: &str,
    replace: bool,
    expect: Option<[u8; 32]>,
) -> Refused<()> {
    create_private_dir_all(dir)?;
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let staged = dir.join(format!(".emc2-opencode-{suffix}.tmp"));
    let backup = replace.then(|| dir.join(format!(".emc2-opencode-{suffix}.backup")));
    let mut committed = false;

    let result = (|| -> Refused<()> {
        write_private_new(&staged, content.as_bytes()).map_err(|_| Refusal::Config)?;
        if replace {
            let backup = backup.as_ref().expect("backup path when replacing");
            let original = fs::read(target).map_err(|_| Refusal::Config)?;
            write_private_new(backup, &original).map_err(|_| Refusal::Config)?;
            let current = fs::read(target).map_err(|_| Refusal::Config)?;
            if expect.is_some_and(|expect| Sha256::digest(&current)[..] != expect[..]) {
                return Err(Refusal::Changed);
            }
            #[cfg(windows)]
            if target.exists() {
                fs::remove_file(target).map_err(|_| Refusal::Changed)?;
            }
            fs::rename(&staged, target).map_err(|_| Refusal::Changed)?;
        } else {
            fs::hard_link(&staged, target).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    Refusal::Changed
                } else {
                    Refusal::Config
                }
            })?;
            fs::remove_file(&staged).map_err(|_| Refusal::Config)?;
        }
        committed = true;
        Ok(())
    })();

    if !committed {
        let _ = fs::remove_file(&staged);
        if let Some(backup) = backup {
            let _ = fs::remove_file(backup);
        }
    }
    result
}

fn setup_open_code_config_inner(
    credential: &str,
    env: &HashMap<String, String>,
    home: Option<PathBuf>,
    replace_confirmed: bool,
) -> OpenCodeSetupResult {
    if !is_open_code_credential(credential) {
        return OpenCodeSetupResult::Failed;
    }
    let result = (|| -> Refused<OpenCodeSetupResult> {
        let Some(dir) = config_dir_from(env, home) else {
            return Ok(OpenCodeSetupResult::Manual);
        };
        let root = dir.parent().ok_or(Refusal::Location)?.to_path_buf();
        assert_safe_directory(&root)?;
        assert_safe_directory(&dir)?;
        let target = target_file(&dir)?;
        let inspection = inspect_file(&target, credential)?;
        match inspection {
            Inspection::Unchanged => Ok(OpenCodeSetupResult::Saved),
            Inspection::New => {
                let content =
                    open_code_config(credential, OPENCODE_ENDPOINT).ok_or(Refusal::Config)?;
                write_config_file(&dir, &target, &format!("{content}\n"), false, None)?;
                Ok(OpenCodeSetupResult::Saved)
            }
            Inspection::Edit {
                text,
                digest,
                replace,
            } => {
                if replace && !replace_confirmed {
                    return Ok(OpenCodeSetupResult::ConfirmReplace);
                }
                assert_safe_directory(&root)?;
                assert_safe_directory(&dir)?;
                if target_file(&dir)? != target {
                    return Err(Refusal::Location);
                }
                let again = inspect_file(&target, credential)?;
                let Inspection::Edit {
                    digest: again_digest,
                    ..
                } = again
                else {
                    return if matches!(again, Inspection::Unchanged) {
                        Ok(OpenCodeSetupResult::Saved)
                    } else {
                        Err(Refusal::Changed)
                    };
                };
                if again_digest != digest {
                    return Err(Refusal::Changed);
                }
                let content = with_entry(&text, credential)?;
                write_config_file(&dir, &target, &content, true, Some(digest))?;
                Ok(OpenCodeSetupResult::Saved)
            }
        }
    })();
    match result {
        Ok(result) => result,
        Err(Refusal::Location) => OpenCodeSetupResult::Manual,
        Err(Refusal::Config | Refusal::Changed) => OpenCodeSetupResult::Failed,
    }
}

/// Save the grant credential into the user-level OpenCode config when that file is unambiguous.
///
/// A differing existing `mcp.emc2` entry is never replaced unless `replace_confirmed` is true.
/// The result intentionally carries no filesystem path or credential material.
pub fn setup_open_code_config(credential: &str, replace_confirmed: bool) -> OpenCodeSetupResult {
    setup_open_code_config_inner(
        credential,
        &std::env::vars().collect::<HashMap<_, _>>(),
        dirs::home_dir(),
        replace_confirmed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credential() -> String {
        "a".repeat(64)
    }

    fn temp_home() -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("emc2-opencode-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).expect("temp home");
        path
    }

    fn setup_in(home: PathBuf, replace_confirmed: bool) -> OpenCodeSetupResult {
        setup_open_code_config_inner(
            &credential(),
            &HashMap::new(),
            Some(home),
            replace_confirmed,
        )
    }

    #[test]
    fn config_contains_only_the_scoped_emc2_entry() {
        let credential = credential();
        let config = open_code_config(&credential, OPENCODE_ENDPOINT).expect("config");
        let value: serde_json::Value = serde_json::from_str(&config).expect("valid json");
        assert_eq!(value["$schema"], "https://opencode.ai/config.json");
        assert_eq!(value["mcp"]["emc2"]["type"], "remote");
        assert_eq!(value["mcp"]["emc2"]["url"], OPENCODE_ENDPOINT);
        assert_eq!(value["mcp"]["emc2"]["enabled"], true);
        assert_eq!(value["mcp"]["emc2"]["oauth"], false);
        assert_eq!(
            value["mcp"]["emc2"]["headers"]["Authorization"],
            format!("Bearer {credential}")
        );
    }

    #[test]
    fn malformed_credentials_are_rejected_and_preview_is_redacted() {
        assert!(open_code_config("x", OPENCODE_ENDPOINT).is_none());
        assert!(open_code_config(&"A".repeat(64), OPENCODE_ENDPOINT).is_none());
        let preview = open_code_config_preview();
        assert!(preview.contains("YOUR_GRANT_CREDENTIAL"));
        assert!(!preview.contains(&"0".repeat(64)));
    }

    #[test]
    fn one_button_setup_creates_private_user_config() {
        let home = temp_home();
        assert_eq!(setup_in(home.clone(), false), OpenCodeSetupResult::Saved);
        let path = home.join(".config/opencode/opencode.json");
        let text = fs::read_to_string(&path).expect("config written");
        assert!(text.contains("\"emc2\""));
        assert!(text.contains(OPENCODE_ENDPOINT));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(home.join(".config/opencode"))
                    .expect("dir")
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&path).expect("file").permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(setup_in(home.clone(), false), OpenCodeSetupResult::Saved);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn one_button_setup_preserves_jsonc_comments_and_requires_replace_confirmation() {
        let home = temp_home();
        let dir = home.join(".config/opencode");
        fs::create_dir_all(&dir).expect("config dir");
        let path = dir.join("opencode.jsonc");
        fs::write(
            &path,
            "{\n  // keep me\n  \"theme\": \"dark\",\n  \"mcp\": {\n    \"other\": {\"type\": \"local\"},\n    \"emc2\": {\"type\": \"remote\", \"url\": \"old\"}\n  }\n}\n",
        )
        .expect("seed config");
        assert_eq!(
            setup_in(home.clone(), false),
            OpenCodeSetupResult::ConfirmReplace
        );
        assert_eq!(setup_in(home.clone(), true), OpenCodeSetupResult::Saved);
        let text = fs::read_to_string(&path).expect("config written");
        assert!(text.contains("// keep me"));
        assert!(text.contains("\"theme\": \"dark\""));
        assert!(text.contains("\"other\""));
        assert!(text.contains(OPENCODE_ENDPOINT));
        assert!(!text.contains("\"url\": \"old\""));
        assert!(dir.read_dir().expect("dir").any(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .ends_with(".backup")
        }));
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn custom_opencode_locations_are_manual() {
        let home = temp_home();
        let mut env = HashMap::new();
        env.insert("OPENCODE_CONFIG".into(), "/tmp/custom.json".into());
        assert_eq!(
            setup_open_code_config_inner(&credential(), &env, Some(home.clone()), false),
            OpenCodeSetupResult::Manual
        );
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn malformed_or_ambiguous_configs_are_not_touched() {
        let home = temp_home();
        let dir = home.join(".config/opencode");
        fs::create_dir_all(&dir).expect("config dir");
        fs::write(dir.join("opencode.json"), "{}").expect("json");
        fs::write(dir.join("opencode.jsonc"), "{}").expect("jsonc");
        assert_eq!(setup_in(home.clone(), true), OpenCodeSetupResult::Manual);
        let _ = fs::remove_file(dir.join("opencode.jsonc"));
        fs::write(dir.join("opencode.json"), "{ not valid").expect("invalid");
        assert_eq!(setup_in(home.clone(), true), OpenCodeSetupResult::Failed);
        let _ = fs::remove_dir_all(home);
    }
}
