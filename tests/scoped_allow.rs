//! `allow.namesInPaths`: one watchlist term allowed only inside the listed places.
//! Synthetic fixtures only.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::tempdir;

/// The term the entry allows, and a longer term that contains it.
const ALLOWED: &str = "SyntheticAlpha";
const LONGER: &str = "SyntheticAlphaBeta";
const REASON: &str = "Synthetic public mention";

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

fn write(cwd: &Path, relative: &str, body: &str) {
    let path = cwd.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// A repository at `<temp>/repo` and a config at `<temp>/config.json`, outside it,
/// as the entry's terms are private: a committed config would publish them.
fn fixture(temp: &Path, allow: Value) -> (PathBuf, PathBuf) {
    let cwd = temp.join("repo");
    fs::create_dir_all(&cwd).unwrap();
    git(&cwd, &["init", "-q"]);
    git(&cwd, &["config", "user.name", "Synthetic Fixture"]);
    git(&cwd, &["config", "user.email", "fixture@example.com"]);
    git(&cwd, &["config", "core.hooksPath", "no-hooks"]);
    let needles = temp.join("needles.txt");
    fs::write(&needles, format!("{ALLOWED}\n{LONGER}\n")).unwrap();
    let config = temp.join("config.json");
    fs::write(
        &config,
        json!({
            "watchlists": [{"type": "lines", "path": needles.to_str().unwrap(), "label": "synthetic"}],
            "requireWatchlists": true,
            "structural": {"windowsPath": false, "posixHome": false, "privateIp": false, "email": false},
            "allow": allow
        })
        .to_string(),
    )
    .unwrap();
    (cwd, config)
}

fn entry(name: &str, paths: &[&str]) -> Value {
    json!({"name": name, "paths": paths, "reason": REASON})
}

fn run(cwd: &Path, config: &Path, args: &[&str]) -> Output {
    command(env!("CARGO_BIN_EXE_doxguard"), cwd)
        .args(["scan", "--block", "--config", config.to_str().unwrap()])
        .args(args)
        .output()
        .unwrap()
}

fn scan(cwd: &Path, config: &Path, args: &[&str]) -> (Option<i32>, Value, String) {
    let output = run(cwd, config, &[&["--format", "json"], args].concat());
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let report = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("no JSON report; stderr={stderr}"));
    (output.status.code(), report, stderr)
}

