use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use emc2_core::is_personal_mail_domain;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::error::{MailError, MailResult};

const REGISTRY_URL: &str = "https://thesvg.org/api/registry.json";
const ICON_URL: &str = "https://thesvg.org/icons";
const FAVICON_URL: &str = "https://icons.duckduckgo.com/ip3";
const REGISTRY_MAX_AGE: Duration = Duration::from_secs(3 * 24 * 60 * 60);
const REGISTRY_RETRY: Duration = Duration::from_secs(5 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_IMAGE_BYTES: usize = 512 * 1024;
const MAX_REGISTRY_BYTES: usize = 8 * 1024 * 1024;
const SYNC_LIMIT: usize = 300;
const CONCURRENCY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoStatus {
    Found,
    Missing,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogoImage {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogoSummary {
    pub total: usize,
    pub found: usize,
    pub missing: usize,
    pub failed: usize,
}

#[derive(Clone, Debug)]
struct LogoEntry {
    slug: String,
    title: String,
    aliases: Vec<String>,
    variants: Vec<String>,
}

#[derive(Default)]
struct RegistryIndex {
    hosts: HashMap<String, Vec<Arc<LogoEntry>>>,
    registrable: HashMap<String, Vec<Arc<LogoEntry>>>,
    names: HashMap<String, Arc<LogoEntry>>,
}

type RegistryMemory = Mutex<HashMap<PathBuf, (Instant, Option<Arc<RegistryIndex>>)>>;

fn memory() -> &'static RegistryMemory {
    static MEMORY: OnceLock<RegistryMemory> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(HashMap::new()))
}

type MissMemory = Mutex<HashMap<PathBuf, HashMap<String, Instant>>>;

fn miss_memory() -> &'static MissMemory {
    static MEMORY: OnceLock<MissMemory> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn known_missing_logo(dir: &Path, domain: &str) -> bool {
    let Ok(mut memory) = miss_memory().lock() else {
        return false;
    };
    if memory.len() > 4
        && let Some(oldest) = memory.keys().next().cloned()
    {
        memory.remove(&oldest);
    }
    let Some(misses) = memory.get_mut(dir) else {
        return false;
    };
    misses.retain(|_, at| at.elapsed() < REGISTRY_RETRY);
    misses.contains_key(domain)
}

#[derive(Clone)]
struct CacheEntry<T> {
    value: T,
    bytes: usize,
    expires: Instant,
    used: u64,
}

struct ByteCache<T> {
    entries: HashMap<PathBuf, CacheEntry<T>>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    ttl: Duration,
    clock: u64,
}

impl<T: Clone> ByteCache<T> {
    fn new(max_entries: usize, max_bytes: usize, ttl: Duration) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            max_entries,
            max_bytes,
            ttl,
            clock: 0,
        }
    }

    fn get(&mut self, key: &Path) -> Option<T> {
        let expired = self
            .entries
            .get(key)
            .is_some_and(|entry| entry.expires <= Instant::now());
        if expired && let Some(entry) = self.entries.remove(key) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
        self.clock += 1;
        let used = self.clock;
        let entry = self.entries.get_mut(key)?;
        entry.used = used;
        Some(entry.value.clone())
    }

    fn set(&mut self, key: PathBuf, value: T, bytes: usize) {
        if bytes > self.max_bytes {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        self.clock += 1;
        self.entries.insert(
            key,
            CacheEntry {
                value,
                bytes,
                expires: Instant::now() + self.ttl,
                used: self.clock,
            },
        );
        self.bytes += bytes;
        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
            }
        }
    }
}

fn favicon_memory() -> &'static Mutex<ByteCache<LogoImage>> {
    static MEMORY: OnceLock<Mutex<ByteCache<LogoImage>>> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(ByteCache::new(128, 8 * 1024 * 1024, REGISTRY_RETRY)))
}

fn favicon_misses() -> &'static Mutex<ByteCache<bool>> {
    static MEMORY: OnceLock<Mutex<ByteCache<bool>>> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(ByteCache::new(256, 256, REGISTRY_RETRY)))
}

type PendingFavicons = Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>;

