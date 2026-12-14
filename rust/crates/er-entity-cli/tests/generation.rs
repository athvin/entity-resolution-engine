#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("er-entity-{test}-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == "erweb" {
            continue;
        }
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture(test: &str) -> TempDir {
    let root = TempDir::new(test);
    copy_tree(
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities")),
        &root.0.join("entities"),
    );
    root
}

fn generate(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_er-entity"))
        .args(["gen", "--root"])
        .arg(root)
        .output()
        .unwrap()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn mtimes(root: &Path, prefix: &Path, out: &mut BTreeMap<PathBuf, SystemTime>) {
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            mtimes(&path, prefix, out);
        } else {
            out.insert(
                path.strip_prefix(prefix).unwrap().to_path_buf(),
                fs::metadata(path).unwrap().modified().unwrap(),
            );
        }
    }
}

#[test]
fn second_generation_writes_zero_files_and_preserves_mtimes() {
    let root = fixture("unchanged");
    assert_success(&generate(&root.0));
    let mut before = BTreeMap::new();
    mtimes(&root.0, &root.0, &mut before);
    assert!(!before.is_empty());

    std::thread::sleep(std::time::Duration::from_millis(1100));
    let second = generate(&root.0);
    assert_success(&second);
    let stdout = String::from_utf8_lossy(&second.stdout);
    assert!(
        stdout.contains("er-entity gen: 0 file(s) written"),
        "{stdout}"
    );
    assert!(
        !stdout.lines().any(|line| line.starts_with("wrote ")),
        "{stdout}"
    );

    let mut after = BTreeMap::new();
    mtimes(&root.0, &root.0, &mut after);
    assert_eq!(after, before);
}

#[test]
fn formatter_failure_fails_generation_and_names_the_output() {
    let root = fixture("formatter-failure");
    let bin = root.0.join("bin");
    fs::create_dir(&bin).unwrap();
    let formatter = bin.join("rustfmt");
    fs::write(
        &formatter,
        "#!/bin/sh\nprintf 'planted rustfmt failure\\n' >&2\nexit 42\n",
    )
    .unwrap();
    fs::set_permissions(&formatter, fs::Permissions::from_mode(0o755)).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_er-entity"))
        .args(["gen", "--root"])
        .arg(&root.0)
        .env("PATH", &bin)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("rustfmt failed for "), "{stderr}");
    assert!(stderr.contains("rust/crates/er-entities/src/"), "{stderr}");
    assert!(stderr.contains(".rs"), "{stderr}");
    assert!(stderr.contains("planted rustfmt failure"), "{stderr}");
}
