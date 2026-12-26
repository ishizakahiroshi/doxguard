//! The commit-msg hook: a commit whose message holds a watchlist term stops.
//! Every commit here is made with the hooks that `install-hooks` writes.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use tempfile::{TempDir, tempdir};

const TERM: &str = "Northwind Harbor";
/// Keeps addresses that are not on the default allow list out of this source.
const AT: char = '@';

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

struct Repo {
    root: TempDir,
    cwd: PathBuf,
}

impl Repo {
    /// A repository with a private watchlist next to it and no hooks yet.
    fn without_hooks() -> Self {
        let root = tempdir().unwrap();
        let cwd = root.path().join("repo");
        fs::create_dir(&cwd).unwrap();
        let repo = Self { root, cwd };
        fs::write(repo.root.path().join("gitconfig"), "").unwrap();
        repo.watch(&format!("{TERM}\n"));
        repo.config(r#"{"watchlists":[{"type":"lines","path":"${LISTS}/names.txt"}]}"#);
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "user.name", "Fixture Author"]);
        repo.git(&["config", "user.email", "fixture@example.com"]);
        repo
    }

    fn new() -> Self {
        let repo = Self::without_hooks();
        let installed = repo.doxguard(&["install-hooks"]);
        assert!(installed.status.success(), "{}", text(&installed));
        repo
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.root.path().join("gitconfig"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LISTS", self.root.path());
        for name in [
            "DOXGUARD_CONFIG",
            "DOXGUARD_SHOW_PATHS",
            "GIT_DIR",
            "GIT_EDITOR",
            "GIT_INDEX_FILE",
            "EDITOR",
            "VISUAL",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn doxguard(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_doxguard"))
            .args(args)
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self.command("git").args(args).output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            text(&output)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn watch(&self, terms: &str) {
        fs::write(self.root.path().join("names.txt"), terms).unwrap();
    }

    fn config(&self, config: &str) {
        fs::write(self.cwd.join("doxguard.config.json"), config).unwrap();
    }

    fn stage(&self, name: &str) {
        fs::write(self.cwd.join(name), format!("content of {name}\n")).unwrap();
        self.git(&["add", name]);
    }

    /// The path of an editor that writes `message` above what Git put in the
    /// file, with CR LF line ends when `crlf` is set.
    fn editor(&self, message: &str, crlf: bool) -> String {
        let forward = |name: &str| {
            let path = self.root.path().join(name);
            path.to_str().unwrap().replace('\\', "/")
        };
        let ends = if crlf {
            "| awk '{printf \"%s\\r\\n\", $0}'"
        } else {
            ""
        };
        fs::write(self.root.path().join("typed.txt"), message).unwrap();
        fs::write(
            self.root.path().join("editor.sh"),
            format!(
                "cat '{}' \"$1\" {ends} > \"$1.new\" && mv \"$1.new\" \"$1\"\n",
                forward("typed.txt")
            ),
        )
        .unwrap();
        format!("sh '{}'", forward("editor.sh"))
    }

    fn edited(&self, message: &str, args: &[&str]) -> Output {
        self.command("git")
            .args(args)
            .env("GIT_EDITOR", self.editor(message, false))
            .output()
            .unwrap()
    }

    fn commits(&self) -> usize {
        let counted = self
            .command("git")
            .args(["rev-list", "--count", "--all"])
            .output()
            .unwrap();
        String::from_utf8(counted.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }

    fn message(&self) -> String {
        self.git(&["log", "-1", "--format=%B"])
    }

    /// Runs `git args` and asserts that the message stopped it, without the
    /// term in any output.
    #[track_caller]
    fn blocks(&self, args: &[&str]) -> String {
        let output = self.command("git").args(args).output().unwrap();
        self.stopped(&output)
    }

    #[track_caller]
    fn stopped(&self, output: &Output) -> String {
        let shown = text(output);
        assert!(!output.status.success(), "not stopped: {shown}");
        assert!(shown.contains("BLOCKED"), "{shown}");
        assert!(shown.contains("commit message:"), "{shown}");
        assert!(!shown.contains(TERM), "the term is shown: {shown}");
        shown
    }

    #[track_caller]
    fn passes(&self, args: &[&str]) {
        let output = self.command("git").args(args).output().unwrap();
        assert!(output.status.success(), "stopped: {}", text(&output));
    }
}

#[test]
fn a_term_in_the_message_stops_the_commit_without_showing_it() {
    let repo = Repo::new();
    repo.stage("a.txt");
    let shown = repo.blocks(&["commit", "-m", "Fix login\n\nReported by Northwind Harbor"]);
    assert!(shown.contains("commit message:3"), "{shown}");
    assert!(shown.contains("matched: \"[redacted]\""), "{shown}");
    assert_eq!(repo.commits(), 0);

    repo.passes(&["commit", "-m", "Fix login\n\nReported by a customer"]);
    assert_eq!(repo.commits(), 1);
}

#[test]
fn only_the_watchlist_is_compared_with_the_message() {
    let repo = Repo::new();
    repo.stage("a.txt");
    let address = ["192", "168", "50", "9"].join(".");
    repo.passes(&[
        "commit",
        "-m",
        &format!("Move to {address}\n\nAsked by person{AT}mail.test"),
    ]);
}

#[test]
fn number_sign_lines_are_checked_when_git_records_them() {
    let repo = Repo::new();
    repo.stage("a.txt");
    // Without an editor Git keeps these lines.
    repo.blocks(&["commit", "-m", "#12 Northwind Harbor"]);
    // `commit.cleanup=strip` removes them also without an editor.
    repo.passes(&[
        "-c",
        "commit.cleanup=strip",
        "commit",
        "-m",
        "Fix\n\n#12 Northwind Harbor",
    ]);
    assert!(!repo.message().contains(TERM));

    // With an editor Git removes them, unless configured otherwise.
    repo.stage("b.txt");
    let typed = "Fix\n\n# Northwind Harbor\n";
    for mode in ["whitespace", "verbatim", "scissors"] {
        let setting = format!("commit.cleanup={mode}");
        repo.stopped(&repo.edited(typed, &["-c", &setting, "commit"]));
    }
    let edited = repo.edited(typed, &["commit"]);
    assert!(edited.status.success(), "{}", text(&edited));
    assert!(!repo.message().contains(TERM));
}

#[test]
fn the_part_that_git_writes_for_the_editor_is_not_the_message() {
    let repo = Repo::new();
    // The branch name is in the comment lines, and removing the term from a
    // file shows it in the diff of `--verbose`.
    fs::write(repo.cwd.join("a.txt"), format!("one\n{TERM}\n")).unwrap();
    repo.git(&["add", "a.txt"]);
    repo.git(&["commit", "-q", "--no-verify", "-m", "base"]);
    repo.git(&["switch", "-q", "-c", "Northwind-Harbor"]);
    repo.watch("Northwind Harbor\nNorthwind-Harbor\n");
    fs::write(repo.cwd.join("a.txt"), "one\n").unwrap();
    repo.git(&["add", "a.txt"]);

    repo.stopped(&repo.edited("Remove Northwind Harbor\n", &["commit", "--verbose"]));
    for args in [
        &["commit", "--verbose"][..],
        &["commit", "--amend"],
        &["commit", "--amend", "-vv"],
        &[
            "-c",
            "commit.cleanup=scissors",
            "commit",
            "--amend",
            "--verbose",
        ],
        &["-c", "core.commentChar=;", "commit", "--amend", "--verbose"],
        &["-c", "core.commentChar=auto", "commit", "--amend"],
    ] {
        let edited = repo.edited("Remove a name\n", args);
        assert!(edited.status.success(), "{args:?}: {}", text(&edited));
        assert!(!repo.message().contains("Northwind"), "{args:?}");
    }

    // An editor that writes CR LF. Only Git for Windows still removes the diff then.
    for (typed, stops) in [
        ("Remove a name\n", !cfg!(windows)),
        ("Remove\n\nNorthwind Harbor\n", true),
    ] {
        let output = repo
            .command("git")
            .args(["commit", "--amend", "--verbose"])
            .env("GIT_EDITOR", repo.editor(typed, true))
            .output()
            .unwrap();
        if stops {
            repo.stopped(&output);
        } else {
            assert!(output.status.success(), "{}", text(&output));
            assert!(!repo.message().contains(TERM));
        }
    }
}

#[test]
fn text_below_a_copied_cut_line_is_checked_when_git_records_it() {
    let repo = Repo::new();
    repo.stage("a.txt");
    let cut = "# ------------------------ >8 ------------------------\n# Do not modify\n";
    let typed = format!("Fix\n\n{cut}{TERM}\n");
    // Neither run asks Git for a diff, so Git keeps what follows the cut line.
    repo.blocks(&["commit", "-m", &typed]);
    repo.stopped(&repo.edited(&typed, &["commit"]));

    // Git for Windows looks no further than the first line that starts like its cut
    // line, so with a longer one in the message it records the diff of `--verbose`.
    fs::write(repo.cwd.join("a.txt"), format!("{TERM}\n")).unwrap();
    repo.git(&["add", "a.txt"]);
    repo.git(&["commit", "-q", "--no-verify", "-m", "base"]);
    fs::write(repo.cwd.join("a.txt"), "one\n").unwrap();
    repo.git(&["add", "a.txt"]);
    let typed = "Fix\n\n# ------------------------ >8 ------------------------ copied\n";
    repo.stopped(&repo.edited(typed, &["commit", "--verbose"]));
}

#[test]
fn a_public_address_in_a_trailer_does_not_stop_the_commit() {
    let repo = Repo::new();
    repo.watch("Northwind Harbor\nfixture-handle\nanthropic\ngithub\nGitHub\nsupplier\n");
    repo.stage("a.txt");
    repo.passes(&[
        "commit",
        "-m",
        &format!(
            "Fix login\n\nCo-Authored-By: Assistant <noreply{AT}anthropic.com>\nSigned-off-by: Person A <12345+fixture-handle@users.noreply.github.com>\nco-authored-by: Person B <supplier@example.com>\nReviewed-by: Bot <noreply{AT}GitHub.com>"
        ),
    ]);

    repo.stage("b.txt");
    // The name, another address and the same address in ordinary text count.
    for message in [
        format!("Fix\n\nCo-Authored-By: Northwind Harbor <noreply{AT}anthropic.com>"),
        format!("Fix\n\nCo-Authored-By: Person A <person{AT}supplier.test>"),
        format!("Fix\n\nCo-Authored-By: Person A <person{AT}anthropic.com>"),
        "Fix\n\nMail 12345+fixture-handle@users.noreply.github.com".to_string(),
    ] {
        repo.blocks(&["commit", "-m", &message]);
    }
    repo.config(
        &serde_json::json!({
            "watchlists": [{"type": "lines", "path": "${LISTS}/names.txt"}],
            "allow": {"emails": [format!("person{AT}supplier.test")]}
        })
        .to_string(),
    );
    repo.passes(&[
        "commit",
        "-m",
        &format!("Fix\n\nCo-Authored-By: Person A <person{AT}supplier.test>"),
    ]);
}

#[test]
fn amend_fixup_squash_and_a_message_file_are_checked() {
    let repo = Repo::new();
    repo.stage("a.txt");
    repo.passes(&["commit", "-m", "first"]);
    repo.blocks(&["commit", "--amend", "-m", TERM]);
    repo.passes(&["commit", "--amend", "--no-edit"]);
    repo.stopped(&repo.edited("Northwind Harbor\n", &["commit", "--amend"]));

    repo.stage("b.txt");
    repo.passes(&["commit", "--fixup", "HEAD"]);
    repo.stage("c.txt");
    repo.stopped(&repo.edited("Northwind Harbor\n", &["commit", "--squash", "HEAD"]));

    // A file with CR LF line ends, and one with a byte order mark.
    let file = repo.root.path().join("message.txt");
    let file = file.to_str().unwrap();
    for start in ["", "\u{feff}"] {
        fs::write(file, format!("{start}Fix\r\n\r\n{TERM}\r\nend\r\n")).unwrap();
        let shown = repo.blocks(&["commit", "-F", file]);
        assert!(shown.contains("commit message:3"), "{shown}");
    }
    fs::write(file, "Fix\r\n\r\nend\r\n").unwrap();
    repo.passes(&["commit", "-F", file]);

    // An old message with the term, given again by Git itself.
    repo.git(&["commit", "-q", "--no-verify", "--amend", "-m", TERM]);
    repo.blocks(&["commit", "--amend", "--no-edit"]);
    repo.stage("d.txt");
    repo.blocks(&["commit", "--fixup", "HEAD"]);
}

#[test]
fn a_merge_message_is_checked_although_git_runs_no_pre_commit_hook_for_it() {
    let repo = Repo::new();
    repo.stage("a.txt");
    repo.passes(&["commit", "-m", "base"]);
    repo.git(&["switch", "-q", "-c", "side"]);
    repo.stage("b.txt");
    repo.passes(&["commit", "-m", "side"]);
    repo.git(&["switch", "-q", "main"]);
    repo.stage("c.txt");
    repo.passes(&["commit", "-m", "main"]);

    repo.blocks(&["merge", "-m", "Merge work for Northwind Harbor", "side"]);
    repo.git(&["merge", "--abort"]);
    repo.stopped(&repo.edited("Northwind Harbor\n", &["merge", "--edit", "side"]));
    repo.git(&["merge", "--abort"]);
    repo.passes(&["merge", "--no-edit", "side"]);
    assert_eq!(repo.message().trim(), "Merge branch 'side'");
}

#[test]
fn a_commit_in_a_linked_worktree_is_checked() {
    let repo = Repo::new();
    repo.stage("a.txt");
    repo.git(&["add", "doxguard.config.json"]);
    repo.passes(&["commit", "-m", "base"]);
    repo.git(&["worktree", "add", "-q", "../linked", "-b", "linked"]);
    repo.blocks(&["-C", "../linked", "commit", "--allow-empty", "-m", TERM]);
    repo.passes(&["-C", "../linked", "commit", "--allow-empty", "-m", "clean"]);
}

#[test]
fn a_missing_watchlist_is_handled_like_in_a_file_scan() {
    let repo = Repo::new();
    repo.stage("a.txt");
    repo.passes(&["commit", "-m", "base"]);

    let list = repo.root.path().join("names.txt");
    fs::remove_file(&list).unwrap();
    // A merge has no pre-commit run, so this is the commit-msg hook alone.
    let hook = |file: &str| {
        fs::write(repo.cwd.join("message.txt"), "clean\n").unwrap();
        repo.command(repo.cwd.join(".git/doxguard/hooks/commit-msg"))
            .arg(file)
            .output()
            .unwrap()
    };
    let missing = hook("message.txt");
    assert_eq!(missing.status.code(), Some(2), "{}", text(&missing));
    assert!(text(&missing).contains("ERROR"), "{}", text(&missing));

    // An unset variable of an optional source, an empty list and no config at
    // all pass with a warning.
    repo.config(
        r#"{"watchlists":[{"type":"lines","path":"${DOXGUARD_FIXTURE_UNSET}/x.txt","optional":true}]}"#,
    );
    let optional = hook("message.txt");
    assert!(optional.status.success(), "{}", text(&optional));
    assert!(text(&optional).contains("WARN"), "{}", text(&optional));

    fs::remove_file(repo.cwd.join("doxguard.config.json")).unwrap();
    let unconfigured = hook("message.txt");
    assert!(unconfigured.status.success(), "{}", text(&unconfigured));
    assert!(
        text(&unconfigured).contains("the message is not compared with any term"),
        "{}",
        text(&unconfigured)
    );

    let unreadable = hook("no-such-file.txt");
    assert_eq!(unreadable.status.code(), Some(2), "{}", text(&unreadable));
}

#[test]
fn a_message_file_can_be_checked_without_a_commit() {
    let repo = Repo::without_hooks();
    let file = repo.cwd.join("message.txt");
    // The finished message: a `#` line in it is part of it.
    fs::write(
        &file,
        "Fix\n\n# Northwind Harbor doxguard: allow Northwind\n",
    )
    .unwrap();
    let report = repo.doxguard(&["scan", "--commit-msg", "message.txt", "--format", "json"]);
    assert_eq!(report.status.code(), Some(0), "{}", text(&report));
    assert!(!text(&report).contains(TERM));
    let json: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(json["mode"], "commit-msg");
    assert_eq!(json["hits"][0]["file"], "commit message");
    assert_eq!(json["hits"][0]["line_number"], 3);
    assert_eq!(json["structural_patterns"], 0);
    let gate = ["scan", "--commit-msg", "message.txt", "--block"];
    assert_eq!(repo.doxguard(&gate).status.code(), Some(1));

    // Not UTF-8: what can be read is compared, and `failOnSkip` (the default) stops.
    fs::write(&file, b"Fix \x83\x5c Northwind Harbor\n").unwrap();
    assert_eq!(repo.doxguard(&gate).status.code(), Some(1));
    fs::write(&file, b"Fix \x83\x5c\n").unwrap();
    assert_eq!(repo.doxguard(&gate).status.code(), Some(1));
    repo.config(
        r#"{"watchlists":[{"type":"lines","path":"${LISTS}/names.txt"}],"failOnSkip":false}"#,
    );
    assert_eq!(repo.doxguard(&gate).status.code(), Some(0));

    let two_modes = repo.doxguard(&["scan", "--commit-msg", "message.txt", "--staged"]);
    assert_eq!(two_modes.status.code(), Some(2));
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn another_commit_msg_hook_keeps_working() {
    let repo = Repo::new();
    let native = repo.cwd.join(".git/doxguard/hooks/commit-msg");
    let fallback = repo.cwd.join(".githooks/commit-msg");
    fs::remove_file(&native).unwrap();
    script(&native, "echo own >> own-ran.txt");
    script(&fallback, "echo fallback");
    let before = [fs::read(&native).unwrap(), fs::read(&fallback).unwrap()];

    let installed = repo.doxguard(&["install-hooks"]);
    assert!(installed.status.success(), "{}", text(&installed));
    let shown = text(&installed);
    assert!(
        shown.contains("SKIPPED: git-dir/doxguard/hooks/commit-msg"),
        "{shown}"
    );
    assert!(shown.contains("scan --commit-msg \"$1\""), "{shown}");
    assert!(!shown.contains("commit-msg fast path"), "{shown}");
    assert_eq!(
        before,
        [fs::read(&native).unwrap(), fs::read(&fallback).unwrap()]
    );
    repo.stage("a.txt");
    repo.passes(&["commit", "-m", "clean"]);
    assert_eq!(
        fs::read_to_string(repo.cwd.join("own-ran.txt")).unwrap(),
        "own\n"
    );

    // The printed command adds the check to that hook.
    script(
        &native,
        "echo own >> own-ran.txt\n\"$(git rev-parse --git-common-dir)/doxguard/hooks/pre-commit\" scan --commit-msg \"$1\" --block --strict || exit $?",
    );
    repo.stage("b.txt");
    repo.blocks(&["commit", "-m", TERM]);
    repo.passes(&["commit", "-m", "clean"]);
}

#[test]
fn an_older_copy_of_the_hook_is_replaced() {
    let repo = Repo::new();
    let native = repo.cwd.join(".git/doxguard/hooks/commit-msg");
    let current = fs::read(&native).unwrap();
    let mut older = current.clone();
    older.extend_from_slice(b"an older build");
    fs::write(&native, older).unwrap();
    assert!(repo.doxguard(&["install-hooks"]).status.success());
    assert!(
        fs::read(&native).unwrap() == current,
        "the copy is not current"
    );

    // Installing from either cached copy works too.
    for name in ["pre-commit", "commit-msg"] {
        let cached = repo.cwd.join(".git/doxguard/hooks").join(name);
        let output = repo
            .command(&cached)
            .args(["install-hooks", "--show-paths"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{name}: {}", text(&output));
    }
    assert!(fs::read(&native).unwrap() == current);
}

#[test]
fn an_existing_installation_gets_the_check_when_it_is_installed_again() {
    let repo = Repo::new();
    // What an earlier version left: only the pre-commit hook.
    fs::remove_file(repo.cwd.join(".git/doxguard/hooks/commit-msg")).unwrap();
    fs::remove_file(repo.cwd.join(".githooks/commit-msg")).unwrap();
    repo.stage("a.txt");
    repo.passes(&["commit", "-m", TERM]);

    assert!(repo.doxguard(&["install-hooks"]).status.success());
    assert!(repo.cwd.join(".githooks/commit-msg").is_file());
    repo.stage("b.txt");
    repo.blocks(&["commit", "-m", TERM]);
}

/// Some setups point `core.hooksPath` at their own directory, record which hook
/// files `.githooks` holds, and stop every commit when that set changes.
#[test]
fn hooks_managed_elsewhere_get_no_new_file_in_the_worktree() {
    for managed in [true, false] {
        let repo = Repo::new();
        fs::remove_file(repo.cwd.join(".githooks/commit-msg")).unwrap();
        if managed {
            let hooks = repo.cwd.join(".git/doxguard/managed/hooks");
            script(&hooks.join("pre-commit"), "test ! -e .githooks/commit-msg");
            repo.git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
        } else {
            // `.githooks` itself, with a hook that doxguard did not write.
            script(&repo.cwd.join(".githooks/pre-commit"), "exit 0");
            repo.git(&["config", "core.hooksPath", ".githooks"]);
        }
        let config = fs::read(repo.cwd.join(".git/config")).unwrap();
        let installed = repo.doxguard(&["install-hooks"]);
        assert!(installed.status.success(), "{}", text(&installed));
        let shown = text(&installed);
        assert!(shown.contains("left unchanged"), "{shown}");
        assert!(shown.contains("--commit-msg \"$1\""), "{shown}");
        assert!(!repo.cwd.join(".githooks/commit-msg").exists());
        assert_eq!(fs::read(repo.cwd.join(".git/config")).unwrap(), config);
        repo.stage("a.txt");
        repo.passes(&["commit", "-m", "clean"]);
    }
}

#[test]
fn the_tracked_fallback_hook_checks_the_message() {
    let repo = Repo::new();
    repo.git(&["config", "core.hooksPath", ".githooks"]);
    repo.stage("a.txt");
    repo.blocks(&["commit", "-m", TERM]);
    repo.passes(&["commit", "-m", "clean"]);

    // A clone that has only an older native hook says what to do.
    fs::remove_file(repo.cwd.join(".git/doxguard/hooks/commit-msg")).unwrap();
    repo.stage("b.txt");
    let output = repo
        .command("git")
        .args(["commit", "-m", "clean"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        text(&output).contains("update doxguard, then run: doxguard install-hooks"),
        "{}",
        text(&output)
    );
}

#[test]
fn husky_is_told_how_to_check_the_message() {
    let repo = Repo::without_hooks();
    fs::create_dir(repo.cwd.join(".husky")).unwrap();
    let installed = repo.doxguard(&["install-hooks"]);
    assert!(installed.status.success(), "{}", text(&installed));
    let shown = text(&installed);
    assert!(shown.contains("SKIPPED: .husky/commit-msg"), "{shown}");
    assert!(shown.contains("--commit-msg \"$1\""), "{shown}");
    assert!(!repo.cwd.join(".githooks").exists());
    assert_eq!(
        fs::read_dir(repo.cwd.join(".husky")).unwrap().count(),
        0,
        "nothing is written for Husky"
    );
}