fn pending_favicons() -> &'static PendingFavicons {
    static PENDING: OnceLock<PendingFavicons> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

static WAITING_FAVICON_WORK: AtomicUsize = AtomicUsize::new(0);

fn favicon_work() -> &'static tokio::sync::Semaphore {
    static WORK: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    WORK.get_or_init(|| tokio::sync::Semaphore::new(4))
}

async fn acquire_favicon_work() -> Option<tokio::sync::SemaphorePermit<'static>> {
    let work = favicon_work();
    if let Ok(permit) = work.try_acquire() {
        return Some(permit);
    }
    let waiting = WAITING_FAVICON_WORK.fetch_add(1, Ordering::AcqRel) + 1;
    if waiting > 32 {
        WAITING_FAVICON_WORK.fetch_sub(1, Ordering::AcqRel);
        return None;
    }
    let permit = work.acquire().await.ok();
    WAITING_FAVICON_WORK.fetch_sub(1, Ordering::AcqRel);
    permit
}

fn record_missing_logo(dir: &Path, domain: &str) {
    let Ok(mut memory) = miss_memory().lock() else {
        return;
    };
    if memory.len() >= 4
        && !memory.contains_key(dir)
        && let Some(oldest) = memory.keys().next().cloned()
    {
        memory.remove(&oldest);
    }
    let misses = memory.entry(dir.to_path_buf()).or_default();
    misses.retain(|_, at| at.elapsed() < REGISTRY_RETRY);
    if misses.len() >= 512
        && let Some(oldest) = misses
            .iter()
            .max_by_key(|(_, at)| at.elapsed())
            .map(|(domain, _)| domain.clone())
    {
        misses.remove(&oldest);
    }
    misses.insert(domain.into(), Instant::now());
}

pub fn normalize_domain(value: &str) -> Option<String> {
    let host = value
        .rsplit('@')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.len() > 253 {
        return None;
    }
    let valid = host.split('.').count() > 1
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
        && host
            .rsplit('.')
            .next()
            .is_some_and(|tld| tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_lowercase()));
    if !valid {
        return None;
    }
    Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
}

fn is_free_mail(domain: &str) -> bool {
    is_personal_mail_domain(domain) || domain.starts_with("gmx.")
}

pub fn registrable_domain(host: &str) -> String {
    const MULTI_PART_SUFFIXES: &[&str] = &[
        "ac.uk", "co.id", "co.il", "co.in", "co.jp", "co.ke", "co.kr", "co.nz", "co.th", "co.uk",
        "co.za", "com.ar", "com.au", "com.br", "com.cn", "com.hk", "com.mx", "com.my", "com.ng",
        "com.ph", "com.pl", "com.sg", "com.tr", "com.tw", "com.ua", "com.vn", "gov.uk", "ne.jp",
        "net.au", "org.au", "org.uk", "or.jp",
    ];
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 {
        return host.into();
    }
    let suffix = labels[labels.len() - 2..].join(".");
    let width = if MULTI_PART_SUFFIXES.contains(&suffix.as_str()) {
        3
    } else {
        2
    };
    labels[labels.len() - width..].join(".")
}

