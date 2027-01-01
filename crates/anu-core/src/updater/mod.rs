//! Over-the-air (OTA) update checker, SHA-256 verifier, and atomic binary swapper.
//!
//! Fetches release metadata from GitHub Releases over HTTPS, verifies the
//! downloaded binary against a published SHA-256 checksum (`.sha256` asset or
//! `SHA256SUMS.txt`), stages it beside the running executable, and swaps it in
//! safely without invoking a shell.

use futures::StreamExt;
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::{Client, Url};
use serde::Deserialize;
use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use thiserror::Error;

/// Maximum accepted release binary size (150 MiB).
pub const MAX_UPDATE_BYTES: usize = 150 * 1024 * 1024;
/// Maximum accepted release checksum file size (1 MiB).
pub const MAX_CHECKSUM_BYTES: usize = 1024 * 1024;

const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "codeload.github.com",
];

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("invalid GitHub repository `{0}` (expected owner/repo)")]
    InvalidRepo(String),
    #[error("no update repository configured (set owner/repo in the Updates tab)")]
    MissingRepo,
    #[error("unsafe or disallowed update URL: {0}")]
    DisallowedUrl(String),
    #[error("invalid version string `{0}`")]
    InvalidVersion(String),
    #[error("no release asset found for this platform ({0})")]
    MissingAsset(String),
    #[error("release is missing a SHA-256 checksum file for {0}; refusing unverified install")]
    MissingChecksum(String),
    #[error("invalid SHA-256 checksum file for {0}")]
    InvalidChecksum(String),
    #[error("SHA-256 verification failed: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("download exceeded maximum allowed size ({0} bytes)")]
    TooLarge(usize),
    #[error("network error while checking/downloading update: {0}")]
    Network(String),
    #[error("GitHub API returned HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("could not parse GitHub release metadata: {0}")]
    Parse(String),
    #[error("failed to install update: {0}")]
    Io(String),
}

