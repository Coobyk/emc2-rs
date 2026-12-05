//! OpenCode client configuration for scoped local MCP grants.

/// Fixed loopback MCP endpoint used by the desktop application.
pub const OPENCODE_ENDPOINT: &str = "http://127.0.0.1:32145/mcp";

/// A grant credential is 32 server-generated random bytes as lowercase hex.
pub fn is_open_code_credential(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

/// The complete user-config fragment, including the credential.
pub fn open_code_config(credential: &str, endpoint: &str) -> Option<String> {
    if !is_open_code_credential(credential) {
        return None;
    }
    let config = serde_json::json!({
        "$schema": "https://opencode.ai/config.json",
        "mcp": {
            "emc2": {
                "type": "remote",
                "url": endpoint,
                "enabled": true,
                "oauth": false,
                "headers": {
                    "Authorization": format!("Bearer {credential}"),
                },
            },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_contains_only_the_scoped_emc2_entry() {
        let credential = "a".repeat(64);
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
}
