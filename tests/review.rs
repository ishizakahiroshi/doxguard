use doxguard::review;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::{TempDir, tempdir};

fn git(cwd: &Path, args: &[&str]) -> Output {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(args)
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}
fn repo() -> TempDir {
    let tmp = tempdir().unwrap();
    git(tmp.path(), &["init", "-q"]);
    git(tmp.path(), &["config", "user.name", "Fixture Author"]);
    git(tmp.path(), &["config", "user.email", "fixture@example.com"]);
    // Explicit hermetic config keeps author environment and watchlists out of all fixtures.
    fs::write(tmp.path().join("review-config.json"), "{}").unwrap();
    tmp
}
fn collect(root: &Path) -> review::Review {
    review::collect(root, Some(&root.join("review-config.json")), true).unwrap()
}
fn ignore(root: &Path) {
    fs::write(root.join(".gitignore"), "/.doxguard/reports/\n").unwrap();
}

#[test]
fn staged_snapshot_and_context_never_use_unstaged_text() {
    let tmp = repo();
    let root = tmp.path();
    // Make line-ending normalization identical on every platform (CI runs Linux/macOS).
    git(root, &["config", "core.autocrlf", "true"]);
    fs::write(
        root.join("space 日本語.txt"),
        "old=192.168.50.9\r\nkeep\r\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture"]);
    fs::write(
        root.join("space 日本語.txt"),
        "old=192.168.50.9\nkeep\nnew=192.168.50.10\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    fs::write(
        root.join("space 日本語.txt"),
        "UNSTAGED_ONLY=192.168.50.11\n",
    )
    .unwrap();
    let result = collect(root);
    assert_eq!(result.findings.len(), 2);
    assert_eq!(result.findings[0].change, "existing");
    assert_eq!(result.findings[1].change, "added");
    assert_eq!(result.findings[1].hit.line_number, 3);
    assert!(!result.findings[1].context.contains("UNSTAGED_ONLY"));
    assert_eq!(result.snapshot, collect(root).snapshot);
    fs::write(root.join("space 日本語.txt"), "changed=192.168.50.12\n").unwrap();
    git(root, &["add", "."]);
    assert_ne!(result.snapshot, collect(root).snapshot);
}

#[test]
fn initial_commit_rename_and_deletion_are_classified() {
    let tmp = repo();
    let root = tmp.path();
    fs::write(
        root.join("old file.txt"),
        "a=192.168.50.9\nb=192.168.50.10\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    assert!(collect(root).findings.iter().all(|f| f.change == "added"));
    git(root, &["commit", "-qm", "fixture"]);
    git(root, &["mv", "old file.txt", "new file.txt"]);
    assert!(
        collect(root)
            .findings
            .iter()
            .all(|f| f.change == "existing")
    );
    git(root, &["commit", "-qm", "rename fixture"]);
    fs::write(root.join("new file.txt"), "a=192.168.50.9\n").unwrap();
    git(root, &["add", "."]);
    let result = collect(root);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].change, "existing");
}

#[test]
fn output_requires_ignore_rejects_tracked_and_never_overwrites() {
    let tmp = repo();
    let root = tmp.path();
    assert!(review::destination(root).is_err());
    assert!(!root.join(".doxguard").exists());
    fs::write(root.join(".gitignore"), "/.doxguard/reports/review.html\n").unwrap();
    assert!(review::destination(root).is_err());
    ignore(root);
    let dir = review::destination(root).unwrap();
    fs::write(root.join("fixture.txt"), "value=192.168.50.9\n").unwrap();
    git(root, &["add", "."]);
    let report = collect(root);
    let path = review::write(&dir, &report).unwrap();
    let before = fs::read(&path).unwrap();
    assert!(review::write(&dir, &report).is_err());
    assert_eq!(before, fs::read(&path).unwrap());
    let status = git(root, &["status", "--porcelain"]);
    assert!(!String::from_utf8_lossy(&status.stdout).contains(".doxguard"));
    git(root, &["add", "-f", ".doxguard/reports"]);
    assert!(review::destination(root).is_err());
}