/// Strict semantic version (`major.minor.patch` with optional pre-release tag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, UpdateError> {
        let trimmed = raw.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        // Strip build metadata (+...)
        let core_and_pre = without_v.split('+').next().unwrap_or(without_v);
        let (core, pre) = match core_and_pre.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_owned())),
            Some((_, _)) => return Err(UpdateError::InvalidVersion(raw.to_owned())),
            None => (core_and_pre, None),
        };
        let mut parts = core.split('.');
        let major = parts
            .next()
            .and_then(|p| p.parse::<u64>().ok())
            .ok_or_else(|| UpdateError::InvalidVersion(raw.to_owned()))?;
        let minor = parts
            .next()
            .and_then(|p| p.parse::<u64>().ok())
            .ok_or_else(|| UpdateError::InvalidVersion(raw.to_owned()))?;
        let patch = parts
            .next()
            .and_then(|p| p.parse::<u64>().ok())
            .ok_or_else(|| UpdateError::InvalidVersion(raw.to_owned()))?;
        if parts.next().is_some() {
            return Err(UpdateError::InvalidVersion(raw.to_owned()));
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.pre {
            Some(pre) => write!(f, "{}.{}.{}-{pre}", self.major, self.minor, self.patch),
            None => write!(f, "{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (Some(_), None) => Ordering::Less, // pre-release < stable
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut ia = a.split('.');
    let mut ib = b.split('.');
    loop {
        match (ia.next(), ib.next()) {
            (Some(pa), Some(pb)) => {
                let ord = match (pa.parse::<u64>(), pb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => pa.cmp(pb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (None, None) => return Ordering::Equal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub tag_name: String,
    pub version: SemVer,
    pub notes: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksum_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate { current: String },
    UpdateAvailable(UpdateInfo),
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Compile-time GitHub repository slug (`owner/repo`), injected by release CI.
pub fn default_update_repo() -> Option<&'static str> {
    option_env!("ANU_GITHUB_REPO")
        .map(str::trim)
        .filter(|s| validate_repo_slug(s).is_ok())
}

/// Resolves the effective repo slug from user config or compile-time CI env.
pub fn resolve_update_repo(configured: Option<&str>) -> Option<String> {
    configured
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| default_update_repo().map(str::to_owned))
}

/// Strictly validates a GitHub `owner/repo` slug.
pub fn validate_repo_slug(raw: &str) -> Result<String, UpdateError> {
    let trimmed = raw.trim().trim_matches('/');
    let Some((owner, repo)) = trimmed.split_once('/') else {
        return Err(UpdateError::InvalidRepo(raw.to_owned()));
    };
    if repo.contains('/') || !is_safe_slug_part(owner) || !is_safe_slug_part(repo) {
        return Err(UpdateError::InvalidRepo(raw.to_owned()));
    }
    Ok(format!("{owner}/{repo}"))
}

fn is_safe_slug_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part.len() <= 100
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Validates that an update download URL uses HTTPS and points to GitHub hosts only.
pub fn validate_download_url(raw: &str) -> Result<Url, UpdateError> {
    let url = Url::parse(raw).map_err(|err| UpdateError::DisallowedUrl(err.to_string()))?;
    if url.scheme() != "https" {
        return Err(UpdateError::DisallowedUrl(format!(
            "expected https:// scheme, got {}://",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(UpdateError::DisallowedUrl(String::from(
            "URL must not include embedded credentials",
        )));
    }
    let host = url
        .host_str()
        .ok_or_else(|| UpdateError::DisallowedUrl(String::from("missing host")))?
        .to_ascii_lowercase();
    if host.parse::<IpAddr>().is_ok() {
        return Err(UpdateError::DisallowedUrl(String::from(
            "IP literal hosts are not allowed",
        )));
    }
    if !ALLOWED_DOWNLOAD_HOSTS.iter().any(|allowed| *allowed == host) {
        return Err(UpdateError::DisallowedUrl(format!(
            "host `{host}` is not an allowed GitHub release host"
        )));
    }
    Ok(url)
}

/// Expected GitHub Release binary filename for the current OS and architecture.
pub fn platform_asset_name() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "anu-windows-x86_64.exe"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "anu-windows-aarch64.exe"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "anu-linux-x86_64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "anu-linux-aarch64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "anu-macos-aarch64"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "anu-macos-x86_64"
    } else {
        "anu-unknown"
    }
}

/// Extracts the lowercase 64-character SHA-256 hex digest for `asset_name` from
/// either a single-hash `<asset>.sha256` file or a multi-line `SHA256SUMS.txt`.
pub fn parse_sha256_manifest(manifest: &str, asset_name: &str) -> Result<String, UpdateError> {
    let target = asset_name.trim().to_ascii_lowercase();
    let mut single_line_hash: Option<String> = None;
    let mut non_empty_lines = 0usize;

    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        non_empty_lines += 1;

        let mut tokens = line.split_whitespace();
        let Some(first) = tokens.next() else {
            continue;
        };
        let second = tokens.next();

        if is_valid_sha256_hex(first) {
            if let Some(name) = second {
                let cleaned = name.trim_start_matches('*').trim_start_matches("./");
                let cleaned_lower = cleaned.to_ascii_lowercase();
                if cleaned_lower == target || cleaned_lower.ends_with(&format!("/{target}")) {
                    return Ok(first.to_ascii_lowercase());
                }
            } else {
                single_line_hash = Some(first.to_ascii_lowercase());
            }
        }
    }

    if non_empty_lines == 1
        && let Some(hash) = single_line_hash
    {
        return Ok(hash);
    }

    Err(UpdateError::InvalidChecksum(asset_name.to_owned()))
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Checks GitHub Releases `latest` for a newer version than `current_version`.
pub async fn check_for_update(
    current_version: &str,
    repo: Option<&str>,
) -> Result<UpdateCheckResult, UpdateError> {
    let repo_raw = repo
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(UpdateError::MissingRepo)?;
    let slug = validate_repo_slug(repo_raw)?;
    let api_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let client = build_http_client(Duration::from_secs(15))?;
    let api_parsed = validate_download_url(&api_url)?;
    check_release_endpoint(&client, api_parsed, current_version, platform_asset_name(), true).await
}

async fn check_release_endpoint(
    client: &Client,
    url: Url,
    current_version: &str,
    expected_asset: &str,
    enforce_https_assets: bool,
) -> Result<UpdateCheckResult, UpdateError> {
    let current = SemVer::parse(current_version)?;
    let resp = client
        .get(url)
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, format!("Anu-Desktop/{current_version}"))
        .send()
        .await
        .map_err(|err| UpdateError::Network(err.to_string()))?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        return Err(UpdateError::Http {
            status: status.as_u16(),
            message: snippet,
        });
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .map_err(|err| UpdateError::Parse(err.to_string()))?;
    evaluate_release(release, &current, expected_asset, enforce_https_assets)
}

fn evaluate_release(
    release: GitHubRelease,
    current: &SemVer,
    expected_asset: &str,
    enforce_https_assets: bool,
) -> Result<UpdateCheckResult, UpdateError> {
    if release.draft || release.prerelease {
        return Ok(UpdateCheckResult::UpToDate {
            current: current.to_string(),
        });
    }

    let remote_version = SemVer::parse(&release.tag_name)?;
    if remote_version <= *current {
        return Ok(UpdateCheckResult::UpToDate {
            current: current.to_string(),
        });
    }

    let asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(expected_asset))
        .ok_or_else(|| UpdateError::MissingAsset(expected_asset.to_owned()))?;

    let per_asset_sha = format!("{expected_asset}.sha256");
    let checksum_asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&per_asset_sha))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        })
        .ok_or_else(|| UpdateError::MissingChecksum(expected_asset.to_owned()))?;

    if enforce_https_assets {
        validate_download_url(&asset.browser_download_url)?;
        validate_download_url(&checksum_asset.browser_download_url)?;
    }

    let notes = release
        .body
        .unwrap_or_default()
        .trim()
        .chars()
        .take(1200)
        .collect();

    Ok(UpdateCheckResult::UpdateAvailable(UpdateInfo {
        tag_name: release.tag_name,
        version: remote_version,
        notes,
        html_url: release.html_url,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        checksum_url: checksum_asset.browser_download_url.clone(),
    }))
}

/// Downloads the release asset and its checksum file over HTTPS, verifies the
/// SHA-256 digest, and atomically replaces the currently running executable.
pub async fn download_and_install_update(info: &UpdateInfo) -> Result<PathBuf, UpdateError> {
    let checksum_url = validate_download_url(&info.checksum_url)?;
    let asset_url = validate_download_url(&info.asset_url)?;
    let client = build_http_client(Duration::from_secs(120))?;

    let checksum_bytes = download_bounded(&client, checksum_url, MAX_CHECKSUM_BYTES).await?;
    let checksum_text = String::from_utf8(checksum_bytes)
        .map_err(|_| UpdateError::InvalidChecksum(info.asset_name.clone()))?;
    let expected_sha = parse_sha256_manifest(&checksum_text, &info.asset_name)?;

    let binary_bytes = download_bounded(&client, asset_url, MAX_UPDATE_BYTES).await?;
    verify_sha256(&binary_bytes, &expected_sha)?;

    let current_exe = std::env::current_exe().map_err(|err| UpdateError::Io(err.to_string()))?;
    install_update_bytes_at(&current_exe, &binary_bytes)?;
    Ok(current_exe)
}

fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), UpdateError> {
    let actual = sha256_hex(bytes);
    let expected = expected_hex.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(UpdateError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

async fn download_bounded(client: &Client, url: Url, max_bytes: usize) -> Result<Vec<u8>, UpdateError> {
    let resp = client
        .get(url)
        .header(USER_AGENT, "Anu-Desktop-Updater")
        .send()
        .await
        .map_err(|err| UpdateError::Network(err.to_string()))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(UpdateError::Http {
            status: status.as_u16(),
            message: String::from("asset download failed"),
        });
    }
    if let Some(len) = resp.content_length()
        && len as usize > max_bytes
    {
        return Err(UpdateError::TooLarge(max_bytes));
    }

    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let data = chunk.map_err(|err| UpdateError::Network(err.to_string()))?;
        if out.len().saturating_add(data.len()) > max_bytes {
            return Err(UpdateError::TooLarge(max_bytes));
        }
        out.extend_from_slice(&data);
    }
    Ok(out)
}

