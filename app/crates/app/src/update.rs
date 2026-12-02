// Copyright (C) 2026 EncidXVII
// SPDX-License-Identifier: GPL-3.0-or-later

//! Update check: the newest GitHub release against this version, once when the app starts and when the switch in
//! Settings is turned on. It never installs anything: Settings then offers the release page. The app's only network
//! request, to api.github.com with a generic User-Agent and nothing that identifies the user; off when the switch
//! is off.

const REPO: &str = "EncidXVII/FoveaXR";

fn parts(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

/// True when `candidate` is a newer version than `current` (numeric, a `v` prefix allowed).
fn newer(candidate: &str, current: &str) -> bool {
    parts(candidate) > parts(current)
}

/// The release's tag in GitHub's "latest release" answer, if it is a plain version tag.
fn tag(json: &str) -> Option<&str> {
    let rest = json.split_once("\"tag_name\"")?.1;
    let tag = rest.split('"').nth(1)?;
    (!tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))).then_some(tag)
}

/// The version newer than `current` that the answer names, without its `v`.
fn parse<'a>(json: &'a str, current: &str) -> Option<&'a str> {
    tag(json).filter(|t| newer(t, current)).map(|t| t.trim_start_matches('v'))
}

/// Where a version is downloaded. Built here, not taken from the answer, so only this address is ever opened.
pub fn page(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/v{version}")
}

/// The newest release if it is newer than `current`. A machine that is offline, a rate limit or an answer that
/// cannot be read are all None.
fn newest(current: &str) -> Option<String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    // curl ships with Windows 10 and later and with every Linux desktop: no HTTP client in the app.
    let mut cmd = std::process::Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    cmd.args(["-sfL", "--max-time", "10", "-H", "User-Agent: FoveaXR-update-check", &url]);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // no console window
    let out = cmd.output().ok()?;
    parse(&String::from_utf8_lossy(&out.stdout), current).map(str::to_owned)
}

/// Asks once, off the UI thread; `found` gets a version only when one is newer than this build.
pub fn check(found: impl FnOnce(String) + Send + 'static) {
    std::thread::spawn(move || {
        if let Some(version) = newest(env!("CARGO_PKG_VERSION")) {
            found(version);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_plain_tag_counts() {
        let answer = r#"{"url":"https://api.github.com/x","html_url":"https://github.com/x","tag_name":"v0.5.0","name":"FoveaXR 0.5.0"}"#;
        assert_eq!(parse(answer, "0.4.3"), Some("0.5.0"));
        assert_eq!(parse(answer, "0.5.0"), None);
        assert_eq!(parse(answer, "0.10.0"), None);
        assert_eq!(parse(r#"{"tag_name":"v0.5.0\"><script>"}"#, "0.4.3"), None);
        assert_eq!(parse(r#"{"tag_name":"v9/../x"}"#, "0.4.3"), None);
        assert_eq!(parse(r#"{"message":"rate limit"}"#, "0.4.3"), None);
        assert_eq!(parse("", "0.4.3"), None);
        assert_eq!(page("0.5.0"), "https://github.com/EncidXVII/FoveaXR/releases/tag/v0.5.0");
    }

    /// The real request (needs the network): `cargo test -p fov-app -- --ignored`.
    #[test]
    #[ignore = "asks GitHub"]
    fn github_names_a_release_newer_than_an_old_build() {
        let found = newest("0.0.1").unwrap_or_else(|| panic!("no release found"));
        assert!(newer(&found, "0.0.1"), "{found}");
        assert_eq!(newest("999.0.0"), None);
    }
}