fn name_key(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn brand_site(value: &str) -> Option<(String, bool)> {
    let url = url::Url::parse(value).ok()?;
    if url.scheme() != "https" && url.scheme() != "http" {
        return None;
    }
    let host = normalize_domain(url.host_str()?)?;
    Some((host, url.path().is_empty() || url.path() == "/"))
}

fn score_entry(host: &str, entry: &LogoEntry, root: bool) -> usize {
    let label = name_key(host.split('.').next().unwrap_or(host));
    usize::from(root) * 4
        + usize::from(
            std::iter::once(&entry.slug)
                .chain(std::iter::once(&entry.title))
                .chain(entry.aliases.iter())
                .any(|name| name_key(name) == label),
        ) * 2
        + usize::from(!entry.slug.ends_with("-badge"))
}

fn push_ranked(
    buckets: &mut HashMap<String, Vec<(Arc<LogoEntry>, bool)>>,
    host: &str,
    entry: Arc<LogoEntry>,
    root: bool,
) {
    buckets
        .entry(host.to_string())
        .or_default()
        .push((entry, root));
}

fn build_index(icons: &[serde_json::Value]) -> RegistryIndex {
    let mut host_buckets: HashMap<String, Vec<(Arc<LogoEntry>, bool)>> = HashMap::new();
    let mut registrable_buckets: HashMap<String, Vec<(Arc<LogoEntry>, bool)>> = HashMap::new();
    let mut entries = Vec::new();
    for icon in icons.iter().take(20_000) {
        let Some(object) = icon.as_object() else {
            continue;
        };
        let Some(slug) = object.get("slug").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if slug.len() > 200
            || !slug
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            continue;
        }
        let strings = |key: &str, cap: usize| {
            object
                .get(key)
                .and_then(serde_json::Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .filter(|value| value.len() <= cap)
                        .take(64)
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let entry = Arc::new(LogoEntry {
            slug: slug.into(),
            title: object
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .chars()
                .take(512)
                .collect(),
            aliases: strings("aliases", 512),
            variants: strings("variants", 64),
        });
        entries.push(Arc::clone(&entry));
        if let Some(site) = object
            .get("url")
            .and_then(serde_json::Value::as_str)
            .and_then(brand_site)
        {
            push_ranked(&mut host_buckets, &site.0, Arc::clone(&entry), site.1);
            push_ranked(
                &mut registrable_buckets,
                &registrable_domain(&site.0),
                entry,
                site.1,
            );
        }
    }
    let rank = |buckets: HashMap<String, Vec<(Arc<LogoEntry>, bool)>>| {
        buckets
            .into_iter()
            .map(|(host, mut hits)| {
                hits.sort_by_key(|(entry, root)| {
                    std::cmp::Reverse(score_entry(&host, entry, *root))
                });
                (host, hits.into_iter().map(|(entry, _)| entry).collect())
            })
            .collect()
    };
    let mut names = HashMap::new();
    for entry in &entries {
        names
            .entry(name_key(&entry.slug))
            .or_insert_with(|| Arc::clone(entry));
    }
    for entry in &entries {
        for alias in &entry.aliases {
            names
                .entry(name_key(alias))
                .or_insert_with(|| Arc::clone(entry));
        }
    }
    for entry in &entries {
        names
            .entry(name_key(&entry.title))
            .or_insert_with(|| Arc::clone(entry));
    }
    names.retain(|key, _| !key.is_empty());
    RegistryIndex {
        hosts: rank(host_buckets),
        registrable: rank(registrable_buckets),
        names,
    }
}

fn match_domain(index: &RegistryIndex, value: &str) -> Option<Arc<LogoEntry>> {
    let domain = normalize_domain(value)?;
    if is_free_mail(&domain) {
        return None;
    }
    if let Some(entries) = index.hosts.get(&domain) {
        return entries.first().cloned();
    }
    let base = registrable_domain(&domain);
    if let Some(entries) = index.registrable.get(&base) {
        return entries.first().cloned();
    }
    index
        .names
        .get(&name_key(base.split('.').next().unwrap_or(&base)))
        .cloned()
}

fn variant_of(entry: &LogoEntry) -> &str {
    for variant in ["color", "default", "mono"] {
        if entry.variants.iter().any(|value| value == variant) {
            return variant;
        }
    }
    entry.variants.first().map_or("default", String::as_str)
}

fn client(timeout: Duration) -> MailResult<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(MailError::transport)
}

async fn response_bytes(response: reqwest::Response, limit: usize) -> MailResult<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(MailError::InvalidInput(
            "response byte limit exceeded".into(),
        ));
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(MailError::transport)?;
        if bytes.len() + chunk.len() > limit {
            return Err(MailError::InvalidInput(
                "response byte limit exceeded".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn valid_svg(bytes: &[u8]) -> bool {
    let prefix: Vec<u8> = bytes.iter().take(256).copied().collect();
    let start = String::from_utf8_lossy(&prefix);
    let start = start.trim_start();
    let lower = start.to_ascii_lowercase();
    lower.starts_with("<?xml") || lower.starts_with("<svg") || lower.starts_with("<!doctype svg")
}

fn read_file_capped(path: &Path, limit: usize) -> Option<(Vec<u8>, bool)> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > limit {
        return None;
    }
    let fresh = metadata
        .modified()
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age < REGISTRY_MAX_AGE);
    Some((bytes, fresh))
}

fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let temporary = path.with_extension("tmp");
    if std::fs::write(&temporary, bytes).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(temporary, path);
    } else {
        let _ = std::fs::remove_file(temporary);
    }
}

