use reqwest::Client;

use crate::{
    error::network::{Error, Result},
    projects::{Issue, Repository, TaskChange},
};

pub(crate) async fn create_issue(
    _client: &Client,
    _repo: &Repository,
    _title: &str,
    _body: &str,
) -> Result<Issue> {
    Err(Error::Text(text!("Create issues from a computer.")))
}

pub(crate) async fn issues(
    _client: &Client,
    _repo: &Repository,
    _number: Option<u64>,
) -> Result<Vec<Issue>> {
    Err(Error::Text(text!("Import issues from a computer.")))
}

pub(crate) async fn update_issue(
    _client: &Client,
    _repo: &Repository,
    _number: u64,
    _change: TaskChange,
) -> Result<Issue> {
    Err(Error::Text(text!("Change linked issues from a computer.")))
}
