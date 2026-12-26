//! Inputs that must not end in a plain `OK` when something was not checked, or
//! was checked with less than the configured watchlist.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

const NEEDLE: &str = "SyntheticNeedle";
/// Keeps an address that is not on the default allow list out of this source.
const AT: char = '@';

/// A line with a private IPv4 address, built at run time for the same reason.
fn private_host_line() -> String {
    format!("host {}\n", ["192", "168", "50", "9"].join("."))
}

fn git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fixture git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_doxguard"))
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

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A repository whose root config reads `list` as its only watchlist, kept in
/// the returned directory outside the repository.
fn repository(root: &Path, list: &str) -> std::path::PathBuf {
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    fs::write(root.join("terms.txt"), list).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Fixture Author"]);
    git(&repo, &["config", "user.email", "fixture@example.com"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    let config = serde_json::json!({
        "watchlists": [{"type": "lines", "path": root.join("terms.txt")}]
    });
    fs::write(repo.join("doxguard.config.json"), config.to_string()).unwrap();
    repo
}

fn utf16(text: &str, big_endian: bool) -> Vec<u8> {
    text.encode_utf16()
        .flat_map(|unit| {
            if big_endian {
                unit.to_be_bytes()
            } else {
                unit.to_le_bytes()
            }
        })
        .collect()
}

#[test]
fn utf16_without_a_byte_order_mark_is_a_coverage_skip_in_every_mode() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "SyntheticNeedle\n");
    fs::write(repo.join(".gitignore"), "/.doxguard/reports/\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "base"],
    );
    let text = format!("owner = {NEEDLE}\r\n");
    fs::write(repo.join("le.txt"), utf16(&text, false)).unwrap();
    fs::write(repo.join("be.txt"), utf16(&text, true)).unwrap();
    git(&repo, &["add", "le.txt", "be.txt"]);

    let skipped = |args: &[&str]| {
        let output = run(&repo, args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        for name in ["le.txt", "be.txt"] {
            assert!(
                stderr.lines().any(|line| line.contains("WARN: skipped")
                    && line.contains(name)
                    && line.contains("UTF-16")),
                "{args:?}: {stderr}"
            );
        }
    };
    skipped(&["scan", "--staged", "--block", "--strict"]);
    skipped(&["scan", "--all-tracked", "--block", "--strict"]);
    skipped(&[
        "scan", "--path", "le.txt", "--path", "be.txt", "--block", "--strict",
    ]);
    let review = run(&repo, &["review", "--staged", "--strict"]);
    assert_eq!(review.status.code(), Some(1), "{}", stderr(&review));
    assert!(
        String::from_utf8_lossy(&review.stdout).contains("2 coverage skips"),
        "{}",
        String::from_utf8_lossy(&review.stdout)
    );
    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "utf-16"],
    );
    skipped(&["scan", "--history", "--block", "--strict"]);
}

#[test]
fn a_file_that_looks_like_utf16_keeps_its_findings_in_every_mode() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "SyntheticNeedle\n");
    fs::write(repo.join(".gitignore"), "/.doxguard/reports/\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "base"],
    );
    // NUL separated fields: the start reads like UTF-16, the term is plain text.
    fs::write(repo.join("fields.dat"), format!("1\x002\0{NEEDLE}\0\n")).unwrap();
    git(&repo, &["add", "fields.dat"]);
    // The findings alone must stop the gate, without `failOnSkip`.
    let found = |args: &[&str]| {
        let output = run(&repo, args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains("BLOCKED"), "{args:?}: {stderr}");
        assert!(stderr.contains("fields.dat:1"), "{args:?}: {stderr}");
        assert!(
            stderr
                .lines()
                .any(|line| line.contains("WARN: skipped fields.dat") && line.contains("UTF-16")),
            "{args:?}: {stderr}"
        );
    };
    found(&["scan", "--staged", "--block"]);
    found(&["scan", "--all-tracked", "--block"]);
    found(&["scan", "--path", "fields.dat", "--block"]);
    let review = run(&repo, &["review", "--staged"]);
    let stdout = String::from_utf8_lossy(&review.stdout).into_owned();
    assert!(stdout.contains("1 findings"), "{stdout}");
    assert!(stdout.contains("1 coverage skips"), "{stdout}");
    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "fields"],
    );
    found(&["scan", "--history", "--block"]);
}

