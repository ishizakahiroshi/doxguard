# Changelog

All notable changes to doxguard are documented here.

## [Unreleased]

## [0.5.0] - 2026-12-26

### Added

- A commit whose message holds a watchlist term stops. `doxguard init` and `doxguard install-hooks` install a `commit-msg` hook besides `pre-commit`, and `doxguard scan --commit-msg <file>` runs the same check by hand. Only the watchlist applies, the term is hidden in the report, and lines that Git takes out of the message are not compared; public addresses in lines such as `Co-Authored-By:` do not stop a commit. An existing commit-msg hook is left as it is, with the line to add to it. **Clones set up with an earlier version get this only after running `doxguard install-hooks` again**; that also adds `.githooks/commit-msg`, unless `core.hooksPath` names another place. / コミットの説明文に監視語が入っていると、commit を止めるようにしました。`doxguard init` と `doxguard install-hooks` が、`pre-commit` に加えて `commit-msg` の hook も入れます。手で試すときは `doxguard scan --commit-msg <ファイル>` です。見るのは監視語だけで、語は伏せて報告し、Git が説明文から消す行は見ません。`Co-Authored-By:` のような行の公開のメールでは止まりません。すでにある commit-msg hook はそのまま残し、足す 1 行を案内します。**前の版で設定したリポジトリでは、`doxguard install-hooks` を入れ直すまで変わりません。** 入れ直すと `.githooks/commit-msg` も増えます（`core.hooksPath` が別の場所を指すときは増やしません）。
- `noise.widthInsensitive` (off by default) matches full-width and half-width forms of a watchlist term: `ＡＢＣ` and `ABC`, `ｶﾞ` and `ガ`, the ideographic space and a space. / `noise.widthInsensitive`（既定は切）で、監視語の全角と半角の違い（`ＡＢＣ` と `ABC`、`ｶﾞ` と `ガ`、全角と半角の空白）を同じとみなせるようにしました。
- Reports say how many files were left out without reading their content (`Contents not read: N file(s) (binary)`, and files skipped by `includeDefaultExemptPaths`), so a pass is not taken to mean that every file was read. JSON adds `skipped_binary` and `skipped_built_in_exempt`. / 中を読まずに飛ばしたファイルの件数を、報告に 1 行出すようにしました（画像などのバイナリと、`includeDefaultExemptPaths` で飛ばした分）。合格を「全部見た」と受け取らずに済みます。JSON には `skipped_binary` と `skipped_built_in_exempt` を足しました。

### Changed

- `doxguard init` in a subdirectory of a repository stops with exit 2, writes nothing and says how to change to the root. Before, it reported `CREATED` for a CI workflow that GitHub does not read there. / リポジトリの下のフォルダで `doxguard init` を打つと、何も作らずに終了コード 2 で止まり、ルートへの移り方を案内するようにしました。これまでは、GitHub が読まない場所に CI の設定を作って `CREATED` と出していました。
- A file with a binary extension (`.obj`, `.bin`, `.pdf` and so on) is scanned when its content is text, in every scan mode and in `review`; before, the extension alone skipped it. Such a file can now stop a commit. / 拡張子がバイナリのもの（`.obj`・`.bin`・`.pdf` など）でも、中身が文字なら、どのモードと `review` でも検査するようにしました。これまでは拡張子だけで飛ばしていたので、新しく止まることがあります。
- A watchlist term is found whichever way its accents and Japanese voicing marks are stored (`ガ` as one character, or `カ` followed by a combining mark, as in file names from macOS), in contents and in file and directory names. Text that passed before can be found now. / 監視語を、濁点やアクセントの持ち方（`ガ` が 1 文字か、`カ` と結合文字の 2 つか。macOS のファイル名は後者）が違っていても見つけるようにしました。本文と、ファイル名・フォルダ名の両方です。今まで通っていた文で検出が増えることがあります。
- `--path` and `--packaged` run in a subdirectory without its own `doxguard.config.json` now use the one at the repository root, with its watchlists; before, such a scan ran without any watchlist. `exemptPaths`, `allow.namesInPaths` and relative watchlist paths in it stay relative to the root. A config in the working directory still comes first. All settings of the root config apply, also the ones that loosen a check, such as `failOnSkip: false`. Such a scan can now find more, or stop with exit 2 when a required watchlist is not available there. / `--path` と `--packaged` を、`doxguard.config.json` の無い下のフォルダで動かしたとき、リポジトリのルートの設定と監視語リストを使うようにしました（これまでは監視語なしで検査していました）。その中の `exemptPaths`・`allow.namesInPaths`・相対の監視語リストのパスは、ルートから見た場所のままです。作業フォルダに設定があれば、今までどおりそちらを使います。ルートの設定は、`failOnSkip: false` のようにゆるめる項目も含めて、すべて効きます。検出が増えることや、必要な監視語リストが無いときに終了コード 2 で止まることがあります。

