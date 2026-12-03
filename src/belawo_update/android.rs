// BELAWO: Android update notice (network, download, state). Counterpart of the Windows updater in
// `belawo_update.rs`; all decisions (manifest validation, version/ABI choice, redirect hosts, check
// interval, installation gate) are pure functions in `libs/belawo_update_core::android` and are
// unit-tested there.
//
// Flow (driven from Dart, `flutter/lib/mobile/belawo_android_update.dart`):
//   check()    manifest -> offer (kept in PENDING)
//   download() APK into the app-private cache, size + SHA256 checked against the manifest
//   verify()   Kotlin reports package/versionCode/signing certificates of the downloaded APK and of
//              the installed app; `verify_downloaded_apk` decides. A refused package is remembered
//              (SHA256) and deleted; it is not downloaded again.
// Only then Kotlin hands the file to the system installer, which asks the user.
use belawo_update_core::{
    is_allowed_redirect_target, is_check_due, is_rejected, parse_android_manifest,
    rejected_list_with, verify_downloaded_apk, AndroidArtifact, AndroidManifest, ApkIdentity,
    ANDROID_MANIFEST_URL, MANIFEST_MAX_BYTES, MAX_REDIRECTS,
};
use hbb_common::{
    anyhow::anyhow,
    bail,
    config::LocalConfig,
    log,
    sha2::{Digest, Sha256},
    ResultType,
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const OPTION_LAST_CHECK: &str = "belawo-android-update-last-check";
const OPTION_REJECTED: &str = "belawo-android-update-rejected";
const MANIFEST_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_REQUEST_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const COPY_BUFFER_SIZE: usize = 64 * 1024;

struct Pending {
    manifest: AndroidManifest,
    artifact: AndroidArtifact,
    /// Set once the file passed the size + SHA256 check.
    downloaded: Option<PathBuf>,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
static DOWNLOADED_BYTES: AtomicU64 = AtomicU64::new(0);
static TOTAL_BYTES: AtomicU64 = AtomicU64::new(0);

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn lock_pending() -> std::sync::MutexGuard<'static, Option<Pending>> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Client that only follows redirects to the GitHub hosts (and at most `MAX_REDIRECTS` of them).
fn client() -> reqwest::blocking::Client {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        let url = attempt.url();
        if is_allowed_redirect_target(url.scheme(), url.host_str().unwrap_or(""), url.port()) {
            attempt.follow()
        } else {
            let target = url.host_str().unwrap_or("?").to_owned();
            attempt.error(format!("redirect to {target} refused"))
        }
    });
    crate::hbbs_http::create_http_client_with_redirect_policy(policy)
}

/// The final URL must still be on an allowed host (redirects are filtered by the policy above;
/// this also holds if the client builder had to fall back to a default client).
fn check_final_url(response: &reqwest::blocking::Response, first_url: &str) -> ResultType<()> {
    let url = response.url();
    if url.as_str() == first_url
        || is_allowed_redirect_target(url.scheme(), url.host_str().unwrap_or(""), url.port())
    {
        return Ok(());
    }
    bail!("Update download ended on a foreign host: {:?}", url.host_str())
}

fn get(url: &str, timeout: Duration) -> ResultType<Option<reqwest::blocking::Response>> {
    let response = client().get(url).timeout(timeout).send()?;
    check_final_url(&response, url)?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        bail!("Update request to {url} failed with HTTP status {status}");
    }
    Ok(Some(response))
}

fn fetch_manifest() -> ResultType<Option<Vec<u8>>> {
    let Some(response) = get(ANDROID_MANIFEST_URL, MANIFEST_REQUEST_TIMEOUT)? else {
        return Ok(None);
    };
    let limit = MANIFEST_MAX_BYTES as u64;
    let mut bytes = Vec::new();
    response.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("Update manifest exceeds {limit} bytes");
    }
    Ok(Some(bytes))
}

