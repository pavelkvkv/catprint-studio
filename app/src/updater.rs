//! GitHub Releases auto-update: version comparison, release lookup, package
//! download with SHA-256 verification, privileged installation and restart.
//!
//! Only the release marked `latest` by the project's own GitHub repository is
//! considered. The `.deb` is verified against the `.sha256` asset published
//! next to it before `pkexec apt-get install` is allowed to touch the system.

use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/pavelkvkv/catprint-studio/releases/latest";
pub const RELEASES_HTML_URL: &str = "https://github.com/pavelkvkv/catprint-studio/releases";
pub const DEFAULT_INTERVAL_DAYS: u64 = 7;

const MAX_RELEASE_JSON_BYTES: u64 = 512 * 1024;
const MAX_SHA_BYTES: u64 = 4096;
const MAX_DEB_BYTES: u64 = 256 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// `MAJOR.MINOR.PATCH+BUILD` parsed from a release tag such as `v0.5.0+12`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub build: u64,
}

impl ReleaseVersion {
    /// Parses `vX.Y.Z+N`, `X.Y.Z+N` or `X.Y.Z` (build defaults to 0).
    /// Pre-release tags (`-rc1`) and malformed strings are rejected.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text
            .strip_prefix('v')
            .or_else(|| text.strip_prefix('V'))
            .unwrap_or(text);
        if text.is_empty() || text.contains('-') {
            return None;
        }
        let (core, build) = match text.split_once('+') {
            Some((core, build)) => (core, Some(build)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = parse_u64(parts.next()?)?;
        let minor = parse_u64(parts.next()?)?;
        let patch = parse_u64(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let build = match build {
            Some(build) => parse_u64(build)?,
            None => 0,
        };
        Some(Self {
            major,
            minor,
            patch,
            build,
        })
    }

    /// `v0.5.0+11`, as shown to the user next to release tags.
    pub fn display_tag(&self) -> String {
        format!(
            "v{}.{}.{}+{}",
            self.major, self.minor, self.patch, self.build
        )
    }

    /// `0.5.0+11`, matching the embedded build number.
    pub fn display_version(&self) -> String {
        format!(
            "{}.{}.{}+{}",
            self.major, self.minor, self.patch, self.build
        )
    }
}

fn parse_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Version of the running binary (`CARGO_PKG_VERSION` + `BUILD_NUMBER`).
pub fn current_version() -> ReleaseVersion {
    let mut version = ReleaseVersion::parse(env!("CARGO_PKG_VERSION")).unwrap_or(ReleaseVersion {
        major: 0,
        minor: 0,
        patch: 0,
        build: 0,
    });
    version.build = option_env!("CATPRINT_BUILD_NUMBER")
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    version
}

fn user_agent() -> String {
    format!("catprint-studio/{}", current_version().display_version())
}

/// Debian architecture name for the running binary.
pub fn deb_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "armhf",
        "x86" => "i386",
        other => other,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: ReleaseVersion,
    pub tag: String,
    pub html_url: String,
    pub notes: String,
    pub deb: ReleaseAsset,
    pub sha256: ReleaseAsset,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
}

/// Checks GitHub for a newer release than `current`.
///
/// Returns `Ok(None)` when the latest release is not newer (or the repository
/// has no published release yet) and `Err` on network/protocol failures.
pub fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    check_for_update_from(RELEASES_API_URL, current_version(), deb_arch())
}