fn trim_image_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut kept = Vec::new();
    let mut bytes = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|extension| extension == "json" || extension == "svg")
        {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        bytes += metadata.len() as usize;
        kept.push((
            path,
            metadata.len() as usize,
            metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        ));
    }
    kept.sort_by_key(|(_, _, modified)| std::cmp::Reverse(*modified));
    while kept.len() > 256 || bytes > 16 * 1024 * 1024 {
        let Some((path, size, _)) = kept.pop() else {
            break;
        };
        if std::fs::remove_file(path).is_ok() {
            bytes = bytes.saturating_sub(size);
        } else {
            break;
        }
    }
}

async fn download_registry() -> Option<Vec<serde_json::Value>> {
    let response = client(REQUEST_TIMEOUT * 2)
        .ok()?
        .get(REGISTRY_URL)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response_bytes(response, MAX_REGISTRY_BYTES).await.ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let icons = value.get("icons")?.as_array()?;
    (icons.len() <= 20_000).then(|| icons.clone())
}

fn parse_cached_registry(path: &Path) -> Option<(Vec<serde_json::Value>, bool)> {
    let (bytes, _) = read_file_capped(path, 9 * 1024 * 1024)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let fetched_at = value.get("fetchedAt")?.as_f64()?;
    if !fetched_at.is_finite() {
        return None;
    }
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |age| age.as_millis() as f64);
    let fresh = now - fetched_at < REGISTRY_MAX_AGE.as_millis() as f64;
    let icons = value.get("icons")?.as_array()?;
    (icons.len() <= 20_000).then(|| (icons.clone(), fresh))
}

fn cached_registry(path: &Path) -> Option<Vec<serde_json::Value>> {
    let (icons, fresh) = parse_cached_registry(path)?;
    fresh.then_some(icons)
}

async fn read_registry(dir: &Path) -> Option<Arc<RegistryIndex>> {
    let file = dir.join("logo-registry.json");
    if let Some(icons) = cached_registry(&file) {
        return Some(Arc::new(build_index(&icons)));
    }
    if let Some(icons) = download_registry().await {
        if let Ok(bytes) = serde_json::to_vec(&serde_json::json!({
            "fetchedAt": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |age| age.as_millis() as u64),
            "icons": icons.clone(),
        })) {
            write_atomic(&file, &bytes);
        }
        return Some(Arc::new(build_index(&icons)));
    }
    let (icons, _) = parse_cached_registry(&file)?;
    Some(Arc::new(build_index(&icons)))
}

type PendingRegistries =
    Mutex<HashMap<PathBuf, Arc<tokio::sync::OnceCell<Option<Arc<RegistryIndex>>>>>>;

fn pending_registries() -> &'static PendingRegistries {
    static PENDING: OnceLock<PendingRegistries> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn registry(dir: &Path) -> Option<Arc<RegistryIndex>> {
    let key = dir.to_path_buf();
    if let Ok(memory) = memory().lock()
        && let Some((at, value)) = memory.get(&key)
    {
        let age = at.elapsed();
        let valid = if value.is_some() {
            age < REGISTRY_MAX_AGE
        } else {
            age < REGISTRY_RETRY
        };
        if valid {
            return value.clone();
        }
    }
    let (cell, owner) = {
        let Ok(mut pending) = pending_registries().lock() else {
            return None;
        };
        if let Some(cell) = pending.get(&key) {
            (cell.clone(), false)
        } else {
            let cell = Arc::new(tokio::sync::OnceCell::new());
            pending.insert(key.clone(), cell.clone());
            (cell, true)
        }
    };
    let value = cell.get_or_init(|| read_registry(dir)).await.clone();
    if owner {
        if let Ok(mut pending) = pending_registries().lock() {
            pending.remove(&key);
        }
        if let Ok(mut memory) = memory().lock() {
            if memory.len() >= 4
                && let Some(oldest) = memory.keys().next().cloned()
            {
                memory.remove(&oldest);
            }
            memory.insert(key, (Instant::now(), value.clone()));
        }
    }
    value
}

