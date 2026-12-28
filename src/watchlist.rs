use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;

use crate::{
    config::{ColumnSpec, Config, WatchlistSource},
    folding::Folding,
};

const WATCHLIST_MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistItem {
    pub needle: String,
    pub source: String,
}

#[derive(Debug)]
pub struct WatchlistMatcher {
    items: Vec<WatchlistItem>,
    matcher: Option<AhoCorasick>,
    folding: Folding,
    folded: Option<FoldedMatcher>,
    statistics: WatchlistStatistics,
}

/// Finds the terms in text that spells them differently but looks the same
/// (see [`Folding`]). It only adds to what the plain matcher finds.
#[derive(Debug)]
struct FoldedMatcher {
    matcher: AhoCorasick,
    /// Per pattern, the items that share the folded form, in load order.
    items: Vec<Vec<usize>>,
    /// Every needle is plain, so plain text needs no folding.
    plain_needles: bool,
}

impl FoldedMatcher {
    fn new(
        items: &[WatchlistItem],
        folding: Folding,
        allowed_names: &HashSet<String>,
    ) -> Result<Option<Self>> {
        // A term spelled like an allowed name only in its folded form keeps
        // matching its own spelling, but must not stop the allowed one.
        let allowed: HashSet<String> = allowed_names
            .iter()
            .map(|name| folding.fold(name).text)
            .collect();
        let mut patterns: Vec<String> = Vec::new();
        let mut shared: Vec<Vec<usize>> = Vec::new();
        let mut known: HashMap<String, usize> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            let pattern = folding.fold(&item.needle).text;
            if pattern.is_empty() || allowed.contains(&pattern) {
                continue;
            }
            if let Some(&position) = known.get(&pattern) {
                shared[position].push(index);
            } else {
                known.insert(pattern.clone(), patterns.len());
                patterns.push(pattern);
                shared.push(vec![index]);
            }
        }
        if patterns.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            matcher: AhoCorasickBuilder::new()
                .match_kind(MatchKind::Standard)
                .build(&patterns)?,
            items: shared,
            plain_needles: items.iter().all(|item| folding.is_plain(&item.needle)),
        }))
    }

    /// Occurrences whose spelling is not that of a loaded needle; the plain
    /// matcher reports the others.
    fn occurrences(
        &self,
        items: &[WatchlistItem],
        folding: Folding,
        line: &str,
        maximum: usize,
    ) -> Vec<(usize, std::ops::Range<usize>)> {
        if self.plain_needles && folding.is_plain(line) {
            return Vec::new();
        }
        let folded = folding.fold(line);
        self.matcher
            .find_overlapping_iter(&folded.text)
            .filter_map(|found| {
                let span = folded.original(found.range())?;
                let text = &line[span.clone()];
                let shared = &self.items[found.pattern().as_usize()];
                if shared.iter().any(|&index| items[index].needle == text) {
                    return None;
                }
                // Two plain spellings that differ (`É` and `é`) are not the same term.
                let plain = folding.is_plain(text);
                let index = *shared
                    .iter()
                    .find(|&&index| !(plain && folding.is_plain(&items[index].needle)))?;
                let word = |character| folding.is_ascii_word(character);
                (!cut_from_a_word(&items[index].needle, line, &span, maximum, word))
                    .then_some((index, span))
            })
            .collect()
    }
}

/// Whether a needle of at most `maximum` characters (0 for no limit) sits
/// inside a longer word.
fn cut_from_a_word(
    needle: &str,
    line: &str,
    span: &std::ops::Range<usize>,
    maximum: usize,
    word: impl Fn(char) -> bool,
) -> bool {
    maximum > 0
        && needle.chars().count() <= maximum
        && (line[..span.start].chars().next_back().is_some_and(&word)
            || line[span.end..].chars().next().is_some_and(&word))
}

/// Counts candidates after variant expansion, before deduplication.
#[derive(Debug, Clone, Default, Serialize)]
pub struct WatchlistStatistics {
    pub candidates: usize,
    pub too_short: usize,
    pub short_kana: usize,
    pub allow_listed: usize,
    pub duplicate: usize,
    pub loaded: usize,
}

impl WatchlistMatcher {
    pub fn new(items: Vec<WatchlistItem>) -> Result<Self> {
        Self::with_folding(items, Folding::default(), &HashSet::new())
    }

