use std::{process::Stdio, time::Duration};

use reqwest::{Client, Method, Url, header::USER_AGENT};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use zeroize::Zeroizing;

use super::repository;
use crate::{
    network::{Error, Result, invalid},
    projects::{Issue, Repository, TaskChange},
    protocol::{GitHubState, RepositoryChoice, RepositoryList},
};

async fn gh() -> Option<std::path::PathBuf> {
    crate::agents::executable(&kodosi_os::process::default_shell(), "gh").await
}

const HOSTLESS_TOKENS: [&str; 5] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "CODESPACES",
];

fn for_host(mut command: tokio::process::Command, host: &str) -> tokio::process::Command {
    if !host.eq_ignore_ascii_case("github.com") {
        for name in HOSTLESS_TOKENS {
            command.env_remove(name);
        }
    }
    command
}

async fn gh_token(gh: &std::path::Path, host: &str) -> Result<Option<Zeroizing<String>>> {
    let mut command = for_host(tokio::process::Command::new(gh), host);
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        command
            .args(["auth", "token", "--hostname", host])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await;
    let Ok(Ok(output)) = output else {
        return Ok(None);
    };
    if !output.status.success() {
        return Ok(None);
    }
    let token = Zeroizing::new(
        String::from_utf8(output.stdout)
            .map_err(|_| Error::Text(text!("Kodosi cannot get your GitHub credentials.")))?
            .trim()
            .to_owned(),
    );
    Ok((!token.is_empty()).then_some(token))
}