async fn download_icon(entry: &LogoEntry) -> Option<Vec<u8>> {
    let url = format!("{ICON_URL}/{}/{}.svg", entry.slug, variant_of(entry));
    let response = client(REQUEST_TIMEOUT).ok()?.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response_bytes(response, MAX_IMAGE_BYTES).await.ok()?;
    (!bytes.is_empty() && valid_svg(&bytes)).then_some(bytes)
}

fn read_svg_cache(file: &Path) -> Option<(Vec<u8>, bool)> {
    let (bytes, fresh) = read_file_capped(file, MAX_IMAGE_BYTES)?;
    valid_svg(&bytes).then_some((bytes, fresh))
}

fn canonical_base64_size(value: &str) -> Option<usize> {
    if !value.len().is_multiple_of(4)
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        return None;
    }
    let padding = if value.ends_with("==") {
        2
    } else if value.ends_with('=') {
        1
    } else {
        0
    };
    let end = value.len() - padding;
    if value[..end].contains('=') || (padding != 0 && end < 2) {
        return None;
    }
    if padding != 0 {
        let last = value.as_bytes()[end - 1];
        let alphabet_index = match last {
            b'A'..=b'Z' => last - b'A',
            b'a'..=b'z' => last - b'a' + 26,
            b'0'..=b'9' => last - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        let mask = if padding == 2 { 15 } else { 3 };
        if alphabet_index & mask != 0 {
            return None;
        }
    }
    Some(value.len() / 4 * 3 - padding)
}

fn read_fallback_cache(file: &Path) -> Option<(LogoImage, bool)> {
    let (bytes, fresh) = read_file_capped(file, 700_000)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let content_type = value.get("type")?.as_str()?;
    if !valid_image_type(content_type) {
        return None;
    }
    let encoded = value.get("body")?.as_str()?;
    let size = canonical_base64_size(encoded)?;
    if size == 0 || size > MAX_IMAGE_BYTES {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    if bytes.len() != size {
        return None;
    }
    Some((
        LogoImage {
            content_type: content_type.into(),
            bytes,
        },
        fresh,
    ))
}

fn write_fallback_cache(file: &Path, image: &LogoImage) {
    let value = serde_json::json!({
        "type": image.content_type,
        "body": base64::engine::general_purpose::STANDARD.encode(&image.bytes),
    });
    if let Ok(bytes) = serde_json::to_vec(&value) {
        write_atomic(file, &bytes);
    }
}

fn valid_image_type(value: &str) -> bool {
    let Some(kind) = value.strip_prefix("image/") else {
        return false;
    };
    !kind.is_empty()
        && kind
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'+' | b'-'))
}

async fn download_favicon(domain: &str) -> Option<LogoImage> {
    let response = client(REQUEST_TIMEOUT)
        .ok()?
        .get(format!("{FAVICON_URL}/{domain}.ico"))
        .send()
        .await
        .ok()?;
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim)
        .map(str::to_string)?;
    if !response.status().is_success() || !valid_image_type(&content_type) {
        return None;
    }
    let bytes = response_bytes(response, MAX_IMAGE_BYTES).await.ok()?;
    (!bytes.is_empty()).then_some(LogoImage {
        content_type,
        bytes,
    })
}

fn cached_favicon(memory: &Mutex<ByteCache<LogoImage>>, file: &Path) -> Option<LogoImage> {
    memory.lock().ok()?.get(file)
}

fn cached_favicon_miss(memory: &Mutex<ByteCache<bool>>, file: &Path) -> bool {
    memory
        .lock()
        .ok()
        .and_then(|mut memory| memory.get(file))
        .unwrap_or(false)
}