    /// `allowed_names` are the normalized `allow.names`, already left out of `items`.
    pub fn with_folding(
        items: Vec<WatchlistItem>,
        folding: Folding,
        allowed_names: &HashSet<String>,
    ) -> Result<Self> {
        let matcher = if items.is_empty() {
            None
        } else {
            Some(
                AhoCorasickBuilder::new()
                    .match_kind(MatchKind::Standard)
                    .build(items.iter().map(|item| item.needle.as_str()))?,
            )
        };
        let folded = FoldedMatcher::new(&items, folding, allowed_names)?;
        let statistics = WatchlistStatistics {
            candidates: items.len(),
            loaded: items.len(),
            ..Default::default()
        };
        Ok(Self {
            items,
            matcher,
            folding,
            folded,
            statistics,
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Whether `needle` (normalized like a loaded needle) is one of the loaded needles.
    pub fn contains_needle(&self, needle: &str) -> bool {
        self.items.iter().any(|item| item.needle == needle)
    }

    /// The loaded needle that a reported spelling belongs to.
    pub(crate) fn needle_of<'a>(&'a self, spelling: &'a str) -> &'a str {
        if self.contains_needle(spelling) {
            return spelling;
        }
        self.matches_spanned(spelling)
            .find(|(_, span)| *span == (0..spelling.len()))
            .map_or(spelling, |(item, _)| item.needle.as_str())
    }

    pub fn matches<'a>(&'a self, line: &'a str) -> impl Iterator<Item = &'a WatchlistItem> {
        self.matches_spanned(line).map(|(item, _)| item)
    }

    /// First occurrence per needle, with its byte range in the haystack. An
    /// occurrence in the needle's own spelling comes before the others.
    pub fn matches_spanned<'a>(
        &'a self,
        line: &'a str,
    ) -> impl Iterator<Item = (&'a WatchlistItem, std::ops::Range<usize>)> {
        self.matches_spanned_with_boundary(line, 0)
    }

    pub fn statistics(&self) -> &WatchlistStatistics {
        &self.statistics
    }

    /// First occurrence per needle that passes the short needle boundary
    /// (`maximum`, 0 for none), with its byte range in the haystack.
    pub fn matches_spanned_with_boundary<'a>(
        &'a self,
        line: &'a str,
        maximum: usize,
    ) -> impl Iterator<Item = (&'a WatchlistItem, std::ops::Range<usize>)> {
        let mut seen = HashSet::new();
        self.counted_occurrences(line, maximum)
            .filter_map(move |(index, span)| seen.insert(index).then(|| (&self.items[index], span)))
    }

    /// Every occurrence the matcher counts, overlapping ones included: the
    /// same needles (so `allow.names` is already applied) and the same short
    /// needle boundary as [`Self::matches_spanned_with_boundary`].
    pub fn occurrences_with_boundary<'a>(
        &'a self,
        line: &'a str,
        maximum: usize,
    ) -> impl Iterator<Item = (&'a WatchlistItem, std::ops::Range<usize>)> {
        self.counted_occurrences(line, maximum)
            .map(move |(index, span)| (&self.items[index], span))
    }

    fn counted_occurrences<'a>(
        &'a self,
        line: &'a str,
        maximum: usize,
    ) -> impl Iterator<Item = (usize, std::ops::Range<usize>)> + 'a {
        let folded = self.folded.as_ref().map_or_else(Vec::new, |folded| {
            folded.occurrences(&self.items, self.folding, line, maximum)
        });
        self.matcher
            .as_ref()
            .into_iter()
            .flat_map(move |matcher| matcher.find_overlapping_iter(line))
            .filter_map(move |found| {
                if !self.folding.is_boundary(line, found.start())
                    || !self.folding.is_boundary(line, found.end())
                {
                    return None;
                }
                let index = found.pattern().as_usize();
                let needle = &self.items[index].needle;
                let word = |character| self.folding.is_ascii_word(character);
                (!cut_from_a_word(needle, line, &found.range(), maximum, word))
                    .then_some((index, found.range()))
            })
            .chain(folded)
    }
}

#[derive(Debug)]
pub struct LoadedWatchlists {
    pub matcher: WatchlistMatcher,
    pub warnings: Vec<String>,
}

/// Normalize a needle exactly as `load` does before de-duplication and matching.
pub(crate) fn normalize_needle(value: &str, ascii_case_insensitive: bool) -> String {
    if ascii_case_insensitive {
        value.to_ascii_lowercase()
    } else {
        value.to_owned()
    }
}