/// What the person of this computer signs in with at the provider of a repository.
pub(crate) async fn token_for(repo: &Repository) -> Result<Option<Zeroizing<String>>> {
    let url = Url::parse(&repo.url)
        .map_err(|_| Error::Text(text!("This repository address is not valid.")))?;
    let host = url
        .host_str()
        .ok_or_else(|| Error::Text(text!("The repository address has no server name.")))?;
    if repo.provider == "github"
        && let Some(gh) = gh().await
        && let Some(token) = gh_token(&gh, host).await?
    {
        return Ok(Some(token));
    }
    if repo.provider == "gitea"
        && let (Ok(origin), Ok(value)) = (
            std::env::var("KODOSI_GITEA_URL"),
            std::env::var("KODOSI_GITEA_TOKEN"),
        )
    {
        let origin =
            Url::parse(&origin).map_err(|_| invalid("Invalid configured Gitea address."))?;
        if origin.origin() == url.origin() {
            return Ok(Some(Zeroizing::new(value)));
        }
    }
    let mut command = for_host(tokio::process::Command::new("git"), host);
    let host = url
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
    let Ok(mut child) = command
        .args(["credential", "fill"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    else {
        return Ok(None);
    };
    if let Some(mut input) = child.stdin.take() {
        input
            .write_all(format!("protocol={}\nhost={host}\n\n", url.scheme()).as_bytes())
            .await?;
    }
    let result = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output()).await;
    if let Ok(Ok(output)) = result
        && output.status.success()
    {
        let text = Zeroizing::new(String::from_utf8(output.stdout).map_err(|_| {
            Error::Text(text!(
                "Kodosi cannot get the credentials of this repository."
            ))
        })?);
        return Ok(text.lines().find_map(|line| {
            line.strip_prefix("password=")
                .map(|value| Zeroizing::new(value.to_owned()))
        }));
    }
    Ok(None)
}

fn api_url(repo: &Repository, path: &str) -> Result<Url> {
    let mut url = Url::parse(&repo.url)
        .map_err(|_| Error::Text(text!("This repository address is not valid.")))?;
    let prefix = if repo.provider == "github" {
        if repo.host == "github.com" {
            url.set_host(Some("api.github.com"))
                .map_err(|_| invalid("Invalid GitHub host."))?;
            ""
        } else {
            "/api/v3"
        }
    } else {
        "/api/v1"
    };
    let (path, query) = path
        .split_once('?')
        .map_or((path, None), |(path, query)| (path, Some(query)));
    url.set_path(&format!("{prefix}/{path}"));
    url.set_query(query);
    Ok(url)
}

async fn api_with_token(
    client: &Client,
    repo: &Repository,
    method: Method,
    path: &str,
    body: Option<Value>,
    auth: Option<&str>,
) -> Result<Value> {
    let mut request = client
        .request(method, api_url(repo, path)?)
        .header(USER_AGENT, "Kodosi")
        .header("Accept", "application/json");
    if let Some(token) = auth {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await?;
    let status = response.status();
    let limited = response
        .headers()
        .get("x-ratelimit-remaining")
        .is_some_and(|remaining| remaining.as_bytes() == b"0");
    let bytes = crate::identity::oidc::read_bounded(response, 2 * 1024 * 1024).await?;
    if !status.is_success() {
        return Err(Error::Text(match status.as_u16() {
            403 | 429 if limited => text!(
                "The issue provider limits your requests now. Try again later, or connect your account for a higher limit."
            ),
            403 => text!(
                "Your provider account or token does not have access to these issues. Check its issue permissions."
            ),
            401 => connect_message(repo),
            404 => text!("The repository or issue is unavailable to your account."),
            409 | 422 => text!(
                "The issue changed, or the provider could not apply the update. Refresh and try again."
            ),
            429 => text!("The issue provider is busy. Try again in a moment."),
            _ => text!(
                "The issue provider returned HTTP {status}.",
                status = status.as_u16()
            ),
        }));
    }
    if bytes.is_empty() {
        Ok(Value::Null)
    } else {
        Ok(serde_json::from_slice(&bytes)?)
    }
}

fn connect_message(repo: &Repository) -> crate::text::Text {
    if repo.provider == "github" {
        text!("Connect your GitHub account with gh auth login, then try again.")
    } else {
        text!(
            "Connect your Gitea account through Git credentials or KODOSI_GITEA_URL and KODOSI_GITEA_TOKEN, then try again."
        )
    }
}

fn issue(repo: &Repository, value: &Value) -> Result<Issue> {
    Ok(Issue {
        repository_id: repo.id.clone(),
        number: value["number"]
            .as_u64()
            .ok_or_else(|| invalid("Issue number is missing."))?,
        title: value["title"].as_str().unwrap_or_default().to_owned(),
        body: value["body"].as_str().unwrap_or_default().to_owned(),
        url: value["html_url"].as_str().unwrap_or_default().to_owned(),
        closed: value["state"].as_str() == Some("closed"),
        assignees: value["assignees"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|user| user["login"].as_str().map(str::to_owned))
            .collect(),
    })
}

const LISTED_ISSUES: usize = 100;

pub(crate) async fn issues(
    client: &Client,
    repo: &Repository,
    number: Option<u64>,
) -> Result<Vec<Issue>> {
    let auth = token_for(repo).await?;
    issues_with_token(client, repo, number, auth.as_deref().map(String::as_str)).await
}

pub(crate) async fn issues_with_token(
    client: &Client,
    repo: &Repository,
    number: Option<u64>,
    auth: Option<&str>,
) -> Result<Vec<Issue>> {
    let path = format!(
        "repos/{}/{}/issues{}",
        repo.owner,
        repo.repository,
        number.map_or_else(String::new, |n| format!("/{n}"))
    );
    if number.is_some() {
        let value = api_with_token(client, repo, Method::GET, &path, None, auth).await?;
        return Ok(vec![issue(repo, &value)?]);
    }
    let size = if repo.provider == "github" {
        "per_page"
    } else {
        "limit"
    };
    let value = api_with_token(
        client,
        repo,
        Method::GET,
        &format!("{path}?state=open&{size}={LISTED_ISSUES}"),
        None,
        auth,
    )
    .await?;
    value
        .as_array()
        .ok_or_else(|| invalid("The provider did not return an issue list."))?
        .iter()
        .filter(|value| value.get("pull_request").is_none_or(Value::is_null))
        .map(|item| issue(repo, item))
        .collect()
}

pub(crate) async fn update_issue(
    client: &Client,
    repo: &Repository,
    number: u64,
    change: TaskChange,
) -> Result<Issue> {
    let auth = token_for(repo).await?;
    let auth = auth.as_deref().map(String::as_str);
    let path = format!("repos/{}/{}/issues/{number}", repo.owner, repo.repository);
    let change = match change {
        TaskChange::Close => json!({"state":"closed"}),
        TaskChange::Reopen => json!({"state":"open"}),
        TaskChange::Claim => {
            let user = api_with_token(client, repo, Method::GET, "user", None, auth).await?;
            let login = user["login"]
                .as_str()
                .ok_or_else(|| Error::Text(text!("Your provider account is unavailable.")))?;
            json!({"assignees":[login]})
        }
        TaskChange::Release => json!({"assignees":[]}),
    };
    issue(
        repo,
        &api_with_token(client, repo, Method::PATCH, &path, Some(change), auth).await?,
    )
}

pub(crate) async fn create_issue(
    client: &Client,
    repo: &Repository,
    title: &str,
    body: &str,
) -> Result<Issue> {
    let Some(auth) = token_for(repo).await? else {
        return Err(Error::Text(connect_message(repo)));
    };
    let path = format!("repos/{}/{}/issues", repo.owner, repo.repository);
    let created = api_with_token(
        client,
        repo,
        Method::POST,
        &path,
        Some(json!({"title":title,"body":body})),
        Some(auth.as_str()),
    )
    .await?;
    issue(repo, &created)
}

const CHOICE_FOLDERS: usize = 16;

pub(crate) async fn choices(client: &Client, folders: Vec<String>) -> Result<RepositoryList> {
    let (mut repositories, (github, account)) =
        tokio::join!(folder_choices(folders), account_repositories(client));
    for choice in account {
        if !repositories
            .iter()
            .any(|known| known.url.eq_ignore_ascii_case(&choice.url))
        {
            repositories.push(choice);
        }
    }
    Ok(RepositoryList {
        github,
        repositories,
    })
}

async fn folder_choices(folders: Vec<String>) -> Vec<RepositoryChoice> {
    use futures_util::stream::{self, StreamExt as _};

    let candidates: Vec<String> = folders.into_iter().take(CHOICE_FOLDERS).collect();
    let probed: Vec<_> = stream::iter(candidates.into_iter().map(|folder| async move {
        let repo = crate::git::origin(std::path::Path::new(&folder))
            .await
            .and_then(|remote| repository(&remote, None).ok());
        (folder, repo)
    }))
    .buffered(4)
    .collect()
    .await;
    let mut repositories: Vec<RepositoryChoice> = Vec::new();
    for (folder, repo) in probed {
        let Some(repo) = repo else {
            continue;
        };
        if !repositories
            .iter()
            .any(|known| known.url.eq_ignore_ascii_case(&repo.url))
        {
            repositories.push(RepositoryChoice {
                name: repo.name,
                url: repo.url,
                provider: repo.provider,
                folder: Some(folder),
                private: false,
            });
        }
    }
    repositories
}

async fn account_repositories(client: &Client) -> (GitHubState, Vec<RepositoryChoice>) {
    let Some(gh) = gh().await else {
        return (GitHubState::Missing, Vec::new());
    };
    let Ok(Some(auth)) = gh_token(&gh, "github.com").await else {
        return (GitHubState::SignedOut, Vec::new());
    };
    let Ok(github) = repository("https://github.com/github/github", Some("github")) else {
        return (GitHubState::Ready, Vec::new());
    };
    let listed = api_with_token(
        client,
        &github,
        Method::GET,
        "user/repos?per_page=100&sort=pushed&affiliation=owner,collaborator,organization_member",
        None,
        Some(auth.as_str()),
    )
    .await;
    let items = match listed {
        Ok(Value::Array(items)) => items,
        Ok(_) => Vec::new(),
        Err(error) => {
            tracing::warn!(%error, "could not list the GitHub repositories");
            Vec::new()
        }
    };
    (GitHubState::Ready, account_choices(&items))
}

fn account_choices(items: &[Value]) -> Vec<RepositoryChoice> {
    items
        .iter()
        .filter_map(|item| {
            let repo = repository(item["html_url"].as_str()?, Some("github")).ok()?;
            Some(RepositoryChoice {
                name: repo.name,
                url: repo.url,
                provider: repo.provider,
                folder: None,
                private: item["private"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_com_gets_a_token_from_the_environment() {
        let removed = |host: &str| {
            for_host(tokio::process::Command::new("gh"), host)
                .as_std()
                .get_envs()
                .filter(|(_, value)| value.is_none())
                .map(|(name, _)| name.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(removed("github.com"), Vec::<String>::new());
        let mut collector = removed("collector.example");
        collector.sort();
        let mut expected = HOSTLESS_TOKENS.map(str::to_owned).to_vec();
        expected.sort();
        assert_eq!(collector, expected);
    }

    #[test]
    fn provider_endpoints_and_issue_fields_preserve_repository_and_assignment() {
        let github = repository("https://github.com/team/api", None).unwrap();
        assert_eq!(
            api_url(&github, "repos/team/api/issues?state=open&per_page=100")
                .unwrap()
                .as_str(),
            "https://api.github.com/repos/team/api/issues?state=open&per_page=100"
        );
        let enterprise = repository("https://git.example/team/api", Some("github")).unwrap();
        assert_eq!(
            api_url(&enterprise, "user").unwrap().as_str(),
            "https://git.example/api/v3/user"
        );
        let gitea = repository("https://forge.example/team/ui", None).unwrap();
        assert_eq!(
            api_url(&gitea, "user").unwrap().as_str(),
            "https://forge.example/api/v1/user"
        );
        let mapped = issue(&gitea,&json!({"number":7,"title":"Fix layout","body":null,"state":"closed",
            "html_url":"https://forge.example/team/ui/issues/7","assignees":[{"login":"alice"},{"login":"bob"}]})).unwrap();
        assert_eq!(mapped.title, "Fix layout");
        assert_eq!(mapped.body, "");
        assert_eq!(mapped.assignees, ["alice", "bob"]);
        assert!(mapped.closed);
        assert!(issue(&gitea, &json!({"title":"missing identity"})).is_err());
    }
}
