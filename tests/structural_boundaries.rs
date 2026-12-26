//! Boundary handling of the built-in structural patterns: values written
//! directly against Japanese text, sentence-final periods after an IPv4
//! address, and POSIX home paths versus web routes under `/home/`.

use doxguard::{config::Config, patterns};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

/// Keeps addresses that are not on the default allow list out of this source.
const AT: char = '@';

/// A private IPv4 address, built at run time for the same reason.
fn ip(octets: [u8; 4]) -> String {
    octets.map(|octet| octet.to_string()).join(".")
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_doxguard"))
        .current_dir(cwd)
        .args(args)
        .env_remove("DOXGUARD_CONFIG")
        .output()
        .unwrap()
}

/// Scan `body` as fixture.txt with the given structural settings and return
/// `(line_number, source)` for every hit, sorted.
fn hits(structural: serde_json::Value, body: &str) -> Vec<(u64, String)> {
    let temp = tempdir().unwrap();
    let config = serde_json::json!({"structural": structural, "failOnSkip": true});
    fs::write(temp.path().join("doxguard.config.json"), config.to_string()).unwrap();
    fs::write(temp.path().join("fixture.txt"), body).unwrap();
    let output = run(
        temp.path(),
        &["scan", "--path", "fixture.txt", "--format", "json"],
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "scan did not print JSON: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let mut found: Vec<(u64, String)> = report["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| {
            (
                hit["line_number"].as_u64().unwrap(),
                hit["source"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

fn only(name: &str) -> serde_json::Value {
    let mut structural = serde_json::json!({
        "windowsPath": false, "posixHome": false, "privateIp": false, "email": false,
        "domain": false, "ipv4": false, "privateRepoPath": false
    });
    structural[name] = serde_json::Value::Bool(true);
    structural
}

fn lines_hit(found: &[(u64, String)]) -> Vec<u64> {
    found.iter().map(|(line, _)| *line).collect()
}

#[test]
fn default_private_ip_is_found_directly_next_to_japanese_text() {
    let found = hits(
        only("privateIp"),
        concat!(
            "IPは192.168.1.10です\n",
            "接続先10.0.0.5です\n",
            "サーバー172.16.0.9に接続\n",
            // ASCII neighbours keep their old meaning: no hit.
            "build10.0.0.5\n",
            "id_192.168.1.10\n",
            "110.0.0.1\n",
        ),
    );
    assert_eq!(lines_hit(&found), [1, 2, 3], "{found:?}");
    assert!(found.iter().all(|(_, source)| source.contains("RFC1918")));
}

#[test]
fn default_email_is_found_directly_next_to_japanese_text() {
    let found = hits(
        only("email"),
        concat!(
            // example.com is on the default allow list, so use other reserved names.
            "連絡先はuser@corp.example.testです\n",
            "お問い合わせはinfo@example.orgまで\n",
            "担当者staff@mail.example.netへ\n",
            // Retina image names stay quiet next to Japanese text too.
            "画像icon@2x.pngを使う\n",
        ),
    );
    assert_eq!(lines_hit(&found), [1, 2, 3], "{found:?}");
    assert!(found.iter().all(|(_, source)| source.contains("Email")));
}

#[test]
fn ipv4_before_a_sentence_final_period_is_found() {
    let found = hits(
        only("privateIp"),
        concat!(
            "The NAS is at 192.168.1.20.\n",
            "host 10.0.0.5, 10.0.0.6.\n",
            // A following digit still means a longer dotted value.
            "version 10.0.0.5.1\n",
            "10.0.0.5.12 build\n",
        ),
    );
    assert_eq!(lines_hit(&found), [1, 2, 2], "{found:?}");

    let found = hits(
        only("ipv4"),
        concat!(
            "Use 203.0.113.9.\n",
            "release 1.2.3.4.5\n",
            "999.192.0.2.9\n",
        ),
    );
    assert_eq!(lines_hit(&found), [1], "{found:?}");
}

#[test]
fn posix_home_pattern_leaves_web_routes_that_end_after_home_alone() {
    // Built at run time so the source holds no POSIX home path.
    let body = format!(
        concat!(
            "router.navigate(\"/{home}/dashboard\");\n",
            "const api = '/{users}/profile';\n",
            "app/{home}/page.tsx\n",
            "https://example.com/{home}/index.html\n",
            "see /{home}/synthetic-user/project\n",
        ),
        home = "home",
        users = "Users",
    );
    let found = hits(only("posixHome"), &body);
    assert_eq!(lines_hit(&found), [5], "{found:?}");

    let config = Config::default();
    let built = patterns::build(&config).unwrap();
    let pattern = built
        .iter()
        .find(|pattern| pattern.name == "POSIX home path")
        .unwrap();
    let with_slash = format!("see /{}/{}/project", "home", "synthetic-user");
    assert_eq!(
        pattern.regex.find(&with_slash).unwrap().as_str(),
        format!("/{}/{}/", "home", "synthetic-user")
    );
}

#[test]
fn posix_home_ending_at_the_user_name_is_found_where_a_home_is_written() {
    // Built at run time so the source holds no POSIX home path.
    let home = format!("/{}/synthetic-user", "home");
    let users = format!("/{}/synthetic-user", "Users");
    let route = format!("/{}/dashboard", "home");
    let body = [
        // Found: the value of HOME, the argument of cd, a cwd key.
        format!("HOME={home}"),
        format!("export HOME=\"{users}\""),
        format!("cd {home}"),
        format!("$ cd '{users}' && ls"),
        format!("{{\"cwd\": \"{home}\"}}"),
        format!("cwd: {users}"),
        // Not found: routes and other names that end one segment after home.
        format!("router.navigate(\"{route}\");"),
        format!("abcd {route}"),
        format!("MYHOME={route}"),
        format!("{{\"redirect\": \"{route}\"}}"),
        format!("cwd_backup {route}"),
    ]
    .join("\n");
    let found = hits(only("posixHome"), &body);
    assert_eq!(lines_hit(&found), [1, 2, 3, 4, 5, 6], "{found:?}");
}

#[test]
fn posix_home_ending_at_the_user_name_is_not_found_under_a_route_key_named_home() {
    // Built at run time so the source holds no POSIX home path.
    let home = format!("/{}/synthetic-user", "home");
    let route = format!("/{}/dashboard", "home");
    let body = [
        // Found: the HOME variable, also as a quoted key in an env object.
        format!("env HOME={home} make"),
        format!("{{\"env\": {{\"HOME\": \"{home}\"}}}}"),
        // Not found: a route under a key or property spelled home.
        format!("const routes = {{ home: \"{route}\" }};"),
        format!("home: {route}"),
        format!("{{\"Home\": \"{route}\"}}"),
        format!("location.home = '{route}'"),
        format!("home={route}"),
        format!("config.HOME = '{route}'"),
        format!("{{HOME: '{route}'}}"),
        format!("HOME: {route}"),
    ]
    .join("\n");
    let found = hits(only("posixHome"), &body);
    assert_eq!(lines_hit(&found), [1, 2], "{found:?}");
}

#[test]
fn posix_home_ending_at_the_user_name_is_found_as_a_home_value_inside_quotes_or_after_equals() {
    // Built at run time so the source holds no POSIX home path.
    let home = format!("/{}/synthetic-user", "home");
    let route = format!("/{}/dashboard", "home");
    let body = [
        // Found: HOME= written inside a quoted assignment or after another '='.
        format!("Environment=\"HOME={home}\""),
        format!("  - \"HOME={home}\""),
        format!("ENV [\"HOME={home}\"]"),
        format!("docker run --env=HOME={home} img"),
        format!("'HOME={home}'"),
        format!("docker run -e HOME={home} img"),
        format!("export HOME='{home}'"),
        // Not found: names that only end in HOME, or a property named HOME.
        format!("\"MYHOME={route}\""),
        format!("'APP_HOME={route}'"),
        format!("--env=MYHOME={route}"),
        format!("settings.HOME={route}"),
        format!("\"home={route}\""),
    ]
    .join("\n");
    let found = hits(only("posixHome"), &body);
    assert_eq!(lines_hit(&found), [1, 2, 3, 4, 5, 6, 7], "{found:?}");
}

#[test]
fn values_in_markdown_underscore_emphasis_are_found() {
    let found = hits(
        only("email"),
        &[
            &format!("_staff{AT}example.org_\n"),
            &format!("contact __staff{AT}example.org__ first\n"),
            // example.com is on the default allow list, with emphasis too.
            "_staff@example.com_\n",
            "_icon@2x.png_\n",
            // A longer identifier is not an address in emphasis.
            "handler@module.name_suffix\n",
        ]
        .concat(),
    );
    assert_eq!(lines_hit(&found), [1, 2], "{found:?}");

    let found = hits(
        only("privateIp"),
        &[
            format!("_{}_\n", ip([192, 168, 1, 10])),
            format!("host __{}__ is up\n", ip([10, 0, 0, 5])),
            format!("id_{}\n", ip([192, 168, 1, 10])),
            format!("{}_backup\n", ip([192, 168, 1, 10])),
        ]
        .concat(),
    );
    assert_eq!(lines_hit(&found), [1, 2], "{found:?}");
}

#[test]
fn emphasis_markers_are_not_part_of_the_reported_value() {
    let temp = tempdir().unwrap();
    fs::write(
        temp.path().join("doxguard.config.json"),
        serde_json::json!({
            "allow": {"emails": [format!("public{AT}example.org")], "ipv4": [ip([10, 0, 0, 5])]}
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        temp.path().join("fixture.txt"),
        format!(
            "_staff{AT}example.org_ _public{AT}example.org_ _{}_ _{}_\n",
            ip([10, 0, 0, 5]),
            ip([10, 0, 0, 6])
        ),
    )
    .unwrap();
    let output = run(
        temp.path(),
        &[
            "scan",
            "--path",
            "fixture.txt",
            "--format",
            "json",
            "--show-matches",
        ],
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut matched: Vec<_> = report["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["matched"].as_str().unwrap())
        .collect();
    matched.sort_unstable();
    assert_eq!(
        matched,
        [ip([10, 0, 0, 6]), format!("staff{AT}example.org")]
    );
}

#[test]
fn personal_paths_with_json_escaped_slashes_are_found() {
    // Built at run time so the source holds no personal path.
    let home = format!(r"\/{}\/synthetic-user", "home");
    let windows = format!(r"C:\/{}\/synthetic-user", "Users");
    let body = [
        format!("{{\"root\":\"{home}\\/project\"}}"),
        format!("{{\"HOME\":\"{home}\"}}"),
        format!("{{\"root\":\"{windows}\\/project\"}}"),
        // Not found: a route that ends one segment after home, as without escapes.
        format!("{{\"redirect\":\"{home}\"}}"),
    ]
    .join("\n");
    let structural = serde_json::json!({
        "windowsPath": true, "posixHome": true, "privateIp": false, "email": false
    });
    let mut lines = lines_hit(&hits(structural, &body));
    lines.dedup();
    assert_eq!(lines, [1, 2, 3]);
}

#[test]
fn web_routes_in_a_javascript_regex_are_not_home_paths() {
    // Built at run time so the source holds no home path. The slash that closes
    // the regex is not a separator of the path.
    let route = format!(r"\/{}\/dashboard", "home");
    let body = [
        format!("if (/^{route}/.test(path)) {{}}"),
        format!("p.replace(/{route}/g, \"/\")"),
        format!("if (/^{route}\\/?$/.test(path)) {{}}"),
        // Found: the path goes on after the name.
        format!("{{\"root\":\"{route}\\/project\"}}"),
        format!("{{\"root\":\"{route}\\/\"}}"),
    ]
    .join("\n");
    let found = hits(only("posixHome"), &body);
    assert_eq!(lines_hit(&found), [4, 5], "{found:?}");
}
