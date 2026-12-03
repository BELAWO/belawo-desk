//! BELAWO: pure logic of the BELAWO Desk self-updater (see docs/plan-updater.md in blw-desk).
//!
//! Everything here is free of I/O so that it can be unit-tested cheaply:
//! manifest parsing and strict validation, `(version, build)` ordering, release tag parsing and
//! the signer-name check. Network, download, hashing and Authenticode live in the `rustdesk` crate.

use serde_derive::Deserialize;
use std::fmt;

/// Manifest location. The server redirects it to the latest GitHub release asset.
pub const MANIFEST_URL: &str = "https://desk.belawo.at/update.json";
/// Every artifact URL must start with this prefix (and match the exact scheme below).
pub const RELEASE_URL_PREFIX: &str = "https://github.com/BELAWO/belawo-desk/releases/download/";
/// Upper bound of the manifest document.
pub const MANIFEST_MAX_BYTES: usize = 64 * 1024;
/// Upper bound of an artifact (the real ones are ~26 MB).
pub const MAX_ARTIFACT_SIZE: u64 = 512 * 1024 * 1024;
/// Required Authenticode signer organization (subject attribute `O`).
pub const SIGNER_ORGANIZATION: &str = "EDV-Service Center BELAWO GmbH";
/// Release asset name prefix; must match `APP_EXE_NAME` in `.github/workflows/belawo-windows.yml`.
pub const ASSET_NAME_PREFIX: &str = "BELAWO-Desk";
/// Platform suffix of the asset names (Windows x64 is the only supported target).
pub const ASSET_PLATFORM_SUFFIX: &str = "x86_64";

const MAX_VERSION_SEGMENT_DIGITS: usize = 5;
const MAX_BUILD_DIGITS: usize = 9;

pub type Result<T> = std::result::Result<T, UpdateError>;

/// Plain message error; converts into `anyhow::Error` via `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError(pub(crate) String);

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(UpdateError(msg.into()))
}

/// Upstream version plus BELAWO build number. Ordering is `(version, build)`, lexicographic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReleaseId {
    pub version: [u32; 3],
    pub build: u32,
}

impl ReleaseId {
    pub fn new(version: &str, build: u32) -> Result<Self> {
        Ok(Self {
            version: parse_version(version)?,
            build,
        })
    }

    /// Strictly newer than `installed`: no downgrade, no re-install of the same release.
    pub fn is_newer_than(&self, installed: &ReleaseId) -> bool {
        self > installed
    }

    /// Git tag / URL path segment of this release, e.g. `v1.5.3-b2`.
    pub fn tag(&self) -> String {
        format!("v{}-b{}", self.version_string(), self.build)
    }

    pub fn version_string(&self) -> String {
        format!("{}.{}.{}", self.version[0], self.version[1], self.version[2])
    }
}

impl fmt::Display for ReleaseId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-b{}", self.version_string(), self.build)
    }
}

fn parse_digits(s: &str, max_digits: usize, what: &str) -> Result<u32> {
    if s.is_empty() || s.len() > max_digits || !s.bytes().all(|b| b.is_ascii_digit()) {
        return err(format!("invalid {what}: {s:?}"));
    }
    if s.len() > 1 && s.starts_with('0') {
        return err(format!("invalid {what} (leading zero): {s:?}"));
    }
    s.parse::<u32>()
        .or_else(|_| err(format!("invalid {what}: {s:?}")))
}

/// `major.minor.patch`, three numeric segments without leading zeros.
pub fn parse_version(version: &str) -> Result<[u32; 3]> {
    let segments: Vec<&str> = version.split('.').collect();
    if segments.len() != 3 {
        return err(format!("version must have 3 segments: {version:?}"));
    }
    let mut out = [0u32; 3];
    for (slot, segment) in out.iter_mut().zip(segments) {
        *slot = parse_digits(segment, MAX_VERSION_SEGMENT_DIGITS, "version segment")?;
    }
    Ok(out)
}

/// Parses a release tag of the form `v<major>.<minor>.<patch>-b<build>`.
pub fn parse_release_tag(tag: &str) -> Result<ReleaseId> {
    let Some(rest) = tag.strip_prefix('v') else {
        return err(format!("release tag must start with 'v': {tag:?}"));
    };
    let Some((version, build)) = rest.split_once("-b") else {
        return err(format!("release tag must look like v1.2.3-b4: {tag:?}"));
    };
    Ok(ReleaseId {
        version: parse_version(version)?,
        build: parse_digits(build, MAX_BUILD_DIGITS, "build number")?,
    })
}

/// Compile-time `BELAWO_BUILD` value (`option_env!`): missing or malformed means build 0.
pub fn parse_build_number(raw: Option<&str>) -> u32 {
    raw.and_then(|s| parse_digits(s.trim(), MAX_BUILD_DIGITS, "build number").ok())
        .unwrap_or(0)
}