pub(crate) fn check_for_update_from(
    url: &str,
    current: ReleaseVersion,
    arch: &str,
) -> Result<Option<UpdateInfo>, String> {
    let response = ureq::AgentBuilder::new()
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(CHECK_TIMEOUT)
        .timeout_write(CHECK_TIMEOUT)
        .build()
        .get(url)
        .set("User-Agent", &user_agent())
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call();
    let response = match response {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(ureq::Error::Status(code, _)) => {
            return Err(format!("GitHub API вернул ошибку HTTP {code}"));
        }
        Err(other) => return Err(format!("не удалось связаться с GitHub: {other}")),
    };
    let mut body = String::new();
    response
        .into_reader()
        .take(MAX_RELEASE_JSON_BYTES + 1)
        .read_to_string(&mut body)
        .map_err(|err| format!("ошибка чтения ответа GitHub: {err}"))?;
    if body.len() as u64 > MAX_RELEASE_JSON_BYTES {
        return Err("ответ GitHub слишком большой".into());
    }
    parse_release(&body, current, arch)
}

pub(crate) fn parse_release(
    json: &str,
    current: ReleaseVersion,
    arch: &str,
) -> Result<Option<UpdateInfo>, String> {
    let release: GitHubRelease =
        serde_json::from_str(json).map_err(|err| format!("некорректный ответ GitHub: {err}"))?;
    if release.draft || release.prerelease {
        return Err("GitHub вернул черновик или предрелиз вместо стабильного релиза".into());
    }
    let version = ReleaseVersion::parse(&release.tag_name)
        .ok_or_else(|| format!("не удалось разобрать тег релиза «{}»", release.tag_name))?;
    if version <= current {
        return Ok(None);
    }

    let suffix = format!("_{arch}.deb");
    let deb = release
        .assets
        .iter()
        .find(|asset| asset.name.ends_with(&suffix) && safe_asset_filename(&asset.name).is_ok())
        .ok_or_else(|| {
            format!(
                "в релизе {} нет пакета для архитектуры {arch}",
                release.tag_name
            )
        })?;
    let sha_name = format!("{}.sha256", deb.name);
    let sha = release
        .assets
        .iter()
        .find(|asset| asset.name == sha_name)
        .ok_or_else(|| format!("в релизе {} нет файла {sha_name}", release.tag_name))?;
    validate_download_url(&deb.browser_download_url)?;
    validate_download_url(&sha.browser_download_url)?;

    let html_url = if release.html_url.starts_with("https://github.com/") {
        release.html_url
    } else {
        format!("{RELEASES_HTML_URL}/tag/{}", release.tag_name)
    };
    Ok(Some(UpdateInfo {
        version,
        tag: release.tag_name,
        html_url,
        notes: release.body.unwrap_or_default().trim().to_string(),
        deb: ReleaseAsset {
            name: deb.name.clone(),
            url: deb.browser_download_url.clone(),
            size: deb.size,
        },
        sha256: ReleaseAsset {
            name: sha.name.clone(),
            url: sha.browser_download_url.clone(),
            size: sha.size,
        },
    }))
}

/// Accepts only HTTPS GitHub release download URLs, so a hijacked or
/// malformed API response cannot redirect the updater elsewhere.
fn validate_download_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("ссылка на пакет должна использовать HTTPS: {url}"))?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.contains('@') || authority.contains(':') {
        return Err(format!(
            "ссылка на пакет содержит недопустимый адрес: {authority}"
        ));
    }
    const ALLOWED_HOSTS: [&str; 3] = [
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
    ];
    let host = authority.to_ascii_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(format!(
            "ссылка на пакет ведёт на неожиданный хост: {authority}"
        ));
    }
    if path.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("некорректная ссылка на пакет: {url}"));
    }
    Ok(())
}

fn safe_asset_filename(name: &str) -> Result<String, DownloadError> {
    let ok = !name.is_empty()
        && name.len() < 200
        && name.ends_with(".deb")
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'));
    if ok {
        Ok(name.to_string())
    } else {
        Err(DownloadError::Failed(format!(
            "недопустимое имя файла пакета: {name}"
        )))
    }
}

/// Parses the SHA-256 hex digest from a `.sha256` asset (`hash` or
/// `hash  filename`).
pub fn parse_sha256(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    Cancelled,
    Failed(String),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DownloadError::Cancelled => f.write_str("загрузка отменена"),
            DownloadError::Failed(message) => f.write_str(message),
        }
    }
}

