//! Changes of who is in a project and what it is called.

use std::collections::BTreeSet;

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::Catalog;
use crate::{
    Command, EventBody,
    network::{
        Error, NetworkEvent, Result,
        backend_client::{BackendClient, Marked, named, unsupported},
        http::Credentials,
    },
    protocol::{ProjectEntry, ProjectMemberEntry, Reply},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    project: ProjectEntry,
    members: Vec<ProjectMemberEntry>,
    #[serde(default)]
    friend_only: Vec<FriendOnly>,
}

/// The sessions that a member shares with this person only as a friend.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FriendOnly {
    user_id: String,
    terminals: u32,
}

impl Catalog {
    pub(in super::super) fn event(self) -> NetworkEvent {
        let mut marked = BTreeSet::new();
        let projects = self.projects.into_iter().map(|project| {
            let id = project.id.to_string();
            if project.marked_unread {
                marked.insert(id.clone());
            }
            ProjectEntry {
                id,
                name: project.name,
                owner_user_id: project.owner_user_id,
                unread: false,
                new_messages: 0,
            }
        });
        NetworkEvent::Projects {
            list: EventBody::ProjectsSnapshot {
                projects: projects.collect(),
                invitations: self.invitations,
                projects_truncated: self.projects_truncated,
                invitations_truncated: self.invitations_truncated,
            },
            marked,
        }
    }

    /// Whether the list names all projects.
    pub(in super::super) const fn is_whole(&self) -> bool {
        !self.projects_truncated
    }

    pub(in super::super) fn ids(&self) -> BTreeSet<Uuid> {
        self.projects.iter().map(|project| project.id).collect()
    }
}

impl BackendClient {
    pub(in super::super) async fn project_list(&self) -> Result<Catalog> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(Catalog::default());
        }
        let mut catalog: Catalog = credentials.device().get("api/projects").await?;
        self.learn_hidden(&credentials, &mut catalog).await;
        Ok(catalog)
    }

    /// What the settings of a project show.
    pub(in super::super) async fn open_project(&self, project: Uuid) -> Result<Reply> {
        let path = format!("api/projects/{project}");
        let detail: Detail = self.credentials()?.device().get(&path).await?;
        let mut members = detail.members;
        for alone in detail.friend_only {
            for member in &mut members {
                if member.user_id == alone.user_id {
                    member.friend_only_terminals = alone.terminals;
                }
            }
        }
        let project = detail.project;
        Ok(Reply::Project { project, members })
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
        let mut invitations = self.project_list().await?.invitations.into_iter();
        let project = invitations
            .find(|listed| named(&listed.id).is_ok_and(|id| id == invitation))
            .ok_or_else(|| Error::Text(text!("This invitation is unavailable.")))?;
        let project = named(&project.project_id)?;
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
