//! A commit message as Git records it.
//!
//! Git runs the commit-msg hook while its own template is still in the message
//! file: comment lines, and the diff of `--verbose`. Those can hold a term that
//! never enters the commit, such as a branch name or a line that is being
//! removed. When it is unclear whether Git keeps a line, the line is checked.

use std::{borrow::Cow, env, path::Path, process::Command, sync::OnceLock};

use anyhow::{Context, Result, bail};
use regex::{Captures, Regex};

use crate::{
    config::Config,
    patterns::email_allowed,
    scan::{ContentLoad, UTF16_SKIP, git_program, is_utf16_without_mark},
};

/// The line below which Git drops everything, after the comment prefix and a space.
const CUT_LINE: &str = "------------------------ >8 ------------------------";
/// What Git chooses from with `core.commentChar=auto`.
const AUTO_COMMENT: &str = "#;@!$%^&|:";
/// Domains whose `noreply` address programs add to trailer lines by themselves, besides
/// the addresses that `allow.emails` and `allow.emailDomains` allow.
const TOOL_DOMAINS: [&str; 2] = ["anthropic.com", "github.com"];

/// What the running Git command takes out of the message after the hook.
#[derive(Debug)]
pub(crate) struct Cleanup {
    /// Git opened an editor, so its template is in the file.
    editor: bool,
    /// `commit.cleanup`; empty when unset.
    mode: String,
    /// `core.commentChar` or `core.commentString`.
    comment: String,
}

impl Cleanup {
    /// `None` when no commit is running: the file then holds a finished message.
    pub(crate) fn of_running_commit(cwd: &Path) -> Result<Option<Self>> {
        // Git sets this for the hooks of every commit and merge.
        if env::var_os("GIT_INDEX_FILE").is_none_or(|value| value.is_empty()) {
            return Ok(None);
        }
        let output = Command::new(git_program()?)
            .args([
                "config",
                "--null",
                "--get-regexp",
                r"^(commit\.cleanup|core\.comment(char|string))$",
            ])
            .current_dir(cwd)
            .output()
            .context("failed to start git")?;
        // Exit code 1 means that none of them is set.
        if !matches!(output.status.code(), Some(0 | 1)) {
            bail!("could not read the Git settings for commit messages");
        }
        let mut cleanup = Self {
            // Git gives its hooks this value when it opens no editor.
            editor: env::var_os("GIT_EDITOR").is_none_or(|value| value != ":"),
            mode: String::new(),
            comment: "#".to_owned(),
        };
        // `<key>\n<value>\0`, in the order in which Git reads them: the last one counts.
        for entry in String::from_utf8_lossy(&output.stdout).split('\0') {
            match entry.split_once('\n') {
                Some(("commit.cleanup", value)) => cleanup.mode = value.to_owned(),
                Some((_, value)) if !value.is_empty() => cleanup.comment = value.to_owned(),
                _ => {}
            }
        }
        Ok(Some(cleanup))
    }

    /// The start of a comment line; `None` when no line counts as one.
    fn comment_prefix(&self, lines: &[&[u8]]) -> Option<&str> {
        if !self.comment.eq_ignore_ascii_case("auto") {
            return Some(&self.comment);
        }
        // Git chose a character that starts no line of the message. Its template shows
        // which one: it ends in that character alone, or has the cut line.
        let last = lines.iter().rev().find(|line| !line.is_empty())?;
        AUTO_COMMENT
            .split_inclusive(|_: char| true)
            .find(|choice| *last == choice.as_bytes() || cut_position(lines, choice).is_some())
            .filter(|_| self.editor)
    }

