use std::{fs, path::Path, process::Command};

use tempfile::tempdir;

fn is_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Strips a YAML comment: `#` at the start of the line or after whitespace.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'#' && (index == 0 || bytes[index - 1].is_ascii_whitespace()) {
            return &line[..index];
        }
    }
    line
}

/// Returns the value of every `uses` key on `line`, whether it is written as a
/// block mapping (`uses: x`, `- uses: x`), with a quoted key, or inside a flow
/// mapping (`{ name: y, uses: x }`). A `uses` key with no inline value is
/// returned as an empty string so the caller fails closed.
fn uses_values(line: &str) -> Vec<&str> {
    let line = strip_comment(line);
    let mut values = Vec::new();
    let mut from = 0;
    while let Some(offset) = line[from..].find("uses") {
        let at = from + offset;
        from = at + "uses".len();
        let before = line[..at].trim_end_matches(['"', '\'']).trim_end();
        let starts_key = before.chars().all(|c| c == '-' || c.is_whitespace())
            || before.ends_with('{')
            || before.ends_with(',');
        if !starts_key {
            continue;
        }
        let Some(value) = line[from..]
            .trim_start_matches(['"', '\''])
            .trim_start()
            .strip_prefix(':')
        else {
            continue;
        };
        let value = value.split([',', '}']).next().unwrap().trim();
        values.push(value.trim_matches(['"', '\'']));
    }
    values
}

/// Returns the number of remote action references in `workflow`, panicking if any
/// of them is not pinned to a full lowercase 40-character commit SHA (or, for a
/// `docker://` image, to a `sha256` digest).
fn assert_actions_are_commit_pinned(name: &str, workflow: &str) -> usize {
    let mut count = 0;
    for line in workflow.lines() {
        for spec in uses_values(line) {
            assert!(
                !spec.is_empty() && !spec.starts_with(['|', '>']),
                "{name}: write the action reference on the same line as its uses key"
            );
            if spec.starts_with("./") {
                continue;
            }
            count += 1;
            if let Some(image) = spec.strip_prefix("docker://") {
                let digest = image
                    .rsplit_once("@sha256:")
                    .map_or("", |(_, digest)| digest);
                assert!(
                    is_lower_hex(digest, 64),
                    "{name}: docker image must use a sha256 digest: {spec}"
                );
                continue;
            }
            let revision = spec
                .rsplit_once('@')
                .unwrap_or_else(|| panic!("{name}: action reference has no revision: {spec}"))
                .1;
            assert!(
                is_lower_hex(revision, 40),
                "{name}: action must use a full commit SHA: {spec}"
            );
        }
    }
    count
}

fn rejected(workflow: &str) -> bool {
    std::panic::catch_unwind(|| assert_actions_are_commit_pinned("synthetic.yml", workflow))
        .is_err()
}

#[test]
fn pin_checker_rejects_every_mutable_reference_form() {
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    let pinned = format!(
        "steps:\n  - uses: example-org/example-action@{SHA} # v1\n  - uses: ./local-action\n  - name: step\n    uses: docker://example.test/tool@sha256:{}\n",
        "a".repeat(64)
    );
    assert_eq!(assert_actions_are_commit_pinned("pinned.yml", &pinned), 2);
    let uppercase = format!(
        "steps:\n  - uses: example-org/example-action@{}\n",
        SHA.to_uppercase()
    );
    let short = format!(
        "steps:\n  - uses: example-org/example-action@{}\n",
        &SHA[..7]
    );
    let too_long = format!("steps:\n  - uses: example-org/example-action@{SHA}0\n");
    let digest_then_tag = format!(
        "steps:\n  - uses: docker://example.test/tool@sha256:{}:1\n",
        "a".repeat(64)
    );
    let cases = [
        "steps:\n  - uses: example-org/example-action@v1\n",
        "steps:\n  - uses: example-org/example-action@1.85.0\n",
        "steps:\n  - uses: example-org/example-action@main\n",
        "steps:\n  - uses:example-org/example-action@v1\n",
        "steps:\n  - uses : example-org/example-action@v1\n",
        "steps:\n  - \"uses\": example-org/example-action@v1\n",
        "steps:\n  - 'uses': example-org/example-action@v1\n",
        "steps:\n  - uses: \"example-org/example-action@v1\"\n",
        "steps:\n  - { name: step, uses: example-org/example-action@v1 }\n",
        "steps:\n  - {uses: example-org/example-action@v1}\n",
        "steps:\n  - uses:\n      example-org/example-action@v1\n",
        "steps:\n  - uses: >\n      example-org/example-action@v1\n",
        "jobs:\n  call:\n    uses: example-org/example-repo/.github/workflows/ci.yml@v1\n",
        "steps:\n  - uses: docker://example.test/tool:1\n",
        digest_then_tag.as_str(),
        uppercase.as_str(),
        short.as_str(),
        too_long.as_str(),
        "steps:\n  - uses: example-org/example-action\n",
    ];
    for workflow in cases {
        assert!(
            rejected(workflow),
            "accepted a mutable reference:\n{workflow}"
        );
    }
}

