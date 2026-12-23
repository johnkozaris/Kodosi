//! Which version of an agent is installed, and which one is the newest.

use std::{cmp::Ordering, path::Path, sync::LazyLock, time::Duration};

use reqwest::{Client, Response, redirect::Policy};
use semver::Version;

use super::Route;
use crate::agents::host::{Agent, read_json};

const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MOST_BYTES: usize = 256 * 1024;

/// What decides which version comes next: the installed one, how it came, and the channel that the
/// person chose in the agent's own settings.
#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::agents::host) struct Current {
    pub version: Option<String>,
    pub route: Route,
    pub channel: Option<String>,
}

pub(super) fn channel(home: &Path, agent: Agent) -> Option<String> {
    let (folder, _) = agent.known().home?;
    let settings = read_json(&home.join(folder).join("settings.json"))?;
    settings["autoUpdatesChannel"].as_str().map(str::to_owned)
}

pub(in crate::agents::host) fn version_in(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let version = word
            .trim_matches(['(', ')', ',', '.', ';', ':', '"', '\''])
            .trim_start_matches('v')
            .trim_start_matches("rust-v");
        Version::parse(version).is_ok().then(|| version.to_owned())
    })
}

pub(in crate::agents::host) fn is_higher(installed: &str, newest: &str) -> bool {
    let versions = Version::parse(installed)
        .ok()
        .zip(Version::parse(newest).ok());
    versions.is_some_and(|(now, newest)| newest.cmp_precedence(&now) == Ordering::Greater)
}

pub(in crate::agents::host) fn major_of(version: Option<&str>) -> Option<u64> {
    Some(Version::parse(version?).ok()?.major)
}

pub(super) async fn newest(agent: Agent, now: &Current) -> Option<String> {
    static WEB: LazyLock<Option<Client>> = LazyLock::new(|| {
        Client::builder()
            .timeout(HTTP_TIMEOUT)
            .connect_timeout(Duration::from_secs(5))
            .redirect(Policy::limited(5))
            .user_agent(format!("Kodosi/{}", crate::PRODUCT_VERSION))
            .build()
            .ok()
    });
    let known = agent.known();
    let said = (known.newest)(WEB.as_ref()?, now).await?;
    (known.version_in)(&said)
}

pub(in crate::agents::host) async fn page(web: &Client, url: &str) -> Option<String> {
    let mut response = web
        .get(url)
        .send()
        .await
        .and_then(Response::error_for_status)
        .ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > MOST_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).ok()
}

/// The tag of the newest release of a repository on GitHub, which its address leads to.
pub(in crate::agents::host) async fn newest_release(
    web: &Client,
    repository: &str,
) -> Option<String> {
    let url = format!("https://github.com/{repository}/releases/latest");
    let answer = web.head(url).send().await;
    let newest = answer.and_then(Response::error_for_status).ok()?;
    let (_, tag) = newest.url().path().split_once("/releases/tag/")?;
    Some(tag.to_owned())
}

pub(in crate::agents::host) async fn package_version(
    web: &Client,
    (package, tag): (&str, &str),
) -> Option<String> {
    let page = page(web, &format!("https://registry.npmjs.org/{package}/{tag}")).await?;
    let package: serde_json::Value = serde_json::from_str(&page).ok()?;
    package["version"].as_str().map(str::to_owned)
}
