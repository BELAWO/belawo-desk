//! CI helper: validates a generated `update-android.json` with exactly the parser the app uses and
//! checks that it names the pinned signing certificate.
//! Usage: cargo run --locked -p belawo_update_core --example validate_android_manifest -- update-android.json
//! `--allow-unpinned-signer` is only for the CI self-test with a throwaway key.
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let allow_unpinned = args.iter().any(|a| a == "--allow-unpinned-signer");
    args.retain(|a| a != "--allow-unpinned-signer");
    let Some(path) = args.first().cloned() else {
        eprintln!(
            "usage: validate_android_manifest [--allow-unpinned-signer] <update-android.json>"
        );
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    };
    match belawo_update_core::parse_android_manifest(&bytes) {
        Ok(m) if allow_unpinned || m.signer_sha256 == belawo_update_core::PINNED_SIGNER_SHA256 => {
            println!(
                "{path}: valid Android manifest for release {} (versionCode {}, {} APKs)",
                m.release,
                m.version_code,
                m.artifacts.len()
            );
            ExitCode::SUCCESS
        }
        Ok(m) => {
            eprintln!(
                "{path}: signer {} is not the pinned certificate",
                m.signer_sha256
            );
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{path}: INVALID manifest: {e}");
            ExitCode::FAILURE
        }
    }
}