fn describe_ureq_error(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        other => other.to_string(),
    }
}

fn fetch_small_text(url: &str) -> Result<String, DownloadError> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(CHECK_TIMEOUT)
        .timeout_write(CHECK_TIMEOUT)
        .build();
    let response = agent
        .get(url)
        .set("User-Agent", &user_agent())
        .call()
        .map_err(|err| {
            DownloadError::Failed(format!(
                "не удалось скачать контрольную сумму: {}",
                describe_ureq_error(err)
            ))
        })?;
    let mut text = String::new();
    response
        .into_reader()
        .take(MAX_SHA_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|err| DownloadError::Failed(format!("ошибка чтения контрольной суммы: {err}")))?;
    if text.len() as u64 > MAX_SHA_BYTES {
        return Err(DownloadError::Failed(
            "файл контрольной суммы слишком большой".into(),
        ));
    }
    Ok(text)
}

/// A verified `.deb` on disk. The digest is kept so installation re-checks
/// the file immediately before invoking `pkexec`, even when a retry reuses a
/// package downloaded minutes or days earlier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadedPackage {
    pub path: PathBuf,
    pub sha256: String,
}

/// Downloads the `.deb` for `info` into `dest_dir`, verifies its SHA-256
/// against the release's `.sha256` asset and atomically renames it into
/// place. `cancel` is checked between chunks; a cancelled or failed download
/// leaves no partial file behind.
pub fn download_update(
    info: &UpdateInfo,
    dest_dir: &Path,
    cancel: Arc<AtomicBool>,
) -> Result<DownloadedPackage, DownloadError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    let filename = safe_asset_filename(&info.deb.name)?;
    let sha_text = fetch_small_text(&info.sha256.url)?;
    let expected = parse_sha256(&sha_text).ok_or_else(|| {
        DownloadError::Failed("файл контрольной суммы имеет неверный формат".into())
    })?;
    fs::create_dir_all(dest_dir).map_err(|err| {
        DownloadError::Failed(format!("не удалось создать каталог загрузок: {err}"))
    })?;
    prune_updates_dir(dest_dir);
    let part_path = dest_dir.join(format!(".{filename}.part"));
    let final_path = dest_dir.join(&filename);

    let result = (|| -> Result<(), DownloadError> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(CONNECT_TIMEOUT)
            .timeout_read(DOWNLOAD_READ_TIMEOUT)
            .timeout_write(DOWNLOAD_READ_TIMEOUT)
            .build();
        let response = agent
            .get(&info.deb.url)
            .set("User-Agent", &user_agent())
            .set("Accept", "application/octet-stream")
            .call()
            .map_err(|err| {
                DownloadError::Failed(format!(
                    "не удалось скачать пакет: {}",
                    describe_ureq_error(err)
                ))
            })?;
        if let Some(length) = response
            .header("Content-Length")
            .and_then(|value| value.trim().parse::<u64>().ok())
        {
            if length > MAX_DEB_BYTES {
                return Err(DownloadError::Failed(format!(
                    "пакет слишком большой ({} байт)",
                    length
                )));
            }
        }
        let mut reader = response.into_reader();
        let mut file = fs::File::create(&part_path).map_err(|err| {
            DownloadError::Failed(format!("не удалось создать файл пакета: {err}"))
        })?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(DownloadError::Cancelled);
            }
            let read = reader
                .read(&mut buffer)
                .map_err(|err| DownloadError::Failed(format!("ошибка загрузки пакета: {err}")))?;
            if read == 0 {
                break;
            }
            total = total.saturating_add(read as u64);
            if total > MAX_DEB_BYTES {
                return Err(DownloadError::Failed(
                    "пакет превышает допустимый размер".into(),
                ));
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])
                .map_err(|err| DownloadError::Failed(format!("ошибка записи пакета: {err}")))?;
        }
        file.flush()
            .map_err(|err| DownloadError::Failed(format!("ошибка записи пакета: {err}")))?;
        if total == 0 {
            return Err(DownloadError::Failed("скачанный пакет пуст".into()));
        }
        let actual = format!("{:x}", hasher.finalize());
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(DownloadError::Failed(
                "контрольная сумма SHA-256 пакета не совпадает".into(),
            ));
        }
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(DownloadError::Failed(format!(
            "не удалось сохранить пакет: {err}"
        )));
    }
    // A cancellation that raced with the final chunk must not install.
    if cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&final_path);
        return Err(DownloadError::Cancelled);
    }
    Ok(DownloadedPackage {
        path: final_path,
        sha256: expected,
    })
}