### Fixed

- A watchlist term in UTF-16 text without a byte order mark is found, in every scan mode and in `review`. Text of only hiragana was the worst case: all its bytes are also ASCII, so it passed as fully scanned. Content that is valid UTF-8 and holds a NUL byte or only kana is read a second time as UTF-16, and only a watchlist match is reported from it. / BOM の無い UTF-16 の中の監視語を、どのモードと `review` でも見つけるようにしました。ひらがなだけの文は、すべてのバイトが ASCII と同じ値になるため、全部検査したことになって通っていました。UTF-8 として読め、NUL を含むか仮名だけの中身を、UTF-16 としても読み直し、監視語が見つかったときだけ報告します。
- An `allow` object without `emailDomains` keeps the default domains (`example.com` and `users.noreply.github.com`); before, writing any other `allow` setting made addresses at those domains stop the scan. A written `emailDomains` still replaces the default, and nothing else is allowed by this change. / 設定の `allow` に `emailDomains` を書かなくても、既定のドメイン（`example.com` と `users.noreply.github.com`）の許可が残るようにしました。これまでは、`allow` のほかの項目を 1 つ書くだけで、それらのメールで止まっていました。`emailDomains` を書けば今までどおり置き換わり、ほかに許可されるものはありません。
- The npm publish job retries only on an npm `429` error line, not on `429` appearing inside a package checksum.
- Text saved as UTF-16 without a byte order mark is reported as a coverage skip in every scan mode and in `review`, instead of being counted as scanned although no term in it could match. It is recognized by ASCII letters alternating with NUL bytes: two at the start of the file, four in a row anywhere, or a UTF-16 CR LF line ending. Findings in the same file are still reported. With `--strict` or `failOnSkip`, staging such a file now stops the gate; save it as UTF-8. / BOM の無い UTF-16 で保存したテキストを、中の語が一致しようがないのに検査済みと数えず、どのモードと `review` でも coverage skip として報告するようにしました。見分けは、英数字などの ASCII の文字と NUL が交互に並ぶ所（先頭で 2 文字、途中なら 4 文字続き、または UTF-16 の CR LF の改行）で行います。同じファイルの中の検出は、今までどおり出ます。`--strict` か `failOnSkip` では、stage すると止まります。UTF-8 で保存し直してください。
- An email address or a private IPv4 address wrapped in underscores (Markdown emphasis such as `_user@example.com_`) is found; the underscores are not part of the reported value. / 下線で囲んだメールと private IPv4 アドレス（Markdown の強調、`_user@example.com_` など）も検出するようにしました。下線は報告する値に含めません。
- Personal Windows paths and POSIX home paths are found in JSON that escapes every slash as `\/`. / すべての `/` を `\/` と書く JSON の中の、Windows の個人のパスと POSIX のホームのパスも検出するようにしました。
- With `--path`, a path that leaves a listed directory through `..` (`generated/../note.txt`) no longer counts as inside it for `exemptPaths` and `allow.namesInPaths`, so it is checked in full. / `--path` で、`..` で一覧のフォルダの外へ出るパス（`generated/../note.txt`）を、`exemptPaths` と `allow.namesInPaths` の中とみなさず、全部検査するようにしました。
- A scan warns when the watchlist sources it read hold no active terms, also without `requireWatchlists`, so an emptied list no longer looks like a normal pass. The exit code is unchanged; `--fail-on-empty-watchlist` still stops the scan. / 読み込んだ監視語リストに有効な語が 1 つも無いとき、`requireWatchlists` を付けていなくても警告を出し、空になったリストが普通の合格に見えないようにしました。終了コードは変わりません。止めたいときは今までどおり `--fail-on-empty-watchlist` を使います。
- A config file saved as UTF-8 with a byte order mark is read instead of failing with a JSON error at line 1. / 「UTF-8（BOM 付き）」で保存した設定ファイルを、1 行目の JSON の誤りとして止めずに読めるようにしました。
- A text report with findings from a run without `--block` ends with a note that the exit code is 0 and that `--strict` alone does not block. / `--block` を付けずに検出があったとき、終了コードは 0 であることと、`--strict` だけでは止まらないことを、報告の最後に 1 行出すようにしました。
- The npm launcher exits 2 when a signal that Node itself survives ended the native binary; it could exit 0 before. / ネイティブの実行ファイルが、Node 自身は終わらないシグナルで止められたとき、npm の起動役が終了コード 2 で終わるようにしました（0 で終わることがありました）。