/// Looks for a newer APK. `force == false` (automatic check) is skipped when the last successful
/// check is younger than 24 h. Result: `{"update": null | {version, version_code, size, abi}}`.
pub fn check(force: bool, installed_version_code: u64, device_abis: &[String]) -> ResultType<Value> {
    let last_check = LocalConfig::get_option(OPTION_LAST_CHECK).parse::<u64>().ok();
    if !force && !is_check_due(last_check, unix_now()) {
        log::debug!("Android update check skipped: last check is younger than 24 h");
        return Ok(json!({ "update": null }));
    }
    let bytes = fetch_manifest()?;
    // A 404 (no manifest in the latest release, e.g. the Android build failed) is a valid answer.
    LocalConfig::set_option(OPTION_LAST_CHECK.to_owned(), unix_now().to_string());
    let Some(bytes) = bytes else {
        log::debug!("No Android update manifest published ({ANDROID_MANIFEST_URL}).");
        *lock_pending() = None;
        return Ok(json!({ "update": null }));
    };
    let manifest =
        parse_android_manifest(&bytes).map_err(|e| anyhow!("Invalid Android update manifest: {e}"))?;
    if !manifest.is_newer_than(installed_version_code) {
        log::debug!(
            "No Android update: installed versionCode {installed_version_code}, manifest {}",
            manifest.version_code
        );
        *lock_pending() = None;
        return Ok(json!({ "update": null }));
    }
    let Some(artifact) = manifest.select_artifact(device_abis).cloned() else {
        log::warn!("Android update {} has no APK for ABIs {device_abis:?}", manifest.release);
        return Ok(json!({ "update": null }));
    };
    if is_rejected(&LocalConfig::get_option(OPTION_REJECTED), &artifact.sha256) {
        log::warn!("Android update {} was rejected before, ignoring it", manifest.release);
        return Ok(json!({ "update": null }));
    }
    log::info!(
        "Android update available: versionCode {installed_version_code} -> {} ({})",
        manifest.version_code,
        artifact.url
    );
    let info = json!({
        "version": manifest.release.to_string(),
        "version_code": manifest.version_code,
        "size": artifact.size,
        "abi": artifact.abi,
    });
    *lock_pending() = Some(Pending { manifest, artifact, downloaded: None });
    Ok(json!({ "update": info }))
}

/// `{"downloaded": n, "total": n}` of the running download.
pub fn progress() -> Value {
    json!({
        "downloaded": DOWNLOADED_BYTES.load(Ordering::Relaxed),
        "total": TOTAL_BYTES.load(Ordering::Relaxed),
    })
}

/// Downloads the offered APK into `dir` (the app-private cache) and checks size and SHA256 against
/// the manifest. Result: `{"path": ...}`.
pub fn download(dir: &Path) -> ResultType<Value> {
    let artifact = {
        let pending = lock_pending();
        let Some(pending) = pending.as_ref() else {
            bail!("No Android update offered");
        };
        pending.artifact.clone()
    };
    DOWNLOADED_BYTES.store(0, Ordering::Relaxed);
    TOTAL_BYTES.store(artifact.size, Ordering::Relaxed);
    std::fs::create_dir_all(dir)?;
    remove_stale_files(dir);
    let file_name = artifact_file_name(&artifact)?;
    let final_path = dir.join(&file_name);
    let temp_path = dir.join(format!(".{file_name}.part"));

    let result = download_to(&artifact, &temp_path);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp_path);
        if e.downcast_ref::<IntegrityError>().is_some() {
            reject(&artifact.sha256);
        }
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temp_path, &final_path) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(e.into());
    }
    if let Some(pending) = lock_pending().as_mut() {
        pending.downloaded = Some(final_path.clone());
    }
    Ok(json!({ "path": final_path.to_string_lossy() }))
}

#[derive(Debug)]
struct IntegrityError(String);

impl std::fmt::Display for IntegrityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IntegrityError {}