#[test]
fn html_escapes_hostile_context_and_contains_no_external_assets() {
    let tmp = repo();
    let root = tmp.path();
    fs::write(
        root.join("fixture.txt"),
        "192.168.50.9 </script><img src=https://example.invalid/evil onerror=alert(1)>\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    let html = review::render(&collect(root)).unwrap();
    assert!(!html.contains("</script><img"));
    assert!(html.contains("\\u003c/script\\u003e"));
    assert!(!html.contains("<script src="));
    assert!(html.contains("connect-src 'none'"));
    assert!(html.contains("textContent=text"));
}

#[test]
fn cli_reports_counts_without_values_and_requires_staged() {
    let tmp = repo();
    let root = tmp.path();
    ignore(root);
    fs::write(root.join("fixture.txt"), "value=192.168.50.9\n").unwrap();
    git(root, &["add", "."]);
    let out = Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .current_dir(root)
        .env_remove("DOXGUARD_CONFIG")
        .args(["review", "--staged", "--config", "review-config.json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    for bytes in [&out.stdout, &out.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains("192.168.50.9"));
    }
    assert!(String::from_utf8_lossy(&out.stdout).contains("Review saved:"));
    let out = Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .current_dir(root)
        .arg("review")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn nested_review_resolves_explicit_config_and_watchlist_from_invocation_directory() {
    let tmp = repo();
    let root = tmp.path();
    ignore(root);
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(
        nested.join("review-config.json"),
        r#"{"watchlists":[{"type":"lines","path":"names.txt","label":"fixture"}]}"#,
    )
    .unwrap();
    fs::write(nested.join("names.txt"), "SyntheticReviewNeedle\n").unwrap();
    fs::write(root.join("sibling.txt"), "owner=SyntheticReviewNeedle\n").unwrap();
    git(root, &["add", "sibling.txt"]);

    let out = Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .current_dir(&nested)
        .env("DOXGUARD_CONFIG", "review-config.json")
        .args(["review", "--staged", "--strict"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 findings; 0 coverage skips"));
}

#[cfg(unix)]
#[test]
fn output_refuses_symlinks() {
    let tmp = repo();
    let outside = tempdir().unwrap();
    ignore(tmp.path());
    std::os::unix::fs::symlink(outside.path(), tmp.path().join(".doxguard")).unwrap();
    assert!(review::destination(tmp.path()).is_err());
    assert!(!outside.path().join("reports").exists());
}

#[test]
fn alternate_index_is_preserved_and_used_by_cli() {
    let tmp = repo();
    let root = tmp.path();
    ignore(root);
    fs::write(root.join("fixture.txt"), "192.168.50.9\n").unwrap();
    let index = root.join("alternate-index");
    let out = Command::new("git")
        .current_dir(root)
        .env("GIT_INDEX_FILE", &index)
        .args(["add", "fixture.txt"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let before = fs::read(&index).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .current_dir(root)
        .env_remove("DOXGUARD_CONFIG")
        .env("GIT_INDEX_FILE", &index)
        .args(["review", "--staged", "--config", "review-config.json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 findings"));
    assert_eq!(before, fs::read(index).unwrap());
}

#[test]
fn change_classification_ignores_user_diff_settings_and_pathspec_magic() {
    let tmp = repo();
    let root = tmp.path();
    // Colored hunk headers and diff-less attributes must not turn new lines into "existing".
    git(root, &["config", "color.diff", "always"]);
    // Merged hunks must not turn the unchanged line between them into "added".
    git(root, &["config", "diff.interHunkContext", "5"]);
    fs::write(root.join("gap.txt"), "a=1\nmid=192.168.50.15\nb=1\n").unwrap();
    fs::write(root.join(".gitattributes"), "*.dat -diff\n").unwrap();
    fs::write(root.join("colored.txt"), "a=192.168.50.9\n").unwrap();
    fs::write(root.join("attributes.dat"), "a=192.168.50.10\n").unwrap();
    // A glob-like name must match only itself, not other staged files.
    fs::write(root.join("[x]lob.txt"), "keep\nkeep\nkeep\n").unwrap();
    fs::write(root.join("xlob.txt"), "a=192.168.50.11\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture"]);
    fs::write(
        root.join("[x]lob.txt"),
        "keep\nkeep\nkeep\nb=192.168.50.12\n",
    )
    .unwrap();
    fs::write(root.join("fresh.txt"), "c=192.168.50.13\n").unwrap();
    fs::write(root.join("fresh.dat"), "c=192.168.50.14\n").unwrap();
    fs::write(root.join("gap.txt"), "a=2\nmid=192.168.50.15\nb=2\n").unwrap();
    git(root, &["add", "."]);
    let result = collect(root);
    let change = |file: &str| {
        result
            .findings
            .iter()
            .find(|finding| finding.hit.file == file)
            .unwrap_or_else(|| panic!("no finding for {file}"))
            .change
            .clone()
    };
    assert_eq!(change("fresh.txt"), "added");
    assert_eq!(change("fresh.dat"), "added");
    assert_eq!(change("[x]lob.txt"), "added");
    assert_eq!(change("gap.txt"), "existing");
}

#[test]
fn change_classification_ignores_git_diff_opts_in_the_cli() {
    let tmp = repo();
    let root = tmp.path();
    ignore(root);
    fs::write(root.join("fixture.txt"), "a=192.168.50.9\nkeep\nkeep\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture"]);
    fs::write(
        root.join("fixture.txt"),
        "a=192.168.50.9\nkeep\nkeep\nb=192.168.50.10\n",
    )
    .unwrap();
    git(root, &["add", "fixture.txt"]);
    let out = Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .current_dir(root)
        .env_remove("DOXGUARD_CONFIG")
        .env("GIT_DIFF_OPTS", "-u3")
        .args(["review", "--staged", "--config", "review-config.json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let reports: Vec<_> = fs::read_dir(root.join(".doxguard/reports"))
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].matches(r#""change":"existing""#).count(), 1);
    assert_eq!(reports[0].matches(r#""change":"added""#).count(), 1);
}

#[test]
fn change_filter_offers_every_change_class() {
    let html = review::render(&collect(repo().path())).unwrap();
    let start = html.find(r#"<select id="change""#).unwrap();
    let select = &html[start..start + html[start..].find("</select>").unwrap()];
    let values: Vec<_> = regex::Regex::new(r#"<option value="([^"]*)">"#)
        .unwrap()
        .captures_iter(select)
        .map(|found| found[1].to_owned())
        .collect();
    assert_eq!(values, ["", "added", "existing", "unknown"]);
    assert!(!html.contains("</option "));
}

#[test]
fn no_findings_and_unscannable_blob_remain_distinct() {
    let tmp = repo();
    let root = tmp.path();
    fs::write(root.join("clean.txt"), "synthetic clean content\n").unwrap();
    git(root, &["add", "."]);
    let clean = collect(root);
    assert!(clean.findings.is_empty());
    assert_eq!(clean.coverage_skips, 0);
    fs::write(root.join("unreadable.txt"), [0xff, 0xfe, 0x80]).unwrap();
    git(root, &["add", "."]);
    let incomplete = collect(root);
    assert!(incomplete.findings.is_empty());
    assert_eq!(incomplete.coverage_skips, 1);
    assert!(!incomplete.warnings.is_empty());
}

#[test]
fn staged_submodule_without_local_commit_does_not_abort_review() {
    let tmp = repo();
    let root = tmp.path();
    let oid = git(root, &["hash-object", "review-config.json"]).stdout;
    let missing_commit = "1".repeat(std::str::from_utf8(&oid).unwrap().trim().len());
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{missing_commit},module"),
        ],
    );
    fs::write(root.join("fixture.txt"), "value=192.168.50.9\n").unwrap();
    git(root, &["add", "fixture.txt"]);

    let review = collect(root);
    assert_eq!(review.coverage_skips, 1);
    assert!(review.warnings.iter().any(|warning| {
        warning.contains("module") && warning.contains("non-regular staged entry")
    }));
    assert_eq!(review.findings.len(), 1);
    assert_eq!(review.findings[0].hit.file, "fixture.txt");
}

#[cfg(windows)]
#[test]
fn output_refuses_windows_junctions() {
    let tmp = repo();
    let outside = tempdir().unwrap();
    ignore(tmp.path());
    let output = Command::new("cmd.exe")
        .args(["/c", "mklink", "/J"])
        .arg(tmp.path().join(".doxguard"))
        .arg(outside.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "could not create junction fixture");
    assert!(review::destination(tmp.path()).is_err());
    assert!(!outside.path().join("reports").exists());
}

#[test]
fn a_watchlist_word_in_a_file_name_is_a_finding_without_line_context() {
    let tmp = repo();
    let root = tmp.path();
    let outside = tempdir().unwrap();
    let needles = outside.path().join("needles.txt");
    fs::write(&needles, "SyntheticNeedle\n").unwrap();
    fs::write(
        root.join("review-config.json"),
        serde_json::json!({
            "watchlists": [{"type": "lines", "path": needles.to_str().unwrap(), "label": "synthetic"}],
            "structural": {"windowsPath": false, "posixHome": false, "privateIp": false, "email": false}
        })
        .to_string(),
    )
    .unwrap();
    fs::write(root.join("SyntheticNeedle.txt"), "clean\nlines\n").unwrap();
    git(root, &["add", "SyntheticNeedle.txt"]);
    let result = collect(root);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].hit.line_number, 0);
    assert_eq!(result.findings[0].change, "added");
    assert!(result.findings[0].context.is_empty());
    git(root, &["commit", "-qm", "fixture"]);
    fs::write(root.join("SyntheticNeedle.txt"), "clean\nlines\nmore\n").unwrap();
    git(root, &["add", "SyntheticNeedle.txt"]);
    let result = collect(root);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].change, "existing");
}

#[test]
fn a_new_file_in_a_directory_whose_name_is_in_head_is_an_existing_name_finding() {
    let tmp = repo();
    let root = tmp.path();
    let outside = tempdir().unwrap();
    let needles = outside.path().join("needles.txt");
    fs::write(&needles, "SyntheticNeedle\n").unwrap();
    fs::write(
        root.join("review-config.json"),
        serde_json::json!({
            "watchlists": [{"type": "lines", "path": needles.to_str().unwrap(), "label": "synthetic"}],
            "structural": {"windowsPath": false, "posixHome": false, "privateIp": false, "email": false}
        })
        .to_string(),
    )
    .unwrap();
    fs::create_dir_all(root.join("SyntheticNeedle")).unwrap();
    fs::write(root.join("SyntheticNeedle/a.txt"), "clean\n").unwrap();
    git(root, &["add", "SyntheticNeedle/a.txt"]);
    git(root, &["commit", "-qm", "fixture"]);
    fs::write(root.join("SyntheticNeedle/b.txt"), "clean\n").unwrap();
    git(root, &["add", "SyntheticNeedle/b.txt"]);
    let result = collect(root);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].hit.line_number, 0);
    assert_eq!(result.findings[0].change, "existing");
    // A file name that carries the word again is new.
    git(root, &["reset", "-q", "--", "SyntheticNeedle/b.txt"]);
    fs::write(
        root.join("SyntheticNeedle/SyntheticNeedle-c.txt"),
        "clean\n",
    )
    .unwrap();
    git(root, &["add", "SyntheticNeedle/SyntheticNeedle-c.txt"]);
    let result = collect(root);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].change, "added");
}

#[test]
fn a_name_finding_is_placed_only_by_occurrences_the_matcher_counts() {
    let tmp = repo();
    let root = tmp.path();
    let outside = tempdir().unwrap();
    let needles = outside.path().join("needles.txt");
    fs::write(&needles, "SyntheticNeedle\n").unwrap();
    // Case-sensitive, with the short needle boundary.
    fs::write(
        root.join("review-config.json"),
        serde_json::json!({
            "watchlists": [{"type": "lines", "path": needles.to_str().unwrap(), "label": "synthetic"}],
            "structural": {"windowsPath": false, "posixHome": false, "privateIp": false, "email": false},
            "noise": {"shortNeedleMaxLength": 20}
        })
        .to_string(),
    )
    .unwrap();
    fs::create_dir_all(root.join("SyntheticNeedle")).unwrap();
    fs::write(root.join("SyntheticNeedle/a.txt"), "clean\n").unwrap();
    git(root, &["add", "SyntheticNeedle/a.txt"]);
    git(root, &["commit", "-qm", "fixture"]);
    // Neither file name holds a counted occurrence: one has the word inside a
    // longer word, the other in a different case.
    for name in ["xSyntheticNeedley.txt", "syntheticneedle-c.txt"] {
        let path = format!("SyntheticNeedle/{name}");
        fs::write(root.join(&path), "clean\n").unwrap();
        git(root, &["add", &path]);
        let result = collect(root);
        assert_eq!(result.findings.len(), 1, "{name}");
        assert_eq!(result.findings[0].hit.line_number, 0, "{name}");
        assert_eq!(result.findings[0].change, "existing", "{name}");
        git(root, &["reset", "-q", "--", &path]);
    }
}