#[test]
fn repository_workflows_pin_every_remote_action_to_a_commit_sha() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let listed = Command::new("git")
        .args(["ls-files", "--", ".github/workflows"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(listed.status.success(), "git ls-files failed");
    let files: Vec<String> = String::from_utf8(listed.stdout)
        .unwrap()
        .lines()
        .filter(|path| path.ends_with(".yml") || path.ends_with(".yaml"))
        .map(str::to_owned)
        .collect();
    // The release and publishing paths must stay covered even if the file list changes.
    const REQUIRED: [&str; 3] = [
        ".github/workflows/release.yml",
        ".github/workflows/validate.yml",
        ".github/workflows/pages.yml",
    ];
    for required in REQUIRED {
        assert!(
            files.iter().any(|file| file == required),
            "expected tracked workflow {required}"
        );
    }
    for file in &files {
        let workflow = fs::read_to_string(root.join(file)).unwrap();
        // Cross-check the parser: every line that starts with a `uses` key must be
        // seen by it, so a layout the parser does not understand cannot slip through.
        for line in workflow.lines() {
            let key = strip_comment(line)
                .trim_start()
                .trim_start_matches('-')
                .trim_start()
                .trim_start_matches(['"', '\'']);
            if key.starts_with("uses")
                && key["uses".len()..]
                    .trim_start_matches(['"', '\''])
                    .trim_start()
                    .starts_with(':')
            {
                assert!(
                    !uses_values(line).is_empty(),
                    "{file}: the pin check could not read this uses line: {line}"
                );
            }
        }
        let remote = assert_actions_are_commit_pinned(file, &workflow);
        if REQUIRED.contains(&file.as_str()) {
            assert!(
                remote > 0,
                "{file}: expected at least one remote action reference"
            );
        }
    }
}

#[test]
fn generated_ci_config_scans_without_a_private_watchlist_and_is_not_overwritten() {
    let repo = tempdir().unwrap();
    let git = Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(git.status.success());
    let binary = Path::new(env!("CARGO_BIN_EXE_doxguard"));
    let run = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .current_dir(repo.path())
            .env_remove("DOXGUARD_CONFIG")
            .env_remove("DOXGUARD_WATCHLIST_DIR")
            .env_remove("DOXGUARD_SHOW_PATHS")
            .output()
            .unwrap()
    };
    assert!(run(&["init"]).status.success());
    let config_path = repo.path().join("doxguard.ci.json");
    let config = fs::read_to_string(&config_path).unwrap();
    let workflow = fs::read_to_string(repo.path().join(".github/workflows/doxguard.yml")).unwrap();
    assert!(workflow.contains("--config doxguard.ci.json"));
    assert!(
        run(&[
            "scan",
            "--all-tracked",
            "--block",
            "--strict",
            "--config",
            "doxguard.ci.json"
        ])
        .status
        .success()
    );
    fs::write(&config_path, format!("{config}\n")).unwrap();
    assert!(run(&["init"]).status.success());
    assert_eq!(
        fs::read_to_string(config_path).unwrap(),
        format!("{config}\n")
    );
}

#[test]
fn husky_hook_is_preserved_while_native_cache_is_prepared() {
    let repo = tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(repo.path())
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir(repo.path().join(".husky")).unwrap();
    let hook = repo.path().join(".husky/pre-commit");
    let original = "#!/bin/sh\nprintf 'existing check\\n'\n";
    fs::write(&hook, original).unwrap();
    assert!(
        Command::new("git")
            .args(["config", "core.hooksPath", ".husky"])
            .current_dir(repo.path())
            .status()
            .unwrap()
            .success()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .arg("install-hooks")
        .current_dir(repo.path())
        .env_remove("DOXGUARD_CONFIG")
        .env_remove("DOXGUARD_WATCHLIST_DIR")
        .env_remove("DOXGUARD_SHOW_PATHS")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(fs::read_to_string(hook).unwrap(), original);
    assert!(repo.path().join(".git/doxguard/hooks/pre-commit").is_file());
    assert!(!repo.path().join(".githooks/pre-commit").exists());
    let hooks_path = Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(hooks_path.stdout).unwrap().trim(),
        ".husky"
    );
}