/// Exact, case-sensitive match of the signer organization. No trimming, no prefix/substring match.
pub fn signer_organization_matches(organization: &str) -> bool {
    organization == SIGNER_ORGANIZATION
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFormat {
    Exe,
    Msi,
}

impl PackageFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            PackageFormat::Exe => "exe",
            PackageFormat::Msi => "msi",
        }
    }
}

/// A validated artifact entry of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub url: String,
    /// Lower-case hex SHA256.
    pub sha256: String,
    pub size: u64,
}

/// A fully validated manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub release: ReleaseId,
    pub published: String,
    pub exe: Artifact,
    pub msi: Artifact,
}

impl Manifest {
    pub fn artifact(&self, format: PackageFormat) -> &Artifact {
        match format {
            PackageFormat::Exe => &self.exe,
            PackageFormat::Msi => &self.msi,
        }
    }
}

// Unknown fields are ignored on purpose: a newer manifest may add fields without locking out
// clients that are already installed. All fields used here are required and validated.
#[derive(Deserialize)]
struct RawManifest {
    version: String,
    build: u32,
    published: String,
    windows_x86_64: RawPlatform,
}

#[derive(Deserialize)]
struct RawPlatform {
    exe: RawArtifact,
    msi: RawArtifact,
}

#[derive(Deserialize)]
struct RawArtifact {
    url: String,
    sha256: String,
    size: u64,
}

/// Expected asset URL for a release, e.g.
/// `https://github.com/BELAWO/belawo-desk/releases/download/v1.5.3-b2/BELAWO-Desk-1.5.3-b2-x86_64.exe`.
pub fn expected_asset_url(release: &ReleaseId, format: PackageFormat) -> String {
    format!(
        "{RELEASE_URL_PREFIX}{tag}/{ASSET_NAME_PREFIX}-{release}-{ASSET_PLATFORM_SUFFIX}.{ext}",
        tag = release.tag(),
        ext = format.extension()
    )
}

/// Parses and strictly validates a manifest document.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    if bytes.len() > MANIFEST_MAX_BYTES {
        return err(format!(
            "manifest is larger than {MANIFEST_MAX_BYTES} bytes"
        ));
    }
    let raw: RawManifest = serde_json::from_slice(bytes)
        .map_err(|e| UpdateError(format!("manifest is not valid JSON of the expected shape: {e}")))?;
    let release = ReleaseId::new(&raw.version, raw.build)?;
    validate_published(&raw.published)?;
    Ok(Manifest {
        release,
        published: raw.published,
        exe: validate_artifact(raw.windows_x86_64.exe, &release, PackageFormat::Exe)?,
        msi: validate_artifact(raw.windows_x86_64.msi, &release, PackageFormat::Msi)?,
    })
}

fn validate_artifact(raw: RawArtifact, release: &ReleaseId, format: PackageFormat) -> Result<Artifact> {
    let ext = format.extension();
    // https only, fixed host/repo prefix, and the exact tag + file name derived from (version, build).
    let Some(rest) = raw.url.strip_prefix(RELEASE_URL_PREFIX) else {
        return err(format!("{ext} url is not a BELAWO release download url"));
    };
    let Some((tag, file_name)) = rest.split_once('/') else {
        return err(format!("{ext} url has no file name"));
    };
    if parse_release_tag(tag)? != *release {
        return err(format!("{ext} url tag {tag:?} does not match manifest version/build"));
    }
    let expected_file_name = format!("{ASSET_NAME_PREFIX}-{release}-{ASSET_PLATFORM_SUFFIX}.{ext}");
    if file_name != expected_file_name {
        return err(format!("{ext} url file name is not {expected_file_name:?}"));
    }
    if raw.size == 0 || raw.size > MAX_ARTIFACT_SIZE {
        return err(format!("{ext} size {} is out of range", raw.size));
    }
    if raw.sha256.len() != 64
        || !raw
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return err(format!("{ext} sha256 must be 64 lower-case hex characters"));
    }
    Ok(Artifact {
        url: raw.url,
        sha256: raw.sha256,
        size: raw.size,
    })
}

/// `YYYY-MM-DDTHH:MM:SSZ` (UTC, seconds precision), shape only.
pub(crate) fn validate_published(published: &str) -> Result<()> {
    const SHAPE: &[u8; 20] = b"dddd-dd-ddTdd:dd:ddZ";
    let ok = published.len() == SHAPE.len()
        && published.bytes().zip(SHAPE).all(|(b, shape)| match shape {
            b'd' => b.is_ascii_digit(),
            other => b == *other,
        });
    if ok {
        Ok(())
    } else {
        err(format!("published is not an RFC 3339 UTC timestamp: {published:?}"))
    }
}

mod android;
pub use android::*;

#[cfg(test)]
mod tests;
