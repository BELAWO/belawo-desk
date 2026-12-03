use super::*;

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const OTHER_SIGNER: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn release(version: &str, build: u32) -> ReleaseId {
    ReleaseId::new(version, build).unwrap()
}

fn manifest_json_with(version: &str, build: u32, version_code: u64, signer: &str) -> String {
    let r = release(version, build);
    format!(
        r#"{{
  "version": "{version}",
  "build": {build},
  "version_code": {version_code},
  "published": "2026-12-10T12:00:00Z",
  "android": {{
    "arm64-v8a": {{ "url": "{arm64}", "sha256": "{SHA_A}", "size": 41000000 }},
    "armeabi-v7a": {{ "url": "{arm32}", "sha256": "{SHA_B}", "size": 38000000 }}
  }},
  "signer_sha256": "{signer}"
}}"#,
        arm64 = expected_android_asset_url(&r, "arm64-v8a"),
        arm32 = expected_android_asset_url(&r, "armeabi-v7a"),
    )
}

fn manifest_json() -> String {
    manifest_json_with("1.5.3", 3, 1050303, PINNED_SIGNER_SHA256)
}

fn parse(json: &str) -> Result<AndroidManifest> {
    parse_android_manifest(json.as_bytes())
}

fn assert_rejected(json: &str) {
    assert!(parse(json).is_err(), "must be rejected: {json}");
}