/// `BELAWO-Desk-<version>-b<build>-<abi>.apk` from the URL (already validated by the manifest parser).
fn artifact_file_name(artifact: &AndroidArtifact) -> ResultType<String> {
    let name = artifact.url.rsplit('/').next().unwrap_or_default();
    let ok = name.starts_with("BELAWO-Desk-")
        && name.ends_with(".apk")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    if !ok {
        bail!("Unexpected APK file name {name:?}");
    }
    Ok(name.to_owned())
}

fn remove_stale_files(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("BELAWO-Desk-") || name.starts_with(".BELAWO-Desk-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn download_to(artifact: &AndroidArtifact, temp_path: &Path) -> ResultType<()> {
    let Some(response) = get(&artifact.url, DOWNLOAD_REQUEST_TIMEOUT)? else {
        bail!("The update file was not found (HTTP 404)");
    };
    if let Some(len) = response.content_length() {
        if len != artifact.size {
            return Err(IntegrityError(format!(
                "Content-Length {len} differs from the manifest size {}",
                artifact.size
            ))
            .into());
        }
    }
    let mut reader = response.take(artifact.size.saturating_add(1));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; COPY_BUFFER_SIZE];
    let mut written = 0_u64;
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        written += count as u64;
        if written > artifact.size {
            return Err(IntegrityError("The update file is larger than announced".into()).into());
        }
        hasher.update(&buffer[..count]);
        file.write_all(&buffer[..count])?;
        DOWNLOADED_BYTES.store(written, Ordering::Relaxed);
    }
    file.flush()?;
    if written != artifact.size {
        // A cut connection is a network problem, not a bad package: do not remember it.
        bail!("Download incomplete: {written} of {} bytes", artifact.size);
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual != artifact.sha256 {
        return Err(IntegrityError(format!(
            "SHA256 mismatch: expected {}, got {actual}",
            artifact.sha256
        ))
        .into());
    }
    Ok(())
}

fn reject(sha256: &str) {
    let stored = LocalConfig::get_option(OPTION_REJECTED);
    LocalConfig::set_option(OPTION_REJECTED.to_owned(), rejected_list_with(&stored, sha256));
}

/// Final gate before installation: the identity of the downloaded APK and of the installed app, as
/// read by `PackageManager`, must pass `verify_downloaded_apk`. On refusal the file is deleted and
/// the package is remembered as rejected. Result: `{"path": ...}` of the APK that may be installed.
pub fn verify(
    apk_package: String,
    apk_version_code: u64,
    apk_signers: Vec<String>,
    installed_version_code: u64,
    installed_signers: Vec<String>,
) -> ResultType<Value> {
    let (manifest, artifact, path) = {
        let pending = lock_pending();
        let Some(Pending { manifest, artifact, downloaded: Some(path) }) = pending.as_ref() else {
            bail!("No downloaded Android update to verify");
        };
        (manifest.clone(), artifact.clone(), path.clone())
    };
    let apk = ApkIdentity {
        package_name: apk_package,
        version_code: apk_version_code,
        signer_sha256: apk_signers,
    };
    let installed = ApkIdentity {
        package_name: belawo_update_core::ANDROID_APPLICATION_ID.to_owned(),
        version_code: installed_version_code,
        signer_sha256: installed_signers,
    };
    if let Err(e) = verify_downloaded_apk(&manifest, &apk, &installed) {
        log::error!("Android update {} refused: {e}", manifest.release);
        let _ = std::fs::remove_file(&path);
        reject(&artifact.sha256);
        *lock_pending() = None;
        return Err(anyhow!("{e}"));
    }
    Ok(json!({ "path": path.to_string_lossy() }))
}

/// Wraps a result for Dart: `{"ok": true, ...}` or `{"ok": false, "error": "..."}`.
pub fn to_json(result: ResultType<Value>) -> String {
    let value = match result {
        Ok(Value::Object(mut map)) => {
            map.insert("ok".to_owned(), Value::Bool(true));
            Value::Object(map)
        }
        Ok(other) => json!({ "ok": true, "value": other }),
        Err(e) => {
            log::warn!("Android update: {e}");
            json!({ "ok": false, "error": e.to_string() })
        }
    };
    value.to_string()
}