#[test]
fn utf16_text_that_does_not_start_with_ascii_is_a_coverage_skip() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "SyntheticNeedle\n");
    for (name, text) in [
        ("kana.txt", format!("あい {NEEDLE}")),
        ("quote.txt", format!("“{NEEDLE}”")),
        ("mixed.txt", format!("Aあ {NEEDLE}")),
        ("later-line.txt", format!("あい\nう\n{NEEDLE}\n")),
        ("line-ends.txt", "あい\r\nうえ\r\n".to_owned()),
    ] {
        for big_endian in [false, true] {
            fs::write(repo.join(name), utf16(&text, big_endian)).unwrap();
            git(&repo, &["add", name]);
            for args in [
                &["scan", "--path", name, "--block", "--strict"][..],
                &["scan", "--staged", "--block", "--strict"][..],
            ] {
                let output = run(&repo, args);
                let stderr = stderr(&output);
                assert_eq!(output.status.code(), Some(1), "{name}: {stderr}");
                assert!(
                    stderr.lines().any(|line| line.contains("WARN: skipped")
                        && line.contains(name)
                        && line.contains("UTF-16")),
                    "{name}, big endian {big_endian}: {stderr}"
                );
            }
            git(&repo, &["rm", "-q", "--cached", name]);
        }
    }
}

#[test]
fn text_that_only_holds_a_nul_byte_is_still_scanned() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "SyntheticNeedle\n");
    // A NUL later in the text, and one at the start, are not the UTF-16 pattern.
    fs::write(repo.join("later.txt"), format!("a\0bcd {NEEDLE}\n")).unwrap();
    fs::write(repo.join("short.txt"), "a\0b").unwrap();
    // NUL separated records with some one-letter fields, and binary numbers.
    fs::write(repo.join("records.txt"), "name\x001\x002\0value\0\n").unwrap();
    fs::write(repo.join("numbers.dat"), [1, 0, 9, 0, 2, 0, 5, 0, 1, 0]).unwrap();
    git(
        &repo,
        &[
            "add",
            "later.txt",
            "short.txt",
            "records.txt",
            "numbers.dat",
        ],
    );
    let output = run(&repo, &["scan", "--staged", "--block", "--strict"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("later.txt:1"), "{stderr}");
    assert!(!stderr.contains("WARN: skipped"), "{stderr}");
}

#[test]
fn an_empty_watchlist_warns_without_require_watchlists() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "# every term was removed\n");
    fs::write(repo.join("note.txt"), "safe\n").unwrap();
    git(&repo, &["add", "note.txt"]);
    let output = run(&repo, &["scan", "--staged", "--block", "--strict"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("no active terms"), "{stderr}");
    assert!(!stderr.contains("terms.txt"), "{stderr}");
}