### Documentation

- README starts with what doxguard is, then installation and quick start; the HTML review section moved after the scan commands. It now also covers `--history`, `--files-from-list`, `watch add`, the difference between `--block` and `--strict`, and how to raise the version pinned in a CI workflow. / README を、何の道具か・入れ方・最初の使い方の順に始まるように並べ替え、HTML review の節を scan の後ろへ移しました。`--history`・`--files-from-list`・`watch add`・`--block` と `--strict` の違い・CI で固定した版の上げ方も書きました。

## [0.4.0] - 2026-12-21

### Added

- File and directory names are matched against the watchlist in every scan mode and in `review`, so a private name in a path blocks the gate even when the content is clean or is never read (binaries, exempt files). A name hit has line number `0` and a `source` starting with `path: `; JSON consumers must accept line `0`. `allow.names` and `noise.shortNeedleMaxLength` apply; with `noise.stagedAddedLinesOnly`, a name hit is suppressed as an existing finding when every directory or file name in the path that holds the word is already in `HEAD`, so adding a file to a directory whose name is already in `HEAD` does not newly block. Only occurrences that would be a hit on their own count, so a short word inside a longer word does not make a name new. / ファイル名・フォルダ名も、すべてのモードと `review` で監視語と照合するようにしました。本文に問題が無くても、また本文を読まないファイル（バイナリ・免除したファイル）でも、パスに私的な名前があれば止まります。名前での検出は行番号 `0`、`source` は `path: ` で始まります。JSON を読む道具は行 `0` を受け付ける必要があります。`allow.names` と `noise.shortNeedleMaxLength` を当て、`noise.stagedAddedLinesOnly` のときは、パスのうち監視語を含むフォルダ名・ファイル名がすべて `HEAD` に既にあれば既存の検出として除きます。`HEAD` に既にある名前のフォルダへファイルを足しても新しくは止まりません。それだけで検出になる出現だけを数えるので、長い語の中にある短い語では名前が新しいとはみなしません。
- `allow.namesInPaths` allows one watchlist term only inside the listed repository-relative files or directories (trailing `/`), with a required `reason`. Inside those places only that term's hits are dropped, in contents, file and directory names, `--history` and `review`; the term still blocks everywhere else, and other terms (including a longer term that contains it) still block there. Reports count the dropped hits (`scoped_allowed_hits` in JSON, one summary line in text) without showing them, an entry whose term is not loaded is named by its number in a warning (skipped when no watchlist term is loaded, as in CI), and errors for a bad entry name its number and field, never its values. Keep the entries in a local config, like the watchlist. / `allow.namesInPaths` で、監視語 1 つを、書き出したリポジトリから見たファイルかフォルダ（末尾が `/`）の中だけで許せるようにしました。理由（`reason`）は必須です。その場所の中で外すのはその語の当たりだけで、本文・ファイル名とフォルダ名・`--history`・`review` のどれでも同じです。同じ語はほかの場所で止まり続け、別の監視語（その語を含む長い語も）はその場所でも止まります。外した数は値を出さずに数え（JSON の `scoped_allowed_hits`、文字の要約の 1 行）、読み込んだ監視語に無い登録は番号だけを警告に出します（CI のように監視語を 1 つも読み込んでいないときは出しません）。登録の誤りも、何番目のどの項目かだけを示し、値は出しません。登録は監視語と同じく手元の設定に置いてください。