struct PendingFavicon {
    lock: Arc<tokio::sync::Mutex<()>>,
    file: PathBuf,
}

impl Drop for PendingFavicon {
    fn drop(&mut self) {
        if Arc::strong_count(&self.lock) == 2
            && let Ok(mut pending) = pending_favicons().lock()
        {
            pending.remove(&self.file);
        }
    }
}

async fn favicon_image(dir: &Path, domain: &str) -> Option<LogoImage> {
    let file = dir.join("logos").join(format!("{domain}.json"));
    let memory = favicon_memory();
    if let Some(image) = cached_favicon(memory, &file) {
        return Some(image);
    }
    let misses = favicon_misses();
    if cached_favicon_miss(misses, &file) {
        return None;
    }
    let lock = {
        let mut pending = pending_favicons().lock().ok()?;
        if pending.len() >= 36 && !pending.contains_key(&file) {
            return None;
        }
        pending
            .entry(file.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    };
    let _pending_entry = PendingFavicon {
        lock,
        file: file.clone(),
    };
    let guard_lock = _pending_entry.lock.clone();
    let _guard = guard_lock.lock_owned().await;
    if let Some(image) = cached_favicon(memory, &file) {
        return Some(image);
    }
    if cached_favicon_miss(misses, &file) {
        return None;
    }
    let _permit = acquire_favicon_work().await?;
    let on_disk = read_fallback_cache(&file);
    let fetched = if on_disk.as_ref().is_some_and(|(_, fresh)| *fresh) {
        None
    } else {
        download_favicon(domain).await
    };
    if let Some(image) = fetched.as_ref() {
        write_fallback_cache(&file, image);
        trim_image_cache(&dir.join("logos"));
    }
    let image = fetched.or_else(|| on_disk.map(|(image, _)| image));
    if let Some(image) = image.clone() {
        let bytes = image.bytes.len();
        if let Ok(mut memory) = memory.lock() {
            memory.set(file, image, bytes);
        }
    } else if let Ok(mut misses) = misses.lock() {
        misses.set(file, true, 1);
    }
    image
}

async fn resolve_with_registry(
    dir: &Path,
    domain: &str,
    index: Option<Arc<RegistryIndex>>,
    favicon_fallback: bool,
) -> (LogoStatus, Option<LogoImage>) {
    let cache_dir = dir.join("logos");
    let svg_file = cache_dir.join(format!("{domain}.svg"));
    if let Some((bytes, fresh)) = read_svg_cache(&svg_file)
        && fresh
    {
        return (
            LogoStatus::Found,
            Some(LogoImage {
                content_type: "image/svg+xml".into(),
                bytes,
            }),
        );
    }
    let stale_logo = || {
        read_svg_cache(&svg_file).map(|(bytes, _)| LogoImage {
            content_type: "image/svg+xml".into(),
            bytes,
        })
    };

    if known_missing_logo(dir, domain) {
        if let Some(image) = stale_logo() {
            return (LogoStatus::Found, Some(image));
        }
        if favicon_fallback && let Some(image) = favicon_image(dir, domain).await {
            return (LogoStatus::Found, Some(image));
        }
        return (LogoStatus::Missing, None);
    }

    let entry = index
        .as_deref()
        .and_then(|index| match_domain(index, domain));
    if let Some(entry) = entry.as_ref()
        && let Some(bytes) = download_icon(entry).await
    {
        write_atomic(&svg_file, &bytes);
        trim_image_cache(&cache_dir);
        return (
            LogoStatus::Found,
            Some(LogoImage {
                content_type: "image/svg+xml".into(),
                bytes,
            }),
        );
    }

    let bimi = crate::bimi::bimi_logo(domain).await;
    if let crate::bimi::BimiResult::Found(bytes) = bimi {
        write_atomic(&svg_file, &bytes);
        trim_image_cache(&cache_dir);
        return (
            LogoStatus::Found,
            Some(LogoImage {
                content_type: "image/svg+xml".into(),
                bytes,
            }),
        );
    }

    // A stale registry/BIMI SVG outranks the favicon service even when its
    // refresh just failed. The renderer-facing fallback is only used when no
    // curated or sender-published mark exists at all.
    if let Some(image) = stale_logo() {
        return (LogoStatus::Found, Some(image));
    }
    if favicon_fallback && let Some(image) = favicon_image(dir, domain).await {
        return (LogoStatus::Found, Some(image));
    }

    if index.is_none() || bimi == crate::bimi::BimiResult::Failed {
        return (LogoStatus::Failed, None);
    }
    if entry.is_none() {
        // Unknown domains are remembered briefly only after both the registry
        // answered and BIMI affirmatively produced no usable logo. Failed BIMI
        // lookups and registry icon download failures are retried.
        record_missing_logo(dir, domain);
        return (LogoStatus::Missing, None);
    }
    (LogoStatus::Failed, None)
}

type LogoOutcome = (LogoStatus, Option<LogoImage>);
type PendingLogoKey = (PathBuf, String);
type PendingLogos = Mutex<HashMap<PendingLogoKey, Arc<tokio::sync::OnceCell<LogoOutcome>>>>;

fn pending_logos() -> &'static PendingLogos {
    static PENDING: OnceLock<PendingLogos> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

static WAITING_LOGO_WORK: AtomicUsize = AtomicUsize::new(0);

fn logo_work() -> &'static tokio::sync::Semaphore {
    static WORK: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    WORK.get_or_init(|| tokio::sync::Semaphore::new(4))
}