fn abis(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// ---- manifest -------------------------------------------------------------------------------

#[test]
fn parses_valid_manifest() {
    let m = parse(&manifest_json()).unwrap();
    assert_eq!(m.release, release("1.5.3", 3));
    assert_eq!(m.version_code, 1050303);
    assert_eq!(m.signer_sha256, PINNED_SIGNER_SHA256);
    assert_eq!(m.artifacts.len(), 2);
    assert_eq!(
        m.artifacts[0].url,
        "https://github.com/BELAWO/belawo-desk/releases/download/v1.5.3-b3/BELAWO-Desk-1.5.3-b3-arm64-v8a.apk"
    );
    assert_eq!(m.artifacts[1].abi, "armeabi-v7a");
}

#[test]
fn ignores_unknown_fields_and_unknown_abis() {
    let json = manifest_json()
        .replacen('{', r#"{"future": [1],"#, 1)
        .replacen(
            r#""android": {"#,
            r#""android": { "x86_64": {"url": "http://evil/", "sha256": "x", "size": 0},"#,
            1,
        );
    let m = parse(&json).unwrap();
    assert_eq!(m.artifacts.len(), 2);
}

#[test]
fn accepts_manifest_with_a_single_abi() {
    let clean = r#"{"version":"1.5.3","build":3,"version_code":1050303,"published":"2026-12-10T12:00:00Z","android":{"arm64-v8a":{"url":"https://github.com/BELAWO/belawo-desk/releases/download/v1.5.3-b3/BELAWO-Desk-1.5.3-b3-arm64-v8a.apk","sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","size":5}},"signer_sha256":"0E35CE5F2E04F238B96598A0D1B800C1D1D76751C0FD2A3DBB451911B14962EF"}"#;
    let m = parse(clean).unwrap();
    assert_eq!(m.artifacts.len(), 1);
    assert!(m.select_artifact(&abis(&["armeabi-v7a"])).is_none());
}

#[test]
fn rejects_oversized_document_and_garbage() {
    let mut json = manifest_json();
    json.push_str(&" ".repeat(crate::MANIFEST_MAX_BYTES));
    assert_rejected(&json);
    assert_rejected("");
    assert_rejected("{}");
    assert_rejected("[]");
}

#[test]
fn rejects_version_code_that_does_not_match_version_and_build() {
    assert_rejected(&manifest_json_with(
        "1.5.3",
        3,
        1050304,
        PINNED_SIGNER_SHA256,
    ));
    assert_rejected(&manifest_json_with(
        "1.5.3",
        3,
        1050300,
        PINNED_SIGNER_SHA256,
    ));
    assert_rejected(&manifest_json_with("1.5.3", 3, 0, PINNED_SIGNER_SHA256));
}

#[test]
fn rejects_versions_outside_the_version_code_scheme() {
    assert_rejected(&manifest_json_with(
        "1.100.0",
        1,
        11000001,
        PINNED_SIGNER_SHA256,
    ));
    assert_rejected(&manifest_json_with(
        "1.5.3",
        100,
        1050400,
        PINNED_SIGNER_SHA256,
    ));
}

#[test]
fn rejects_malformed_signer_digest() {
    for bad in [
        "",
        &PINNED_SIGNER_SHA256.to_lowercase(),
        &PINNED_SIGNER_SHA256[..63],
        "0E:35:CE:5F:2E:04:F2:38:B9:65:98:A0:D1:B8:00:C1:D1:D7:67:51:C0:FD:2A:3D:BB:45:19:11:B1:49:62:EF",
    ] {
        assert_rejected(&manifest_json_with("1.5.3", 3, 1050303, bad));
    }
}

#[test]
fn rejects_urls_outside_the_release_download_prefix() {
    let good = expected_android_asset_url(&release("1.5.3", 3), "arm64-v8a");
    for bad in [
        good.replace("https://github.com/BELAWO", "https://github.com/evil"),
        good.replace("https://", "http://"),
        good.replace("github.com", "github.com.evil.example"),
        good.replace("v1.5.3-b3", "v1.5.3-b2"),
        good.replace("arm64-v8a.apk", "armeabi-v7a.apk"),
        good.replace(".apk", ".exe"),
        "https://desk.belawo.at/android".to_owned(),
    ] {
        assert_rejected(&manifest_json().replace(&good, &bad));
    }
}

#[test]
fn rejects_bad_hash_and_size() {
    assert_rejected(&manifest_json().replace(SHA_A, &SHA_A.to_uppercase()));
    assert_rejected(&manifest_json().replace(SHA_A, &SHA_A[..63]));
    assert_rejected(&manifest_json().replace("41000000", "0"));
    assert_rejected(&manifest_json().replace("41000000", "999999999999"));
}

#[test]
fn rejects_manifest_without_a_supported_abi() {
    let json = r#"{"version":"1.5.3","build":3,"version_code":1050303,"published":"2026-12-10T12:00:00Z","android":{},"signer_sha256":"0E35CE5F2E04F238B96598A0D1B800C1D1D76751C0FD2A3DBB451911B14962EF"}"#;
    assert_rejected(json);
}

// ---- version code / abi ---------------------------------------------------------------------

#[test]
fn version_code_formula() {
    assert_eq!(version_code_of(&release("1.5.3", 3)), Some(1050303));
    assert_eq!(version_code_of(&release("1.5.3", 0)), Some(1050300));
    assert_eq!(version_code_of(&release("1.6.0", 0)), Some(1060000));
    assert_eq!(version_code_of(&release("1.5.3", 100)), None);
    assert_eq!(version_code_of(&release("1.100.0", 0)), None);
    assert_eq!(version_code_of(&release("1.0.100", 0)), None);
}

#[test]
fn version_code_order_follows_release_order() {
    let a = release("1.5.3", 99);
    let b = release("1.5.4", 0);
    assert!(a < b);
    assert!(version_code_of(&a) < version_code_of(&b));
}

#[test]
fn update_only_when_strictly_newer() {
    let m = parse(&manifest_json()).unwrap();
    assert!(m.is_newer_than(1050302));
    assert!(m.is_newer_than(71));
    assert!(!m.is_newer_than(1050303));
    assert!(!m.is_newer_than(1050400));
}

#[test]
fn selects_the_apk_of_the_preferred_device_abi() {
    let m = parse(&manifest_json()).unwrap();
    let pick = |list: &[&str]| m.select_artifact(&abis(list)).map(|a| a.abi.as_str());
    assert_eq!(
        pick(&["arm64-v8a", "armeabi-v7a", "armeabi"]),
        Some("arm64-v8a")
    );
    assert_eq!(pick(&["armeabi-v7a", "armeabi"]), Some("armeabi-v7a"));
    // device preference wins over manifest order
    assert_eq!(pick(&["armeabi-v7a", "arm64-v8a"]), Some("armeabi-v7a"));
    assert_eq!(pick(&["x86_64", "x86"]), None);
    assert_eq!(pick(&[]), None);
}

// ---- redirects ------------------------------------------------------------------------------

#[test]
fn redirects_only_to_github_hosts_over_https() {
    for host in [
        "github.com",
        "GitHub.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
    ] {
        assert!(is_allowed_redirect_target("https", host, None), "{host}");
        assert!(
            is_allowed_redirect_target("https", host, Some(443)),
            "{host}"
        );
    }
}

#[test]
fn refuses_foreign_redirect_targets() {
    for host in [
        "evil.example",
        "github.com.evil.example",
        "evilgithub.com",
        "gist.github.com",
        "githubusercontent.com",
        "raw.githubusercontent.com",
        "desk.belawo.at",
        "",
        "github.com ",
    ] {
        assert!(!is_allowed_redirect_target("https", host, None), "{host:?}");
    }
    assert!(!is_allowed_redirect_target("http", "github.com", None));
    assert!(!is_allowed_redirect_target(
        "https",
        "github.com",
        Some(8443)
    ));
}

// ---- check interval and rejected list -------------------------------------------------------

#[test]
fn check_is_due_after_24_hours() {
    let now = 1_800_000_000;
    assert!(is_check_due(None, now));
    assert!(!is_check_due(Some(now), now));
    assert!(!is_check_due(Some(now - CHECK_INTERVAL_SECS + 1), now));
    assert!(is_check_due(Some(now - CHECK_INTERVAL_SECS), now));
    assert!(is_check_due(Some(now + 1), now), "clock set back");
}

#[test]
fn rejected_list_remembers_and_caps() {
    assert!(!is_rejected("", SHA_A));
    let stored = rejected_list_with("", SHA_A);
    assert!(is_rejected(&stored, SHA_A));
    assert!(!is_rejected(&stored, SHA_B));
    assert_eq!(rejected_list_with(&stored, SHA_A), stored, "no duplicates");
    let both = rejected_list_with(&stored, SHA_B);
    assert!(is_rejected(&both, SHA_A) && is_rejected(&both, SHA_B));

    let mut stored = String::new();
    for i in 0..(MAX_REJECTED + 3) {
        stored = rejected_list_with(&stored, &format!("{i:064x}"));
    }
    let list = rejected_list(&stored);
    assert_eq!(list.len(), MAX_REJECTED);
    assert!(!is_rejected(&stored, &format!("{:064x}", 0)));
    assert!(is_rejected(&stored, &format!("{:064x}", MAX_REJECTED + 2)));
}

#[test]
fn rejected_list_ignores_malformed_entries() {
    assert_eq!(rejected_list_with("garbage,,xyz", "nope"), "");
    assert_eq!(rejected_list_with("garbage", SHA_A), SHA_A);
}

// ---- installation gate ----------------------------------------------------------------------

fn identity(code: u64, signers: &[&str]) -> ApkIdentity {
    ApkIdentity {
        package_name: ANDROID_APPLICATION_ID.to_owned(),
        version_code: code,
        signer_sha256: signers.iter().map(|s| s.to_string()).collect(),
    }
}

fn good_manifest() -> AndroidManifest {
    parse(&manifest_json()).unwrap()
}

fn verify(apk: &ApkIdentity, installed: &ApkIdentity) -> Result<()> {
    verify_downloaded_apk(&good_manifest(), apk, installed)
}

fn msg(r: Result<()>) -> String {
    r.expect_err("must be refused").to_string()
}

#[test]
fn pinned_constant_is_a_well_formed_digest() {
    assert!(is_signer_digest(PINNED_SIGNER_SHA256));
}

#[test]
fn installs_a_correctly_signed_newer_apk() {
    let apk = identity(1050303, &[PINNED_SIGNER_SHA256]);
    let installed = identity(1050302, &[PINNED_SIGNER_SHA256]);
    assert_eq!(verify(&apk, &installed), Ok(()));
}

#[test]
fn refuses_apk_signed_with_a_foreign_certificate() {
    let apk = identity(1050303, &[OTHER_SIGNER]);
    let installed = identity(1050302, &[PINNED_SIGNER_SHA256]);
    assert!(msg(verify(&apk, &installed)).contains("pinned"));
}

#[test]
fn refuses_when_installed_app_has_another_signer() {
    // e.g. a debug-signed development build: Android would refuse the update anyway
    let apk = identity(1050303, &[PINNED_SIGNER_SHA256]);
    let installed = identity(1050302, &[OTHER_SIGNER]);
    assert!(msg(verify(&apk, &installed)).contains("installed app"));
}

#[test]
fn pinned_constant_wins_over_a_manifest_naming_another_signer() {
    let manifest = parse(&manifest_json_with("1.5.3", 3, 1050303, OTHER_SIGNER)).unwrap();
    // APK, installed app and manifest all agree on the foreign signer: still refused.
    let apk = identity(1050303, &[OTHER_SIGNER]);
    let installed = identity(1050302, &[OTHER_SIGNER]);
    assert!(verify_downloaded_apk(&manifest, &apk, &installed).is_err());
    // genuine APK but the manifest names another signer: refused as well.
    let apk = identity(1050303, &[PINNED_SIGNER_SHA256]);
    let installed = identity(1050302, &[PINNED_SIGNER_SHA256]);
    assert!(msg(verify_downloaded_apk(&manifest, &apk, &installed)).contains("manifest"));
}

#[test]
fn refuses_multiple_missing_or_malformed_signers() {
    let installed = identity(1050302, &[PINNED_SIGNER_SHA256]);
    for signers in [
        vec![],
        vec![PINNED_SIGNER_SHA256, OTHER_SIGNER],
        vec![PINNED_SIGNER_SHA256, PINNED_SIGNER_SHA256],
        vec!["not-a-digest"],
        vec!["0e35ce5f2e04f238b96598a0d1b800c1d1d76751c0fd2a3dbb451911b14962ef"],
    ] {
        let apk = identity(1050303, &signers);
        assert!(verify(&apk, &installed).is_err(), "{signers:?}");
    }
    let apk = identity(1050303, &[PINNED_SIGNER_SHA256]);
    assert!(verify(&apk, &identity(1050302, &[])).is_err());
}

#[test]
fn refuses_wrong_package_name() {
    let mut apk = identity(1050303, &[PINNED_SIGNER_SHA256]);
    apk.package_name = "com.carriez.flutter_hbb".to_owned();
    let installed = identity(1050302, &[PINNED_SIGNER_SHA256]);
    assert!(msg(verify(&apk, &installed)).contains("package"));
}

#[test]
fn refuses_version_code_that_differs_from_the_manifest_or_is_not_newer() {
    let installed = identity(1050302, &[PINNED_SIGNER_SHA256]);
    // APK of another release than the manifest announced (e.g. swapped file)
    let apk = identity(1050400, &[PINNED_SIGNER_SHA256]);
    assert!(msg(verify(&apk, &installed)).contains("manifest"));
    // downgrade / same version
    let installed_new = identity(1050303, &[PINNED_SIGNER_SHA256]);
    let apk = identity(1050303, &[PINNED_SIGNER_SHA256]);
    assert!(msg(verify(&apk, &installed_new)).contains("not newer"));
    let installed_newer = identity(1050400, &[PINNED_SIGNER_SHA256]);
    assert!(verify(&apk, &installed_newer).is_err());
}
