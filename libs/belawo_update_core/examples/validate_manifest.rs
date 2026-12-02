//! CI helper: validates a generated `update.json` with exactly the parser the client uses.
//! Usage: cargo run --locked -p belawo_update_core --example validate_manifest -- update.json
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: validate_manifest <update.json>");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    };
    match belawo_update_core::parse_manifest(&bytes) {
        Ok(manifest) => {
            println!("{path}: valid manifest for release {}", manifest.release);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{path}: INVALID manifest: {e}");
            ExitCode::FAILURE
        }
    }
}
