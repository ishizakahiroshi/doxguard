//! Watchlist matching on file and directory names. Synthetic fixtures only.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

const NEEDLE: &str = "SyntheticNeedle";

fn command(program: &str, cwd: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(cwd);
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("GIT_") || name.starts_with("DOXGUARD_") {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", cwd.join("absent-global.gitconfig"))
        .env("GIT_CONFIG_SYSTEM", cwd.join("absent-system.gitconfig"));
    command
}

fn git(cwd: &Path, args: &[&str]) {
    let result = command("git", cwd).args(args).output().unwrap();
    assert!(
        result.status.success(),
        "git: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

/// A repository at `cwd` (created) whose watchlist lives next to it, outside
/// the repository, so no tracked file carries the word in its content.
fn repo(cwd: &Path, settings: Value) {
    fs::create_dir_all(cwd).unwrap();
    git(cwd, &["init", "-q"]);
    git(cwd, &["config", "user.name", "Synthetic Fixture"]);
    git(cwd, &["config", "user.email", "fixture@example.com"]);
    git(cwd, &["config", "core.hooksPath", "no-hooks"]);
    let needles = cwd.parent().unwrap().join("needles.txt");
    fs::write(&needles, format!("{NEEDLE}\n")).unwrap();
    let mut config = serde_json::json!({
        "watchlists": [{"type": "lines", "path": needles.to_str().unwrap(), "label": "synthetic"}],
        "requireWatchlists": true,
        "structural": {"windowsPath": false, "posixHome": false, "privateIp": false, "email": false},
        "noise": {"asciiCaseInsensitive": true}
    });
    if let Value::Object(extra) = settings {
        for (key, value) in extra {
            config[key] = value;
        }
    }
    fs::write(cwd.join("doxguard.config.json"), config.to_string()).unwrap();
    git(cwd, &["add", "doxguard.config.json"]);
    git(cwd, &["commit", "-qm", "synthetic baseline"]);
}

fn scan(cwd: &Path, args: &[&str]) -> (Option<i32>, Value, String) {
    let mut full = vec!["scan", "--block", "--format", "json"];
    full.extend_from_slice(args);
    let output: Output = command(env!("CARGO_BIN_EXE_doxguard"), cwd)
        .args(&full)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let report = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("no JSON report; stderr={stderr}"));
    (output.status.code(), report, stderr)
}

fn path_hits(report: &Value) -> Vec<&Value> {
    report["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hit| hit["line_number"] == 0)
        .collect()
}

fn write(cwd: &Path, relative: &str, body: &[u8]) {
    let path = cwd.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn a_watchlist_word_in_a_path_blocks_every_mode() {
    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(cwd, serde_json::json!({}));
    // Clean content: only the directory name and the file name carry the word.
    write(
        cwd,
        &format!("clients/{NEEDLE}/notes.md"),
        b"meeting notes\n",
    );
    write(cwd, "docs/syntheticneedle.md", b"");
    // A binary is never read, but its name is still checked.
    write(cwd, &format!("images/{NEEDLE}.png"), b"\x89PNG");
    git(cwd, &["add", "clients", "docs", "images"]);

    for mode in [
        &["--staged"][..],
        &["--all-tracked"][..],
        &["--path", "clients", "--path", "docs", "--path", "images"][..],
    ] {
        let (code, report, _) = scan(cwd, &[mode, &["--show-matches"]].concat());
        assert_eq!(code, Some(1), "{mode:?}: {report}");
        let hits = path_hits(&report);
        assert_eq!(hits.len(), 3, "{mode:?}: {report}");
        for hit in &hits {
            assert_eq!(hit["kind"], "watchlist");
            assert_eq!(hit["source"], "path: synthetic");
            assert!(
                hit["matched"]
                    .as_str()
                    .unwrap()
                    .eq_ignore_ascii_case(NEEDLE),
                "{hit}"
            );
        }
        assert_eq!(report["hits"].as_array().unwrap().len(), 3, "{report}");
    }

    git(cwd, &["commit", "-qm", "synthetic names"]);
    let (code, report, _) = scan(cwd, &["--history"]);
    assert_eq!(code, Some(1), "{report}");
    let hits = path_hits(&report);
    assert_eq!(hits.len(), 3, "{report}");
    assert!(hits.iter().all(|hit| hit["blob_oid"].is_string()));
}

#[test]
fn a_path_hit_is_redacted_in_reports_and_warnings() {
    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(cwd, serde_json::json!({"maxFileSize": 20}));
    // Oversize, so the skip warning names the file too.
    write(cwd, &format!("{NEEDLE}/big.txt"), &[b'0'; 64]);
    git(cwd, &["add", "--all"]);
    let (code, report, stderr) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(1));
    let text = report.to_string();
    assert!(!text.contains(NEEDLE), "{text}");
    assert!(!stderr.contains(NEEDLE), "{stderr}");
    assert_eq!(path_hits(&report).len(), 1, "{report}");
    assert_eq!(report["hits"][0]["file"], "[redacted]/big.txt");
}

#[test]
fn allow_names_and_short_word_boundaries_apply_to_paths() {
    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(cwd, serde_json::json!({"allow": {"names": [NEEDLE]}}));
    write(cwd, &format!("{NEEDLE}.md"), b"");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(0), "{report}");

    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(
        cwd,
        serde_json::json!({"noise": {"shortNeedleMaxLength": 20}}),
    );
    // Inside a longer ASCII word: no hit. Between separators: hit.
    write(cwd, &format!("x{NEEDLE}y.md"), b"");
    write(cwd, &format!("a/{NEEDLE}_b.md"), b"");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(1), "{report}");
    let hits = path_hits(&report);
    assert_eq!(hits.len(), 1, "{report}");
    assert!(hits[0]["file"].as_str().unwrap().ends_with("_b.md"));
}

#[test]
fn the_staged_baseline_keeps_new_paths_and_suppresses_paths_already_in_head() {
    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(
        cwd,
        serde_json::json!({"noise": {"stagedAddedLinesOnly": true}}),
    );
    write(cwd, &format!("{NEEDLE}.md"), b"first\n");
    git(cwd, &["add", "--all"]);
    git(cwd, &["commit", "-qm", "existing name"]);
    // An edit to a file whose name is already in HEAD is not a new finding.
    write(cwd, &format!("{NEEDLE}.md"), b"first\nsecond\n");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["baseline_suppressed_hits"], 1, "{report}");
    // A new path with the word is.
    write(cwd, &format!("more/{NEEDLE}.txt"), b"x\n");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(path_hits(&report).len(), 1, "{report}");
}