/// `(file, line_number, matched)` of every hit, sorted. Needs `--show-matches`.
fn hits(report: &Value) -> Vec<(String, u64, String)> {
    let mut hits: Vec<_> = report["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| {
            (
                hit["file"].as_str().unwrap().replace('\\', "/"),
                hit["line_number"].as_u64().unwrap(),
                hit["matched"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    hits.sort();
    hits
}

const MODES: [&[&str]; 3] = [&["--staged"], &["--all-tracked"], &["--path", "docs"]];

#[test]
fn content_hits_are_allowed_only_inside_the_listed_place_in_every_mode() {
    let temp = tempdir().unwrap();
    let (cwd, config) = fixture(
        temp.path(),
        json!({"namesInPaths": [entry(ALLOWED, &["docs/a/"])]}),
    );
    write(&cwd, "docs/a/x.txt", &format!("mentions {ALLOWED} here\n"));
    write(&cwd, "docs/b/x.txt", &format!("mentions {ALLOWED} here\n"));
    // The longer term is not in the entry, so it still blocks in the allowed place.
    write(&cwd, "docs/a/y.txt", &format!("mentions {LONGER} here\n"));
    git(&cwd, &["add", "docs"]);
    let expected = vec![
        ("docs/a/y.txt".to_owned(), 1, LONGER.to_owned()),
        ("docs/b/x.txt".to_owned(), 1, ALLOWED.to_owned()),
    ];

    for mode in MODES {
        let (code, report, _) = scan(&cwd, &config, &[mode, &["--show-matches"]].concat());
        assert_eq!(code, Some(1), "{mode:?}: {report}");
        assert_eq!(hits(&report), expected, "{mode:?}: {report}");
        // docs/a/x.txt, and the allowed term inside the longer one in docs/a/y.txt.
        assert_eq!(report["scoped_allowed_hits"], 2, "{mode:?}: {report}");
    }

    git(&cwd, &["commit", "-qm", "synthetic content"]);
    let (code, report, _) = scan(&cwd, &config, &["--history", "--show-matches"]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(hits(&report), expected, "{report}");
    assert_eq!(report["scoped_allowed_hits"], 2, "{report}");
}

#[test]
fn name_hits_are_allowed_only_inside_the_listed_place_in_every_mode() {
    let temp = tempdir().unwrap();
    let (cwd, config) = fixture(
        temp.path(),
        json!({"namesInPaths": [entry(ALLOWED, &["docs/a/", "docs/c/one.md"])]}),
    );
    write(&cwd, &format!("docs/a/{ALLOWED}.md"), "clean\n");
    write(&cwd, &format!("docs/a/{ALLOWED}/inner.md"), "clean\n");
    write(&cwd, &format!("docs/a/{LONGER}.md"), "clean\n");
    write(&cwd, &format!("docs/b/{ALLOWED}.md"), "clean\n");
    // A listed file allows only itself, not its neighbours.
    write(&cwd, "docs/c/one.md", &format!("{ALLOWED}\n"));
    write(&cwd, "docs/c/two.md", &format!("{ALLOWED}\n"));
    git(&cwd, &["add", "docs"]);
    let expected = vec![
        (format!("docs/a/{LONGER}.md"), 0, LONGER.to_owned()),
        (format!("docs/b/{ALLOWED}.md"), 0, ALLOWED.to_owned()),
        ("docs/c/two.md".to_owned(), 1, ALLOWED.to_owned()),
    ];

    for mode in MODES {
        let (code, report, _) = scan(&cwd, &config, &[mode, &["--show-matches"]].concat());
        assert_eq!(code, Some(1), "{mode:?}: {report}");
        assert_eq!(hits(&report), expected, "{mode:?}: {report}");
        // Two names in docs/a/, the term inside the longer name, docs/c/one.md.
        assert_eq!(report["scoped_allowed_hits"], 4, "{mode:?}: {report}");
    }

    git(&cwd, &["commit", "-qm", "synthetic names"]);
    let (code, report, _) = scan(&cwd, &config, &["--history", "--show-matches"]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(hits(&report), expected, "{report}");
    assert_eq!(report["scoped_allowed_hits"], 4, "{report}");
}

#[test]
fn reports_count_allowed_hits_without_showing_them() {
    let temp = tempdir().unwrap();
    let (cwd, config) = fixture(
        temp.path(),
        json!({"namesInPaths": [entry(ALLOWED, &["docs/a/"])]}),
    );
    write(
        &cwd,
        "docs/a/x.txt",
        &format!("{ALLOWED}\n{ALLOWED} again\n"),
    );
    write(&cwd, &format!("docs/a/{ALLOWED}.md"), "clean\n");
    git(&cwd, &["add", "docs"]);

    let (code, report, stderr) = scan(&cwd, &config, &["--staged"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["scoped_allowed_hits"], 3, "{report}");
    assert!(!report.to_string().contains(ALLOWED), "{report}");
    assert!(!stderr.contains(ALLOWED), "{stderr}");

    let output = run(&cwd, &config, &["--staged"]);
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Allowed in their paths (allow.namesInPaths): 3 hit(s)"),
        "{stdout}"
    );
    assert!(!stdout.contains(ALLOWED), "{stdout}");
}

#[test]
fn an_entry_whose_term_is_not_loaded_is_named_by_number_only() {
    let temp = tempdir().unwrap();
    let unknown = "SyntheticUnknownTerm";
    let (cwd, config) = fixture(
        temp.path(),
        json!({"namesInPaths": [
            entry(unknown, &["docs/unknown-place/"]),
            entry(ALLOWED, &["docs/a/"]),
            entry(LONGER, &["docs/a/"])
        ], "names": [LONGER]}),
    );
    write(&cwd, "docs/a/x.txt", "clean\n");
    git(&cwd, &["add", "docs"]);
    for history in [false, true] {
        let mode = if history {
            git(&cwd, &["commit", "-qm", "synthetic"]);
            "--history"
        } else {
            "--staged"
        };
        let (code, report, stderr) = scan(&cwd, &config, &[mode]);
        assert_eq!(code, Some(0), "{mode}: {report}");
        // `allow.names` removed the longer term from the loaded needles, so its
        // entry allows nothing either.
        let warning = "WARN: allow.namesInPaths entries #1, #3 name no loaded watchlist term";
        let warnings: Vec<&str> = report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .filter(|warning| warning.contains("namesInPaths"))
            .collect();
        assert_eq!(warnings.len(), 1, "{mode}: {report}");
        assert!(warnings[0].starts_with(warning), "{mode}: {report}");
        for value in [unknown, "unknown-place", REASON, LONGER] {
            assert!(!report.to_string().contains(value), "{mode}: {report}");
            assert!(!stderr.contains(value), "{mode}: {stderr}");
        }
    }

    // With no needle loaded at all (a CI run without the private watchlist),
    // every entry would be named, so none is.
    let config = temp.path().join("bare.json");
    fs::write(
        &config,
        json!({"allow": {"namesInPaths": [entry(unknown, &["docs/"])]}}).to_string(),
    )
    .unwrap();
    let (code, report, _) = scan(&cwd, &config, &["--all-tracked"]);
    assert_eq!(code, Some(0), "{report}");
    assert!(!report.to_string().contains("namesInPaths"), "{report}");
}

#[test]
fn an_invalid_entry_stops_loading_without_showing_its_values() {
    let temp = tempdir().unwrap();
    let (cwd, _) = fixture(temp.path(), json!({}));
    let name = "SyntheticSecretName";
    let place = "secret-place/";
    let reason = "SyntheticSecretReason";
    let cases = [
        (
            json!({"name": "", "paths": [place], "reason": reason}),
            "entry #1: `name`",
        ),
        (
            json!({"name": " ", "paths": [place], "reason": reason}),
            "entry #1: `name`",
        ),
        (
            json!({"name": name, "paths": [], "reason": reason}),
            "entry #1: `paths`",
        ),
        (
            json!({"name": name, "paths": [place], "reason": " "}),
            "entry #1: `reason`",
        ),
        (
            json!({"name": name, "paths": [place, "secret-place/../out/"], "reason": reason}),
            "entry #1: path #2",
        ),
        (
            json!({"name": name, "paths": ["/secret-place/"], "reason": reason}),
            "entry #1: path #1",
        ),
        (
            json!({"name": name, "paths": ["C:/secret-place/"], "reason": reason}),
            "entry #1: path #1",
        ),
        (
            json!({"name": name, "paths": [place], "reason": reason, "note": "x"}),
            "unknown field `note`",
        ),
        (
            json!({"name": name, "paths": [place]}),
            "missing field `reason`",
        ),
        (
            json!({"name": name, "paths": place, "reason": reason}),
            "invalid type: string, expected an array",
        ),
    ];
    for (index, (entry, expected)) in cases.iter().enumerate() {
        let config = temp.path().join(format!("invalid-{index}.json"));
        fs::write(
            &config,
            json!({"allow": {"namesInPaths": [entry]}}).to_string(),
        )
        .unwrap();
        let output = run(&cwd, &config, &["--staged"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{entry}: {stderr}");
        assert!(stderr.contains(expected), "{entry}: {stderr}");
        for value in [name, "secret-place", reason] {
            assert!(!stderr.contains(value), "{entry}: {stderr}");
        }
    }

    // A string in place of the whole list is not echoed either.
    let config = temp.path().join("invalid-list.json");
    fs::write(
        &config,
        json!({"allow": {"namesInPaths": name}}).to_string(),
    )
    .unwrap();
    let output = run(&cwd, &config, &["--staged"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(!stderr.contains(name), "{stderr}");
}
