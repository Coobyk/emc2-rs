use std::io::Write;
use std::path::{Path, PathBuf};

pub fn browser_safe_download_name(filename: &str) -> String {
    let sanitized: String = filename
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let sanitized = sanitized.trim_matches([' ', '.']).trim().to_string();
    if sanitized.is_empty() {
        "attachment".into()
    } else {
        sanitized
    }
}

fn collision_path(root: &Path, filename: &str, index: u32) -> PathBuf {
    if index == 0 {
        return root.join(filename);
    }
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("attachment");
    let extension = path.extension().and_then(|value| value.to_str());
    let name = extension.map_or_else(
        || format!("{stem} ({index})"),
        |extension| format!("{stem} ({index}).{extension}"),
    );
    root.join(name)
}

pub fn unique_download_path(root: &Path, filename: &str) -> PathBuf {
    let filename = browser_safe_download_name(filename);
    for index in 0..10_000u32 {
        let candidate = collision_path(root, &filename, index);
        if !candidate.exists() {
            return candidate;
        }
    }
    root.join(format!(
        "attachment-{}",
        chrono::Local::now().timestamp_millis()
    ))
}

pub fn browser_download_path(filename: &str) -> PathBuf {
    let root = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_else(std::env::temp_dir);
    unique_download_path(&root, filename)
}

pub fn write_unique(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let root = path.parent().unwrap_or_else(|| Path::new("."));
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("attachment");
    for index in 0..10_000u32 {
        let candidate = collision_path(root, filename, index);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(bytes)?;
                return Ok(candidate);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "download collision limit reached",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_unique_never_overwrites_and_uses_browser_collision_names() {
        let root = std::env::temp_dir().join(format!(
            "emc2-download-write-{}",
            chrono::Local::now()
                .timestamp_nanos_opt()
                .unwrap_or_default()
        ));
        std::fs::create_dir(&root).expect("temp dir");
        let first = write_unique(&root.join("report.pdf"), b"one").expect("first");
        let second = write_unique(&root.join("report.pdf"), b"two").expect("second");
        assert_eq!(first, root.join("report.pdf"));
        assert_eq!(second, root.join("report (1).pdf"));
        assert_eq!(std::fs::read(first).expect("first bytes"), b"one");
        assert_eq!(std::fs::read(second).expect("second bytes"), b"two");
        let _ = std::fs::remove_dir_all(root);
    }
}