### Changed

- npm publishing runs in the `release` environment, which accepts only `v*` tags and waits for maintainer approval. npm-only recovery is dispatched on the tag ref. / npm への公開は `release` 環境で動き、`v*` のタグだけを受け付け、保守者の承認を待つようにしました。npm だけの再公開は、そのタグを指定して起動します。
- The release, validate and pages workflows reference every third-party action by full commit SHA, and a test checks every tracked workflow for it. / release・validate・pages の workflow で、外部の action をすべて commit の SHA で参照するようにし、追跡しているすべての workflow をテストで確かめるようにしました。

### Fixed

- With `includeDefaultExemptPaths: true`, explicit `exemptPaths` keep watchlist matching in `--staged`, `--diff`, `--all-tracked`, `--packaged` and `--history`, as documented; only the built-in exemptions skip a file entirely. Repositories combining both settings may see new watchlist findings in exempt files. / `includeDefaultExemptPaths: true` のときも、明示した `exemptPaths` のファイルで監視語の照合を続けるようにしました（README のとおり）。ファイルを丸ごと飛ばすのは組み込みの免除だけです。両方を設定しているリポジトリでは、免除したファイルの監視語が新たに検出されることがあります。
- `--path` / `--path-from` also keep watchlist matching in configured `exemptPaths`: exempt directories are walked and exempt files skip only the structural patterns, as in the other modes. Path scans may now read more files and report new watchlist findings in exempt paths. / `--path` / `--path-from` でも、設定した `exemptPaths` の中で監視語の照合を続けるようにしました。免除したフォルダもたどり、免除したファイルで飛ばすのは構造パターンだけです（ほかのモードと同じ）。path での走査は読むファイルが増え、免除したパスで監視語が新たに検出されることがあります。
- The built-in private IPv4 and email patterns use ASCII word boundaries, so values written directly against Japanese (or other non-ASCII) text are found. / 組み込みの private IPv4 とメールの検査で、日本語などの文字に空白なしでつながった値も検出するようにしました。
- A POSIX home path that ends at the user name (no `/` after it) is found where a home directory is written: the value of the `HOME` environment variable (`HOME=`, also inside quotes or after another `=` as in `Environment="HOME=..."` or `--env=HOME=...`, or a quoted `"HOME":` key), the argument of `cd`, or a `cwd` key. `HOME` is matched case-sensitively. Elsewhere a path must still continue after the user name, so web routes such as `/home/<page>` are not reported, also under a key or property spelled `home` (`home: "/home/<page>"`, `location.home = ...`). / ユーザー名で終わる POSIX のホームのパス（後ろに `/` が無いもの）も、ホームを書く場所（環境変数 `HOME` の値（`HOME=`（引用符の中や別の `=` の後ろ、`Environment="HOME=..."`・`--env=HOME=...` を含む）か、引用符で囲んだ `"HOME":` のキー）・`cd` の後ろ・`cwd` のキーの値）では検出するようにしました。`HOME` は大文字と小文字を区別します。それ以外の場所では今までどおりユーザー名の後ろにパスが続くときだけ検出し、`/home/<ページ名>` のような Web のパスは、`home` という名前のキーやプロパティの値（`home: "/home/<ページ名>"`・`location.home = ...`）でも止めません。
- An IPv4 address followed by a sentence-final period is found; a period counts as part of a longer dotted value only when a digit follows it. / 文末のピリオドが続く IPv4 アドレスも検出するようにしました。ピリオドの後に数字が続くときだけ、長い番号の一部とみなします。
- `watch add --stdin` strips a byte order mark at the start of each line, so the first term from a file saved as "UTF-8 with BOM" (also when several such files are piped together) is added as written and matches. / `watch add --stdin` で各行の先頭の BOM を外し、「UTF-8（BOM 付き）」で保存したファイルの最初の語も（そのようなファイルを複数まとめて流したときも）、そのまま追加されて一致するようにしました。
- A Git LFS pointer is reported as a coverage skip in every scan mode and in `review`, instead of being counted as scanned content. With `--strict` or `failOnSkip`, staging an LFS-tracked text file now stops the gate; scan the fetched file with `--path`. / Git LFS のポインタは、どのモードと `review` でも、中身を見たことにせず coverage skip として報告するようにしました。`--strict` か `failOnSkip` では、LFS で追跡したテキストを stage すると止まります。取り出した実体は `--path` で検査できます。
- With `noise.stagedAddedLinesOnly`, a staged non-UTF-8 file is reported as a coverage skip instead of stopping the whole scan with an error. / `noise.stagedAddedLinesOnly` を使うとき、UTF-8 でない staged のファイルがあっても、走査全体をエラーで止めず、そのファイルを coverage skip として報告するようにしました。
- `review` classifies added and existing lines with the same hardened diff as the scan baseline, so Git color settings, `GIT_DIFF_OPTS`, `diff.interHunkContext`, binary or `-diff` attributes and glob-like file names no longer change the result. / `review` の「追加・変更行／既存行」の判定に、走査の基準と同じ固めた差分を使い、Git の色設定・`GIT_DIFF_OPTS`・`diff.interHunkContext`・binary や `-diff` の属性・ワイルドカードに見えるファイル名で結果が変わらないようにしました。
- The HTML review offers the "added or changed lines" filter again (a broken closing tag had removed the option). / HTML review の差分区分で「追加・変更行」を選べるようにしました（閉じタグの誤りで選択肢が消えていました）。
- `review` also works on file systems without hard links (such as FAT32 and exFAT) by writing the final file directly, still without replacing an existing report. / ハードリンクを使えないファイルシステム（FAT32・exFAT など）でも、最終のファイルを直接書いて `review` を作れるようにしました。既存のレポートを上書きしないのは今までと同じです。
- The Linux and macOS `.tar.gz` archives on GitHub Releases keep the executable bit on `doxguard`, so the extracted binary runs without `chmod`. / GitHub Release の Linux・macOS 用 `.tar.gz` で、`doxguard` に実行の権限が付いたまま入るようにしました。展開してすぐ実行できます。
- The release gate looks up Validate runs by the release commit, so npm-only recovery of an older tag is no longer stopped because the run fell outside the most recent 50 runs, and a stop now names the commit and the run result. / release のゲートで、Validate の run を release の commit で絞って探すようにしました。古いタグの npm だけの再公開が、直近 50 件の外に出たという理由で止まらなくなり、止まるときは commit と run の結果を表示します。
- README no longer says that releases without `SOURCE_COMMIT.txt` (v0.1.0) can be recovered with npm_only; the workflow has always stopped on them. / README から、`SOURCE_COMMIT.txt` の無い release（v0.1.0）を npm_only で再公開できるという記述を外しました。workflow はその場合に止まります。
- README states that the first row of a CSV watchlist is always read as the header, even when the column is selected by number. / README に、CSV の監視語リストの 1 行目は列番号で指定したときも見出しとして読み、監視語にならないことを書きました。

