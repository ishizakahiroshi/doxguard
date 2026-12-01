use doxguard::review;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

fn git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fixture git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn init(cwd: &Path) {
    git(cwd, &["init", "-q"]);
    git(cwd, &["config", "user.name", "Fixture Author"]);
    git(cwd, &["config", "user.email", "fixture@example.com"]);
    fs::write(cwd.join("doxguard.config.json"), "{}").unwrap();
}
fn commit(cwd: &Path) {
    git(
        cwd,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "fixture"],
    );
}
fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .args(args)
        .current_dir(cwd)
        .env_remove("DOXGUARD_CONFIG")
        .env_remove("DOXGUARD_SHOW_PATHS")
        .env_remove("DOXGUARD_WATCHLIST_DIR")
        .env_remove("GIT_GRAFT_FILE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap()
}
fn report(cwd: &Path, mode: &str) -> (i32, Value) {
    let output = run(cwd, &["scan", mode, "--format", "json"]);
    let value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "no JSON report (exit {:?}): {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code().unwrap(), value)
}
fn warned(value: &Value, file: &str, reason: &str) -> bool {
    value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .any(|warning| warning.contains(file) && warning.contains(reason))
}

/// A synthetic Git LFS pointer: the index and an un-fetched checkout hold
/// only this text, never the tracked content.
fn lfs_pointer() -> String {
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 4096\n",
        "0".repeat(64)
    )
}

#[test]
fn lfs_pointers_are_reported_as_uninspected_in_every_content_reader() {
    let fixture = tempdir().unwrap();
    let cwd = fixture.path();
    init(cwd);
    fs::write(cwd.join("customers.csv"), lfs_pointer()).unwrap();
    git(cwd, &["add", "customers.csv", "doxguard.config.json"]);

    let (_, staged) = report(cwd, "--staged");
    assert_eq!(staged["coverage_skips"], 1, "{staged}");
    assert!(
        warned(&staged, "customers.csv", "Git LFS pointer"),
        "{staged}"
    );

    let reviewed = review::collect(cwd, Some(&cwd.join("doxguard.config.json")), true).unwrap();
    assert_eq!(reviewed.coverage_skips, 1);
    assert!(
        reviewed
            .warnings
            .iter()
            .any(|warning| warning.contains("Git LFS pointer"))
    );

    commit(cwd);
    for mode in ["--all-tracked", "--history"] {
        let (_, value) = report(cwd, mode);
        assert_eq!(value["coverage_skips"], 1, "{mode}: {value}");
        assert!(
            warned(&value, "customers.csv", "Git LFS pointer"),
            "{mode}: {value}"
        );
    }
    let (_, paths) = report(cwd, "--path=customers.csv");
    assert_eq!(paths["coverage_skips"], 1, "{paths}");
}

#[test]
fn a_large_file_that_only_starts_like_a_pointer_is_still_scanned() {
    let fixture = tempdir().unwrap();
    let cwd = fixture.path();
    init(cwd);
    let mut text = lfs_pointer();
    text.push_str(&"synthetic padding line\n".repeat(64));
    text.push_str("host=192.168.50.9\n");
    fs::write(cwd.join("notes.txt"), text).unwrap();
    git(cwd, &["add", "notes.txt"]);
    let (exit, value) = report(cwd, "--staged");
    assert_eq!(value["coverage_skips"], 0, "{value}");
    assert_eq!(value["hits"].as_array().unwrap().len(), 1, "{value}");
    assert_eq!(exit, 0);
}

#[test]
fn a_small_file_that_only_starts_like_a_pointer_is_still_scanned() {
    let fixture = tempdir().unwrap();
    let cwd = fixture.path();
    init(cwd);
    fs::write(
        cwd.join("notes.txt"),
        "version https://git-lfs.github.com/spec/v1\nhost=192.168.50.9\n",
    )
    .unwrap();
    git(cwd, &["add", "notes.txt"]);
    let (exit, value) = report(cwd, "--staged");
    assert_eq!(value["coverage_skips"], 0, "{value}");
    assert_eq!(value["hits"].as_array().unwrap().len(), 1, "{value}");
    assert_eq!(exit, 0);

    let reviewed = review::collect(cwd, Some(&cwd.join("doxguard.config.json")), true).unwrap();
    assert_eq!(reviewed.coverage_skips, 0);

    commit(cwd);
    for mode in ["--all-tracked", "--history", "--path=notes.txt"] {
        let (_, value) = report(cwd, mode);
        assert_eq!(value["coverage_skips"], 0, "{mode}: {value}");
        assert_eq!(
            value["hits"].as_array().unwrap().len(),
            1,
            "{mode}: {value}"
        );
    }
}

#[test]
fn staged_baseline_reports_non_utf8_files_as_skips_instead_of_failing() {
    let fixture = tempdir().unwrap();
    let cwd = fixture.path();
    init(cwd);
    fs::write(
        cwd.join("doxguard.config.json"),
        json!({"noise": {"stagedAddedLinesOnly": true}}).to_string(),
    )
    .unwrap();
    fs::write(
        cwd.join("legacy.txt"),
        [b'a', 0x82, 0xa0, b'\n', 0xff, b'\n'],
    )
    .unwrap();
    fs::write(cwd.join("leak.txt"), "host=192.168.50.9\n").unwrap();
    git(cwd, &["add", "legacy.txt", "leak.txt"]);
    let output = run(cwd, &["scan", "--staged", "--block", "--format", "json"]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["baseline_applied"], true);
    assert_eq!(value["coverage_skips"], 1, "{value}");
    assert!(warned(&value, "legacy.txt", "non-UTF-8"), "{value}");
    assert_eq!(value["hits"].as_array().unwrap().len(), 1, "{value}");
    assert_eq!(value["hits"][0]["file"], "leak.txt");
}
