# doxguard

> Keep *you* out of your public repos — at native speed.

doxguard is a Rust-powered pre-commit and pre-publish gate that stops personal identity data from
leaking into public repositories: names, employers and customers, internal hostnames, private IPs,
personal filesystem paths, and non-public email addresses.

Credential scanners such as gitleaks and trufflehog look for API keys and tokens. doxguard looks
for **you**. Use both.

## Why it is fast

- Native Rust executable with no runtime dependency in the scanning path
- Aho–Corasick matches all watchlist terms in one pass instead of scanning once per term
- Files are scanned in parallel for repository-wide and package checks
- `doxguard install-hooks` caches the current native binary under the repository's git directory;
  commits do not start Node, npm, or Cargo

The npm package is an installation and trial entry point. The scanner it launches is a
platform-specific native binary.

## Install

Try without keeping an installation:

```console
npx doxguard scan --all-tracked
```

For repeated use, install once and wire the native fast path:

```console
npm install --global doxguard
doxguard init
```

`pnpm add --global doxguard` and `bun install --global doxguard` use the same npm registry package.

### Linux with npm 10 (bundled with Node 22)

With npm 10.x on Linux, `npx doxguard` can fail with `sh: 1: doxguard: not found`
because npm does not create the `.bin` link for packages that have
`optionalDependencies`. Any of these works:

```console
npm install --global doxguard
```

```console
npm install doxguard && npm rebuild doxguard
```

or use npm 11 or later.

Supported v0.5.0 targets:

- Windows x64 and ARM64
- Linux x64 and ARM64
- macOS x64 and Apple Silicon

## Quick start

Create a private watchlist outside the repository:

```text
# One term per line
Northwind Harbor
Contoso Works
```

Then, at the root of a git repository:

```console
doxguard init
```

This creates, without overwriting existing files:

- `doxguard.config.json`
- `doxguard.ci.json`, with no private watchlists
- `.githooks/pre-commit` and `.githooks/commit-msg` as portable fallbacks
- a direct native `pre-commit` and `commit-msg` under the local git directory, selected by
  `core.hooksPath`: the first scans the staged files, the second the
  [commit message](#commit-messages)
- `.github/workflows/doxguard.yml` for structural-only CI scanning

In a subdirectory `init` stops without writing anything, because GitHub reads workflows, and
commits read the config, only at the root.

Set the environment variable referenced by the generated config. The path itself does not enter
the repository:

```powershell
$env:DOXGUARD_WATCHLIST_DIR = "D:/private/watchlists"
```

```sh
export DOXGUARD_WATCHLIST_DIR="$HOME/private/watchlists"
```

The generated local config requires its watchlist: an unset variable or an unreadable source
stops the scan with exit 2. Only sources explicitly marked `optional: true` may skip an unset
environment variable with a warning; a resolved but missing or unreadable source is still an
error. The generated CI workflow selects `doxguard.ci.json`, whose empty watchlist
list enables structural-only scanning without private sources.

For diagrams of installation, watchlist setup, and the daily commit flow, see the
[historical 0.1.0 visual guide](https://ishizakahiroshi.github.io/doxguard/).
Follow this README for current setup and scan behavior; the older guide predates the stricter
local watchlist requirements and the separate CI config.

## Scan commands

```console
doxguard scan --staged --block
doxguard scan --diff --block
doxguard scan --all-tracked --dry-run
doxguard scan --packaged --block
doxguard scan --all-tracked --format json
doxguard scan --all-tracked --block --strict

doxguard scan --path ./instructions --path ./global-rules.md --block --strict

doxguard scan --path-from ./paths.txt --block --format json
```

Exactly one mode is required:

- `--staged`: added, copied, renamed, or modified files in the git index (reads index blobs, not the worktree)
- `--diff`: working-tree changes compared with `HEAD`
- `--all-tracked`: all files returned by `git ls-files`
- `--packaged`: files returned by `npm pack --dry-run --json`
- `--history`: every blob reachable from any Git ref, including deleted files and old versions.
  Commit messages, author names and tag messages are not scanned here (the commit-msg hook checks
  a message [when you commit](#commit-messages)). It needs a full clone, and
  stops with exit 2 instead of a partial result when the repository exceeds its limits (120
  seconds, 10,000 commits, 256 MiB of file content)
- `--files-from-list <file>`: the repository files named in a UTF-8 list (one path per line,
  relative to the working directory), including files Git ignores
- `--commit-msg <file>`: a [commit message](#commit-messages) in a file, compared with the
  watchlist only
- `--path` / `--path-from`: literal files or recursively scanned directories, including
  files outside git. Repeat `--path` or combine it with a UTF-8 path list (one literal
  path per line). Empty lists and missing paths return exit 2. Directory links and
  Windows junctions are never followed; they count as coverage skips. Path mode applies
  configured `exemptPaths` the same way as the other modes (structural checks skipped,
  watchlist matching still runs) and treats binary extensions the same way, but does not
  inherit the built-in repository exemptions for tests, config, lockfiles, and local docs.
  Relative configured exemptions are interpreted from the working directory.
  Path mode and `--packaged` read `doxguard.config.json` from the working directory. When a
  subdirectory of a repository has none, they use the one at the repository root with all
  its settings, and the places named in it stay relative to the root. With neither, the scan runs without your
  watchlist and says so in a warning.
  Findings and skip warnings name each file as it was passed, plus the part found
  by walking a directory; the working directory's absolute path is not added.

Text and JSON reports redact matched values by default. They retain the file, line
number, detection type, and variable/key name when recognizable; prose has no key.
Use `--show-matches` only when you explicitly want the original values. JSON keeps
the `matched` field as `"[redacted]"` and adds a nullable `variable` field.
Redaction treats `/` and `\` as the same separator and a run of them as one, so a
value found in a file's text is also hidden from that file's name on Windows.
A path-like value is also hidden in its form without a leading separator and
trailing `.`, `-`, `_` and `.git`, so a path that ended a sentence, was a clone
URL or started at `/` is hidden in a relative file name too.
A name you write on the command line is reported as written (for example,
running `--path <name>` from inside your home folder reports that folder name).

File and directory names are checked against the watchlist too, in every mode, so a
private name in a path blocks even when the file's content is clean (or is not read,
such as an image). Only the watchlist applies to names, with
`allow.names`, `allow.namesInPaths` and `noise.shortNeedleMaxLength` as for content; inline
directives do not.
The name checked is the repository-relative path; for `--path` it is the path below the
working directory, or for a root outside it only the part found below that root, so
the location you scan from is never matched. A name hit is reported with line number
`0`, kind `watchlist` and a `source` that starts with `path: ` followed by the watchlist
label. With `noise.stagedAddedLinesOnly`, a name hit counts as an existing finding, like
an unchanged line, when every directory or file name in the path that holds the word
already exists in `HEAD`: a new file in a directory whose name is already in `HEAD` is
not a new finding, but a new file or directory name carrying the word is. Only
occurrences that would be a hit on their own count here, so a short word inside a longer
word (under `noise.shortNeedleMaxLength`) does not make a name new.

Without `--block` a scan only reports: it exits `0` even when the report starts with `BLOCKED`.
A gate needs `--block`; `--strict` alone does not stop anything.

`--strict` (or config `allow.disallowBareAllow` + `failOnSkip`) turns on a harder gate: bare
`doxguard: allow` is ignored, and unscanned coverage skips (oversize / non-UTF-8 / UTF-16 / symlink /
Git LFS pointer) fail when combined with `--block`. Prefer `--strict` in CI.

A Git LFS pointer is only a reference to the tracked content, so it is reported as a
coverage skip rather than as a scanned file. Fetch the content and scan it with `--path`.

For instruction files that must use only the configured allowlist, also set
`allow.disallowInlineAllow: true` to ignore all inline allow directives (default: off).

The built-in repository exemptions (tests, config, local docs, hooks, workflow files, and
lockfiles) are off by default, so those files are scanned as well. Set
`includeDefaultExemptPaths: true` to skip them as 0.1.0 always did. Explicit `exemptPaths`
and binary extensions work the same either way.

A file with a known binary extension (images, PDF, archives, `.bin`, `.obj` and so on) is scanned
when its content is text: valid UTF-8 without NUL bytes. Otherwise its content is not read, which
is not a coverage skip and does not stop a strict gate. The report says how many files that was,
together with the ones skipped by `includeDefaultExemptPaths`, for example
`Contents not read: 3 file(s) (binary)`. JSON has `skipped_binary` and `skipped_built_in_exempt`.

Set `requireWatchlists: true` when configured watchlist sources must all be
available; unresolved environment variables and missing source files then exit
with a configuration error instead of reducing watchlist coverage. Readable sources
with no active terms only produce a warning; pass `--fail-on-empty-watchlist` to
`scan` to stop with exit `2` in that case.

Non-UTF-8 files remain coverage skips; path scans also check recoverable text
for matches, without claiming that the complete file was inspected. Text that looks like
UTF-16 without a byte order mark (ASCII characters alternating with NUL bytes) is handled
the same way in every mode; save it as UTF-8 to have it inspected. Content that holds NUL
bytes or only kana is also read as UTF-16 and compared with the watchlist, so a term in such a
file stops the scan; the reported line number is the one an editor shows. A scan with
coverage skips and no matches reports `INCOMPLETE` rather than `OK`.

Exit codes are stable: `0` means pass/report-only, `1` means a `--block` scan found matches (or
coverage skips under strict/`failOnSkip`), and `2` means usage or configuration error.

## Commit messages

A name in a commit message stays in the published history even when every file is clean. The
`commit-msg` hook compares the message with the watchlist and stops the commit when a term is in
it. The report gives the line number and the watchlist label, and hides the term as in files. To
see it, run:

```console
doxguard scan --commit-msg "$(git rev-parse --git-path COMMIT_EDITMSG)" --show-matches
```

- Only the watchlist applies, not the structural patterns, so an ordinary email address or path does
  not stop a message. `allow.names` and the `noise` settings for terms apply as in files.
  `allow.namesInPaths` and inline `doxguard: allow` do not: such a comment would be published in the
  message.
- In a line such as `Co-Authored-By: Name <address>` or `Signed-off-by:`, an address that
  `allow.emails` or `allow.emailDomains` allows (by default GitHub's `users.noreply.github.com`) is
  not compared, and neither is the `noreply` address at `anthropic.com` or `github.com`. The name
  before the address is compared.
- What Git takes out again is not compared: the comment lines of its template and the diff of
  `git commit --verbose`. Without an editor (`-m`, `-F`) Git keeps lines that start with `#`, so they
  are compared. `commit.cleanup` and `core.commentChar` are honored in Git's settings. A
  `--cleanup` option on the command line is not visible to a hook, so with an editor, `#` lines that
  only this option keeps are not compared.
- A missing, unreadable or empty watchlist is handled as in a scan of files, and a message that is
  not UTF-8 is a coverage skip, which stops the commit.
- Git runs the hook for `git commit` (also with `--amend`, `--fixup` and `--squash`), for the message
  of `git merge`, and for a commit that you `reword` in an interactive rebase. It does not run it for
  the other messages of `git rebase`, `git cherry-pick`, `git revert` and `git am`, **even when you
  edit them** (the message of a squash in a rebase, or after a conflict in one), or with
  `--no-verify`. Check such a message by hand: save it in a file and run
  `doxguard scan --commit-msg <file>`.

A commit-msg hook that you already have is not replaced. If it is the one in use, or if Husky or
another `core.hooksPath` runs your hooks, `doxguard install-hooks` says so and prints this line to
add to that hook:

```sh
"$(git rev-parse --git-common-dir)/doxguard/hooks/pre-commit" scan --commit-msg "$1" --block --strict || exit $?
```

## Review staged findings in a private HTML report

Add `/.doxguard/reports/` to the repository's `.gitignore`, then run:

```sh
doxguard review --staged --strict
# An explicit configuration is also supported:
doxguard review --staged --config doxguard.local.json --strict
```

Open the reported HTML file locally. It shows detected values, file and line,
staged context, detection reasons and whether Git reports the line as added or
existing. Unstaged edits are not used. Rename classification follows Git's rename
detection: a rename below Git's similarity threshold is an added file. This is
not a claim that a word first appeared in repository history. Unavailable
comparisons are marked unknown. Changed index or HEAD during collection aborts
the review; rerun it after staging finishes. Alternate `GIT_INDEX_FILE` is honored.

The report uses immutable blob IDs captured from the index and has no external
assets or network requests. Warnings and coverage gaps remain visible. Terminal
output contains the generated path and counts, not detected values or context.
Exit codes: `0` = no findings or coverage gaps, `1` = report created with findings
or coverage gaps, `2` = output/configuration/Git error. Existing scan modes and
commit hooks are unchanged; a review is never a replacement for their gate.

Review output requires Git exclusion and refuses tracked output directories,
symlinks/reparse points and existing filenames. The complete report is published
without overwriting an existing file. Unix directories/files use 0700/0600;
Windows uses inherited directory permissions. Git exclusion does not encrypt a
report or prevent cloud synchronization. Review HTML contains private values;
keep it local and do not attach it to issues or upload it to an AI conversation.
Reports are not opened automatically.

Each finding has an unreviewed/public/replace/hold decision and a memo. Save in
browser storage, or export/import a decisions JSON file. Browser storage can be
unavailable for local files; JSON import/export remains available. JSON downloads
use the browser's download location, not a CLI-controlled destination. Keep them
outside Git or in the ignored report directory. JSON contains entered memos but
does not automatically copy detected words/context. Imports require the exact
repository and content fingerprint, so changed snapshots do not inherit stale
decisions. The AI summary copies only finding numbers and decision states.

Decisions never edit source, allowlists, baseline, ignore rules or the Git index.
After making any intended source changes, stage them and rerun
`doxguard scan --staged --block --strict`. A “public” memo does not bypass scanning.

## Configuration

`doxguard.config.json` supports line lists and CSV columns. Numeric CSV columns are 1-based.
The first CSV row is always read as the header and never becomes a watchlist term, even when
the column is selected by number; give header-less CSV files a header row.

```json
{
  "watchlists": [
    {
      "type": "lines",
      "path": "${PRIVATE_LISTS}/names.txt",
      "label": "private names"
    },
    {
      "type": "csv",
      "path": "${PRIVATE_LISTS}/systems.csv",
      "column": "display_name",
      "label": "internal systems",
      "parenVariants": true
    }
  ],
  "structural": {
    "windowsPath": true,
    "posixHome": true,
    "privateIp": true,
    "email": true,
    "custom": [
      {
        "name": "Internal ticket",
        "regex": "PRIVATE-[0-9]+",
        "suggestion": "Replace the private ticket identifier"
      }
    ]
  },
  "allow": {
    "names": ["Public Product"],
    "emails": ["public@example.com"],
    "emailDomains": ["example.com", "users.noreply.github.com"],
    "disallowBareAllow": false,
    "disallowInlineAllow": false
  },
  "noise": {
    "minNeedleLength": 2,
    "skipShortKanaGivenNames": true,
    "asciiCaseInsensitive": false,
    "widthInsensitive": false
  },
  "exemptPaths": ["generated/"],
  "includeDefaultExemptPaths": true,
  "requireWatchlists": false,
  "failOnSkip": false
}
```

Watchlist terms are compared by the characters you see: a letter stored with a separate combining
mark (`カ` + `゛` for `ガ`, as in file names from macOS) matches the same letter stored as one
character. Set `noise.widthInsensitive: true` to also match full-width and half-width forms
(`ＡＢＣ` and `ABC`, `ｶﾞ` and `ガ`, the ideographic space and a space). Other differences, such as
the number of spaces, still need their own line in the watchlist.

Every setting you leave out keeps its default, also inside `allow`: without `emailDomains`,
addresses at `example.com` and `users.noreply.github.com` stay allowed. A list you write replaces
the default, so `"emailDomains": []` allows neither.

Text files are streamed line by line and read to the end whatever their size, so a large
generated file is inspected instead of becoming a coverage skip. Set `maxFileSize` (bytes) only
when you want a cap: larger scan targets then count as coverage skips. Watchlist sources and
`--history` blobs are still loaded whole and keep a 1 MiB default limit.

Watchlist paths should use `${ENV_VAR}` expansion. Literal paths work but produce a warning so a
private path is not accidentally committed. `DOXGUARD_CONFIG` can point to an entirely local config
when even the source layout should stay out of the repository.

Each `exemptPaths` entry is a repository-relative exact file or directory subtree. An exempt path
skips the **structural** patterns, built-in and `custom` (so synthetic fixtures with placeholder IPs or paths do
not fail the scan), but **watchlist matching still runs** on it, so an exempt file cannot silently
hide a real private identity. For example, `generated/` exempts `generated/report.txt` from
structural checks, while `src/generated/report.txt` and `generated.json` stay fully scanned.
Absolute paths and `.` / `..` path components are rejected. To exempt a directory subtree, end the
entry with `/` (for example `generated/`). A bare `generated` (no trailing slash) matches only a
file or path named exactly `generated`, not the `generated/` subtree.

Built-in structural checks detect:

- personal Windows absolute-path prefixes
- POSIX user home paths: `/home/<name>/` or `/Users/<name>/` followed by more path, and a path that ends at the user name where a home directory is written (the value of the `HOME` environment variable as `HOME=` (also inside quotes or after another `=`, as in `Environment="HOME=..."` or `--env=HOME=...`) or a quoted `"HOME":` key, the argument of `cd`, or a `cwd` key such as `"cwd": "..."`). `HOME` is matched case-sensitively, so a web route such as `/home/<page>`, also under a key or property spelled `home` (`home: "/home/<page>"`, `location.home = ...`), is not reported.
- RFC1918 private IPv4 addresses
- email addresses not covered by the public allowlist (image names like `icon@2x.png` are not treated as emails)

For instruction files, enable allowlist checks in a **local config**:

```json
{
  "structural": {
    "domain": true,
    "ipv4": true,
    "privateRepoPath": true
  },
  "allow": {
    "domains": ["example.com"],
    "ipv4": ["192.0.2.0/24", "203.0.113.9"],
    "privateRepos": ["synthetic-public-project"],
    "disallowInlineAllow": true
  },
  "includeDefaultExemptPaths": false,
  "requireWatchlists": true,
  "failOnSkip": true
}
```

These three checks default to off. Domains cover `.jp`, `.com`, `.net`, `.org`,
`.io`, `.dev`, `.ai`, `.co`, `.me`, `.app`, `.cloud`, `.tech`, and synthetic `.test`;
`.sh`, `.py`, and `.pl` are excluded because they commonly identify script files.
`allow.domains` permits exact domains and their subdomains, ignoring ASCII case.
`allow.privateRepos` permits exact repository names in `github/private/<name>` paths.
IPv4 checks validate octets and detect bare addresses without requiring host context;
four-component version numbers can therefore also require an explicit exception.
`allow.ipv4` accepts exact addresses and CIDR networks and applies to the existing
RFC1918 check too. Enabling `structural.ipv4` replaces the RFC1918-only pattern with
the broader check, so each IP is reported once. Explicitly allow only intentionally
public values, and keep private allowlists outside version control.

## Adding watchlist terms

`doxguard watch add` appends terms to a `lines` watchlist outside the repository. It never
prints, removes or rewrites a term:

```console
doxguard watch add --stdin < new-terms.txt
doxguard watch add --dry-run "Northwind Harbor"
```

Terms given as arguments stay in your shell history, so prefer `--stdin`. The output shows counts
only. Exit `2` with `REJECTED` means the named kinds of terms (such as `too-short`) were refused
while the others were added; `--source <N>` selects another `lines` source than the first.

## Allowing a term only in named places

Some files must publish a word that is also on your watchlist, such as a public figure whose
surname matches a family name. `allow.names` would drop the term everywhere, and an inline
`doxguard: allow WORD` writes the word into the published file next to the value (and needs at
least 4 characters). `allow.namesInPaths` allows one term only inside the files or directories
you list:

```json
{
  "allow": {
    "namesInPaths": [
      {
        "name": "Person A",
        "paths": ["site/articles/public-interview/", "docs/press.md"],
        "reason": "Public figure quoted in a published interview"
      }
    ]
  }
}
```

- `name` is one watchlist term as the scan reports it (`--show-matches` shows it), compared with
  the same ASCII case rule as the watchlist (`noise.asciiCaseInsensitive`).
- `paths` are repository-relative files, or directories ending in `/`, checked like
  `exemptPaths`: absolute paths and `.` / `..` components are rejected. For `--path` scans they
  are compared with the path below the working directory (or below the repository root, when a
  subdirectory uses the root config).
- `reason` is required: say why the term may appear there.
- Inside those places only that term's hits are dropped, in contents, in file and directory
  names, in `--history` and in `review`. The term still blocks everywhere else, and other terms,
  including a longer term that contains it, still block inside those places.
- Reports count the dropped hits without showing them: `scoped_allowed_hits` in JSON and
  `Allowed in their paths (allow.namesInPaths): N hit(s)` in text. An entry whose term is not a
  loaded watchlist term allows nothing and is named by its number in a warning; the warning is
  skipped when no watchlist term is loaded at all, as in CI.
- An error in an entry names its number and field, never its values.

Keep these entries in a local config (`DOXGUARD_CONFIG` or `--config`), like the watchlist
itself: a committed config would publish which words you watch for.

## Inline exceptions

Use an exception only when the value is intentionally public:

```text
Public Product // doxguard: allow Public
fixture=192.168.50.9 # doxguard: allow 192.168.50.9
```

`doxguard: allow WORD` exempts matching values containing `WORD` (WORD must be at least 4 characters).
Bare `doxguard: allow` (no token) exempts all matches on that line unless `allow.disallowBareAllow`
or `--strict` is enabled. The former `secrets-scan: allow` spelling remains compatible for migration.

## Hook upgrades

Run this after upgrading doxguard:

```console
doxguard install-hooks
```

It refreshes the cached native binaries in the local git directory (once per clone; linked
worktrees share them). The cache is never tracked. If
Husky is detected, doxguard leaves it untouched and prints the command to add to the existing hook.

Upgrading alone does not change a clone: one set up with version 0.4.0 or earlier does not check
[commit messages](#commit-messages) until you run `doxguard install-hooks` there again.

That run also adds `.githooks/commit-msg` next to a `.githooks/pre-commit` that doxguard wrote, for
you to commit. It does not when `core.hooksPath` names another place. If a tool of yours records which
files `.githooks` holds, update its record when that file arrives. In a clone whose `core.hooksPath` is
`.githooks` itself, commits stop once that file arrives, until you run `doxguard install-hooks` there with
the new version. When you add the file on Windows, use `git add --chmod=+x .githooks/commit-msg`:
Git on Linux and macOS skips a hook that is not executable.

The CI workflow written by `init` names one exact version, so it does not follow that upgrade. A
new version can find more than the old one, so check before raising it:

1. Read the [changelog](https://github.com/ishizakahiroshi/doxguard/blob/main/CHANGELOG.md) from
   the pinned version to the new one.
2. In the repository, run the command from the workflow with the new version, for example
   `npx --yes doxguard@<version> scan --all-tracked --block --strict --config doxguard.ci.json`.
3. Fix or allow what it reports, then change the version in `.github/workflows/doxguard.yml` in
   the same pull request.

## Privacy and safety

- Watchlist contents are read locally and never sent anywhere.
- Repository config contains environment-variable references, not private absolute paths.
- CI normally runs structural patterns only because private watchlists are unavailable there.
- Scan commands are read-only: they report and return an exit code, but never edit or delete files.
- Files with a known binary extension are skipped unless they hold text, and the report counts
  them. Lockfiles retain structural checks, while `exemptPaths`
  retain watchlist checks. `includeDefaultExemptPaths: true` opts into the old built-in exemptions
  and lockfile skips. Text files are read in full unless `maxFileSize` is set.
  A passing scan is not a verdict that large raw data (for example conversation logs) is safe to hand to a third party: set `maxFileSize` so oversized files are reported as coverage skips instead of being read whole, and review such data separately.

## 日本語

doxguard は、本名・家族名・勤務先・顧客名・社内ホスト名・私的パス・非公開メールなど、
「自分自身の情報」が公開リポジトリへ混入するのを止めるRust製スキャナです。

監視語はAho–Corasickで一括検索し、ファイルは並列走査します。`init` / `install-hooks` 後の
pre-commitは `.git` 内に保存したネイティブバイナリを直接起動するため、日常のコミットで
Node・npm・Cargoの起動待ちは発生しません。watchlistは手元から出ず、CIでは構造パターンだけが
動作します。APIキーを検知するgitleaks等とは競合せず、補完関係です。構造検査のメールでは、
`icon@2x.png` のような `@2x` 形式の画像名は対象外です。

止まった理由を画面で確かめたいときは、`doxguard review --staged` で、検出した語・場所・前後の行を
手元だけの HTML にまとめられます（先に `/.doxguard/reports/` を `.gitignore` に入れます）。検査を
止める働きがあるのは `--block` を付けた `scan` だけで、`--strict` だけでは止まりません。

公開してよい場所が決まっている語は、`allow.namesInPaths` で「監視語 1 つ」と「場所（ファイル、
または末尾が `/` のフォルダ）」の組と理由を書くと、その場所の中のその語の当たりだけが外れます。
同じ語はほかの場所で止まり続け、別の監視語はその場所でも止まります。外した数は値を出さずに
数えます。組は監視語と同じく、手元の設定（`DOXGUARD_CONFIG`）に置いてください。

コミットの説明文も、監視語と照らし合わせます。監視語が入っていると `commit-msg` の hook が commit を
止め、語は伏せて行番号だけを出します。見るのは監視語だけで、ふつうのメールやパスでは止まりません。
`Co-Authored-By:` のような行の公開のメールは対象外です（名前は見ます）。エディタを開いたときに Git が
後で消す `#` の行と `--verbose` の差分は見ず、`-m` のように Git が `#` の行を残すときは見ます。すでにある
別の commit-msg hook は置き換えず、足す 1 行を案内します。`git rebase`（`reword` を除く）・
`git cherry-pick`・`git revert`・`git am` の説明文では、エディタで直したときも Git がこの hook を
呼びません。ファイルに保存して `doxguard scan --commit-msg <ファイル>` で見てください。
**0.4.0 以前に設定したリポジトリでは、版を上げただけでは説明文の検査は始まりません。
`doxguard install-hooks` を入れ直してください。**

## Development

```console
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release --locked
npm pack --dry-run --json --ignore-scripts
```

All fixtures must be synthetic. Never commit a real watchlist or a literal private path.

## License

MIT © Hiroshi Ishizaka (ishizakahiroshi)

## Safety notes

- Git selectors preserve complete NUL-delimited names, including spaces and quotes.
  Explicit paths keep native operating-system resolution; a literal Unix backslash
  is not changed into a directory separator. Explicit paths can intentionally read
  outside the repository; recursive traversal still skips linked entries.
  When a parent directory of an explicit path is a link (symlink or junction), the path
  is still read and the result and exit code are unchanged, but one fixed `NOTE:` line
  on stderr says a link was crossed (the location appears only with `--show-paths`).
- Staged scans include file-type changes and scan regular index objects rather than
  worktree aliases. Links and gitlinks are coverage skips; use
  `--block --strict` to fail closed.
- UTF-8 BOM is accepted at the beginning of a lines watchlist.
  `requireWatchlists` requires readable configured sources, not nonempty contents.
  With or without it, when the sources that were read hold no active terms, the scan
  prints a fixed warning on stderr and still exits `0`. Add `--fail-on-empty-watchlist` to exit `2` instead.
- Default reports redact ASCII-case variants in hit metadata. `--show-matches`
  explicitly opts into original match metadata.
- `--packaged` supports one standalone package at its own root. Workspace and
  multi-package selections fail as unsupported instead of scanning root aliases.
  npm lifecycle scripts remain disabled during the manifest query.
- Initialization rejects linked output paths and linked ancestors. Existing
  custom/Husky/default Git hooks are preserved, including a commit-msg hook; when a default hook is present,
  integrate the prepared doxguard hook manually instead of replacing hooksPath.
- CI and generated workflows use Node.js 24 LTS. Rust MSRV remains 1.85.
  Release jobs consume one resolved tag commit and require Validate for that SHA.
  New canonical releases include SOURCE_COMMIT.txt in the checksum manifest.
  Releases without SOURCE_COMMIT.txt (v0.1.0) cannot be recovered with npm_only;
  the recovery job stops when the marker is missing.
  npm publishing runs in the `release` environment: only `v*` tag refs may use it,
  and each run waits for maintainer approval. Dispatch npm-only recovery on the tag ref.
- See [SECURITY.md](SECURITY.md) before reporting a possible vulnerability.
