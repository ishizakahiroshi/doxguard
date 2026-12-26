use anyhow::Result;
use regex::Regex;

use crate::config::{Config, compile_custom_regex};

#[derive(Debug, Clone)]
enum AllowRule {
    Email,
    Domain,
    Ipv4,
    /// Like `Ipv4`, but an address glued to an ASCII word is not reported.
    PrivateIpv4,
    PrivateRepo,
    PosixHome,
}

#[derive(Debug, Clone)]
pub struct StructuralPattern {
    pub name: String,
    pub regex: Regex,
    pub suggestion: String,
    allow: Option<AllowRule>,
}

impl StructuralPattern {
    pub fn is_allowed(&self, matched: &str, config: &Config) -> bool {
        match self.allow {
            Some(AllowRule::Email) => email_allowed(matched, config),
            Some(AllowRule::Domain) => config.allow.domains.iter().any(|allowed| {
                let matched = matched.to_ascii_lowercase();
                let allowed = allowed.trim().trim_matches('.').to_ascii_lowercase();
                matched == allowed || matched.ends_with(&format!(".{allowed}"))
            }),
            Some(AllowRule::Ipv4 | AllowRule::PrivateIpv4) => {
                ipv4_address(matched).is_some_and(|address| {
                    config
                        .allow
                        .ipv4
                        .iter()
                        .filter_map(|s| ipv4_network(s))
                        .any(|(net, mask)| address & mask == net & mask)
                })
            }
            Some(AllowRule::PrivateRepo) => {
                matched.rsplit(['/', '\\']).next().is_some_and(|repo| {
                    config
                        .allow
                        .private_repos
                        .iter()
                        .any(|allowed| allowed.eq_ignore_ascii_case(repo))
                })
            }
            Some(AllowRule::PosixHome) | None => false,
        }
    }

    /// The part of a regex match that is the value itself. The email and private
    /// IPv4 patterns accept underscores after a value (Markdown emphasis,
    /// `_user@example.com_`), because `_` is a word character and would hide
    /// the boundary; those markers are not part of the value.
    pub fn value_span(&self, line: &str, span: std::ops::Range<usize>) -> std::ops::Range<usize> {
        let matched = &line[span.clone()];
        let trailing = matched.len() - matched.trim_end_matches('_').len();
        let leading = matched.len() - matched.trim_start_matches('_').len();
        match self.allow {
            Some(AllowRule::PrivateIpv4) => span.start..span.end - trailing,
            // A local part may start with `_`, so drop only the opening half of
            // a pair.
            Some(AllowRule::Email) => span.start + leading.min(trailing)..span.end - trailing,
            _ => span,
        }
    }

