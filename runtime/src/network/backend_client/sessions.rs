//! The sessions of the server as this device lists and changes them.

use reqwest::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{BackendClient, Marked, commands::Done, named, unsupported};
use crate::{
    Command,
    network::{
        Answered, Error, NetworkEvent, RemoteSession, Result, http::Credentials, wire::SessionDto,
    },
    protocol::Reply,
};

impl BackendClient {
    /// Changes a session that the person saw. Its answer can say more than that it worked.
    pub(super) async fn change_session(&self, command: &Command) -> Result<Done> {
        let credentials = self.credentials()?;
        let (id, run) = (command.session_id(), command.incarnation_id());
        let current = self
            .read_session(&credentials, named(id.unwrap_or_default())?)
            .await?;
        let id = current.id;
        if current.incarnation_id != named(run.unwrap_or_default())? {
            return Err(Error::Stale);
        }
        let mut answer = Answered::Done;
        let mut body = json!({"incarnationId":current.incarnation_id,"expectedRevision":current.authorization_revision});
        let (method, path) = match command {
            Command::LeaveSession { .. } => (Method::DELETE, "/members/me"),
            Command::HideSession { .. } => {
                body = json!({"incarnationId":current.incarnation_id});
                (Method::PUT, "/hidden")
            }
            Command::CloseSession { .. } => {
                if !current.host_online {
                    let text = format!(
                        "{} is offline. The session closes when it is back.",
                        current.host_name
                    );
                    answer = Answered::With(Reply::Closes { text });
                }
                body = Self::close_request(&credentials, &current)?;
                (Method::PUT, "/close-request")
            }
            Command::RenameSession { name, .. } => {
                body["name"] = json!(name);
                (Method::PATCH, "")
            }
            Command::AttachSession {
                project_id,
                expected_project_id,
                expected_user_ids,
                ..
            } => {
                let project = project_id.as_deref().map(named).transpose()?;
                let place = expected_project_id.as_deref().map(named).transpose()?;
                let shown = (current.project_id, current.shared_with.clone());
                #[cfg(feature = "host")]
                let shown = self
                    .kept_sharing(&credentials, &current)
                    .await?
                    .unwrap_or(shown);
                let same = crate::protocol::same_participants(&shown.1, expected_user_ids);
                if shown.0 != place || !same {
                    return Err(Error::Text(crate::network::sharing_changed()));
                }
                body["projectId"] = json!(project);
                body["choice"] = self.project_choice(&credentials, &current, project).await?;
                (Method::PUT, "/project")
            }
            _ => return Err(unsupported()),
        };
        credentials
            .device()
            .tell(method, &format!("api/sessions/{id}{path}"), body)
            .await?;
        Ok(Done {
            events: vec![self.session_event().await?],
            answer,
        })
    }

    pub(crate) async fn mark(&self, marked: Marked, unread: bool) -> Result<()> {
        let path = match marked {
            Marked::Session(id) => format!("api/sessions/{id}/unread"),
            Marked::Project(id) => format!("api/projects/{id}/unread"),
        };
        let method = if unread { Method::PUT } else { Method::DELETE };
        self.credentials()?
            .device()
            .tell(method, &path, Value::Null)
            .await
    }

    pub(crate) async fn listed_terminals(&self) -> Result<Vec<RemoteSession>> {
        let credentials = self.credentials()?;
        let sessions: Vec<SessionDto> = credentials.device().get("api/sessions").await?;
        Ok(sessions
            .into_iter()
            .map(RemoteSession::from)
            .filter(|terminal| terminal.owner_user_id == credentials.user_id)
            .collect())
    }

    pub(super) async fn session_event(&self) -> Result<NetworkEvent> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(NetworkEvent::Sessions(Vec::new()));
        }
        let sessions: Vec<SessionDto> = credentials.device().get("api/sessions").await?;
        credentials.account.state().sessions =
            sessions.iter().map(|dto| (dto.id, dto.clone())).collect();
        #[cfg(feature = "host")]
        for dto in &sessions {
            let Some(publication) = credentials.account.publication(dto.id) else {
                continue;
            };
            // A quit and relaunch can leave the old incarnation in the list.
            if let Err(error) = self
                .observe_publication(&publication, &credentials, dto)
                .await
                && !matches!(error, Error::Stale)
            {
                return Err(error);
            }
        }
        let sessions = sessions.into_iter().map(RemoteSession::from);
        Ok(NetworkEvent::Sessions(sessions.collect()))
    }

    pub(crate) async fn end_hosted(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let _operation = self.settled().await?;
        self.delete_session(id, incarnation).await
    }

    pub(super) async fn delete_session(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let path = format!("api/sessions/{id}?incarnationId={incarnation}");
        self.credentials()?
            .device()
            .tell(Method::DELETE, &path, Value::Null)
            .await
    }

    /// The session, and whether it comes from the last list instead of from the server.
    pub(crate) async fn known_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<(SessionDto, bool)> {
        let kept = credentials.account.state().sessions.get(&id).cloned();
        match kept {
            Some(dto) => Ok((dto, true)),
            None => Ok((self.fetch_session(credentials, id).await?, false)),
        }
    }

    pub(in crate::network) async fn read_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<SessionDto> {
        let path = format!("api/sessions/{id}");
        let dto: SessionDto = credentials.device().get(&path).await?;
        credentials.check()?;
        (dto.id == id).then_some(dto).ok_or(Error::Stale)
    }

    pub(crate) async fn fetch_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<SessionDto> {
        let dto = self.read_session(credentials, id).await?;
        let sessions = &mut credentials.account.state().sessions;
        sessions.insert(id, dto.clone());
        Ok(dto)
    }
}