#[test]
fn the_staged_baseline_judges_each_name_hit_by_the_part_of_the_path_it_is_in() {
    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(
        cwd,
        serde_json::json!({"noise": {"stagedAddedLinesOnly": true}}),
    );
    write(cwd, &format!("{NEEDLE}/a.md"), b"first\n");
    git(cwd, &["add", "--all"]);
    git(cwd, &["commit", "-qm", "existing directory name"]);
    // A new file in a directory whose name is already in HEAD adds no new name.
    write(cwd, &format!("{NEEDLE}/b.md"), b"second\n");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["baseline_suppressed_hits"], 1, "{report}");
    // A new file name carrying the word in that directory is still new, and so
    // is the same word in a directory that is not in HEAD.
    write(cwd, &format!("{NEEDLE}/{NEEDLE}-c.md"), b"third\n");
    write(cwd, &format!("other/{NEEDLE}/d.md"), b"fourth\n");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(1), "{report}");
    let mut files: Vec<&str> = path_hits(&report)
        .iter()
        .map(|hit| hit["file"].as_str().unwrap())
        .collect();
    files.sort();
    assert_eq!(files.len(), 2, "{report}");
    assert!(files[0].ends_with("-c.md"), "{report}");
    assert!(files[1].ends_with("/d.md"), "{report}");
    // Only b.md. The word is reported once per path, so the -c.md hit (whose
    // first occurrence is the directory already in HEAD) is kept because its
    // file name carries the word again.
    assert_eq!(report["baseline_suppressed_hits"], 1, "{report}");
}

#[test]
fn the_staged_baseline_ignores_a_short_word_inside_a_longer_word_when_placing_a_name_hit() {
    let temp = tempdir().unwrap();
    let cwd = &temp.path().join("repo");
    repo(
        cwd,
        serde_json::json!({"noise": {
            "stagedAddedLinesOnly": true,
            "asciiCaseInsensitive": true,
            "shortNeedleMaxLength": 20
        }}),
    );
    write(cwd, &format!("{NEEDLE}/a.md"), b"first\n");
    git(cwd, &["add", "--all"]);
    git(cwd, &["commit", "-qm", "existing directory name"]);
    // The file name holds the word only inside a longer word, which the
    // short needle boundary does not count, so the only counted occurrence is
    // the directory already in HEAD.
    write(cwd, &format!("{NEEDLE}/x{NEEDLE}y.md"), b"second\n");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["baseline_suppressed_hits"], 1, "{report}");
    // A counted occurrence in the new file name is still new.
    write(cwd, &format!("{NEEDLE}/{NEEDLE}_c.md"), b"third\n");
    git(cwd, &["add", "--all"]);
    let (code, report, _) = scan(cwd, &["--staged"]);
    assert_eq!(code, Some(1), "{report}");
    let hits = path_hits(&report);
    assert_eq!(hits.len(), 1, "{report}");
    assert!(
        hits[0]["file"].as_str().unwrap().ends_with("_c.md"),
        "{report}"
    );
}

#[test]
fn path_mode_matches_only_below_the_working_directory_or_the_named_root() {
    let temp = tempdir().unwrap();
    // The working directory's own location carries the word; it was not
    // named by the scan and must not be matched.
    let cwd = temp.path().join(format!("{NEEDLE}-home")).join("project");
    fs::create_dir_all(&cwd).unwrap();
    repo(&cwd, serde_json::json!({}));
    write(&cwd, "src/clean.md", b"clean\n");
    let absolute = cwd.join("src");
    let absolute = absolute.to_str().unwrap();
    for target in ["src", "src/clean.md", absolute] {
        let (code, report, _) = scan(&cwd, &["--path", target]);
        assert_eq!(code, Some(0), "--path {target}: {report}");
    }
    // Outside the working directory, only the part below the named root counts.
    let outside = temp.path().join(format!("{NEEDLE}-outside"));
    write(&outside, "inner/clean.md", b"clean\n");
    write(&outside, &format!("inner/{NEEDLE}.md"), b"clean\n");
    let (code, report, _) = scan(&cwd, &["--path", outside.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(path_hits(&report).len(), 1, "{report}");
}