/// Parse the text of a `lines` watchlist: BOM stripped, blank and `#` lines dropped.
pub(crate) fn parse_lines(text: &str) -> Vec<String> {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// `allow.names` in the same normalized form `load` compares against.
pub(crate) fn allowed_names(config: &Config) -> HashSet<String> {
    config
        .allow
        .names
        .iter()
        .map(|name| normalize_needle(name, config.noise.ascii_case_insensitive))
        .collect()
}

/// Expand `${NAME}` references; on failure returns the sorted names of the unset
/// (or empty) variables. Variable names are not secret; their values never leave here.
pub(crate) fn expand_path_names(
    template: &str,
    cwd: &Path,
    env: &HashMap<String, String>,
) -> std::result::Result<PathBuf, Vec<String>> {
    static VARIABLE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let variable = VARIABLE.get_or_init(|| {
        regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}").expect("static regex")
    });
    let mut missing = Vec::new();
    let expanded = variable.replace_all(template, |captures: &regex::Captures<'_>| {
        let name = &captures[1];
        match env.get(name) {
            Some(value) if !value.is_empty() => value.clone(),
            _ => {
                missing.push(name.to_owned());
                String::new()
            }
        }
    });
    if !missing.is_empty() {
        missing.sort();
        missing.dedup();
        return Err(missing);
    }
    let path = PathBuf::from(expanded.as_ref());
    Ok(if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    })
}

fn is_short_kana(value: &str) -> bool {
    value.chars().count() <= 2
        && value
            .chars()
            .all(|character| matches!(character, '\u{3041}'..='\u{3096}' | 'ー'))
}

pub(crate) fn should_skip(value: &str, source: &WatchlistSource, config: &Config) -> bool {
    if value.chars().count() < config.noise.min_needle_length {
        return true;
    }
    let looks_like_given_name = match source {
        WatchlistSource::Csv {
            column: Some(column),
            label,
            ..
        } => {
            let descriptor = match column {
                ColumnSpec::Name(name) => {
                    format!("{} {name}", label.as_deref().unwrap_or_default())
                }
                ColumnSpec::Index(index) => {
                    format!("{} {index}", label.as_deref().unwrap_or_default())
                }
            };
            descriptor.to_ascii_lowercase().contains("given")
        }
        WatchlistSource::Lines { label, .. } => label
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .contains("given"),
        _ => false,
    };
    config.noise.skip_short_kana_given_names && looks_like_given_name && is_short_kana(value)
}

fn expand_variants(value: &str, paren_variants: bool) -> Vec<String> {
    let mut values = vec![value.to_owned()];
    if paren_variants {
        let stripped = value.split(['(', '（']).next().unwrap_or(value).trim();
        if !stripped.is_empty() && stripped != value {
            values.push(stripped.to_owned());
        }
    }
    values
}

/// Rust recognizes name-surrogate Windows junctions as symlinks, without treating
/// unrelated reparse points (such as cloud placeholders) as links.
fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn directory_values(
    path: &Path,
    min_length: usize,
    max_depth: usize,
    max_entries: usize,
    include_link_names: bool,
) -> Result<Vec<String>> {
    let root_metadata = fs::symlink_metadata(path)?;
    if is_link(&root_metadata) || !root_metadata.is_dir() {
        bail!("directory root must be a real directory");
    }
    let mut stack = vec![(path.to_owned(), 1usize)];
    let mut visited = 0usize;
    let mut values = Vec::new();
    while let Some((directory, depth)) = stack.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            visited += 1;
            if visited > max_entries {
                bail!("directory entry limit exceeded");
            }
            let metadata = fs::symlink_metadata(entry.path())?;
            let linked = is_link(&metadata);
            if linked && !include_link_names {
                bail!("directory contains a symbolic link or reparse point");
            }
            // Link metadata describes the directory entry itself. Never inspect
            // its target: the opt-in protects only the link's own basename.
            if linked || metadata.is_file() {
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow!("non-UTF-8 filename"))?;
                if name.chars().count() >= min_length {
                    values.push(name);
                }
            } else if metadata.is_dir() {
                if depth < max_depth {
                    stack.push((entry.path(), depth + 1));
                }
            } else {
                bail!("directory contains a non-regular entry");
            }
        }
    }
    Ok(values)
}

/// Read at most `limit` bytes. The size check before this call can be outrun by a file
/// that is replaced afterwards, so the read itself is bounded too (fail closed).
fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("watchlist source grew past the size limit while reading");
    }
    Ok(bytes)
}

