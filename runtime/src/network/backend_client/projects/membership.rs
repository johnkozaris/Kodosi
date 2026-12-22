//! Changes of who is in a project and what it is called.

use super::*;

impl BackendClient {
    pub(in super::super) async fn project_list(&self) -> Result<Value> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(json!({"type":"projects.snapshot","projects":[],"invitations":[]}));
        }
        let mut projects: Value = self
            .inner
            .http
            .device(Method::GET, "api/projects", &credentials, None)
            .await?;
        self.learn_hidden(&credentials, &mut projects).await;
        projects["type"] = json!("projects.snapshot");
        Ok(projects)
    }

    pub(in super::super) async fn project_mutation(
        &self,
        operation: &str,
        args: &Value,
    ) -> Result<()> {
        let credentials = self.credentials()?;
        let request_id = wire::id(args, "requestId")?;
        let (method, path, body) = match operation {
            "project.create" => (
                Method::POST,
                "api/projects".to_owned(),
                Some(json!({"id":request_id,"name":wire::text(args,"name")?})),
            ),
            "project.invitation.accept" | "project.invitation.reject" => (
                Method::POST,
                format!(
                    "api/projects/invitations/{}/{}",
                    wire::id(args, "invitationId")?,
                    operation.rsplit('.').next().unwrap_or_default()
                ),
                None,
            ),
            other => {
                let id = wire::id(args, "projectId")?;
                match other {
                    "project.rename" => (
                        Method::PATCH,
                        format!("api/projects/{id}"),
                        Some(json!({"name":wire::text(args,"name")?})),
                    ),
                    "project.delete" => (Method::DELETE, format!("api/projects/{id}"), None),
                    "project.unread" => {
                        return self.mark(Marked::Project(id), args["unread"] == true).await;
                    }
                    "project.invite" => {
                        let user = wire::text(args, "userId")?;
                        let keys = self
                            .prepare_project_membership(&credentials, id, Some(user), None)
                            .await?;
                        (
                            Method::POST,
                            format!("api/projects/{id}/invitations"),
                            Some(json!({"id":request_id,"userId":user,"keys":keys})),
                        )
                    }
                    "project.removeMember" => {
                        let user = wire::text(args, "userId")?;
                        let keys = self
                            .prepare_project_membership(&credentials, id, None, Some(user))
                            .await?;
                        (
                            Method::DELETE,
                            format!("api/projects/{id}/members/{user}"),
                            Some(json!({"keys":keys})),
                        )
                    }
                    "project.leave" => {
                        let keys = self
                            .prepare_project_membership(
                                &credentials,
                                id,
                                None,
                                Some(&credentials.user_id),
                            )
                            .await?;
                        (
                            Method::DELETE,
                            format!("api/projects/{id}/members/{}", credentials.user_id),
                            Some(json!({"keys":keys})),
                        )
                    }
                    _ => return Err(invalid("Unsupported project operation.")),
                }
            }
        };
        let (body, project) = if operation == "project.invitation.reject" {
            let (keys, project) = self.leaving_invitation(&credentials, args).await?;
            (Some(json!({ "keys": keys })), Some(project))
        } else {
            (body, wire::id(args, "projectId").ok())
        };
        let signed = body.as_ref().and_then(|body| body.get("keys")).cloned();
        let _response: Value = self
            .inner
            .http
            .device(method, &path, &credentials, body)
            .await?;
        if let Some(project) = project {
            if let Some(signed) = signed {
                self.apply_own_state(&credentials, project, &signed).await?;
            }
            if matches!(operation, "project.leave" | "project.delete") {
                self.forget_project(&credentials, project).await;
            }
        }
        Ok(())
    }

    async fn leaving_invitation(
        &self,
        credentials: &Credentials,
        args: &Value,
    ) -> Result<(Value, Uuid)> {
        let list = self.project_list().await?;
        let invitation = wire::text(args, "invitationId")?;
        let project = list["invitations"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item["id"].as_str() == Some(invitation))
            })
            .and_then(|item| item["projectId"].as_str())
            .ok_or_else(|| Error::Text(text!("This invitation is unavailable.")))?;
        let project = Uuid::parse_str(project).map_err(|_| invalid("Invalid project identity."))?;
        let keys = self
            .prepare_project_membership(credentials, project, None, Some(&credentials.user_id))
            .await?;
        Ok((keys, project))
    }
}

pub(in super::super) fn members_with_friend_only(detail: &Value) -> Value {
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
    members
}