    /// Rust regex has no lookaround. Check token boundaries without consuming
    /// separators so adjacent values can both be found.
    pub fn valid_span(&self, line: &str, span: std::ops::Range<usize>) -> bool {
        let before = line[..span.start].chars().next_back();
        let after = line[span.end..].chars().next();
        match self.allow {
            Some(AllowRule::Domain) => {
                let word = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
                !(before.is_some_and(word)
                    || after.is_some_and(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
                    || (after == Some('.')
                        && line[span.end + 1..].starts_with(|c: char| c.is_ascii_alphanumeric())))
            }
            Some(AllowRule::Ipv4 | AllowRule::PrivateIpv4) => {
                let glued = matches!(self.allow, Some(AllowRule::PrivateIpv4))
                    && line[..span.start]
                        .trim_end_matches('_')
                        .ends_with(|c: char| c.is_ascii_alphanumeric());
                // A '.' after the address only continues it when a digit follows;
                // otherwise it ends the sentence (`... 192.0.2.1.`).
                !(glued
                    || before.is_some_and(|c| c.is_ascii_digit() || c == '.')
                    || after.is_some_and(|c| c.is_ascii_digit())
                    || (after == Some('.')
                        && line[span.end + 1..].starts_with(|c: char| c.is_ascii_digit())))
            }
            Some(AllowRule::Email) => {
                let trailing_domain = after == Some('.')
                    && line[span.end + 1..].starts_with(|c: char| c.is_ascii_alphanumeric());
                trailing_domain || !is_density_image_name(&line[span.clone()])
            }
            // `/home/<name>/...` always counts. A path that ends at the user name
            // counts only where a home directory is written (the value of HOME,
            // the argument of cd, a cwd key), so web routes such as
            // `/home/<page>` stay quiet.
            Some(AllowRule::PosixHome) => {
                goes_on_after_the_name(&line[span.clone()], &line[span.end..])
                    || written_as_a_home(&line[..span.start])
            }
            _ => true,
        }
    }
}

/// Whether a matched home path has a separator after the user name. A path that
/// escapes its slashes (`\/home\/<name>`) must escape that one too: a bare `/`
/// there closes a JavaScript regex (`/^\/home\/<page>/`), and `\/?` is the
/// optional last slash of a route in one.
fn goes_on_after_the_name(matched: &str, after: &str) -> bool {
    let Some(path) = matched.strip_suffix('/') else {
        return false;
    };
    let escaped = path.trim_end_matches('\\');
    let before_name = escaped.rfind('/').map_or("", |slash| &escaped[..slash]);
    if before_name.ends_with('\\') {
        path.ends_with('\\') && !after.starts_with('?')
    } else {
        true
    }
}

/// Whether the text before a home path that ends at the user name places it
/// where a home directory is written: `HOME=<path>`, `cd <path>`, or a `cwd`
/// key (`"cwd": "<path>"`, `cwd: <path>`, `cwd=<path>`). An opening quote
/// before the path is allowed.
///
/// `HOME` is the environment variable only: it is matched case-sensitively,
/// takes `=` (or `:` when the key itself is quoted, as in a JSON env object),
/// and must start a word in a shell-like position, inside a quote or after
/// another `=` (`Environment="HOME=..."`, `--env=HOME=...`). A route under a key or
/// property spelled `home` (`home: "/home/<page>"`, `location.home = ...`)
/// therefore stays quiet.
fn written_as_a_home(before: &str) -> bool {
    let unquoted = before.strip_suffix(['"', '\'']).unwrap_or(before);
    let trimmed = unquoted.trim_end_matches([' ', '\t']);
    // `cd` as a command word followed by at least one blank.
    if trimmed.len() < unquoted.len() {
        if let Some(rest) = trimmed.strip_suffix("cd") {
            if rest
                .chars()
                .next_back()
                .is_none_or(|c| c.is_whitespace() || ";&|(`$".contains(c))
            {
                return true;
            }
        }
    }
    let (separator, key) = match trimmed.strip_suffix(['=', ':']) {
        Some(key) => (trimmed[key.len()..].chars().next(), key),
        None => return false,
    };
    let key = key.trim_end_matches([' ', '\t']);
    let (quote, key) = match key.strip_suffix(['"', '\'']) {
        Some(inner) => (key[inner.len()..].chars().next(), inner),
        None => (None, key),
    };
    home_variable(key, quote, separator) || cwd_key(key)
}

/// `HOME` as the environment variable: `HOME=`, `export HOME=`, `env HOME=`,
/// `"HOME=`, `--env=HOME=`, or a quoted key (`"HOME": `, `'HOME'=`). Case-sensitive.
fn home_variable(key: &str, quote: Option<char>, separator: Option<char>) -> bool {
    let Some(rest) = key.strip_suffix("HOME") else {
        return false;
    };
    let previous = rest.chars().next_back();
    match quote {
        // A quoted key must be exactly `HOME` between matching quotes.
        Some(quote) => previous == Some(quote),
        // An unquoted name is a shell or dotenv assignment, also when the
        // assignment itself sits inside quotes or after another '='
        // (`Environment="HOME=..."`, `- "HOME=..."`, `--env=HOME=...`).
        None => {
            separator == Some('=')
                && previous.is_none_or(|c| c.is_whitespace() || ";&|(`\"'=".contains(c))
        }
    }
}

/// A `cwd` key (`"cwd": `, `cwd: `, `cwd=`), on a word boundary.
fn cwd_key(key: &str) -> bool {
    let name = "cwd";
    let Some(start) = key.len().checked_sub(name.len()) else {
        return false;
    };
    key.is_char_boundary(start)
        && key[start..].eq_ignore_ascii_case(name)
        && key[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
}

const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "bmp", "ico", "svg",
];

/// True for image file names such as `icon@2x.png` or `AppIcon-20x20@2x-1.png`
/// that the email regex reads as `local@domain`. Only `@<digits>x` (optionally
/// `-<digits>`) followed by an image extension and nothing else qualifies, so
/// `someone@2x.com` and `a@3x.png.example.com` still count as emails.
fn is_density_image_name(matched: &str) -> bool {
    let Some((_, domain)) = matched.split_once('@') else {
        return false;
    };
    let domain = domain.to_ascii_lowercase();
    let Some((stem, extension)) = domain.rsplit_once('.') else {
        return false;
    };
    if !IMAGE_EXTENSIONS.contains(&extension) {
        return false;
    }
    let (density, suffix) = match stem.split_once('-') {
        Some((density, suffix)) => (density, Some(suffix)),
        None => (stem, None),
    };
    let Some(digits) = density.strip_suffix('x') else {
        return false;
    };
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    numeric(digits) && suffix.is_none_or(numeric)
}

fn ipv4_address(value: &str) -> Option<u32> {
    let parts: Vec<_> = value.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut result = 0u32;
    for part in parts {
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        result = (result << 8) | u32::from(part.parse::<u8>().ok()?);
    }
    Some(result)
}

pub(crate) fn ipv4_network(value: &str) -> Option<(u32, u32)> {
    let (address, prefix) = if let Some((address, prefix)) = value.split_once('/') {
        (address, prefix.parse::<u32>().ok()?)
    } else {
        (value, 32)
    };
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Some((ipv4_address(address)?, mask))
}

pub(crate) fn email_allowed(matched: &str, config: &Config) -> bool {
    let email = matched.to_ascii_lowercase();
    if config
        .allow
        .emails
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&email))
    {
        return true;
    }
    let domain = email
        .split_once('@')
        .map(|(_, domain)| domain)
        .unwrap_or("");
    config.allow.email_domains.iter().any(|allowed| {
        let allowed = allowed.to_ascii_lowercase();
        domain == allowed || domain.ends_with(&format!(".{allowed}"))
    })
}