fn read_values(source: &WatchlistSource, path: &Path, limit: u64) -> Result<Vec<String>> {
    match source {
        WatchlistSource::Lines { .. } => {
            let text = String::from_utf8(read_bounded(path, limit)?)?;
            Ok(parse_lines(&text))
        }
        WatchlistSource::Csv {
            column, columns, ..
        } => {
            let bytes = read_bounded(path, limit)?;
            let mut reader = csv::Reader::from_reader(bytes.as_slice());
            let headers = reader.headers()?.clone();
            let indices: Vec<usize> = column
                .iter()
                .chain(columns.iter().flatten())
                .map(|column| {
                    Ok(match column {
                        ColumnSpec::Name(name) => headers
                            .iter()
                            .enumerate()
                            .position(|(index, header)| {
                                let header = if index == 0 {
                                    header.strip_prefix('\u{feff}').unwrap_or(header)
                                } else {
                                    header
                                };
                                header == name
                            })
                            .ok_or_else(|| anyhow!("column `{name}` not found"))?,
                        ColumnSpec::Index(index) => {
                            let zero_based = index
                                .checked_sub(1)
                                .ok_or_else(|| anyhow!("CSV indices are 1-based"))?;
                            if zero_based >= headers.len() {
                                bail!(
                                    "CSV column index {index} is out of range (headers: {})",
                                    headers.len()
                                );
                            }
                            zero_based
                        }
                    })
                })
                .collect::<Result<_>>()?;
            if indices.is_empty() {
                bail!("CSV source has no selected columns");
            }
            reader
                .records()
                .map(|record| {
                    let record = record?;
                    let cells: Vec<&str> = indices
                        .iter()
                        .map(|index| record.get(*index).unwrap_or_default().trim())
                        .collect();
                    Ok(if cells.iter().any(|cell| cell.is_empty()) {
                        String::new()
                    } else {
                        cells.concat()
                    })
                })
                .filter(|result: &Result<String>| {
                    result
                        .as_ref()
                        .map(|value| !value.is_empty())
                        .unwrap_or(true)
                })
                .collect()
        }
        WatchlistSource::Directory {
            min_name_length,
            max_depth,
            max_entries,
            include_link_names,
            ..
        } => directory_values(
            path,
            *min_name_length,
            *max_depth,
            *max_entries,
            *include_link_names,
        ),
    }
}

