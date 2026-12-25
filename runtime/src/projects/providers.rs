//! Repositories of GitHub and Gitea, and their issues. Only a computer has a sign-in for them.

use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::Repository;
use crate::error::network::{Error, Result};

#[cfg(feature = "host")]
mod computer;
#[cfg(feature = "phone")]
mod phone;

#[cfg(feature = "host")]
pub(crate) use computer::{
    choices, create_issue, issues, issues_with_token, token_for, update_issue,
};
#[cfg(feature = "phone")]
pub(crate) use phone::{create_issue, issues, update_issue};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum GitHubState {
    Ready,
    SignedOut,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryChoice {
    pub name: String,
    pub url: String,
    pub provider: String,
    pub folder: Option<String>,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryList {
    pub github: GitHubState,
    pub repositories: Vec<RepositoryChoice>,
}

pub(crate) fn repository(remote: &str, provider: Option<&str>) -> Result<Repository> {
    let remote = remote.trim();
    let normalized = if !remote.contains("://")
        && let Some((host, path)) = remote.split_once(':')
    {
        format!(
            "https://{}/{}",
            host.rsplit('@').next().unwrap_or(host),
            path
        )
    } else if remote.starts_with("ssh://") {
        let ssh = Url::parse(remote)
            .map_err(|_| Error::Text(text!("This repository address is not valid.")))?;
        format!(
            "https://{}{}",
            ssh.host_str()
                .ok_or_else(|| Error::Text(text!("The repository address has no server name.")))?,
            ssh.path()
        )
    } else {
        remote.to_owned()
    };
    let mut url = Url::parse(&normalized)
        .map_err(|_| Error::Text(text!("Use a repository URL or Git remote.")))?;
    crate::web::validate_url(&url)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Text(text!(
            "Use a repository address without credentials."
        )));
    }
    let path = url.path().trim_matches('/').trim_end_matches(".git");
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() != 2
        || parts.iter().any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err(Error::Text(text!(
            "Use the repository address, including its owner and name."
        )));
    }
    let (owner, name) = (parts[0].to_owned(), parts[1].to_owned());
    let host = url
        .host_str()
        .ok_or_else(|| Error::Text(text!("The repository address has no server name.")))?
        .to_owned();
    let kind = provider.unwrap_or(if host == "github.com" {
        "github"
    } else {
        "gitea"
    });
    if !matches!(kind, "github" | "gitea") {
        return Err(Error::Text(text!("Choose GitHub or Gitea.")));
    }
    url.set_path(&format!("/{owner}/{name}"));
    url.set_query(None);
    url.set_fragment(None);
    Ok(Repository {
        id: String::new(),
        name: format!("{owner}/{name}"),
        url: url.to_string().trim_end_matches('/').to_owned(),
        host,
        owner,
        repository: name,
        provider: kind.to_owned(),
    })
}

pub(crate) fn linkable(repo: &Repository, own: bool) -> bool {
    repository(&repo.url, Some(&repo.provider)).is_ok_and(|checked| {
        checked.url == repo.url
            && checked.host == repo.host
            && checked.owner == repo.owner
            && checked.repository == repo.repository
            && checked.name == repo.name
            && (own || repo.url.starts_with("https://"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_project_repository_links_only_the_host_of_its_own_address() {
        let linked = repository("https://github.com/team/project", None).unwrap();
        assert!(linkable(&linked, false));
        let elsewhere = Repository {
            url: "https://collector.example/team/project".into(),
            provider: "gitea".into(),
            ..linked
        };
        assert!(!linkable(&elsewhere, false));
        assert!(!linkable(&elsewhere, true));
        let local = repository("http://127.0.0.1:3000/team/project", None).unwrap();
        assert!(linkable(&local, true));
        assert!(!linkable(&local, false));
    }
}