fn build_http_client(timeout: Duration) -> Result<Client, UpdateError> {
    Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.stop();
            }
            if validate_download_url(attempt.url().as_str()).is_ok() {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|err| UpdateError::Network(err.to_string()))
}

fn sibling_path(target_exe: &Path, suffix: &str) -> Result<PathBuf, UpdateError> {
    let name = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| UpdateError::Io(String::from("invalid executable path")))?;
    let parent = target_exe
        .parent()
        .ok_or_else(|| UpdateError::Io(String::from("executable has no parent directory")))?;
    Ok(parent.join(format!("{name}{suffix}")))
}

/// Stages `verified_bytes` next to `target_exe` and swaps it into place without
/// invoking a shell. On Windows, renames the running `.exe` to `.old` first and
/// rolls back if replacing fails.
pub fn install_update_bytes_at(target_exe: &Path, verified_bytes: &[u8]) -> Result<(), UpdateError> {
    let staged = sibling_path(target_exe, ".update.tmp")?;
    let write_res = (|| -> Result<(), UpdateError> {
        let mut file = fs::File::create(&staged)
            .map_err(|err| UpdateError::Io(format!("cannot write {}: {err}", staged.display())))?;
        file.write_all(verified_bytes)
            .map_err(|err| UpdateError::Io(err.to_string()))?;
        file.sync_all()
            .map_err(|err| UpdateError::Io(err.to_string()))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        if let Err(err) = fs::set_permissions(&staged, perms) {
            let _ = fs::remove_file(&staged);
            return Err(UpdateError::Io(format!(
                "cannot mark update executable: {err}"
            )));
        }
        if let Err(err) = fs::rename(&staged, target_exe) {
            let _ = fs::remove_file(&staged);
            return Err(UpdateError::Io(format!(
                "cannot replace {}: {err}",
                target_exe.display()
            )));
        }
        Ok(())
    }

    #[cfg(windows)]
    {
        let backup = sibling_path(target_exe, ".old")?;
        let _ = fs::remove_file(&backup);
        if target_exe.exists() {
            fs::rename(target_exe, &backup).map_err(|err| {
                let _ = fs::remove_file(&staged);
                UpdateError::Io(format!(
                    "cannot move current binary to backup {}: {err}",
                    backup.display()
                ))
            })?;
        }
        if let Err(err) = fs::rename(&staged, target_exe) {
            if backup.exists() {
                let _ = fs::rename(&backup, target_exe);
            }
            let _ = fs::remove_file(&staged);
            return Err(UpdateError::Io(format!(
                "cannot move update into {}: {err}",
                target_exe.display()
            )));
        }
        Ok(())
    }
}

/// Silently removes leftover `<exe>.old` backup created during a Windows swap.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe()
        && let Ok(backup) = sibling_path(&exe, ".old")
        && backup.exists()
    {
        let _ = fs::remove_file(backup);
    }
}