pub fn load(
    config: &Config,
    cwd: &Path,
    env: &HashMap<String, String>,
) -> Result<LoadedWatchlists> {
    let mut warnings = Vec::new();
    let mut statistics = WatchlistStatistics::default();
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut any_source_read = false;
    let allowed_owned: HashSet<String> = allowed_names(config);
    let allowed: HashSet<&str> = allowed_owned.iter().map(String::as_str).collect();

    for (source_index, source) in config.watchlists.iter().enumerate() {
        let source_number = source_index + 1;
        let path = match expand_path_names(source.path(), cwd, env) {
            Ok(path) => path,
            Err(missing) => {
                if config.require_watchlists {
                    bail!("required watchlist source is unavailable");
                }
                if source.optional() {
                    warnings.push(format!(
                        "WARN: {} not set; skipped watchlist source #{source_number}",
                        missing.join(", ")
                    ));
                    continue;
                }
                bail!(
                    "required watchlist source #{source_number} has unset or empty environment variable(s) {}; set them, or explicitly use optional: true for structural-only environments",
                    missing.join(", ")
                );
            }
        };
        if !path.exists() {
            if config.require_watchlists {
                bail!("required watchlist source is unavailable");
            }
            bail!(
                "watchlist source #{source_number} resolved successfully but was not found; check the configured environment variable or path"
            );
        }
        let meta = fs::metadata(&path).with_context(|| {
            format!(
                "failed to stat watchlist source #{source_number}; check the file's permissions"
            )
        })?;
        let limit = config.bounded_file_size().min(WATCHLIST_MAX_BYTES);
        if meta.len() > limit && !matches!(source, WatchlistSource::Directory { .. }) {
            bail!(
                "watchlist source #{source_number} is {} bytes (effective limit is {limit}); refuse to load unbounded lists. Trim the file or raise `maxFileSize` in the config",
                meta.len(),
            );
        }
        // A character device (e.g. /dev/zero) reports len 0 and would make the
        // read loop forever; only read regular files.
        if !meta.file_type().is_file() && !matches!(source, WatchlistSource::Directory { .. }) {
            bail!(
                "watchlist source #{source_number} is not a regular file; refuse to read a non-regular path. Point the source at a regular file"
            );
        }
        // Only explicitly optional sources can skip unset environment variables.
        // Once a source resolves, missing/read/parse failures fail closed so protection
        // cannot shrink silently.
        // Reader errors (including CSV records) can contain private cell values.
        // Report only the source number and actionable reason at this boundary.
        let values = read_values(source, &path, limit).map_err(|_| anyhow!(
            "failed to read watchlist source #{source_number}; check readability, UTF-8/CSV columns, directory limits, and symbolic links"
        ))?;
        any_source_read = true;
        let paren_variants = matches!(
            source,
            WatchlistSource::Csv {
                paren_variants: true,
                ..
            }
        );
        for value in values {
            for needle in expand_variants(value.trim(), paren_variants) {
                let needle = normalize_needle(&needle, config.noise.ascii_case_insensitive);
                statistics.candidates += 1;
                if needle.chars().count() < config.noise.min_needle_length {
                    statistics.too_short += 1;
                    continue;
                }
                if should_skip(&needle, source, config) {
                    statistics.short_kana += 1;
                    continue;
                }
                if allowed.contains(needle.as_str()) {
                    statistics.allow_listed += 1;
                    continue;
                }
                if !seen.insert(needle.clone()) {
                    statistics.duplicate += 1;
                    continue;
                }
                statistics.loaded += 1;
                items.push(WatchlistItem {
                    needle,
                    source: source.display_label(source_index),
                });
            }
        }
    }

    // A list that was emptied (by hand or by a sync that failed) would otherwise
    // look like a normal pass. Skipped optional sources have their own warning.
    if any_source_read && items.is_empty() {
        warnings.push(
            "WARN: the readable watchlist sources contain no active terms; only structural patterns are checked (use --fail-on-empty-watchlist to stop instead)"
                .to_owned(),
        );
    }
    let folding = Folding {
        width_insensitive: config.noise.width_insensitive,
        ascii_case_insensitive: config.noise.ascii_case_insensitive,
    };
    let mut matcher = WatchlistMatcher::with_folding(items, folding, &allowed_owned)?;
    matcher.statistics = statistics;
    Ok(LoadedWatchlists { matcher, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(terms: &[&str], width_insensitive: bool) -> WatchlistMatcher {
        let items = terms
            .iter()
            .map(|term| WatchlistItem {
                needle: term.to_string(),
                source: "fixture".to_owned(),
            })
            .collect();
        let folding = Folding {
            width_insensitive,
            ..Default::default()
        };
        WatchlistMatcher::with_folding(items, folding, &HashSet::new()).unwrap()
    }

    #[test]
    fn matches_do_not_split_a_voiced_kana() {
        for width in [false, true] {
            let terms = matcher(&["Xカ", "Xｶ", "Xガ"], width);
            for text in ["Xガ", "Xカ\u{3099}"]
                .into_iter()
                .chain(width.then_some("Xｶﾞ"))
            {
                let mut hits = terms.matches(text);
                assert_eq!(hits.next().unwrap().needle, "Xガ");
                assert!(hits.next().is_none());
            }
            assert_eq!(terms.matches("Xカ").count(), 1);
        }
    }

    #[test]
    fn short_terms_respect_full_width_neighbours_when_enabled() {
        for width in [false, true] {
            let terms = matcher(&["abc"], width);
            for text in ["Ａabc", "abcＡ"] {
                let count = terms.matches_spanned_with_boundary(text, 3).count();
                assert_eq!(count, usize::from(!width));
            }
            assert_eq!(terms.matches_spanned_with_boundary("「abc」", 3).count(), 1);
        }
    }

    #[test]
    fn overlapping_needles_are_all_reported_once() {
        let matcher = WatchlistMatcher::new(vec![
            WatchlistItem {
                needle: "Acme".to_owned(),
                source: "fixture".to_owned(),
            },
            WatchlistItem {
                needle: "Acme Labs".to_owned(),
                source: "fixture".to_owned(),
            },
        ])
        .unwrap();
        let matches: Vec<_> = matcher
            .matches("Acme Labs and Acme")
            .map(|item| item.needle.as_str())
            .collect();
        assert_eq!(matches, ["Acme", "Acme Labs"]);
    }

    #[test]
    fn bounded_read_returns_content_within_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.txt");
        std::fs::write(
            &path, b"alpha
",
        )
        .unwrap();
        assert_eq!(
            read_bounded(&path, 6).unwrap(),
            b"alpha
"
        );
        assert_eq!(
            read_bounded(&path, 1024).unwrap(),
            b"alpha
"
        );
    }

    #[test]
    fn bounded_read_fails_closed_when_the_file_outgrew_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.txt");
        // Simulates a file replaced by a larger one after the size check passed.
        std::fs::write(&path, vec![b'x'; 2048]).unwrap();
        let error = read_bounded(&path, 1024).unwrap_err().to_string();
        assert!(error.contains("grew past the size limit"), "{error}");
    }
}