    /// The message with the lines that Git drops emptied, so that the others keep
    /// their numbers.
    fn recorded(&self, message: &[u8]) -> Vec<u8> {
        let lines: Vec<&[u8]> = message
            .split(|byte| *byte == b'\n')
            // Git for Windows knows its cut line also when an editor wrote CR LF.
            // Elsewhere Git does not, and then records the diff below it.
            .map(|line| match line.strip_suffix(b"\r") {
                Some(text) if cfg!(windows) => text,
                _ => line,
            })
            .collect();
        let Some(prefix) = self.comment_prefix(&lines) else {
            return message.to_vec();
        };
        let is_comment = |line: &[u8]| line.starts_with(prefix.as_bytes());
        // Without `--verbose` Git keeps what is below such a line, for example in a
        // copied message. What Git writes there is a note in comment lines, or a
        // heading in them, each directly followed by a diff.
        let written_by_git = |below: &[&[u8]]| {
            below.iter().enumerate().all(|(index, line)| {
                !is_comment(line)
                    || line.starts_with(b"@@")
                    || below
                        .get(index + 1)
                        .is_some_and(|next| is_comment(next) || next.starts_with(b"diff --"))
            })
        };
        let end = cut_position(&lines, prefix)
            .filter(|_| self.editor)
            .filter(|&cut| self.mode == "scissors" || written_by_git(&lines[cut + 1..]))
            .unwrap_or(lines.len());
        let drops_comments = match self.mode.as_str() {
            "strip" => true,
            "" | "default" => self.editor,
            _ => false,
        };
        let kept: Vec<&[u8]> = lines[..end]
            .iter()
            .map(|line| {
                if drops_comments && is_comment(line) {
                    &[][..]
                } else {
                    line
                }
            })
            .collect();
        kept.join(&b'\n')
    }
}

/// Git always writes a note in comment lines below its cut line. Git for Windows
/// finds none when the first line that starts like it goes on.
fn cut_position(lines: &[&[u8]], prefix: &str) -> Option<usize> {
    let cut = format!("{prefix} {CUT_LINE}");
    lines
        .iter()
        .find(|line| line.starts_with(cut.as_bytes()))
        .filter(|line| **line == cut.as_bytes())?;
    lines
        .windows(2)
        .position(|pair| pair[0] == cut.as_bytes() && pair[1].starts_with(prefix.as_bytes()))
}

/// The part of a message file to compare with the watchlist.
pub(crate) fn content(message: &[u8], cleanup: Option<&Cleanup>, config: &Config) -> ContentLoad {
    let recorded = cleanup.map_or(Cow::Borrowed(message), |cleanup| {
        Cow::Owned(cleanup.recorded(message))
    });
    let text: Vec<_> = String::from_utf8_lossy(&recorded)
        .lines()
        .map(|line| without_public_addresses(line, config).into_owned())
        .collect();
    let text = text.join("\n");
    if std::str::from_utf8(&recorded).is_err() {
        ContentLoad::Partial(text, "non-UTF-8 content")
    } else if is_utf16_without_mark(&recorded) {
        ContentLoad::Partial(text, UTF16_SKIP)
    } else {
        ContentLoad::Text(text)
    }
}