## [0.3.1] - 2026-11-15

### Fixed

- The HTML review JSON import file input now stays within the toolbar on narrow screens. / 狭い画面で HTML review の JSON 読み込み欄がツールバーからはみ出さないようにしました。

## [0.3.0] - 2026-11-15

### Added

- `doxguard review --staged` writes an offline HTML review of detected words, locations and staged context, distinguishing added lines from existing lines using Git's diff and rename detection.
- Private reports require an ignored, untracked `.doxguard/reports/` directory; report publication refuses links, tracked output and overwrites, and terminal output contains counts rather than finding values.
- HTML reviews support search, filters, snapshot-bound browser notes and JSON import/export. Decisions are notes only and never edit source, exceptions or the Git index.
- `scan --fail-on-empty-watchlist` exits `2` when watchlist sources are configured but hold no active terms. Without the flag, `requireWatchlists` still passes with a fixed warning. / 監視語の元が読めるのに有効な語が 0 件のとき、`--fail-on-empty-watchlist` で終了コード 2 にできます。付けない場合は、警告を出して通ります。
- An explicit `--path` that is read through a linked parent directory now prints a one-line notice (pass `--show-paths` to see where). Linked leaf targets are still skipped. / `--path` の途中の親フォルダがリンクのとき、辿ったことを 1 行で知らせます（場所は `--show-paths` で表示）。

