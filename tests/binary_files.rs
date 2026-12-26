//! Files with a binary extension: scanned when they hold text, otherwise
//! counted in the report as not read, without failing a strict gate.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};
use tempfile::tempdir;

const NEEDLE: &str = "SyntheticNeedle";

fn command(program: &str, cwd: &Path, args: &[&str]) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env_remove("DOXGUARD_CONFIG")
        .env_remove("DOXGUARD_SHOW_PATHS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap()
}

fn git(cwd: &Path, args: &[&str]) {
    let output = command("git", cwd, args);
    assert!(
        output.status.success(),
        "fixture git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn commit(cwd: &Path) {
    git(
        cwd,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "synthetic",
        ],
    );
}

fn doxguard(cwd: &Path, args: &[&str]) -> Output {
    command(env!("CARGO_BIN_EXE_doxguard"), cwd, args)
}

fn repository(root: &Path, settings: Value) -> PathBuf {
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    fs::write(root.join("terms.txt"), format!("{NEEDLE}\n")).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Fixture Author"]);
    git(&repo, &["config", "user.email", "fixture@example.com"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    let mut config = settings;
    config["watchlists"] = json!([{"type": "lines", "path": root.join("terms.txt")}]);
    fs::write(repo.join("doxguard.config.json"), config.to_string()).unwrap();
    fs::write(repo.join(".gitignore"), "/.doxguard/reports/\n").unwrap();
    git(&repo, &["add", "."]);
    commit(&repo);
    repo
}

/// Binary content in several shapes, each with the term inside.
fn write_binaries(repo: &Path) -> usize {
    let nul_late = format!("{}\n{NEEDLE}\n\0\n", "text line\n".repeat(2000));
    let not_utf8 = [b"text\n".as_slice(), NEEDLE.as_bytes(), b"\n\xe9t\xe9\n"].concat();
    let header = [b"\x89PNG\r\n\x1a\n".as_slice(), NEEDLE.as_bytes()].concat();
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12345\n",
        "0123456789abcdef".repeat(4)
    );
    let files: [(&str, &[u8]); 4] = [
        ("nul-late.bin", nul_late.as_bytes()),
        ("latin.obj", &not_utf8),
        ("image.png", &header),
        ("tracked.pdf", pointer.as_bytes()),
    ];
    for (name, content) in files {
        fs::write(repo.join(name), content).unwrap();
    }
    files.len()
}

const MODES: [&[&str]; 4] = [
    &["--staged"],
    &["--diff"],
    &["--all-tracked"],
    &["--path", "."],
];

/// `--path .` also walks `.git`; leave its hits out.
fn hits(report: &Value) -> Vec<String> {
    report["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| format!("{}:{}", hit["file"].as_str().unwrap(), hit["line_number"]))
        .filter(|place| !place.contains(".git"))
        .map(|place| place.trim_start_matches(['.', '/', '\\']).to_owned())
        .collect()
}

fn json_scan(repo: &Path, args: &[&str]) -> Value {
    let args = [&["scan", "--format", "json"], args].concat();
    let output = doxguard(repo, &args);
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

#[test]
fn text_with_a_binary_extension_is_scanned_in_every_mode() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), json!({}));
    let binaries = write_binaries(&repo);
    fs::write(
        repo.join("cube.obj"),
        format!("# exported\n# by {NEEDLE}\nv 0 0 0\n"),
    )
    .unwrap();
    git(&repo, &["add", "."]);
    for mode in MODES {
        let report = json_scan(&repo, mode);
        assert_eq!(hits(&report), ["cube.obj:2"], "{mode:?}");
        assert_eq!(report["skipped_binary"], binaries, "{mode:?}: {report}");
    }
    let review = doxguard(&repo, &["review", "--staged"]);
    let stdout = String::from_utf8_lossy(&review.stdout).into_owned();
    assert!(
        stdout.contains("(1 findings; 0 coverage skips)"),
        "{stdout}"
    );
    commit(&repo);
    let report = json_scan(&repo, &["--history"]);
    assert_eq!(hits(&report), ["cube.obj:2"], "history");
    assert_eq!(report["skipped_binary"], binaries, "history: {report}");
}

#[test]
fn a_pass_says_how_many_files_were_not_read() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), json!({}));
    fs::write(repo.join("safe.txt"), "safe\n").unwrap();
    git(&repo, &["add", "."]);
    let strict = |mode: &str| {
        let output = doxguard(&repo, &["scan", mode, "--block", "--strict"]);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(0), "{mode}: {stderr}");
        assert!(stdout.starts_with("OK: "), "{mode}: {stdout}");
        assert!(!stderr.contains("skipped"), "{mode}: {stderr}");
        stdout
    };
    assert!(!strict("--staged").contains("not read"));

    // Not text: still not a coverage skip, but the report counts them.
    write_binaries(&repo);
    git(&repo, &["add", "."]);
    for mode in ["--staged", "--all-tracked"] {
        assert!(strict(mode).contains("Contents not read: 4 file(s) (binary)\n"));
    }
    commit(&repo);
    assert!(strict("--history").contains("Contents not read: 4 file(s) (binary)\n"));
}

#[test]
fn built_in_exemptions_are_counted_as_not_read() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), json!({"includeDefaultExemptPaths": true}));
    fs::create_dir(repo.join("tests")).unwrap();
    fs::write(repo.join("tests/one.txt"), "safe\n").unwrap();
    fs::write(repo.join("Cargo.lock"), "safe\n").unwrap();
    git(&repo, &["add", "."]);
    let output = doxguard(&repo, &["scan", "--staged", "--block", "--strict"]);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("Contents not read: 2 file(s) (built-in exemption)\n"),
        "{stdout}"
    );
}

#[test]
fn settings_apply_to_text_with_a_binary_extension() {
    let temp = tempdir().unwrap();
    let repo = repository(
        temp.path(),
        json!({"exemptPaths": ["models/"], "maxFileSize": 64, "noise": {"stagedAddedLinesOnly": true}}),
    );
    fs::create_dir(repo.join("models")).unwrap();
    // Exempt places keep the watchlist and drop the structural patterns.
    let address = ["192", "168", "50", "9"].join(".");
    fs::write(repo.join("models/a.obj"), format!("{address}\n{NEEDLE}\n")).unwrap();
    // Over `maxFileSize` a binary extension is still not a coverage skip.
    fs::write(repo.join("large.obj"), "v 0 0 0\n".repeat(50)).unwrap();
    git(&repo, &["add", "."]);
    for mode in MODES {
        let report = json_scan(&repo, mode);
        assert_eq!(
            hits(&report)
                .iter()
                .map(|hit| hit.replace('\\', "/"))
                .collect::<Vec<_>>(),
            ["models/a.obj:2"],
            "{mode:?}"
        );
        assert_eq!(report["skipped_binary"], 1, "{mode:?}: {report}");
        assert!(
            !report["warnings"].to_string().contains(".obj"),
            "{mode:?}: {report}"
        );
    }
}
