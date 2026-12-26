//! Watchlist terms and text that look the same but are stored differently:
//! combining marks (always matched) and character width (`noise.widthInsensitive`).

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};
use tempfile::tempdir;

/// `ガギ商会` with one character per syllable, and with combining marks.
const COMPOSED: &str = "ガギ商会";
const DECOMPOSED: &str = "カ\u{3099}キ\u{3099}商会";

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
    git(cwd, &["add", "."]);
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

/// A repository whose watchlist holds `terms`, with `settings` added to its config.
fn repository(root: &Path, terms: &str, settings: Value) -> PathBuf {
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    fs::write(root.join("terms.txt"), terms).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Fixture Author"]);
    git(&repo, &["config", "user.email", "fixture@example.com"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.precomposeunicode", "false"]);
    let mut config = settings;
    config["watchlists"] = json!([{"type": "lines", "path": root.join("terms.txt")}]);
    fs::write(repo.join("doxguard.config.json"), config.to_string()).unwrap();
    fs::write(repo.join(".gitignore"), "/.doxguard/reports/\n").unwrap();
    commit(&repo);
    repo
}

fn scan(cwd: &Path, args: &[&str]) -> Value {
    let args = [&["scan", "--format", "json"], args].concat();
    let output = doxguard(cwd, &args);
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

/// `(file, line, matched)` of every hit.
fn hits(report: &Value) -> Vec<(String, u64, String)> {
    report["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| {
            (
                hit["file"].as_str().unwrap().to_owned(),
                hit["line_number"].as_u64().unwrap(),
                hit["matched"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// The matches in `text`, scanned as one file.
fn matched(repo: &Path, text: &str) -> Vec<String> {
    fs::write(repo.join("note.txt"), text).unwrap();
    let report = scan(repo, &["--path", "note.txt", "--show-matches"]);
    hits(&report).into_iter().map(|hit| hit.2).collect()
}

#[test]
fn a_term_is_found_however_its_marks_are_stored_in_every_mode() {
    for (term, text) in [(COMPOSED, DECOMPOSED), (DECOMPOSED, COMPOSED)] {
        let temp = tempdir().unwrap();
        let repo = repository(temp.path(), &format!("{term}\n"), json!({}));
        fs::write(repo.join("note.txt"), format!("safe\nowner: {text}\n")).unwrap();
        git(&repo, &["add", "note.txt"]);
        let expected = [("note.txt".to_owned(), 2, text.to_owned())];
        for mode in [
            &["--staged"][..],
            &["--diff"],
            &["--all-tracked"],
            &["--path", "note.txt"],
        ] {
            let report = scan(&repo, &[mode, &["--show-matches"]].concat());
            assert_eq!(hits(&report), expected, "{mode:?}");
        }
        let review = doxguard(&repo, &["review", "--staged"]);
        let stdout = String::from_utf8_lossy(&review.stdout).into_owned();
        assert!(stdout.contains("1 findings"), "{stdout}");
        commit(&repo);
        let report = scan(&repo, &["--history", "--show-matches"]);
        assert_eq!(hits(&report), expected, "history");
    }
}

#[test]
fn an_accented_capital_is_found_with_ascii_case_ignored() {
    // `É` stored as `E` and a mark holds an ASCII letter; stored as one character it does not.
    let composed = "\u{c9}mile Zed";
    let decomposed = "E\u{301}mile Zed";
    for (term, text) in [(composed, decomposed), (decomposed, composed)] {
        let temp = tempdir().unwrap();
        let settings = json!({"noise": {"asciiCaseInsensitive": true}});
        let repo = repository(temp.path(), &format!("{term}\n"), settings);
        assert_eq!(matched(&repo, text), [text]);
        assert_eq!(matched(&repo, term), [term]);
    }
    // Between two letters stored as one character each, only ASCII ignores case.
    let temp = tempdir().unwrap();
    let settings = json!({"noise": {"asciiCaseInsensitive": true}});
    let repo = repository(temp.path(), &format!("{composed}\n"), settings);
    assert_eq!(matched(&repo, "\u{c9}MILE ZED"), ["\u{c9}MILE ZED"]);
    assert!(matched(&repo, "\u{e9}mile zed").is_empty());
    assert!(matched(&repo, "\u{e9}mile zed カ\u{3099}").is_empty());
}

#[test]
fn a_different_letter_is_not_the_same_term() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), "サカ\nカ商会\nresume\n", json!({}));
    // Decomposed text exists on the line, so the folded comparison runs.
    let other = "ハ\u{309a}";
    assert!(matched(&repo, &format!("{other} サガ ガ商会 résumé\n")).is_empty());
}

#[test]
fn a_file_name_in_the_other_spelling_is_found_and_hidden() {
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), &format!("{COMPOSED}\n"), json!({}));
    let directory = repo.join(COMPOSED);
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join(format!("{DECOMPOSED}.md")), "safe\n").unwrap();
    git(&repo, &["add", "."]);
    let output = doxguard(&repo, &["scan", "--staged", "--block"]);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("[redacted]/[redacted].md:0"),
        "both spellings must be hidden: {stderr}"
    );
}