fn pattern(
    name: &str,
    regex: &str,
    suggestion: &str,
    allow: Option<AllowRule>,
) -> StructuralPattern {
    StructuralPattern {
        name: name.to_owned(),
        regex: Regex::new(regex).expect("built-in regex must be valid"),
        suggestion: suggestion.to_owned(),
        allow,
    }
}

pub fn build(config: &Config) -> Result<Vec<StructuralPattern>> {
    let mut patterns = Vec::new();
    if config.structural.windows_path {
        patterns.push(pattern(
            "Windows personal absolute path",
            // Case-insensitive Users/dev; allow JSON-style doubled backslashes
            // and JSON-escaped slashes (`C:\/...`).
            r"(?i)[A-Za-z]:(?:\\+/?|/)(?:Users|dev)(?:\\+/?|/)",
            "Remove the personal absolute path or replace it with a placeholder / 個人の絶対パスを削除するか、プレースホルダーへ置き換えてください",
            None,
        ));
    }
    if config.structural.posix_home {
        patterns.push(pattern(
            "POSIX home path",
            // The trailing '/' is optional here; valid_span keeps a path that
            // ends at the user name only where a home directory is written.
            // Some JSON writers escape every slash (`\/`).
            r"\\?/(?:Users|home)\\?/[a-zA-Z0-9_.-]+(?:\\?/)?",
            "Replace the home path with ~/ or a placeholder / ホームパスを ~/ またはプレースホルダーへ置き換えてください",
            Some(AllowRule::PosixHome),
        ));
    }
    if config.structural.private_ip && !config.structural.ipv4 {
        // Real octets only (0-255, zero padding allowed) so version strings like
        // 10.999.0.1 stay quiet while inventory-style 192.168.001.100 still hits.
        // ASCII word boundaries: a Unicode `\b` sees no boundary between a
        // Japanese character and a digit, which hid an address written with no
        // space between it and the surrounding Japanese text. The one before
        // the address is in `valid_span`, so the regex starts with a literal
        // that can be searched for quickly.
        const OCTET: &str = r"(?:25[0-5]|2[0-4]\d|[01]?\d?\d)";
        let private_ip = format!(
            r"(?:10\.{OCTET}\.{OCTET}\.{OCTET}|172\.(?:1[6-9]|2\d|3[01])\.{OCTET}\.{OCTET}|192\.168\.{OCTET}\.{OCTET})_*(?-u:\b)"
        );
        patterns.push(pattern(
            "Private IPv4 (RFC1918)",
            &private_ip,
            "Generalize or remove the internal IP address; for documentation examples, use RFC5737 addresses (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24) / 内部 IP アドレスを一般化するか削除してください。文書の例には RFC5737 の文書用アドレスを使ってください",
            Some(AllowRule::PrivateIpv4),
        ));
    }
    if config.structural.ipv4 {
        const OCTET: &str = r"(?:25[0-5]|2[0-4]\d|[01]?\d?\d)";
        patterns.push(pattern(
            "IPv4 (not on allowlist)",
            &format!(r"{OCTET}\.{OCTET}\.{OCTET}\.{OCTET}"),
            "Remove the IP address or explicitly allow a public address/network",
            Some(AllowRule::Ipv4),
        ));
    }
    if config.structural.domain {
        patterns.push(pattern(
            "Domain (not on allowlist)",
            r"(?i)[a-z0-9][a-z0-9-]{0,62}(?:\.[a-z0-9][a-z0-9-]{0,62})*\.(?:jp|com|net|org|io|dev|ai|co|me|app|cloud|tech|test)",
            "Remove the domain or explicitly allow a public domain",
            Some(AllowRule::Domain),
        ));
    }
    if config.structural.private_repo_path {
        patterns.push(pattern(
            "Private repository path (not on allowlist)",
            r"(?i)github[\\/]+private[\\/]+[A-Za-z0-9_.-]+",
            "Remove the private repository path or explicitly allow a public repository name",
            Some(AllowRule::PrivateRepo),
        ));
    }
    if config.structural.email {
        patterns.push(pattern(
            "Email address (not on public allowlist)",
            // ASCII word boundaries so addresses written directly against
            // Japanese text are still found (see the private IPv4 pattern).
            r"(?-u:\b)[A-Za-z0-9._%+-]+@[A-Za-z0-9][A-Za-z0-9.-]*\.[A-Za-z]{2,}_*(?-u:\b)",
            "Remove the non-public email or add an explicitly public address/domain to allow / 非公開メールを削除するか、公開済みと確認したアドレスまたはドメインを許可設定へ追加してください",
            Some(AllowRule::Email),
        ));
    }
    for custom in &config.structural.custom {
        patterns.push(StructuralPattern {
            name: custom.name.clone(),
            regex: compile_custom_regex(custom)?,
            suggestion: custom
                .suggestion
                .clone()
                .unwrap_or_else(|| format!("Review match for custom pattern: {}", custom.name)),
            allow: None,
        });
    }
    Ok(patterns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_ip_requires_valid_octets() {
        let config = Config::default();
        let patterns = build(&config).unwrap();
        let ip = patterns
            .iter()
            .find(|pattern| pattern.name.contains("RFC1918"))
            .unwrap();
        assert!(ip.regex.is_match("10.255.0.1"));
        assert!(ip.regex.is_match("192.168.50.9"));
        assert!(ip.regex.is_match("172.31.0.254"));
        // Zero-padded octets appear in real inventories and exports.
        assert!(ip.regex.is_match("192.168.001.100"));
        assert!(ip.regex.is_match("10.01.2.3"));
        assert!(!ip.regex.is_match("10.256.0.1"));
        assert!(!ip.regex.is_match("192.168.300.1"));
        assert!(!ip.regex.is_match("172.32.0.1"));
    }

    #[test]
    fn email_allow_supports_exact_and_subdomains() {
        let mut config = Config::default();
        config.allow.emails.push("public@sample.test".to_owned());
        config.allow.email_domains.push("public.test".to_owned());
        assert!(email_allowed("public@sample.test", &config));
        assert!(email_allowed("team@news.public.test", &config));
        assert!(!email_allowed("private@sample.test", &config));
    }
}
