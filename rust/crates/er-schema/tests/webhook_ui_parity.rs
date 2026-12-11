//! The webhook signature header is named consistently by the server and the
//! tenant-facing webhooks UI.
//!
//! The server previously sent `X-ER-Signature` while receiver instructions named
//! `X-ERServer-Signature`. This scanner keeps the live constant and UI aligned.

use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."))
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn code_header() -> String {
    let source = read("rust/crates/er-server/src/webhook.rs");
    source
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix(r#"pub const SIGNATURE_HEADER: &str = ""#)?
                .strip_suffix("\";")
                .map(str::to_string)
        })
        .expect("webhook.rs declares SIGNATURE_HEADER — has it moved or been renamed?")
}

#[test]
fn ui_names_the_header_the_code_sends() {
    let header = code_header();
    let ui = read("frontend/src/components/settings/webhooks-content.tsx");

    assert!(
        ui.contains(&header),
        "webhooks-content.tsx does not name {header}; the tenant-facing UI and the \
         code disagree about the signature header."
    );
    assert!(
        !ui.contains("X-ERServer-Signature"),
        "webhooks-content.tsx names X-ERServer-Signature, which the code has never \
         sent. The header is {header}."
    );
}