#[test]
fn both_spellings_in_the_list_give_one_finding_per_text() {
    let temp = tempdir().unwrap();
    let repo = repository(
        temp.path(),
        &format!("{COMPOSED}\n{DECOMPOSED}\n"),
        json!({}),
    );
    assert_eq!(matched(&repo, &format!("{COMPOSED}\n")), [COMPOSED]);
    assert_eq!(matched(&repo, &format!("{DECOMPOSED}\n")), [DECOMPOSED]);
}

#[test]
fn exceptions_reach_the_other_spelling_but_do_not_drop_listed_terms() {
    // The allowed name stays allowed. The term listed in the other spelling is
    // still found in its own spelling, as before.
    let temp = tempdir().unwrap();
    let repo = repository(
        temp.path(),
        &format!("{DECOMPOSED}\n"),
        json!({"allow": {"names": [COMPOSED]}}),
    );
    assert!(matched(&repo, &format!("{COMPOSED}\n")).is_empty());
    assert_eq!(matched(&repo, &format!("{DECOMPOSED}\n")), [DECOMPOSED]);

    // An inline directive can name the value as the line spells it.
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), &format!("{COMPOSED}\n"), json!({}));
    for token in [COMPOSED, DECOMPOSED] {
        let line = format!("{DECOMPOSED} // doxguard: allow {token}\n");
        assert!(matched(&repo, &line).is_empty(), "{line}");
    }
    assert_eq!(
        matched(
            &repo,
            &format!("{DECOMPOSED} // doxguard: allow unrelated\n")
        ),
        [DECOMPOSED]
    );
}

#[test]
fn width_is_ignored_only_when_configured() {
    let terms = "ガギ商会\nAcme Example\nＸＹ-01\n";
    let line = "ｶﾞｷﾞ商会 Ａｃｍｅ\u{3000}Ｅｘａｍｐｌｅ XY-01\n";
    let temp = tempdir().unwrap();
    let repo = repository(temp.path(), terms, json!({}));
    assert!(matched(&repo, line).is_empty());

    let temp = tempdir().unwrap();
    let settings = json!({"noise": {"widthInsensitive": true}});
    let repo = repository(temp.path(), terms, settings);
    let mut found = matched(&repo, line);
    found.sort();
    let mut expected = ["ｶﾞｷﾞ商会", "Ａｃｍｅ\u{3000}Ｅｘａｍｐｌｅ", "XY-01"];
    expected.sort_unstable();
    assert_eq!(found, expected);
    // An ASCII line is compared with a full-width term too.
    assert_eq!(matched(&repo, "XY-01\n"), ["XY-01"]);
    assert!(matched(&repo, "ＡＣＭＥ ｅｘａｍｐｌｅ\n").is_empty());

    // With the case option, and the word boundary of short terms.
    let temp = tempdir().unwrap();
    let settings = json!({"noise": {
        "widthInsensitive": true, "asciiCaseInsensitive": true, "shortNeedleMaxLength": 3
    }});
    let repo = repository(temp.path(), "Acme Example\nabc\n", settings);
    assert_eq!(
        matched(&repo, "ＡＣＭＥ ｅｘａｍｐｌｅ ＸＡＢＣ\n"),
        ["ＡＣＭＥ ｅｘａｍｐｌｅ"]
    );
    assert_eq!(matched(&repo, "「ＡＢＣ」\n"), ["ＡＢＣ"]);
}

#[test]
fn an_existing_directory_name_in_the_other_spelling_is_not_a_new_finding() {
    let temp = tempdir().unwrap();
    let repo = repository(
        temp.path(),
        &format!("{COMPOSED}\n"),
        json!({"noise": {"stagedAddedLinesOnly": true}}),
    );
    let directory = repo.join(DECOMPOSED);
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("first.md"), "safe\n").unwrap();
    commit(&repo);
    fs::write(directory.join("second.md"), "safe\n").unwrap();
    git(&repo, &["add", "."]);
    let report = scan(&repo, &["--staged"]);
    assert_eq!(report["baseline_suppressed_hits"], 1, "{report}");
    assert!(hits(&report).is_empty(), "{report}");
    // Without the baseline the review lists it, as an existing name.
    let config = json!({"watchlists": [{"type": "lines", "path": temp.path().join("terms.txt")}]});
    fs::write(temp.path().join("review.json"), config.to_string()).unwrap();
    let review = doxguard(&repo, &["review", "--staged", "--config", "../review.json"]);
    assert_eq!(review.status.code(), Some(1));
    let report = fs::read_dir(repo.join(".doxguard/reports"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let html = fs::read_to_string(report.path()).unwrap();
    assert!(html.contains(r#""change":"existing""#));
}
