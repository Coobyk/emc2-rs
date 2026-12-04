use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl AppVersion {
    pub fn parse(input: &str) -> Result<Self, String> {
        let version = input.strip_prefix('v').unwrap_or(input);
        let parts: Vec<&str> = version.split('.').collect();
        if parts.len() != 3 {
            return Err(format!("invalid version `{input}`"));
        }
        let parse_part = |part: &str| {
            if part.is_empty()
                || !part.bytes().all(|byte| byte.is_ascii_digit())
                || (part.len() > 1 && part.starts_with('0'))
            {
                return Err(format!("invalid version `{input}`"));
            }
            part.parse::<u64>()
                .map_err(|_| format!("invalid version `{input}`"))
        };
        Ok(Self {
            major: parse_part(parts[0])?,
            minor: parse_part(parts[1])?,
            patch: parse_part(parts[2])?,
        })
    }
}

impl fmt::Display for AppVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlatform {
    LinuxX64,
    WindowsX64,
    MacosArm64,
    MacosX64,
}

impl TargetPlatform {
    pub fn current() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Some(Self::LinuxX64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            ("macos", "aarch64") => Some(Self::MacosArm64),
            ("macos", "x86_64") => Some(Self::MacosX64),
            _ => None,
        }
    }

    pub fn archive_suffix(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux-x64.tar.gz",
            Self::WindowsX64 => "windows-x64.zip",
            Self::MacosArm64 => "macos-arm64.tar.gz",
            Self::MacosX64 => "macos-x64.tar.gz",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: AppVersion,
    pub tag: String,
    pub notes: String,
    pub asset: ReleaseAsset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckStatus {
    Idle,
    Checking,
    UpToDate { current: AppVersion },
    Available(UpdateInfo),
    UnsupportedPlatform,
    Failed(String),
}

pub fn parse_sha256_sums(text: &str) -> BTreeMap<String, String> {
    let mut sums = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.len() < 66 {
            continue;
        }
        let Some(digest) = line.get(..64) else {
            continue;
        };
        if !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let Some(rest) = line.get(64..) else {
            continue;
        };
        if !rest
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            continue;
        }
        let filename = rest.trim_start();
        let filename = filename.strip_prefix('*').unwrap_or(filename);
        if filename.is_empty() {
            continue;
        }
        sums.insert(filename.to_string(), digest.to_string());
    }
    sums
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum GithubReleases {
    One(GithubRelease),
    Many(Vec<GithubRelease>),
}

fn allowed_download_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

pub fn evaluate_github_release(
    current: AppVersion,
    platform: TargetPlatform,
    release_json: &str,
    sums_text: &str,
) -> Result<UpdateCheckStatus, String> {
    let releases = match serde_json::from_str::<GithubReleases>(release_json)
        .map_err(|error| format!("invalid release JSON: {error}"))?
    {
        GithubReleases::One(release) => vec![release],
        GithubReleases::Many(releases) => releases,
    };
    let stable: Vec<GithubRelease> = releases
        .into_iter()
        .filter(|release| !release.draft && !release.prerelease)
        .collect();
    if stable.is_empty() {
        return Err("no stable release found".to_string());
    }

    let mut latest: Option<(AppVersion, GithubRelease)> = None;
    for release in stable {
        let version = AppVersion::parse(&release.tag_name)
            .map_err(|_| format!("invalid release tag `{}`", release.tag_name))?;
        if latest
            .as_ref()
            .is_none_or(|(latest_version, _)| version > *latest_version)
        {
            latest = Some((version, release));
        }
    }
    let Some((version, release)) = latest else {
        return Err("no stable release found".to_string());
    };

    if version <= current {
        return Ok(UpdateCheckStatus::UpToDate { current });
    }

    let mut matching_assets = release
        .assets
        .iter()
        .filter(|asset| asset.name.ends_with(platform.archive_suffix()));
    let Some(asset) = matching_assets.next() else {
        return Ok(UpdateCheckStatus::UnsupportedPlatform);
    };
    if matching_assets.next().is_some() {
        return Err(format!(
            "multiple release assets match `{}`",
            platform.archive_suffix()
        ));
    }
    if !allowed_download_url(&asset.browser_download_url) {
        return Err("release asset download URL is not an allowed GitHub HTTPS URL".to_string());
    }
    if asset.size == 0 {
        return Err(format!("release asset `{}` has no bytes", asset.name));
    }

    let sums = parse_sha256_sums(sums_text);
    let Some(sha256) = sums.get(&asset.name) else {
        return Err(format!(
            "release asset `{}` is missing from SHA256SUMS.txt",
            asset.name
        ));
    };

    Ok(UpdateCheckStatus::Available(UpdateInfo {
        version,
        tag: release.tag_name,
        notes: release.body.unwrap_or_default(),
        asset: ReleaseAsset {
            name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size_bytes: asset.size,
            sha256: sha256.clone(),
        },
    }))
}

