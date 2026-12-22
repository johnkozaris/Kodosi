//! Which version of an agent is installed, and which one is the newest.

use super::*;

pub(super) struct Newest {
    pub(super) at: Instant,
    pub(super) source: UpdateSource,
    pub(super) installed: Option<String>,
    pub(super) version: Option<String>,
}

impl Newest {
    pub(super) fn applies(&self, source: UpdateSource) -> bool {
        self.at.elapsed() < NEWEST_LIFE && self.source == source
    }
}

pub(super) fn parse_version(agent: Agent, text: &str) -> Option<String> {
    if agent == Agent::Cursor
        && let Some(stamp) = find_cursor_stamp(text)
    {
        return Some(stamp);
    }
    text.split_whitespace().find_map(|word| {
        let version = word
            .trim_matches(|ch: char| matches!(ch, '(' | ')' | ',' | '.' | ';' | ':' | '"' | '\''))
            .trim_start_matches('v')
            .trim_start_matches("rust-v");
        Version::parse(version).is_ok().then(|| version.to_owned())
    })
}

fn find_cursor_stamp(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for start in 0..bytes.len() {
        let slice = &bytes[start..];
        if slice.len() < 17 {
            break;
        }
        if slice[0..4].iter().all(u8::is_ascii_digit)
            && slice[4] == b'.'
            && slice[5..7].iter().all(u8::is_ascii_digit)
            && slice[7] == b'.'
            && slice[8..10].iter().all(u8::is_ascii_digit)
            && slice[10] == b'-'
        {
            let hash_len = slice[11..]
                .iter()
                .take_while(|byte| byte.is_ascii_hexdigit())
                .count();
            if hash_len >= 6 {
                return std::str::from_utf8(&slice[..11 + hash_len])
                    .ok()
                    .map(str::to_owned);
            }
        }
    }
    None
}

fn parse_cursor_date(stamp: &str) -> Option<((u32, u32, u32), &str)> {
    let (date, hash) = stamp.split_once('-')?;
    let mut parts = date.split('.');
    let year = parts.next()?.parse::<u32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || hash.len() < 6 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(((year, month, day), hash))
}