### Changed

- Git and npm error bodies are hidden by default and replaced by a fixed message, so file-system locations stay out of CI logs and transcripts. `--show-paths` restores the full text. / git と npm のエラー本文は、既定では固定の文面にして、場所が CI ログや会話に出ないようにしました。`--show-paths` で本文を表示できます。

### Fixed

- The watchlist file read itself is now bounded (it reads at most the size limit plus one byte and fails closed), so a file replaced by a larger one after the size check can no longer be read whole. / 監視語ファイルの読み込み自体にも上限を設け、サイズ確認のあとに大きいファイルへ差し替えられても全部は読まないようにしました（超えたら失敗）。

### Documentation

- README explains the Linux npm 10 case (`sh: 1: doxguard: not found`) and its workarounds (`npm install --global doxguard`, `npm rebuild doxguard`, or npm 11), and a synthetic-values table was added for contributors. SECURITY.md points to GitHub private vulnerability reporting. / Linux・npm 10 で `doxguard: not found` になる件と回避手順を README に追記し、貢献者向けに合成値の表を追加しました。SECURITY.md は GitHub の非公開の脆弱性報告を案内します。

### Build and release

- Release binaries carry build provenance attestations (generated in a separate job so the build job stays read-only), pre-release tags publish as GitHub pre-releases, and the packaged-content scan runs with `--strict`. CI runs a weekly schedule for `cargo audit`, and Dependabot tracks cargo and GitHub Actions. The guide page no longer loads Google Fonts. / リリースのバイナリに来歴証明（attestation）を付けました（build ジョブは読み取り専用のまま、別ジョブで生成）。プレリリースのタグは GitHub の pre-release として公開し、パッケージ内容の検査は `--strict` で実行します。CI に週 1 回の `cargo audit` と、cargo・GitHub Actions の Dependabot を追加し、案内ページの Google Fonts の読み込みをやめました。

## [0.2.1] - 2026-10-20

Detection scope is unchanged. One false positive and one binary type were fixed.
検出の範囲は変えていません。誤検出1種と binary 1種を直しました。

### Fixed

- Image file names with a pixel-density suffix, such as `icon@2x.png` or `AppIcon-20x20@2x-1.png`, are no longer reported as email addresses. Only `@<digits>x` (optionally `-<digits>`) followed by an image extension and nothing else is exempt; a domain that merely starts like a density suffix (a non-image extension, or a longer domain after the image extension) is still reported. / `icon@2x.png` のような `@2x` 形式の画像名を、メールとして検出しないようにしました。
- `.icns`, `.cur`, `.avif` and `.heic` are now skipped as binary extensions, so such files no longer become non-UTF-8 coverage skips that fail a strict gate. / これらの拡張子を binary として扱い、非 UTF-8 の coverage skip で strict が失敗しないようにしました。

## [0.2.0] - 2026-10-18

### Added

- Opt-in allowlist checks for domains, all IPv4 addresses, and private repository paths.
- Exact/CIDR IPv4 allowances shared with the existing RFC1918 check.
- Literal `--path` and UTF-8 `--path-from` scans outside git, with missing-path errors and coverage accounting for directory links and junctions. Reports name each file as it was passed (plus the part found by walking a directory), so the working directory's absolute path, often under the home directory, is never added.
- Instruction-profile control to disable every inline allow directive (off by default).
- Opt-in `requireWatchlists` to reject unresolved or missing watchlist sources.
- Read-only `--history` scans of blobs reachable from Git refs and `--files-from-list` scans of explicit repository-relative submissions.
- CSV name joining and parenthesis variants, bounded directory-name readers, and opt-in link-name readers that never traverse linked targets.
- Configurable boundaries for short watchlist terms and noise filters, plus an opt-in staged added-line baseline with explicit candidate and suppression counts.
- `watch add` to append terms to a private external lines watchlist, with standard-input and dry-run support and count-only output. Scans remain read-only.