async fn acquire_logo_work() -> Option<tokio::sync::SemaphorePermit<'static>> {
    let work = logo_work();
    if let Ok(permit) = work.try_acquire() {
        return Some(permit);
    }
    let waiting = WAITING_LOGO_WORK.fetch_add(1, Ordering::AcqRel) + 1;
    if waiting > 32 {
        WAITING_LOGO_WORK.fetch_sub(1, Ordering::AcqRel);
        return None;
    }
    let permit = work.acquire().await.ok();
    WAITING_LOGO_WORK.fetch_sub(1, Ordering::AcqRel);
    permit
}

async fn resolve_registry_logo(dir: &Path, domain: &str, favicon_fallback: bool) -> LogoOutcome {
    let key = (dir.to_path_buf(), domain.to_string());
    let (cell, owner) = {
        let Ok(mut pending) = pending_logos().lock() else {
            return (LogoStatus::Failed, None);
        };
        if let Some(cell) = pending.get(&key) {
            (cell.clone(), false)
        } else {
            if pending.len() >= 36 {
                return (LogoStatus::Failed, None);
            }
            let cell = Arc::new(tokio::sync::OnceCell::new());
            pending.insert(key.clone(), cell.clone());
            (cell, true)
        }
    };
    let outcome = cell
        .get_or_init(|| async {
            let Some(_permit) = acquire_logo_work().await else {
                return (LogoStatus::Failed, None);
            };
            let index = registry(dir).await;
            resolve_with_registry(dir, domain, index, favicon_fallback).await
        })
        .await
        .clone();
    if owner && let Ok(mut pending) = pending_logos().lock() {
        pending.remove(&key);
    }
    outcome
}

pub async fn resolve_logo(dir: &Path, value: &str) -> (LogoStatus, Option<LogoImage>) {
    let Some(domain) = normalize_domain(value) else {
        return (LogoStatus::Missing, None);
    };
    if is_free_mail(&domain) {
        return (LogoStatus::Missing, None);
    }
    resolve_registry_logo(dir, &domain, true).await
}

pub async fn sync_logos(dir: &Path, domains: &[String]) -> LogoSummary {
    let mut domains: Vec<String> = domains
        .iter()
        .filter_map(|value| normalize_domain(value))
        .filter(|domain| !is_free_mail(domain))
        .collect();
    domains.sort();
    domains.dedup();
    domains.truncate(SYNC_LIMIT);
    let mut summary = LogoSummary {
        total: domains.len(),
        ..LogoSummary::default()
    };
    let semaphore = Arc::new(tokio::sync::Semaphore::new(CONCURRENCY));
    let mut tasks = Vec::new();
    for domain in domains {
        let dir = dir.to_path_buf();
        let semaphore = Arc::clone(&semaphore);
        tasks.push(tokio::spawn(async move {
            let _permit = semaphore.acquire_owned().await.ok()?;
            Some(resolve_registry_logo(&dir, &domain, false).await.0)
        }));
    }
    for task in tasks {
        match task.await.ok().flatten() {
            Some(LogoStatus::Found) => summary.found += 1,
            Some(LogoStatus::Missing) => summary.missing += 1,
            Some(LogoStatus::Failed) | None => summary.failed += 1,
        }
    }
    summary
}

