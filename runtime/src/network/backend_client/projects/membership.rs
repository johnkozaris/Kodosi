//! Changes of who is in a project and what it is called.

use super::*;

impl BackendClient {
    pub(in super::super) async fn project_list(&self) -> Result<Value> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(json!({"type":"projects.snapshot","projects":[],"invitations":[]}));
        }
        let mut projects: Value = credentials.device().get("api/projects").await?;
        self.learn_hidden(&credentials, &mut projects).await;
        projects["type"] = json!("projects.snapshot");
        Ok(projects)
    }

    /// What the settings of a project show.
    pub(in super::super) async fn open_project(&self, project: Uuid) -> Result<Value> {
        let path = format!("api/projects/{project}");
        let detail: Value = self.credentials()?.device().get(&path).await?;
        let mut members = detail["members"].clone();
        for member in members.as_array_mut().into_iter().flatten() {
            let sessions = detail["friendOnly"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["userId"] == member["userId"])
                .and_then(|entry| entry["terminals"].as_u64())
                .unwrap_or(0);
            member["friendOnlyTerminals"] = json!(sessions);
        }
        Ok(json!({"project":detail["project"],"members":members}))
    }

    pub(in super::super) async fn change_project(&self, command: &Command) -> Result<()> {
        let credentials = self.credentials()?;
        let device = credentials.device();
        let place = |project: &str| Ok::<_, Error>(format!("api/projects/{}", named(project)?));
        match command {
            Command::CreateProject { name, request_id } => {
                let project = json!({"id":named(request_id)?,"name":name});
                device.tell(Method::POST, "api/projects", project).await
            }
            Command::RenameProject {
                project_id, name, ..
            } => {
                let body = json!({ "name": name });
                device.tell(Method::PATCH, &place(project_id)?, body).await
            }
            Command::DeleteProject { project_id, .. } => {
                let project = place(project_id)?;
                device.tell(Method::DELETE, &project, Value::Null).await?;
                credentials.forget_project(named(project_id)?).await;
                Ok(())
            }
            Command::MarkProject {
                project_id, unread, ..
            } => {
                self.mark(Marked::Project(named(project_id)?), *unread)
                    .await
            }
            Command::InviteProject {
                request_id,
                project_id,
                user_id,
            } => {
                let project = named(project_id)?;
                let keys = self
                    .prepare_project_membership(&credentials, project, Some(user_id), None)
                    .await?;
                let body = json!({"id":named(request_id)?,"userId":user_id,"keys":keys});
                let path = format!("api/projects/{project}/invitations");
                device.tell(Method::POST, &path, body).await?;
                self.apply_own_state(&credentials, project, &keys).await
            }
            Command::AcceptProject { invitation_id, .. } => {
                let invitation = named(invitation_id)?;
                let path = format!("api/projects/invitations/{invitation}/accept");
                device.tell(Method::POST, &path, Value::Null).await
            }
            Command::RejectProject { invitation_id, .. } => {
                self.reject_invitation(&credentials, named(invitation_id)?)
                    .await
            }
            Command::RemoveProjectMember {
                project_id,
                user_id,
                ..
            } => {
                self.remove_member(&credentials, named(project_id)?, user_id)
                    .await
            }
            Command::LeaveProject { project_id, .. } => {
                self.leave_project(&credentials, named(project_id)?).await
            }
            _ => Err(unsupported()),
        }
    }

    /// Takes a person out of a project, which gets new keys without them.
    pub(super) async fn remove_member(
        &self,
        credentials: &Credentials,
        project: Uuid,
        user: &str,
    ) -> Result<()> {
        let path = format!("api/projects/{project}/members/{user}");
        self.end_membership(credentials, project, user, Method::DELETE, &path)
            .await
    }

    pub(super) async fn leave_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<()> {
        self.remove_member(credentials, project, &credentials.user_id)
            .await?;
        credentials.forget_project(project).await;
        Ok(())
    }

    /// The project already counts the invited person among its members.
    pub(super) async fn reject_invitation(
        &self,
        credentials: &Credentials,
        invitation: Uuid,
    ) -> Result<()> {
        let list = self.project_list().await?;
        let mut invitations = list["invitations"].as_array().into_iter().flatten();
        let project = invitations
            .find(|listed| wire::id(listed, "id").is_ok_and(|id| id == invitation))
            .ok_or_else(|| Error::Text(text!("This invitation is unavailable.")))?;
        let project = wire::id(project, "projectId")?;
        let path = format!("api/projects/invitations/{invitation}/reject");
        let user = &credentials.user_id;
        self.end_membership(credentials, project, user, Method::POST, &path)
            .await
    }

    async fn end_membership(
        &self,
        credentials: &Credentials,
        project: Uuid,
        user: &str,
        method: Method,
        path: &str,
    ) -> Result<()> {
        let keys = self
            .prepare_project_membership(credentials, project, None, Some(user))
            .await?;
        let body = json!({ "keys": keys });
        credentials.device().tell(method, path, body).await?;
        self.apply_own_state(credentials, project, &keys).await
    }
}

impl Credentials {
    async fn forget_project(&self, project: Uuid) {
        if let Ok(mut cache) = self.projects().await {
            cache.forget(project);
        }
    }
}
