use super::*;

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn manifest_json(version: &str, build: u32) -> String {
    let release = ReleaseId::new(version, build).unwrap();
    format!(
        r#"{{
  "version": "{version}",
  "build": {build},
  "published": "2026-12-10T12:00:00Z",
  "windows_x86_64": {{
    "exe": {{ "url": "{exe}", "sha256": "{SHA_A}", "size": 26112000 }},
    "msi": {{ "url": "{msi}", "sha256": "{SHA_B}", "size": 26661593 }}
  }}
}}"#,
        exe = expected_asset_url(&release, PackageFormat::Exe),
        msi = expected_asset_url(&release, PackageFormat::Msi),
    )
}

fn parse(json: &str) -> Result<Manifest> {
    parse_manifest(json.as_bytes())
}

fn assert_rejected(json: &str) {
    assert!(parse(json).is_err(), "must be rejected: {json}");
}

#[test]
fn parses_valid_manifest() {
    let m = parse(&manifest_json("1.5.3", 2)).unwrap();
    assert_eq!(m.release, ReleaseId::new("1.5.3", 2).unwrap());
    assert_eq!(m.published, "2026-12-10T12:00:00Z");
    assert_eq!(
        m.exe.url,
        "https://github.com/BELAWO/belawo-desk/releases/download/v1.5.3-b2/BELAWO-Desk-1.5.3-b2-x86_64.exe"
    );
    assert_eq!(m.artifact(PackageFormat::Exe).sha256, SHA_A);
    assert_eq!(m.artifact(PackageFormat::Msi).size, 26661593);
    assert!(m.msi.url.ends_with("BELAWO-Desk-1.5.3-b2-x86_64.msi"));
}