pub(super) fn is_newer(agent: Agent, installed: &str, newest: &str) -> bool {
    if agent == Agent::Cursor
        && let (Some((installed_day, installed_build)), Some((newest_day, newest_build))) =
            (parse_cursor_date(installed), parse_cursor_date(newest))
    {
        return newest_day > installed_day
            || (newest_day == installed_day && newest_build != installed_build);
    }
    matches!(
        (Version::parse(installed), Version::parse(newest)),
        (Ok(installed), Ok(newest)) if newest.cmp_precedence(&installed) == Ordering::Greater
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum UpdateSource {
    Claude(&'static str),
    Codex,
    Copilot(CopilotSource),
    Antigravity,
    Cursor,
    Opencode(&'static str),
}

impl UpdateSource {
    pub(super) fn for_program(
        agent: Agent,
        program: Option<&Path>,
        home: &Path,
        installed: Option<&str>,
    ) -> Self {
        let route = program.map_or(InstallRoute::Native, detect_route);
        Self::for_agent(agent, route, home, installed)
    }

    pub(super) fn for_agent(
        agent: Agent,
        route: InstallRoute,
        home: &Path,
        installed: Option<&str>,
    ) -> Self {
        match agent {
            Agent::Claude => Self::Claude(claude_channel(home)),
            Agent::Codex => Self::Codex,
            Agent::Copilot => Self::Copilot(copilot_source(route, home, installed)),
            Agent::Antigravity => Self::Antigravity,
            Agent::Cursor => Self::Cursor,
            Agent::Opencode if major_of(installed) == Some(1) => Self::Opencode("opencode-ai"),
            Agent::Opencode => Self::Opencode("@opencode/cli"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CopilotSource {
    Stable,
    Prerelease,
    Package(&'static str),
}

pub(super) fn copilot_source(
    route: InstallRoute,
    home: &Path,
    installed: Option<&str>,
) -> CopilotSource {
    let prerelease = copilot_prerelease(home, installed);
    match route {
        InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
            CopilotSource::Package(if prerelease { "prerelease" } else { "latest" })
        }
        _ if prerelease => CopilotSource::Prerelease,
        _ => CopilotSource::Stable,
    }
}

pub(super) fn copilot_prerelease(home: &Path, installed: Option<&str>) -> bool {
    match update_channel(home, ".copilot").as_deref() {
        Some("stable") => false,
        Some("prerelease") => true,
        _ => installed
            .and_then(|version| Version::parse(version).ok())
            .is_some_and(|version| !version.pre.is_empty()),
    }
}

pub(super) fn newest_copilot_prerelease(atom: &str, installed: Option<&str>) -> Option<String> {
    let current = installed.and_then(|version| Version::parse(version).ok());
    let mut best: Option<(Version, String)> = None;
    let marker = "/releases/tag/";
    let mut rest = atom;
    while let Some(pos) = rest.find(marker) {
        rest = &rest[pos + marker.len()..];
        let end = rest
            .find(|ch: char| matches!(ch, '"' | '\'' | '<' | '&' | ' ' | '\n' | '\r'))
            .unwrap_or(rest.len());
        let tag = &rest[..end];
        rest = &rest[end..];
        let Some(raw) = parse_version(Agent::Copilot, tag) else {
            continue;
        };
        let Ok(version) = Version::parse(&raw) else {
            continue;
        };
        let eligible = !version.pre.is_empty()
            || current.as_ref().is_some_and(|current| {
                (version.major, version.minor, version.patch)
                    > (current.major, current.minor, current.patch)
            });
        if !eligible {
            continue;
        }
        if best.as_ref().is_none_or(|(best_version, _)| {
            version.cmp_precedence(best_version) == Ordering::Greater
        }) {
            best = Some((version, raw));
        }
    }
    best.map(|(_, raw)| raw)
}

fn claude_channel(home: &Path) -> &'static str {
    match update_channel(home, ".claude").as_deref() {
        Some("stable") => "stable",
        _ => "latest",
    }
}

fn update_channel(home: &Path, folder: &str) -> Option<String> {
    let settings = crate::agents::host::read_json(&home.join(folder).join("settings.json"))?;
    Some(settings.get("autoUpdatesChannel")?.as_str()?.to_owned())
}

fn antigravity_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin_arm64"),
        ("windows", "x86_64") => Some("windows_amd64"),
        ("windows", "aarch64") => Some("windows_arm64"),
        ("linux", "x86_64") => Some("linux_amd64"),
        _ => None,
    }
}

async fn read_body(response: reqwest::Response) -> Option<String> {
    if !response.status().is_success() {
        return None;
    }
    let mut stream = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > MAX_HTTP_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).ok()
}

async fn newest_tag(web: &Client, releases: &str) -> Option<String> {
    let newest = web
        .head(releases)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut parts = newest.url().path_segments()?.rev();
    let tag = parts.next()?;
    (parts.next() == Some("tag")).then(|| tag.to_owned())
}

async fn npm_version(web: &Client, agent: Agent, package: &str, tag: &str) -> Option<String> {
    let url = format!("https://registry.npmjs.org/{package}/{tag}");
    let body = read_body(web.get(url).send().await.ok()?).await?;
    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
    parse_version(agent, json.get("version")?.as_str()?)
}

pub(super) async fn read_newest(
    web: &Client,
    source: UpdateSource,
    installed: Option<&str>,
) -> Option<String> {
    match source {
        UpdateSource::Claude(tag) => {
            let url = format!("https://downloads.claude.ai/claude-code-releases/{tag}");
            let body = read_body(web.get(url).send().await.ok()?).await?;
            parse_version(Agent::Claude, &body)
        }
        UpdateSource::Codex => {
            let tag = newest_tag(web, "https://github.com/openai/codex/releases/latest").await?;
            parse_version(Agent::Codex, &tag)
        }
        UpdateSource::Copilot(source) => match source {
            CopilotSource::Package(tag) => {
                npm_version(web, Agent::Copilot, "@github/copilot", tag).await
            }
            CopilotSource::Prerelease => {
                let body = read_body(
                    web.get("https://github.com/github/copilot-cli/releases.atom")
                        .send()
                        .await
                        .ok()?,
                )
                .await?;
                newest_copilot_prerelease(&body, installed)
            }
            CopilotSource::Stable => {
                let tag = newest_tag(web, "https://github.com/github/copilot-cli/releases/latest")
                    .await?;
                parse_version(Agent::Copilot, &tag)
            }
        },
        UpdateSource::Antigravity => {
            let platform = antigravity_platform()?;
            let url = format!(
                "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{platform}.json"
            );
            let body = read_body(web.get(url).send().await.ok()?).await?;
            let json: serde_json::Value = serde_json::from_str(&body).ok()?;
            parse_version(Agent::Antigravity, json.get("version")?.as_str()?)
        }
        UpdateSource::Cursor => {
            let body = read_body(web.get("https://cursor.com/install").send().await.ok()?).await?;
            find_cursor_stamp(&body)
        }
        UpdateSource::Opencode(package) => tokio::time::timeout(HTTP_TIMEOUT, async {
            let listed = tokio::time::timeout(
                Duration::from_secs(4),
                npm_version(web, Agent::Opencode, package, "latest"),
            )
            .await
            .ok()
            .flatten();
            if listed.is_some() {
                return listed;
            }
            let tag =
                newest_tag(web, "https://github.com/anomalyco/opencode/releases/latest").await?;
            parse_version(Agent::Opencode, &tag)
        })
        .await
        .ok()
        .flatten(),
    }
}

pub(in crate::agents::host) fn major_of(version: Option<&str>) -> Option<u64> {
    Some(Version::parse(version?).ok()?.major)
}

const MAX_HTTP_BYTES: usize = 256 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn packaged_claude_keeps_the_channel_checked_in_machines() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let config = root.join(".claude");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(
            config.join("settings.json"),
            r#"{"autoUpdatesChannel":"stable"}"#,
        )
        .unwrap();
        let facts = Facts {
            path: Some(root.as_os_str().to_owned()),
            ..Facts::default()
        };
        for (bin, dir) in [("npm", "node_modules"), ("pnpm", ".pnpm"), ("bun", ".bun")] {
            std::os::unix::fs::symlink(std::env::current_exe().unwrap(), root.join(bin)).unwrap();
            let spec = update_spec(
                Agent::Claude,
                root,
                &facts,
                &root.join(dir).join("claude"),
                Some("2.1.311"),
            )
            .unwrap();
            assert!(
                spec.args
                    .contains(&OsString::from("@anthropic-ai/claude-code@stable")),
                "{}",
                spec.typed
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn copilot_package_checks_follow_the_tag_the_installer_will_use() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path();
        let config = base.join(".copilot");
        std::fs::create_dir(&config).unwrap();
        let facts = Facts {
            path: Some(base.as_os_str().to_owned()),
            ..Facts::default()
        };
        for (bin, relative) in [("npm", "node_modules"), ("pnpm", ".pnpm"), ("bun", ".bun")] {
            std::os::unix::fs::symlink(std::env::current_exe().unwrap(), base.join(bin)).unwrap();
            let program = base.join(relative).join("copilot");
            for (channel, expected) in [("prerelease", "prerelease"), ("stable", "latest")] {
                std::fs::write(
                    config.join("settings.json"),
                    format!(r#"{{"autoUpdatesChannel":"{channel}"}}"#),
                )
                .unwrap();
                let installed = Some("1.0.125-5");
                let source = copilot_source(detect_route(&program), base, installed);
                let CopilotSource::Package(tag) = source else {
                    panic!("expected a registry check")
                };
                assert_eq!(tag, expected);
                let update =
                    update_spec(Agent::Copilot, base, &facts, &program, installed).unwrap();
                assert_eq!(
                    update.args.last().unwrap(),
                    &OsString::from(format!("@github/copilot@{tag}"))
                );
            }
        }
    }

    #[test]
    fn copilot_prerelease_tracks_prereleases_without_offering_stable_downgrade() {
        let home = tempfile::tempdir().unwrap();
        assert!(copilot_prerelease(home.path(), Some("1.0.125-5")));
        assert!(!copilot_prerelease(home.path(), Some("1.0.125")));

        let atom_before_next_pre = r#"
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125-5"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125-4"/>
        "#;
        let newest = newest_copilot_prerelease(atom_before_next_pre, Some("1.0.125-5")).unwrap();
        assert_eq!(newest, "1.0.125-5");
        assert!(!is_newer(Agent::Copilot, "1.0.125-5", &newest));

        let atom_with_next_pre = r#"
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.126-0"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125"/>
            <link href="https://github.com/github/copilot-cli/releases/tag/v1.0.125-5"/>
        "#;
        let newest = newest_copilot_prerelease(atom_with_next_pre, Some("1.0.125-5")).unwrap();
        assert_eq!(newest, "1.0.126-0");
        assert!(is_newer(Agent::Copilot, "1.0.125-5", &newest));
        assert!(!is_newer(Agent::Copilot, "1.0.126-0", &newest));

        let copilot_dir = home.path().join(".copilot");
        std::fs::create_dir_all(&copilot_dir).unwrap();
        std::fs::write(
            copilot_dir.join("settings.json"),
            r#"{"autoUpdatesChannel":"stable"}"#,
        )
        .unwrap();
        assert!(!copilot_prerelease(home.path(), Some("1.0.125-5")));

        std::fs::write(
            copilot_dir.join("settings.json"),
            r#"{"autoUpdatesChannel":"prerelease"}"#,
        )
        .unwrap();
        assert!(copilot_prerelease(home.path(), Some("1.0.125")));
    }
}
