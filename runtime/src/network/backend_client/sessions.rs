//! The sessions of the server as this device lists and changes them.

use super::*;

impl BackendClient {
    pub(super) async fn current_session(
        &self,
        credentials: &Credentials,
        args: &Value,
    ) -> Result<SessionDto> {
        let id = wire::id(args, "sessionId")?;
        let current = self.read_session(credentials, id).await?;
        if current.incarnation_id != wire::id(args, "expectedRuntimeIncarnationId")? {
            return Err(Error::Stale);
        }
        Ok(current)
    }

    pub(crate) async fn mark(&self, marked: Marked, unread: bool) -> Result<()> {
        let credentials = self.credentials()?;
        let path = match marked {
            Marked::Session(id) => format!("api/sessions/{id}/unread"),
            Marked::Project(id) => format!("api/projects/{id}/unread"),
        };
        let method = if unread { Method::PUT } else { Method::DELETE };
        let _response: Value = self
            .inner
            .http
            .device(method, &path, &credentials, None)
            .await?;
        Ok(())
    }

    pub(crate) async fn listed_terminals(&self) -> Result<Vec<crate::network::RemoteSession>> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        let sessions: Vec<SessionDto> = self
            .inner
            .http
            .device(Method::GET, "api/sessions", &credentials, None)
            .await?;
        Ok(sessions
            .into_iter()
            .map(crate::network::RemoteSession::from)
            .filter(|terminal| terminal.owner_user_id == credentials.user_id)
            .collect())
    }

    pub(super) async fn session_event(&self) -> Result<NetworkEvent> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(NetworkEvent::Sessions(Vec::new()));
        }
        let sessions: Vec<SessionDto> = self
            .inner
            .http
            .device(Method::GET, "api/sessions", &credentials, None)
            .await?;
        if let Ok(mut kept) = self.inner.sessions.lock() {
            *kept = sessions.iter().map(|dto| (dto.id, dto.clone())).collect();
        }
        #[cfg(feature = "host")]
        {
            let owned = {
                let publications = self.inner.publications.lock().await;
                sessions
                    .iter()
                    .filter_map(|dto| Some((Arc::clone(publications.get(&dto.id)?), dto)))
                    .collect::<Vec<_>>()
            };
            for (publication, dto) in owned {
                // A quit and relaunch can leave the old incarnation in the list.
                if let Err(error) = self
                    .observe_publication(&publication, &credentials, dto)
                    .await
                    && !matches!(error, Error::Stale)
                {
                    return Err(error);
                }
            }
        }
        let sessions = sessions
            .into_iter()
            .map(crate::network::RemoteSession::from);
        Ok(NetworkEvent::Sessions(sessions.collect()))
    }

    pub(crate) async fn end_hosted(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let generation = self.generation();
        let _operation = self.inner.operations.read().await;
        terminal_connections::check_generation(self, generation)?;
        self.delete_session(id, incarnation).await
    }

    pub(super) async fn delete_session(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let credentials = self.credentials()?;
        let _response: Value = self
            .inner
            .http
            .device(
                Method::DELETE,
                &format!("api/sessions/{id}?incarnationId={incarnation}"),
                &credentials,
                None,
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn known_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<(SessionDto, bool)> {
        let kept = self
            .inner
            .sessions
            .lock()
            .map_err(|_| Error::Closed)?
            .get(&id)
            .cloned();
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
        let dto: SessionDto = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/sessions/{id}"),
                credentials,
                None,
            )
            .await?;
        self.check_credentials(credentials)?;
        if dto.id != id {
            return Err(Error::Stale);
        }
        Ok(dto)
    }

    pub(crate) async fn fetch_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<SessionDto> {
        let dto = self.read_session(credentials, id).await?;
        if let Ok(mut kept) = self.inner.sessions.lock() {
            kept.insert(id, dto.clone());
        }
        Ok(dto)
    }
}

pub(super) fn session_result(operation: &str, args: &Value) -> Value {
    json!({"type":"session.result","requestId":args["requestId"],"sessionId":args["sessionId"],"operation":operation})
}