#[test]
fn a_scan_below_the_root_uses_the_root_config_and_watchlist() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "SyntheticNeedle\n");
    let package = repo.join("packages/a");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("note.txt"), NEEDLE).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name": "synthetic-package", "version": "0.0.0"}"#,
    )
    .unwrap();
    for args in [
        &["scan", "--path", "note.txt", "--block"][..],
        &["scan", "--path", ".", "--block"][..],
        &["scan", "--packaged", "--block"][..],
    ] {
        let output = run(&package, args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains("note.txt:1"), "{args:?}: {stderr}");
        assert!(!stderr.contains("no doxguard.config.json"), "{stderr}");
    }

    // A relative watchlist path in the root config starts at the root.
    fs::write(
        repo.join("doxguard.config.json"),
        r#"{"watchlists": [{"type": "lines", "path": "../terms.txt"}]}"#,
    )
    .unwrap();
    let output = run(&package, &["scan", "--path", "note.txt", "--block"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));

    // A config in the working directory still comes first.
    fs::write(package.join("doxguard.config.json"), "{}").unwrap();
    let output = run(&package, &["scan", "--path", "note.txt", "--block"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    // With neither, the scan still says that it ran without a watchlist.
    fs::remove_file(package.join("doxguard.config.json")).unwrap();
    fs::remove_file(repo.join("doxguard.config.json")).unwrap();
    let output = run(&package, &["scan", "--path", "note.txt", "--block"]);
    assert!(
        stderr(&output).contains("no doxguard.config.json found"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn places_in_the_root_config_stay_relative_to_the_root() {
    let temp = tempdir().unwrap();
    // On Unix the working directory of a process is spelled without links, and the
    // temporary directory of macOS is below one. The absolute path must match it.
    let root = if cfg!(unix) {
        temp.path().canonicalize().unwrap()
    } else {
        temp.path().to_owned()
    };
    let repo = repository(&root, "SyntheticNeedle\n");
    let package = repo.join("packages/a");
    for directory in ["generated", "fixtures", "press"] {
        fs::create_dir_all(package.join(directory)).unwrap();
        fs::write(
            package.join(directory).join("note.txt"),
            format!("{}{NEEDLE}\n", private_host_line()),
        )
        .unwrap();
    }
    let config = serde_json::json!({
        "watchlists": [{"type": "lines", "path": temp.path().join("terms.txt")}],
        // `generated/` and `press/` name directories at the root, not in the package.
        "exemptPaths": ["generated/", "packages/a/fixtures/"],
        "allow": {"namesInPaths": [
            {"name": NEEDLE, "paths": ["press/", "packages/a/fixtures/"], "reason": "synthetic"}
        ]}
    });
    fs::write(repo.join("doxguard.config.json"), config.to_string()).unwrap();
    let absolute = package.to_str().unwrap();
    for root in [".", absolute] {
        let output = run(&package, &["scan", "--path", root, "--format", "json"]);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut found: Vec<_> = report["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| {
                let file = hit["file"].as_str().unwrap().replace('\\', "/");
                let mut parts = file.rsplit('/');
                parts.next();
                format!("{}:{}", parts.next().unwrap(), hit["line_number"])
            })
            .collect();
        found.sort();
        assert_eq!(
            found,
            ["generated:1", "generated:2", "press:1", "press:2"],
            "{root}: {report}"
        );
    }
}

#[test]
fn a_path_that_leaves_an_exempt_directory_is_not_exempt() {
    let temp = tempdir().unwrap();
    let cwd = temp.path();
    fs::create_dir(cwd.join("generated")).unwrap();
    fs::write(cwd.join("note.txt"), private_host_line()).unwrap();
    fs::write(
        cwd.join("doxguard.config.json"),
        r#"{"exemptPaths": ["generated/"]}"#,
    )
    .unwrap();
    let output = run(cwd, &["scan", "--path", "generated/../note.txt", "--block"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
}

#[test]
fn a_report_only_run_with_findings_says_that_it_does_not_stop_anything() {
    let temp = tempdir().unwrap();
    let cwd = temp.path();
    fs::write(cwd.join("doxguard.config.json"), "{}").unwrap();
    fs::write(cwd.join("note.txt"), private_host_line()).unwrap();
    let note = "NOTE: report only";
    let output = run(cwd, &["scan", "--path", "note.txt", "--strict"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stderr(&output).contains(note), "{}", stderr(&output));
    assert!(stderr(&output).contains("--block"), "{}", stderr(&output));

    for args in [
        &["scan", "--path", "note.txt", "--strict", "--block"][..],
        &["scan", "--path", "doxguard.config.json", "--strict"][..],
    ] {
        let output = run(cwd, args);
        assert!(!stderr(&output).contains(note), "{}", stderr(&output));
    }
}

#[test]
fn a_config_saved_with_a_byte_order_mark_is_read() {
    let temp = tempdir().unwrap();
    let cwd = temp.path();
    fs::write(
        cwd.join("doxguard.config.json"),
        "\u{feff}{\"structural\": {\"privateIp\": false}}",
    )
    .unwrap();
    fs::write(cwd.join("note.txt"), private_host_line()).unwrap();
    let output = run(cwd, &["scan", "--path", "note.txt", "--block"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn a_partial_allow_keeps_the_default_email_domains_and_every_other_stop() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "SyntheticNeedle\nPublic Product\n");
    fs::write(
        repo.join("note.txt"),
        format!(
            "user@example.com\n1+user@users.noreply.github.com\nuser{AT}sample.test\n\
             {NEEDLE}@example.com\nPublic Product\n192.168.50.9\n"
        ),
    )
    .unwrap();
    // The lines that stop the scan, once each.
    let stopped = |allow: serde_json::Value| {
        let config = serde_json::json!({
            "watchlists": [{"type": "lines", "path": temp.path().join("terms.txt")}],
            "allow": allow
        });
        fs::write(repo.join("doxguard.config.json"), config.to_string()).unwrap();
        let output = run(&repo, &["scan", "--path", "note.txt", "--format", "json"]);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut lines: Vec<_> = report["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["line_number"].as_u64().unwrap())
            .collect();
        lines.dedup();
        lines
    };
    assert_eq!(stopped(serde_json::json!({})), [3, 4, 5, 6]);
    // Other settings leave the default domains alone, and allow nothing else.
    assert_eq!(
        stopped(serde_json::json!({"names": ["Public Product"]})),
        [3, 4, 6]
    );
    assert_eq!(
        stopped(serde_json::json!({"disallowBareAllow": true})),
        [3, 4, 5, 6]
    );
    // A written list replaces the default, also an empty one.
    assert_eq!(
        stopped(serde_json::json!({"emailDomains": ["sample.test"]})),
        [1, 2, 4, 5, 6]
    );
    assert_eq!(
        stopped(serde_json::json!({"emailDomains": []})),
        [1, 2, 3, 4, 5, 6]
    );
}

/// Hiragana only: every byte of it in UTF-16 is also ASCII.
const KANA: &str = "さくたのつえ";

#[test]
fn kana_in_utf16_without_a_byte_order_mark_is_found_in_every_mode() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), &format!("{KANA}\n"));
    fs::write(repo.join(".gitignore"), "/.doxguard/reports/\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "base"],
    );
    let names = [
        "le-lines.txt",
        "be-lines.txt",
        "le-no-end.txt",
        "be-no-end.txt",
    ];
    for name in names {
        let text = if name.contains("lines") {
            format!("あい\n「{KANA}」\n")
        } else {
            KANA.to_owned()
        };
        fs::write(repo.join(name), utf16(&text, name.starts_with("be"))).unwrap();
    }
    git(&repo, &["add", "."]);
    let found = |args: &[&str]| {
        let args = [&["scan", "--block", "--show-matches"], args].concat();
        let output = run(&repo, &args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        for name in names {
            let line = if name.contains("lines") { 2 } else { 1 };
            assert!(
                stderr.contains(&format!("{name}:{line}\n")),
                "{args:?}: {stderr}"
            );
        }
        assert!(stderr.contains(KANA), "{args:?}: {stderr}");
    };
    found(&["--staged"]);
    found(&["--diff"]);
    found(&["--all-tracked"]);
    let paths: Vec<_> = names.iter().flat_map(|name| ["--path", name]).collect();
    found(&paths);

    let review = run(&repo, &["review", "--staged"]);
    let stdout = String::from_utf8_lossy(&review.stdout).into_owned();
    assert!(stdout.contains("4 findings"), "{stdout}");
    let report = fs::read_dir(repo.join(".doxguard/reports"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let html = fs::read_to_string(report.path()).unwrap();
    assert!(
        html.contains(&format!(r"1: あい\n2: 「{KANA}」")),
        "context"
    );
    assert!(!html.contains(r#""change":"existing""#));

    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "kana"],
    );
    found(&["--history"]);
}

#[test]
fn a_staged_utf16_line_is_new_although_git_counts_lines_differently() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), &format!("{KANA}\nふたつのこと\n"));
    let config = serde_json::json!({
        "watchlists": [{"type": "lines", "path": temp.path().join("terms.txt")}],
        "noise": {"stagedAddedLinesOnly": true}
    });
    fs::write(repo.join("doxguard.config.json"), config.to_string()).unwrap();
    // `《` holds a byte that Git takes for a line end.
    let before = "《《《\nふたつのこと\n";
    fs::write(repo.join("note.txt"), utf16(before, false)).unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &["-c", "core.hooksPath=/dev/null", "commit", "-qm", "base"],
    );
    let after = format!("{before}《ここ《{KANA}\n");
    fs::write(repo.join("note.txt"), utf16(&after, false)).unwrap();
    git(&repo, &["add", "."]);
    let output = run(&repo, &["scan", "--staged", "--block", "--show-matches"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("note.txt:3\n"), "{stderr}");
    assert!(!stderr.contains("note.txt:2\n"), "{stderr}");
    assert!(stderr.contains("suppressed hits: 1"), "{stderr}");
}

#[test]
fn ascii_text_is_not_taken_for_utf16_kana() {
    let temp = tempdir().unwrap();
    // `あい` in UTF-16LE is the ASCII text `B0D0`.
    let repo = repository(temp.path(), "あい\n");
    fs::write(repo.join("codes.txt"), "10\nB0D0B0D0\nB0D0\n").unwrap();
    fs::write(repo.join("one-line.txt"), "10 B0D0B0D0 end").unwrap();
    fs::write(repo.join("records.txt"), "name\0value\0\n").unwrap();
    git(&repo, &["add", "."]);
    let output = run(&repo, &["scan", "--staged", "--block", "--strict"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}