pub fn verify_sha256_bytes(bytes: &[u8], expected_hex: &str) -> bool {
    crate::types::sha256_hex(bytes) == expected_hex
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DIGEST_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn release_json(
        tag: &str,
        draft: bool,
        prerelease: bool,
        asset_name: &str,
        url: &str,
        size: u64,
    ) -> String {
        format!(
            r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{prerelease},"body":"notes","assets":[{{"name":"{asset_name}","browser_download_url":"{url}","size":{size}}}]}}"#
        )
    }

    fn sums(name: &str, digest: &str) -> String {
        format!("{digest}  {name}\n")
    }

    #[test]
    fn app_version_parses_plain_and_v_prefixed_versions() {
        assert_eq!(
            AppVersion::parse("1.2.3"),
            Ok(AppVersion {
                major: 1,
                minor: 2,
                patch: 3
            })
        );
        assert_eq!(
            AppVersion::parse("v0.30.400"),
            Ok(AppVersion {
                major: 0,
                minor: 30,
                patch: 400
            })
        );
        assert_eq!(
            AppVersion {
                major: 1,
                minor: 2,
                patch: 3
            }
            .to_string(),
            "1.2.3"
        );
    }

    #[test]
    fn app_version_rejects_invalid_and_prerelease_syntax() {
        for input in [
            "",
            "v",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-beta",
            "1.2.3+build",
            "01.2.3",
            "+1.2.3",
            "-1.2.3",
            "V1.2.3",
        ] {
            assert!(AppVersion::parse(input).is_err(), "accepted `{input}`");
        }
    }

    #[test]
    fn app_version_orders_by_major_minor_patch() {
        let v1 = AppVersion::parse("1.9.9").unwrap();
        let v2 = AppVersion::parse("1.10.0").unwrap();
        let v3 = AppVersion::parse("2.0.0").unwrap();
        assert!(v2 > v1);
        assert!(v3 > v2);
        assert_eq!(v1, v1);
    }

    #[test]
    fn target_platforms_have_expected_archive_suffixes() {
        assert_eq!(
            TargetPlatform::LinuxX64.archive_suffix(),
            "linux-x64.tar.gz"
        );
        assert_eq!(
            TargetPlatform::WindowsX64.archive_suffix(),
            "windows-x64.zip"
        );
        assert_eq!(
            TargetPlatform::MacosArm64.archive_suffix(),
            "macos-arm64.tar.gz"
        );
        assert_eq!(
            TargetPlatform::MacosX64.archive_suffix(),
            "macos-x64.tar.gz"
        );
    }

    #[test]
    fn current_platform_matches_supported_compile_target() {
        let expected = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Some(TargetPlatform::LinuxX64),
            ("windows", "x86_64") => Some(TargetPlatform::WindowsX64),
            ("macos", "aarch64") => Some(TargetPlatform::MacosArm64),
            ("macos", "x86_64") => Some(TargetPlatform::MacosX64),
            _ => None,
        };
        assert_eq!(TargetPlatform::current(), expected);
    }

    #[test]
    fn sha256_sums_parses_text_and_binary_entries() {
        let text = format!(
            "{DIGEST_A}  emc2-linux-x64.tar.gz\n{DIGEST_B} *emc2-windows-x64.zip\nshort  bad.tar.gz\n{DIGEST_A}\n{DIGEST_A}no-separator.zip\nzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz  bad.zip\néééééééééééééééééééééééééééééééé  unicode.zip\n"
        );
        let sums = parse_sha256_sums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(
            sums.get("emc2-linux-x64.tar.gz"),
            Some(&DIGEST_A.to_string())
        );
        assert_eq!(
            sums.get("emc2-windows-x64.zip"),
            Some(&DIGEST_B.to_string())
        );
    }

    #[test]
    fn github_release_returns_available_update() {
        let name = "emc2-0.4.0-linux-x64.tar.gz";
        let url =
            format!("https://github.com/collection-of-things/emc2/releases/download/v0.4.0/{name}");
        let json = release_json("v0.4.0", false, false, name, &url, 42);
        let status = evaluate_github_release(
            AppVersion::parse("0.3.0").unwrap(),
            TargetPlatform::LinuxX64,
            &json,
            &sums(name, DIGEST_A),
        )
        .unwrap();
        assert_eq!(
            status,
            UpdateCheckStatus::Available(UpdateInfo {
                version: AppVersion::parse("0.4.0").unwrap(),
                tag: "v0.4.0".into(),
                notes: "notes".into(),
                asset: ReleaseAsset {
                    name: name.into(),
                    download_url: url,
                    size_bytes: 42,
                    sha256: DIGEST_A.into(),
                }
            })
        );
    }

    #[test]
    fn github_release_accepts_githubusercontent_downloads() {
        let name = "emc2-0.4.0-windows-x64.zip";
        let url =
            format!("https://objects.githubusercontent.com/github-production-release-asset/{name}");
        let json = release_json("0.4.0", false, false, name, &url, 42);
        assert!(matches!(
            evaluate_github_release(
                AppVersion::parse("0.3.0").unwrap(),
                TargetPlatform::WindowsX64,
                &json,
                &sums(name, DIGEST_A),
            ),
            Ok(UpdateCheckStatus::Available(_))
        ));
    }

    #[test]
    fn github_release_reports_equal_or_older_versions_up_to_date() {
        let current = AppVersion::parse("0.4.0").unwrap();
        for tag in ["v0.4.0", "v0.3.9"] {
            let name = "emc2-0.4.0-linux-x64.tar.gz";
            let url = format!(
                "https://github.com/collection-of-things/emc2/releases/download/{tag}/{name}"
            );
            let json = release_json(tag, false, false, name, &url, 42);
            assert_eq!(
                evaluate_github_release(
                    current,
                    TargetPlatform::LinuxX64,
                    &json,
                    &sums(name, DIGEST_A),
                ),
                Ok(UpdateCheckStatus::UpToDate { current })
            );
        }
    }

    #[test]
    fn github_release_rejects_drafts_and_prereleases() {
        let current = AppVersion::parse("0.3.0").unwrap();
        let name = "emc2-0.4.0-linux-x64.tar.gz";
        let url =
            format!("https://github.com/collection-of-things/emc2/releases/download/v0.4.0/{name}");
        for (draft, prerelease) in [(true, false), (false, true), (true, true)] {
            let json = release_json("v0.4.0", draft, prerelease, name, &url, 42);
            assert_eq!(
                evaluate_github_release(
                    current,
                    TargetPlatform::LinuxX64,
                    &json,
                    &sums(name, DIGEST_A),
                ),
                Err("no stable release found".to_string())
            );
        }
    }

    #[test]
    fn github_release_requires_allowed_https_hosts() {
        let current = AppVersion::parse("0.3.0").unwrap();
        let name = "emc2-0.4.0-linux-x64.tar.gz";
        for url in [
            "http://github.com/collection-of-things/emc2/releases/download/v0.4.0/emc2-0.4.0-linux-x64.tar.gz",
            "https://evil.example.com/emc2-0.4.0-linux-x64.tar.gz",
            "https://github.com.evil.example/emc2-0.4.0-linux-x64.tar.gz",
        ] {
            let json = release_json("v0.4.0", false, false, name, url, 42);
            assert!(
                evaluate_github_release(
                    current,
                    TargetPlatform::LinuxX64,
                    &json,
                    &sums(name, DIGEST_A),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn github_release_requires_positive_size_and_matching_checksum() {
        let current = AppVersion::parse("0.3.0").unwrap();
        let name = "emc2-0.4.0-linux-x64.tar.gz";
        let url =
            format!("https://github.com/collection-of-things/emc2/releases/download/v0.4.0/{name}");

        let zero = release_json("v0.4.0", false, false, name, &url, 0);
        assert!(
            evaluate_github_release(
                current,
                TargetPlatform::LinuxX64,
                &zero,
                &sums(name, DIGEST_A),
            )
            .is_err()
        );

        let valid = release_json("v0.4.0", false, false, name, &url, 1);
        assert!(evaluate_github_release(current, TargetPlatform::LinuxX64, &valid, "").is_err());
        assert!(
            evaluate_github_release(
                current,
                TargetPlatform::LinuxX64,
                &valid,
                &sums("other-linux-x64.tar.gz", DIGEST_A),
            )
            .is_err()
        );
    }

    #[test]
    fn github_release_reports_missing_platform_asset_as_unsupported() {
        let current = AppVersion::parse("0.3.0").unwrap();
        let name = "emc2-0.4.0-windows-x64.zip";
        let url =
            format!("https://github.com/collection-of-things/emc2/releases/download/v0.4.0/{name}");
        let json = release_json("v0.4.0", false, false, name, &url, 42);
        assert_eq!(
            evaluate_github_release(
                current,
                TargetPlatform::LinuxX64,
                &json,
                &sums(name, DIGEST_A),
            ),
            Ok(UpdateCheckStatus::UnsupportedPlatform)
        );
    }

    #[test]
    fn github_release_selects_latest_stable_object_from_array() {
        let current = AppVersion::parse("0.3.0").unwrap();
        let name = "emc2-0.5.0-linux-x64.tar.gz";
        let url =
            format!("https://github.com/collection-of-things/emc2/releases/download/v0.5.0/{name}");
        let older_name = "emc2-0.4.0-linux-x64.tar.gz";
        let older_url = format!(
            "https://github.com/collection-of-things/emc2/releases/download/v0.4.0/{older_name}"
        );
        let json = format!(
            "[{},{},{}]",
            release_json("v0.4.0", false, false, older_name, &older_url, 42),
            release_json("v0.6.0", false, true, name, &url, 42),
            release_json("v0.5.0", false, false, name, &url, 42)
        );
        let status = evaluate_github_release(
            current,
            TargetPlatform::LinuxX64,
            &json,
            &sums(name, DIGEST_A),
        )
        .unwrap();
        assert!(matches!(
            status,
            UpdateCheckStatus::Available(UpdateInfo { version, .. })
                if version == AppVersion::parse("0.5.0").unwrap()
        ));
    }

    #[test]
    fn github_release_rejects_malformed_json_tags_and_duplicate_assets() {
        let current = AppVersion::parse("0.3.0").unwrap();
        let name = "emc2-0.4.0-linux-x64.tar.gz";
        let url =
            format!("https://github.com/collection-of-things/emc2/releases/download/v0.4.0/{name}");
        assert!(
            evaluate_github_release(
                current,
                TargetPlatform::LinuxX64,
                "not json",
                &sums(name, DIGEST_A),
            )
            .is_err()
        );

        let invalid_tag = release_json("v0.4.0-beta", false, false, name, &url, 42);
        assert!(
            evaluate_github_release(
                current,
                TargetPlatform::LinuxX64,
                &invalid_tag,
                &sums(name, DIGEST_A),
            )
            .is_err()
        );

        let duplicate = format!(
            r#"{{"tag_name":"v0.4.0","draft":false,"prerelease":false,"assets":[{{"name":"{name}","browser_download_url":"{url}","size":42}},{{"name":"copy-{name}","browser_download_url":"{url}","size":42}}]}}"#
        );
        assert!(
            evaluate_github_release(
                current,
                TargetPlatform::LinuxX64,
                &duplicate,
                &sums(name, DIGEST_A),
            )
            .is_err()
        );
    }

    #[test]
    fn sha256_bytes_verify_exact_lowercase_digest() {
        assert!(verify_sha256_bytes(
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        ));
        assert!(!verify_sha256_bytes(
            b"abc",
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        ));
        assert!(!verify_sha256_bytes(
            b"abcd",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        ));
        assert!(!verify_sha256_bytes(b"abc", "abc"));
    }
}