pub fn logo_domain_for_address(address: &str) -> Option<String> {
    let domain = normalize_domain(address)?;
    (!is_free_mail(&domain)).then_some(domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_base64_size_matches_reference_contract() {
        assert_eq!(canonical_base64_size("AAAA"), Some(3));
        assert_eq!(canonical_base64_size("AAA="), Some(2));
        assert_eq!(canonical_base64_size("AA=="), Some(1));
        assert_eq!(canonical_base64_size(""), Some(0));
        assert_eq!(canonical_base64_size("AAA"), None);
        assert_eq!(canonical_base64_size("AA=A"), None);
        assert_eq!(canonical_base64_size("AB=="), None);
        assert_eq!(canonical_base64_size("AAA-"), None);
    }

    #[test]
    fn registry_cache_freshness_uses_stored_fetch_time_not_file_mtime() {
        let root = std::env::temp_dir().join(format!(
            "emc2-logo-registry-test-{}",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("create test dir");
        let file = root.join("logo-registry.json");
        std::fs::write(
            &file,
            serde_json::json!({"fetchedAt": 0, "icons": []}).to_string(),
        )
        .expect("write registry");
        assert!(cached_registry(&file).is_none());
        let (_, fresh) = parse_cached_registry(&file).expect("stale registry remains readable");
        assert!(!fresh);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn byte_cache_refreshes_expires_and_evicts_by_bytes() {
        let mut cache = ByteCache::new(2, 3, Duration::from_secs(60));
        cache.set(PathBuf::from("a"), "aa".to_string(), 2);
        cache.set(PathBuf::from("b"), "b".to_string(), 1);
        assert_eq!(cache.get(Path::new("a")).as_deref(), Some("aa"));
        cache.set(PathBuf::from("c"), "c".to_string(), 1);
        assert!(cache.get(Path::new("b")).is_none());
        assert_eq!(cache.get(Path::new("a")).as_deref(), Some("aa"));
        assert_eq!(cache.get(Path::new("c")).as_deref(), Some("c"));
    }

    #[test]
    fn favicon_content_type_validation_matches_reference_contract() {
        assert!(valid_image_type("image/x-icon"));
        assert!(valid_image_type("image/vnd.microsoft.icon"));
        assert!(valid_image_type("image/svg+xml"));
        assert!(!valid_image_type("text/html"));
        assert!(!valid_image_type("image/"));
        assert!(!valid_image_type("image/x icon"));
        assert!(!valid_image_type("image/../x"));
    }

    #[test]
    fn domain_normalization_and_registrable_rules_match_reference_contract() {
        assert_eq!(
            normalize_domain("person@www.Mail.Example.COM.").as_deref(),
            Some("mail.example.com")
        );
        assert_eq!(normalize_domain("bad host"), None);
        assert!(is_free_mail("gmx.de"));
        assert_eq!(registrable_domain("mail.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(registrable_domain("mail.example.com"), "example.com");
    }

    #[test]
    fn registry_matching_prefers_host_then_registrable_then_brand_name() {
        let icons = vec![
            serde_json::json!({"slug":"example","title":"Example","aliases":[],"variants":["color"],"url":"https://example.com/"}),
            serde_json::json!({"slug":"other","title":"Other","aliases":[],"variants":["default"],"url":"https://other.com/"}),
        ];
        let index = build_index(&icons);
        assert_eq!(
            match_domain(&index, "mail.example.com")
                .expect("match")
                .slug,
            "example"
        );
        assert!(match_domain(&index, "gmail.com").is_none());
    }
}
