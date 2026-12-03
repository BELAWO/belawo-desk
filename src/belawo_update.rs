// BELAWO: manifest based self-update source (replaces the stock RustDesk update check).
//
// Design: docs/plan-updater.md in the blw-desk repo. Pure logic (manifest validation, version
// ordering, signer matching) lives in `libs/belawo_update_core` and is unit-tested there.
// Here: fetching the manifest, the compile-time build number and the memory of rejected packages.
//
// Trust model: the manifest only says *what* to download. Before anything is installed the file
// must (1) match size + SHA256 from the manifest (download code) and (2) carry a valid Authenticode
// signature of the BELAWO signer (`VerifiedUpdateFile::verify_belawo_signature`).
use crate::update_metadata::VerifiedUpdateArtifact;
use belawo_update_core::{
    parse_build_number, parse_manifest, PackageFormat, ReleaseId, MANIFEST_MAX_BYTES, MANIFEST_URL,
};
use hbb_common::{anyhow::anyhow, bail, log, ResultType};
use std::{io::Read, sync::Mutex, time::Duration};

pub(crate) mod android;

const MANIFEST_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

lazy_static::lazy_static! {
    // SHA256 of packages that failed the signature check. They are not downloaded again until the
    // process restarts, so a bad release cannot cause a download loop on every client.
    static ref REJECTED_PACKAGES: Mutex<Vec<String>> = Mutex::new(Vec::new());
}

/// Build number of this binary, set from the release tag `v<version>-b<build>` by CI
/// (`BELAWO_BUILD` at compile time). Local/branch builds are build 0.
pub fn installed_build() -> u32 {
    parse_build_number(option_env!("BELAWO_BUILD"))
}

/// `(upstream version, BELAWO build)` of the running binary.
pub fn installed_release() -> ResultType<ReleaseId> {
    Ok(ReleaseId::new(crate::VERSION, installed_build())?)
}

/// Version shown in the UI (Settings -> About): `<upstream version>-b<build>`, e.g. `1.5.3-b2`.
/// Local/branch builds show `-b0`.
pub fn display_version() -> String {
    installed_release()
        .map(|release| release.to_string())
        .unwrap_or_else(|_| format!("{}-b{}", crate::VERSION, installed_build()))
}

pub fn mark_rejected(sha256: &str) {
    let mut rejected = REJECTED_PACKAGES.lock().unwrap();
    if !rejected.iter().any(|s| s == sha256) {
        rejected.push(sha256.to_owned());
    }
}

pub fn is_rejected(sha256: &str) -> bool {
    REJECTED_PACKAGES.lock().unwrap().iter().any(|s| s == sha256)
}

/// Fetches the manifest. `Ok(None)` when there is no manifest (HTTP 404, e.g. before the first
/// release exists); that is "no update", not an error.
fn fetch_manifest_bytes() -> ResultType<Option<Vec<u8>>> {
    let client = crate::hbbs_http::create_http_client_with_url_strict(MANIFEST_URL)?;
    let response = client
        .get(MANIFEST_URL)
        .timeout(MANIFEST_REQUEST_TIMEOUT)
        .send()?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        bail!("Update manifest request failed with HTTP status {}", status);
    }
    let limit = MANIFEST_MAX_BYTES as u64;
    let mut bytes = Vec::new();
    response.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("Update manifest exceeds {} bytes", limit);
    }
    Ok(Some(bytes))
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
fn requested_format(update_msi: bool) -> PackageFormat {
    if update_msi {
        PackageFormat::Msi
    } else {
        PackageFormat::Exe
    }
}

/// Checks the BELAWO manifest. Returns the package to install when its `(version, build)` is
/// strictly newer than the running binary, `None` when there is nothing to do.
pub fn check_for_update(update_msi: bool) -> ResultType<Option<VerifiedUpdateArtifact>> {
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        let _ = update_msi;
        bail!("BELAWO auto update is only supported on Windows x86_64");
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        let Some(bytes) = fetch_manifest_bytes()? else {
            log::debug!("No update manifest published ({}).", MANIFEST_URL);
            return Ok(None);
        };
        let manifest = parse_manifest(&bytes).map_err(|e| anyhow!("Invalid update manifest: {e}"))?;
        let installed = installed_release()?;
        if !manifest.release.is_newer_than(&installed) {
            log::debug!(
                "No update: installed {}, manifest {}",
                installed,
                manifest.release
            );
            return Ok(None);
        }
        let artifact = manifest.artifact(requested_format(update_msi));
        log::info!(
            "Update available: {} -> {} ({})",
            installed,
            manifest.release,
            artifact.url
        );
        Ok(Some(VerifiedUpdateArtifact {
            version: manifest.release.to_string(),
            url: artifact.url.clone(),
            size: artifact.size,
            sha256: artifact.sha256.clone(),
        }))
    }
}