/// A trailer line such as `Co-Authored-By: Name <address>` without the address,
/// when that is a public one. The name stays, and so does any other address.
fn without_public_addresses<'a>(line: &'a str, config: &Config) -> Cow<'a, str> {
    static TRAILER: OnceLock<Regex> = OnceLock::new();
    static ADDRESS: OnceLock<Regex> = OnceLock::new();
    let trailer = TRAILER.get_or_init(|| Regex::new(r"(?i)^[a-z][a-z-]*-by[ \t]*:").unwrap());
    if !trailer.is_match(line) {
        return Cow::Borrowed(line);
    }
    let address = ADDRESS.get_or_init(|| Regex::new(r"<([^<>\s]+@[^<>\s]+)>").unwrap());
    address.replace_all(line, |found: &Captures<'_>| {
        let public = email_allowed(&found[1], config)
            || TOOL_DOMAINS
                .iter()
                .any(|domain| format!("noreply@{domain}").eq_ignore_ascii_case(&found[1]));
        if public { "<>" } else { &found[0] }.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "# Do not modify or remove the line above.\n";

    fn recorded(editor: bool, mode: &str, comment: &str, message: &str) -> String {
        let cleanup = Cleanup {
            editor,
            mode: mode.to_owned(),
            comment: comment.to_owned(),
        };
        String::from_utf8(cleanup.recorded(message.as_bytes())).unwrap()
    }

    #[test]
    fn comment_lines_are_dropped_only_when_git_drops_them() {
        let message = "a\n# b\r\nc";
        for (editor, mode, dropped) in [
            (true, "", true),
            (true, "default", true),
            (true, "strip", true),
            (true, "scissors", false),
            (true, "whitespace", false),
            (true, "verbatim", false),
            (false, "", false),
            (false, "default", false),
            (false, "strip", true),
            (false, "scissors", false),
        ] {
            let expected = if dropped { "a\n\nc" } else { "a\n# b\nc" };
            assert_eq!(
                recorded(editor, mode, "#", message).replace('\r', ""),
                expected,
                "{editor} {mode}"
            );
        }
        assert_eq!(recorded(true, "", "//", "# a\n// b\nc"), "# a\n\nc");
    }

    #[test]
    fn an_automatic_comment_character_is_read_from_the_template() {
        assert_eq!(
            recorded(true, "", "auto", "# a\nb\n; note\n;\n"),
            "# a\nb\n\n\n"
        );
        let cut = format!("# a\n; {CUT_LINE}\n; note\ndiff --git a b\n+b\n");
        assert_eq!(recorded(true, "", "auto", &cut), "# a");
        // No template at the end, or none at all.
        for (editor, message) in [
            (true, "# a\n; b\nc\n"),
            (true, "a\n; b\n"),
            (
                true,
                "; b\n; ------------------------ >8 ------------------------\nc\n",
            ),
            (false, "a\n# b\n#\n"),
        ] {
            assert_eq!(recorded(editor, "strip", "auto", message), message);
        }
        assert_eq!(recorded(true, "", "auto", "\n\n"), "\n\n");
    }

    #[test]
    fn text_below_the_cut_line_is_dropped_only_when_git_wrote_it() {
        let cut = format!("a\n# {CUT_LINE}\n{NOTE}# note\ndiff --git a b\n-b\n");
        assert_eq!(recorded(true, "", "#", &cut), "a");
        // Only Git for Windows knows its cut line when the editor wrote CR LF.
        let crlf = recorded(true, "", "#", &cut.replace('\n', "\r\n"));
        assert_eq!(crlf.contains("-b"), !cfg!(windows), "{crlf}");
        // Git for Windows looks no further than a first line with more text on it.
        let longer = format!("# {CUT_LINE} \n{cut}");
        assert!(recorded(true, "", "#", &longer).contains("-b"));
        assert_eq!(recorded(false, "", "#", &cut), cut);
        // `-vv` writes two diffs, each below a heading.
        let two = format!("{cut}# ---\n# heading\ndiff --git a b\n-c\n");
        assert_eq!(recorded(true, "", "#", &two), "a");
        // A hunk header is no comment line, also when comments start with `@`.
        let at = cut.replace('#', "@").replace("-b\n", "@@ -1 +0,0 @@\n-b\n");
        assert_eq!(recorded(true, "", "@", &at), "a");
        // Without the note, without a diff, or with a template below: copied text.
        let bare = format!("a\n# {CUT_LINE}\n-b\n");
        assert_eq!(recorded(true, "", "#", &bare), "a\n\n-b\n");
        let text = format!("a\n# {CUT_LINE}\n{NOTE}-b\n");
        assert_eq!(recorded(true, "", "#", &text), "a\n\n\n-b\n");
        let copied = format!("{cut}# template\n");
        assert_eq!(
            recorded(true, "", "#", &copied),
            "a\n\n\n\ndiff --git a b\n-b\n\n"
        );
        assert_eq!(recorded(true, "scissors", "#", &copied), "a");
    }
}