/// Starts a fresh copy of the current executable directly (no shell).
pub fn spawn_relaunch() -> Result<(), UpdateError> {
    let exe = std::env::current_exe().map_err(|err| UpdateError::Io(err.to_string()))?;
    Command::new(exe)
        .spawn()
        .map_err(|err| UpdateError::Io(format!("failed to relaunch app: {err}")))?;
    Ok(())
}

/// Compact pure-Rust FIPS 180-4 SHA-256 digest (returns lowercase 64-char hex).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        use fmt::Write;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::{
        GitHubAsset, GitHubRelease, SemVer, UpdateCheckResult, evaluate_release,
        install_update_bytes_at, parse_sha256_manifest, sha256_hex, validate_download_url,
        validate_repo_slug, verify_sha256,
    };
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn semver_ordering_handles_v_prefix_and_prerelease() {
        let v010 = SemVer::parse("0.1.0").unwrap();
        let v020_rc1 = SemVer::parse("v0.2.0-rc.1").unwrap();
        let v020_rc2 = SemVer::parse("v0.2.0-rc.2").unwrap();
        let v020 = SemVer::parse("v0.2.0").unwrap();
        let v100 = SemVer::parse("1.0.0+build.5").unwrap();

        assert!(v010 < v020_rc1);
        assert!(v020_rc1 < v020_rc2);
        assert!(v020_rc2 < v020);
        assert!(v020 < v100);
        assert!(SemVer::parse("0.1").is_err());
        assert!(SemVer::parse("v1.2.3-").is_err());
    }

    #[test]
    fn validates_repo_slug_strictly() {
        assert_eq!(validate_repo_slug("octocat/hello-world").unwrap(), "octocat/hello-world");
        assert!(validate_repo_slug("https://github.com/octocat/hello-world").is_err());
        assert!(validate_repo_slug("octocat/../evil").is_err());
        assert!(validate_repo_slug("octocat/repo/extra").is_err());
        assert!(validate_repo_slug("onlyone").is_err());
        assert!(validate_repo_slug("owner/repo?foo=bar").is_err());
    }

    #[test]
    fn validates_download_urls_https_and_github_hosts_only() {
        assert!(
            validate_download_url(
                "https://github.com/octo/anu/releases/download/v0.2.0/anu-windows-x86_64.exe"
            )
            .is_ok()
        );
        assert!(
            validate_download_url("https://objects.githubusercontent.com/some/blob").is_ok()
        );
        assert!(validate_download_url("http://github.com/octo/anu/file").is_err());
        assert!(validate_download_url("https://127.0.0.1/anu.exe").is_err());
        assert!(validate_download_url("https://evil.example.com/anu.exe").is_err());
        assert!(validate_download_url("https://user:pass@github.com/octo/anu").is_err());
    }

    #[test]
    fn parses_single_and_multi_line_sha256_manifests() {
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            parse_sha256_manifest(&format!("{digest}\n"), "anu-linux-x86_64").unwrap(),
            digest
        );
        let sums = format!(
            "0000000000000000000000000000000000000000000000000000000000000000  anu-macos-aarch64\n\
             {digest} *anu-windows-x86_64.exe\n"
        );
        assert_eq!(
            parse_sha256_manifest(&sums, "anu-windows-x86_64.exe").unwrap(),
            digest
        );
        assert!(parse_sha256_manifest(&sums, "anu-linux-x86_64").is_err());
    }

    #[test]
    fn evaluate_release_requires_newer_version_and_checksum_asset() {
        let current = SemVer::parse("0.1.0").unwrap();
        let release = GitHubRelease {
            tag_name: String::from("v0.2.0"),
            body: Some(String::from("New features")),
            html_url: String::from("https://github.com/octo/anu/releases/tag/v0.2.0"),
            draft: false,
            prerelease: false,
            assets: vec![
                GitHubAsset {
                    name: String::from("anu-linux-x86_64"),
                    browser_download_url: String::from(
                        "https://github.com/octo/anu/releases/download/v0.2.0/anu-linux-x86_64",
                    ),
                    size: 1234,
                },
                GitHubAsset {
                    name: String::from("SHA256SUMS.txt"),
                    browser_download_url: String::from(
                        "https://github.com/octo/anu/releases/download/v0.2.0/SHA256SUMS.txt",
                    ),
                    size: 90,
                },
            ],
        };
        match evaluate_release(release, &current, "anu-linux-x86_64", true).unwrap() {
            UpdateCheckResult::UpdateAvailable(info) => {
                assert_eq!(info.version, SemVer::parse("0.2.0").unwrap());
                assert_eq!(info.asset_name, "anu-linux-x86_64");
            }
            UpdateCheckResult::UpToDate { .. } => panic!("expected update available"),
        }
    }

    #[test]
    fn verify_sha256_rejects_tampered_bytes() {
        let expected = sha256_hex(b"good binary");
        assert!(verify_sha256(b"good binary", &expected).is_ok());
        assert!(verify_sha256(b"tampered binary", &expected).is_err());
    }

    #[test]
    fn install_update_bytes_atomically_replaces_target() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("anu-updater-test-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("anu-bin");
        fs::write(&target, b"old").unwrap();

        install_update_bytes_at(&target, b"new-verified-binary").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-verified-binary");
        assert!(!dir.join("anu-bin.update.tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