/// Removes packages left by earlier attempts; only `.deb`/`.part` files in
/// the app's own `updates` directory are touched.
fn prune_updates_dir(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".deb") || name.ends_with(".part") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn find_program(name: &str) -> Option<PathBuf> {
    for dir in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        let candidate = Path::new(dir).join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn last_lines(text: &str, max: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let start = lines.len().saturating_sub(max);
    lines[start..].join(" | ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(max_chars).collect();
    truncated.push('…');
    truncated
}

/// Recomputes the SHA-256 of a file on disk and compares it with the digest
/// published in the release.
pub fn verify_sha256_file(path: &Path, expected_sha256: &str) -> Result<(), String> {
    let mut file = fs::File::open(path)
        .map_err(|err| format!("не удалось открыть пакет {}: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("ошибка чтения пакета {}: {err}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        Ok(())
    } else {
        Err("контрольная сумма SHA-256 пакета изменилась перед установкой".into())
    }
}

/// Installs `deb_path` through `pkexec` (graphical polkit password prompt).
/// The file is re-verified against `expected_sha256` first, then `apt-get
/// install -y` resolves dependencies; apt only receives a canonical absolute
/// path, never a shell string.
pub fn install_deb(deb_path: &Path, expected_sha256: &str) -> Result<(), String> {
    if !deb_path.is_file() {
        return Err(format!("пакет не найден: {}", deb_path.display()));
    }
    let abs_path = fs::canonicalize(deb_path).map_err(|err| {
        format!(
            "не удалось определить путь пакета {}: {err}",
            deb_path.display()
        )
    })?;
    verify_sha256_file(&abs_path, expected_sha256)?;
    let apt_get = find_program("apt-get")
        .ok_or_else(|| "не найден apt-get — установите пакет вручную".to_string())?;
    let pkexec = find_program("pkexec").unwrap_or_else(|| PathBuf::from("pkexec"));
    let output = Command::new(&pkexec)
        .arg(&apt_get)
        .arg("install")
        .arg("-y")
        .arg("--allow-downgrades")
        .arg(&abs_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                "pkexec не найден — установите polkit или пакет вручную".to_string()
            } else {
                format!("не удалось запустить pkexec: {err}")
            }
        })?;
    if output.status.success() {
        return Ok(());
    }
    let code = output.status.code().unwrap_or(-1);
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let tail = truncate_chars(&last_lines(&combined, 3), 300);
    let detail = if tail.is_empty() {
        String::new()
    } else {
        format!(": {tail}")
    };
    match code {
        126 => Err(format!(
            "установка отменена или запрещена polkit (pkexec, код 126){detail}"
        )),
        127 => Err(format!(
            "pkexec не смог запустить apt-get (код 127){detail}"
        )),
        _ if tail.is_empty() => Err(format!("apt-get завершился с кодом {code}")),
        _ => Err(format!("apt-get завершился с кодом {code}: {tail}")),
    }
}

/// Path of the binary to launch after a successful update.
///
/// The package always installs to `/usr/bin/catprint-studio`; the running
/// inode may have been replaced, in which case `/proc/self/exe` reports the
/// old path with a ` (deleted)` suffix.
pub fn restart_program() -> PathBuf {
    let installed = PathBuf::from("/usr/bin/catprint-studio");
    if installed.is_file() {
        return installed;
    }
    match std::env::current_exe() {
        Ok(exe) => {
            let text = exe.to_string_lossy();
            if let Some(stripped) = text.strip_suffix(" (deleted)") {
                PathBuf::from(stripped)
            } else {
                exe
            }
        }
        Err(_) => PathBuf::from("catprint-studio"),
    }
}

/// Launches the freshly installed binary with `args` (the open project file,
/// if any). The caller then asks the current window to close.
pub fn spawn_restarted(args: &[String]) -> Result<(), String> {
    let program = restart_program();
    Command::new(&program)
        .args(args)
        .stdin(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("не удалось запустить {}: {err}", program.display()))
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Whether an automatic check is due: enabled, and never checked before or
/// at least `interval_days` (minimum 1) since the last check.
pub fn check_due(
    auto_check: bool,
    last_check_unix: Option<u64>,
    now_unix: u64,
    interval_days: u64,
) -> bool {
    if !auto_check {
        return false;
    }
    let interval = interval_days.max(1).saturating_mul(86_400);
    match last_check_unix {
        None => true,
        // A timestamp in the future means the clock was moved backwards;
        // treat it as stale instead of suppressing updates indefinitely.
        Some(last) if last > now_unix => true,
        Some(last) => now_unix.saturating_sub(last) >= interval,
    }
}

/// Short human-readable time since the last check.
pub fn format_last_check(last_check_unix: Option<u64>, now_unix: u64) -> String {
    let Some(last) = last_check_unix else {
        return "ещё не проверялось".into();
    };
    let ago = now_unix.saturating_sub(last);
    if ago < 60 {
        "только что".into()
    } else if ago < 3_600 {
        format!("{} мин назад", ago / 60)
    } else if ago < 86_400 {
        format!("{} ч назад", ago / 3_600)
    } else {
        format!("{} дн назад", ago / 86_400)
    }
}

pub fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    let value = bytes as f64;
    if value >= MIB {
        format!("{:.1} МБ", value / MIB)
    } else if value >= KIB {
        format!("{:.0} КБ", value / KIB)
    } else {
        format!("{bytes} Б")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn release_json(tag: &str, assets: &[(&str, &str)]) -> String {
        let assets: Vec<serde_json::Value> = assets
            .iter()
            .map(|(name, url)| {
                serde_json::json!({
                    "name": name,
                    "browser_download_url": url,
                    "size": 1024,
                })
            })
            .collect();
        serde_json::json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/pavelkvkv/catprint-studio/releases/tag/{tag}"),
            "body": "Исправления",
            "draft": false,
            "prerelease": false,
            "assets": assets,
        })
        .to_string()
    }

    struct MockResponse {
        status: &'static str,
        body: Vec<u8>,
    }

    fn mock_server(responses: Vec<MockResponse>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf);
                let header = format!(
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                    response.status,
                    response.body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&response.body);
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), handle)
    }

    fn update_info(base: &str, body: &[u8]) -> UpdateInfo {
        let deb_name = "catprint-studio_0.6.0-12_amd64.deb";
        UpdateInfo {
            version: ReleaseVersion::parse("v0.6.0+12").unwrap(),
            tag: "v0.6.0+12".into(),
            html_url: "https://github.com/pavelkvkv/catprint-studio/releases/tag/v0.6.0+12".into(),
            notes: "Что нового".into(),
            deb: ReleaseAsset {
                name: deb_name.into(),
                url: format!("{base}/{deb_name}"),
                size: Some(body.len() as u64),
            },
            sha256: ReleaseAsset {
                name: format!("{deb_name}.sha256"),
                url: format!("{base}/{deb_name}.sha256"),
                size: Some(65),
            },
        }
    }

    #[test]
    fn version_parsing_orders_semver_then_build_number() {
        let a = ReleaseVersion::parse("v0.5.0+11").unwrap();
        let b = ReleaseVersion::parse("0.5.0+12").unwrap();
        let c = ReleaseVersion::parse("v0.5.1+0").unwrap();
        let d = ReleaseVersion::parse("v0.10.0").unwrap();
        assert_eq!(a.display_tag(), "v0.5.0+11");
        assert!(a < b && b < c && c < d);
        assert_eq!(d.build, 0);
        assert_eq!(ReleaseVersion::parse("1.2.3+0").unwrap().build, 0);
        for bad in [
            "",
            "v",
            "0.5",
            "0.5.0.1",
            "0.5.0+",
            "0.5.0+-1",
            "0.5.0+1+2",
            "v0.5.0-rc1",
            "nightly",
            "0.5.x+1",
        ] {
            assert!(ReleaseVersion::parse(bad).is_none(), "must reject {bad:?}");
        }
    }

    #[test]
    fn current_version_embeds_the_build_number() {
        let current = current_version();
        assert_eq!(
            current.display_version(),
            format!(
                "{}+{}",
                env!("CARGO_PKG_VERSION"),
                env!("CATPRINT_BUILD_NUMBER")
            )
        );
    }

    #[test]
    fn release_parser_picks_matching_deb_and_checksum() {
        let json = release_json(
            "v0.6.0+12",
            &[
                (
                    "catprint-studio_0.6.0-12_arm64.deb",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_arm64.deb",
                ),
                (
                    "catprint-studio_0.6.0-12_amd64.deb",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb",
                ),
                (
                    "catprint-studio_0.6.0-12_amd64.deb.sha256",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb.sha256",
                ),
            ],
        );
        let current = ReleaseVersion::parse("v0.5.0+11").unwrap();
        let info = parse_release(&json, current, "amd64").unwrap().unwrap();
        assert_eq!(info.version, ReleaseVersion::parse("v0.6.0+12").unwrap());
        assert_eq!(info.tag, "v0.6.0+12");
        assert_eq!(info.deb.name, "catprint-studio_0.6.0-12_amd64.deb");
        assert_eq!(
            info.sha256.name,
            "catprint-studio_0.6.0-12_amd64.deb.sha256"
        );
        assert_eq!(info.notes, "Исправления");

        // Equal or older releases are not updates.
        assert!(parse_release(&json, info.version, "amd64")
            .unwrap()
            .is_none());
        assert!(
            parse_release(&json, ReleaseVersion::parse("v0.7.0+0").unwrap(), "amd64")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn release_parser_rejects_missing_or_unsafe_assets() {
        let current = ReleaseVersion::parse("v0.5.0+11").unwrap();
        let no_asset = release_json(
            "v0.6.0+12",
            &[(
                "catprint-studio_0.6.0-12_amd64.deb",
                "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb",
            )],
        );
        let err = parse_release(&no_asset, current, "amd64").unwrap_err();
        assert!(err.contains("sha256"), "{err}");

        let no_arch = release_json(
            "v0.6.0+12",
            &[(
                "catprint-studio_0.6.0-12_arm64.deb",
                "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_arm64.deb",
            )],
        );
        assert!(parse_release(&no_arch, current, "amd64").is_err());

        let evil_host = release_json(
            "v0.6.0+12",
            &[
                (
                    "catprint-studio_0.6.0-12_amd64.deb",
                    "https://evil.example/catprint-studio_0.6.0-12_amd64.deb",
                ),
                (
                    "catprint-studio_0.6.0-12_amd64.deb.sha256",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb.sha256",
                ),
            ],
        );
        assert!(parse_release(&evil_host, current, "amd64").is_err());

        let http = release_json(
            "v0.6.0+12",
            &[
                (
                    "catprint-studio_0.6.0-12_amd64.deb",
                    "http://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb",
                ),
                (
                    "catprint-studio_0.6.0-12_amd64.deb.sha256",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb.sha256",
                ),
            ],
        );
        assert!(parse_release(&http, current, "amd64").is_err());
    }

    #[test]
    fn download_url_must_be_https_github_without_userinfo() {
        assert!(validate_download_url(
            "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/pkg.deb"
        )
        .is_ok());
        assert!(validate_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/1/2"
        )
        .is_ok());
        for bad in [
            "https://github.com@evil.example/pkg.deb",
            "https://github.com:443/pkg.deb",
            "https://evil.example/pkg.deb",
            "https://github.com/",
            "https://github.com/pkg with space.deb",
            "http://github.com/pkg.deb",
            "file:///tmp/pkg.deb",
        ] {
            assert!(validate_download_url(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn checksum_and_filename_validation() {
        let digest = "a".repeat(64);
        assert_eq!(parse_sha256(&digest), Some(digest.clone()));
        assert_eq!(
            parse_sha256(&format!("{digest}  catprint-studio_0.5.0-1_amd64.deb\n")),
            Some(digest.clone())
        );
        assert_eq!(parse_sha256(&digest.to_uppercase()), Some(digest));
        assert!(parse_sha256("xyz").is_none());
        assert!(parse_sha256(&"a".repeat(63)).is_none());

        assert_eq!(
            safe_asset_filename("catprint-studio_0.6.0-12_amd64.deb").unwrap(),
            "catprint-studio_0.6.0-12_amd64.deb"
        );
        for bad in [
            "../pkg.deb",
            "dir/pkg.deb",
            "pkg.deb/..",
            ".hidden.deb",
            "pkg.zip",
            "",
        ] {
            assert!(safe_asset_filename(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn check_schedule_respects_interval_and_toggle() {
        let day = 86_400;
        let now = 2_000_000_000;
        assert!(check_due(true, None, now, 7));
        assert!(!check_due(false, None, now, 7));
        assert!(check_due(true, Some(now - 7 * day), now, 7));
        assert!(!check_due(true, Some(now - 7 * day + 1), now, 7));
        assert!(!check_due(true, Some(now - 6 * day), now, 7));
        assert!(check_due(true, Some(now - day), now, 1));
        // A zero interval still checks daily at most.
        assert!(!check_due(true, Some(now - 3600), now, 0));
        // A clock moved backwards must not lock updates out forever; the
        // next check rewrites the timestamp to the current time.
        assert!(check_due(true, Some(now + day), now, 7));
    }

    #[test]
    fn last_check_formatting() {
        let now = 10 * 86_400;
        assert_eq!(format_last_check(None, now), "ещё не проверялось");
        assert_eq!(format_last_check(Some(now - 5), now), "только что");
        assert_eq!(format_last_check(Some(now - 120), now), "2 мин назад");
        assert_eq!(format_last_check(Some(now - 7_200), now), "2 ч назад");
        assert_eq!(format_last_check(Some(now - 3 * 86_400), now), "3 дн назад");
        assert_eq!(format_size(512), "512 Б");
        assert_eq!(format_size(2048), "2 КБ");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 МБ");
    }

    #[test]
    fn check_returns_update_from_mock_api_and_handles_up_to_date() {
        let json = release_json(
            "v0.6.0+12",
            &[
                (
                    "catprint-studio_0.6.0-12_amd64.deb",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb",
                ),
                (
                    "catprint-studio_0.6.0-12_amd64.deb.sha256",
                    "https://github.com/pavelkvkv/catprint-studio/releases/download/v0.6.0+12/catprint-studio_0.6.0-12_amd64.deb.sha256",
                ),
            ],
        );
        let (base, server) = mock_server(vec![MockResponse {
            status: "200 OK",
            body: json.clone().into_bytes(),
        }]);
        let current = ReleaseVersion::parse("v0.5.0+11").unwrap();
        let info = check_for_update_from(&format!("{base}/latest"), current, "amd64")
            .unwrap()
            .unwrap();
        assert_eq!(info.version, ReleaseVersion::parse("v0.6.0+12").unwrap());
        server.join().unwrap();

        let (base, server) = mock_server(vec![MockResponse {
            status: "200 OK",
            body: json.into_bytes(),
        }]);
        let current = ReleaseVersion::parse("v0.6.0+12").unwrap();
        assert!(
            check_for_update_from(&format!("{base}/latest"), current, "amd64")
                .unwrap()
                .is_none()
        );
        server.join().unwrap();

        let (base, server) = mock_server(vec![MockResponse {
            status: "404 Not Found",
            body: b"{\"message\":\"Not Found\"}".to_vec(),
        }]);
        assert!(
            check_for_update_from(&format!("{base}/latest"), current, "amd64")
                .unwrap()
                .is_none()
        );
        server.join().unwrap();
    }

    #[test]
    fn download_verifies_sha256_and_rejects_corruption() {
        let body = b"fake debian package bytes".to_vec();
        let digest = format!("{:x}", Sha256::digest(&body));
        let dir = tempfile::tempdir().unwrap();

        let (base, server) = mock_server(vec![
            MockResponse {
                status: "200 OK",
                body: format!("{digest}  catprint-studio_0.6.0-12_amd64.deb\n").into_bytes(),
            },
            MockResponse {
                status: "200 OK",
                body: body.clone(),
            },
        ]);
        let info = update_info(&base, &body);
        let cancel = Arc::new(AtomicBool::new(false));
        let package = download_update(&info, &dir.path().join("updates"), cancel).unwrap();
        assert_eq!(fs::read(&package.path).unwrap(), body);
        assert_eq!(package.sha256, digest);
        assert_eq!(
            package.path.file_name().unwrap(),
            "catprint-studio_0.6.0-12_amd64.deb"
        );
        server.join().unwrap();

        // Corrupted package must be rejected and leave no files behind.
        let bad_dir = dir.path().join("bad");
        let (base, server) = mock_server(vec![
            MockResponse {
                status: "200 OK",
                body: format!("{digest}  catprint-studio_0.6.0-12_amd64.deb\n").into_bytes(),
            },
            MockResponse {
                status: "200 OK",
                body: b"tampered".to_vec(),
            },
        ]);
        let info = update_info(&base, &body);
        let err = download_update(&info, &bad_dir, Arc::new(AtomicBool::new(false))).unwrap_err();
        assert!(matches!(err, DownloadError::Failed(ref m) if m.contains("SHA-256")));

        let leftovers: Vec<_> = fs::read_dir(&bad_dir).unwrap().flatten().collect();
        assert!(leftovers.is_empty(), "no partial file may remain");
        server.join().unwrap();
    }

    #[test]
    fn cancelled_download_stops_before_network() {
        let dir = tempfile::tempdir().unwrap();
        let body = b"whatever";
        let info = update_info("http://127.0.0.1:1", body);
        let cancel = Arc::new(AtomicBool::new(true));
        let err = download_update(&info, dir.path(), cancel).unwrap_err();
        assert_eq!(err, DownloadError::Cancelled);
    }

    #[test]
    fn install_reports_a_missing_package_without_running_pkexec() {
        let dir = tempfile::tempdir().unwrap();
        let err = install_deb(&dir.path().join("missing.deb"), &"0".repeat(64)).unwrap_err();
        assert!(err.contains("не найден"), "{err}");
    }

    #[test]
    fn install_rejects_a_changed_package_before_running_pkexec() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catprint-studio_0.6.0-12_amd64.deb");
        fs::write(&path, b"replaced package").unwrap();
        let err = install_deb(&path, &"0".repeat(64)).unwrap_err();
        assert!(err.contains("SHA-256"), "{err}");
    }

    #[test]
    fn current_build_number_matches_the_build_file() {
        let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../BUILD_NUMBER"))
            .expect("workspace BUILD_NUMBER must be readable");
        let expected_build: u64 = raw.trim().parse().expect("BUILD_NUMBER is an integer");
        assert_eq!(current_version().build, expected_build);
    }
}