#[test]
fn ignores_unknown_fields() {
    let json = manifest_json("1.5.3", 2).replacen('{', r#"{"future": [1, 2],"#, 1);
    assert!(parse(&json).is_ok());
}

#[test]
fn rejects_oversized_document() {
    let mut json = manifest_json("1.5.3", 2);
    json.push_str(&" ".repeat(MANIFEST_MAX_BYTES));
    assert_rejected(&json);
}

#[test]
fn rejects_malformed_json_and_missing_fields() {
    assert_rejected("");
    assert_rejected("not json");
    assert_rejected("{}");
    assert_rejected(&manifest_json("1.5.3", 2).replace("\"build\": 2,", ""));
    assert_rejected(&manifest_json("1.5.3", 2).replace("\"published\": \"2026-12-10T12:00:00Z\",", ""));
    assert_rejected(&manifest_json("1.5.3", 2).replace("\"windows_x86_64\"", "\"windows_arm64\""));
    // negative / fractional / string build
    assert_rejected(&manifest_json("1.5.3", 2).replace("\"build\": 2", "\"build\": -2"));
    assert_rejected(&manifest_json("1.5.3", 2).replace("\"build\": 2", "\"build\": 2.5"));
    assert_rejected(&manifest_json("1.5.3", 2).replace("\"build\": 2", "\"build\": \"2\""));
}

#[test]
fn rejects_invalid_versions() {
    for v in ["1.5", "1.5.3.1", "1.5.x", "01.5.3", "1..3", "", " 1.5.3", "1.5.3-b2", "1.5.-3", "123456.0.0"] {
        let json = manifest_json("1.5.3", 2).replace("\"version\": \"1.5.3\"", &format!("\"version\": \"{v}\""));
        assert_rejected(&json);
    }
}

#[test]
fn rejects_invalid_published() {
    for p in ["2026-12-10", "2026-12-10T12:00:00+01:00", "2026-12-10 12:00:00Z", "2026-12-10T12:00:00.000Z", ""] {
        let json = manifest_json("1.5.3", 2).replace("2026-12-10T12:00:00Z", p);
        assert_rejected(&json);
    }
}

#[test]
fn rejects_foreign_or_non_https_urls() {
    let good = expected_asset_url(&ReleaseId::new("1.5.3", 2).unwrap(), PackageFormat::Exe);
    let bad = [
        good.replacen("https://", "http://", 1),
        good.replace("github.com/BELAWO/belawo-desk", "github.com/rustdesk/rustdesk"),
        good.replace("github.com", "evil.example"),
        good.replace("github.com", "github.com@evil.example"),
        good.replace("github.com", "github.com:443"),
        good.replace("BELAWO/belawo-desk", "BELAWO/belawo-desk-evil"),
        format!("{good}?x=1"),
        format!("{good}#frag"),
        good.replace("/releases/download/", "/releases/latest/download/"),
        good.replace("/v1.5.3-b2/", "/v1.5.3-b2/../v1.5.3-b3/"),
        good.replace("/v1.5.3-b2/", "/v1.5.3-b2//"),
        good.replace("BELAWO-Desk-1.5.3-b2-x86_64.exe", "evil.exe"),
        good.replace(".exe", ".msi"),
        good.replace(".exe", ".exe/extra"),
        good.replace("https://github.com/BELAWO/belawo-desk/releases/download/", ""),
    ];
    for url in bad {
        let json = manifest_json("1.5.3", 2).replacen(&good, &url, 1);
        assert_rejected(&json);
    }
}

#[test]
fn rejects_url_that_does_not_match_version_and_build() {
    // tag/file name of another build, with a valid prefix
    let other = expected_asset_url(&ReleaseId::new("1.5.3", 3).unwrap(), PackageFormat::Exe);
    let good = expected_asset_url(&ReleaseId::new("1.5.3", 2).unwrap(), PackageFormat::Exe);
    assert_rejected(&manifest_json("1.5.3", 2).replacen(&good, &other, 1));
    // exe url pointing at the msi file name
    let msi = expected_asset_url(&ReleaseId::new("1.5.3", 2).unwrap(), PackageFormat::Msi);
    assert_rejected(&manifest_json("1.5.3", 2).replacen(&good, &msi, 1));
}

#[test]
fn rejects_bad_sha256() {
    for sha in ["", "abc", &"A".repeat(64), &"g".repeat(64), &"a".repeat(63), &"a".repeat(65), &format!(" {}", "a".repeat(63))] {
        assert_rejected(&manifest_json("1.5.3", 2).replacen(SHA_A, sha, 1));
    }
}

#[test]
fn rejects_bad_sizes() {
    assert_rejected(&manifest_json("1.5.3", 2).replace("26112000", "0"));
    assert_rejected(&manifest_json("1.5.3", 2).replace("26112000", &(MAX_ARTIFACT_SIZE + 1).to_string()));
    assert_rejected(&manifest_json("1.5.3", 2).replace("26112000", "-1"));
    assert!(parse(&manifest_json("1.5.3", 2).replace("26112000", &MAX_ARTIFACT_SIZE.to_string())).is_ok());
}

#[test]
fn newer_requires_strictly_greater_version_then_build() {
    let id = |v, b| ReleaseId::new(v, b).unwrap();
    // same version, higher build
    assert!(id("1.5.3", 2).is_newer_than(&id("1.5.3", 1)));
    assert!(id("1.5.3", 1).is_newer_than(&id("1.5.3", 0)));
    // higher upstream version wins regardless of build
    assert!(id("1.5.4", 0).is_newer_than(&id("1.5.3", 9)));
    assert!(id("1.5.5", 1).is_newer_than(&id("1.5.3", 3)));
    assert!(id("1.6.0", 1).is_newer_than(&id("1.5.99", 50)));
    assert!(id("2.0.0", 1).is_newer_than(&id("1.99.99", 1)));
    // numeric (not lexicographic) comparison
    assert!(id("1.5.10", 1).is_newer_than(&id("1.5.9", 1)));
    // equal: no re-install
    assert!(!id("1.5.3", 2).is_newer_than(&id("1.5.3", 2)));
    // downgrades
    assert!(!id("1.5.3", 1).is_newer_than(&id("1.5.3", 2)));
    assert!(!id("1.5.2", 99).is_newer_than(&id("1.5.3", 0)));
    assert!(!id("1.4.9", 1).is_newer_than(&id("1.5.0", 1)));
}

#[test]
fn parses_release_tags() {
    assert_eq!(parse_release_tag("v1.5.3-b2").unwrap(), ReleaseId::new("1.5.3", 2).unwrap());
    assert_eq!(parse_release_tag("v1.5.3-b0").unwrap().build, 0);
    assert_eq!(parse_release_tag("v10.20.30-b123456").unwrap().build, 123456);
    assert_eq!(ReleaseId::new("1.5.3", 2).unwrap().tag(), "v1.5.3-b2");
    assert_eq!(ReleaseId::new("1.5.3", 2).unwrap().to_string(), "1.5.3-b2");
}

#[test]
fn rejects_malformed_release_tags() {
    for tag in [
        "", "1.5.3-b2", "v1.5.3", "v1.5.3-b", "v1.5.3-2", "v1.5.3-b02", "v1.5.3-b-1", "v1.5.3-b2-rc1",
        "v1.5-b2", "v1.5.3.1-b2", "V1.5.3-b2", "v1.5.3-b1234567890", "refs/tags/v1.5.3-b2", "v1.5.3-B2",
        "v1.5.3-b 2", "v01.5.3-b2",
    ] {
        assert!(parse_release_tag(tag).is_err(), "must be rejected: {tag:?}");
    }
}

#[test]
fn build_number_defaults_to_zero() {
    assert_eq!(parse_build_number(None), 0);
    assert_eq!(parse_build_number(Some("")), 0);
    assert_eq!(parse_build_number(Some("abc")), 0);
    assert_eq!(parse_build_number(Some("-1")), 0);
    assert_eq!(parse_build_number(Some("02")), 0);
    assert_eq!(parse_build_number(Some("0")), 0);
    assert_eq!(parse_build_number(Some("7")), 7);
    assert_eq!(parse_build_number(Some(" 12\n")), 12);
}

#[test]
fn signer_must_match_exactly() {
    assert!(signer_organization_matches("EDV-Service Center BELAWO GmbH"));
    for other in [
        "",
        "edv-service center belawo gmbh",
        "EDV-Service Center BELAWO GmbH ",
        " EDV-Service Center BELAWO GmbH",
        "EDV-Service Center BELAWO",
        "EDV-Service Center BELAWO GmbH & Co",
        "Evil EDV-Service Center BELAWO GmbH",
        "EDV-Service Center BELAWO GmbH\0",
        "EDV-Service Center BELAWO GmbH\0Evil",
        "Microsoft Corporation",
        "RustDesk",
    ] {
        assert!(!signer_organization_matches(other), "must be rejected: {other:?}");
    }
}