### Changed

- The built-in repository exemptions (tests, config, local docs, hooks, workflow files, and lockfiles) are now opt-in, so these files are scanned by default. 0.1.0 always skipped them; set `includeDefaultExemptPaths: true` to keep that behavior.
- Text and JSON scan reports redact matched values by default and report line numbers and recognizable variable/key names; `--show-matches` explicitly reveals values. Redaction treats `/` and `\` as the same separator and a run of them as one, so a value found with one spelling is hidden from file names written with another. A path-like value is also hidden in its form without a leading separator and trailing `.`, `-`, `_` and `.git`, which is how a sentence-ending, clone-URL or absolute-path value appears in a relative file name.
- Staged, worktree, list, and path scans stream text files line by line and read them to the end whatever their size, so large generated text no longer becomes a coverage skip that stops a strict gate. `maxFileSize` is now optional: when set, larger scan targets are still coverage skips, and the former 16 MiB staged ceiling no longer caps it. Watchlist sources and history blobs keep the 1 MiB default.
- The staged added-line baseline streams the diff instead of failing when it exceeds 64 MiB.

### Fixed

- Inline allow directives are parsed once per line instead of once per match, so a long line with many matches no longer slows the scan down quadratically.

### Security

- Bind release jobs to a validated tag commit and record canonical source identity.
- Preserve Git/OS path identity and regular staged type-change coverage.
- Accept BOM-prefixed lines watchlists and redact mixed-case report metadata.
- Reject unsupported npm workspace mappings and linked scaffold destinations.
- Preserve existing default hooks; update CI Node.js to 24 LTS.
- Document the current confidential-reporting limitation in SECURITY.md.

## [0.1.0] - 2026-08-03

### Added

- Native Rust scanner with Aho–Corasick watchlist matching and parallel file scanning.
- Line-based and CSV watchlist sources resolved through environment-variable paths.
- Built-in personal-path, private-IP, and non-public-email structural checks.
- Name, email, domain, path, and inline-directive exceptions.
- Staged, diff, all-tracked, and npm-packaged scan modes with text or JSON output.
- Strict mode (`--strict`) that rejects bare inline allows and fails closed on coverage skips.
- Non-destructive `init` and `install-hooks` commands.
- Direct native pre-commit installation under the local git directory.
- Platform npm packages for Windows, Linux, and macOS on x64 and ARM64.
- Cross-platform validation and tag-driven GitHub Release/npm provenance workflows.

### Security

- `git` and `npm` are resolved strictly from PATH directories, never the current
  directory, so a malicious repository cannot plant a fake binary (Windows
  CreateProcess searches the working directory first).
- The generated pre-commit hook embeds the native binary path with POSIX
  single-quoting and refuses control characters, so repository paths containing
  shell metacharacters cannot inject commands.
- Packaged scans strip npm publish credentials from the `npm pack` environment.
- Config files larger than 1 MiB are refused before being read.

### Fixed

- Private IPv4 detection validates octet ranges (0–255) instead of any 1–3 digits.
- Inline allow directives accept hyphenated tokens, and an HTML comment closer
  (`-->`) no longer corrupts the token.
- Oversize staged blobs are size-checked with `git cat-file -s` before being read.
- Watchlist hits report the original line casing under ASCII case-insensitive matching.

[0.1.0]: https://github.com/ishizakahiroshi/doxguard/releases/tag/v0.1.0
[0.2.0]: https://github.com/ishizakahiroshi/doxguard/releases/tag/v0.2.0
[0.2.1]: https://github.com/ishizakahiroshi/doxguard/releases/tag/v0.2.1
