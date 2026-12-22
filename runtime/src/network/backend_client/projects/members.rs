//! Who is in a project, and which devices of theirs get its key.

use super::*;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Parting {
    pub(super) own: Vec<Uuid>,
    pub(super) leave: Vec<Uuid>,
    pub(super) reject: Vec<Uuid>,
}

pub(super) fn parting(list: &Value, own: &str, other: &str) -> Result<Parting> {
    let mut parting = Parting::default();
    for project in list["projects"].as_array().into_iter().flatten() {
        let owner = wire::text(project, "ownerUserId")?;
        if owner == own {
            parting.own.push(wire::id(project, "id")?);
        } else if owner == other {
            parting.leave.push(wire::id(project, "id")?);
        }
    }
    for invitation in list["invitations"].as_array().into_iter().flatten() {
        if wire::text(invitation, "inviterUserId")? == other {
            parting.reject.push(wire::id(invitation, "id")?);
        }
    }
    Ok(parting)
}

impl BackendClient {
    pub(in super::super) async fn end_projects_with(
        &self,
        credentials: &Credentials,
        other: &str,
    ) -> Result<()> {
        let parting = parting(&self.project_list().await?, &credentials.user_id, other)?;
        for project in parting.own {
            let member = match self.project_keys(credentials, project).await {
                Ok(cached) => cached
                    .states
                    .last_key_value()
                    .is_some_and(|(_, current)| current.state.members.contains_key(other)),
                Err(error) if self.listed_member(credentials, project, other).await? => {
                    return Err(error);
                }
                Err(_) => false,
            };
            if member {
                self.project_mutation(
                    "project.removeMember",
                    &json!({"requestId": Uuid::now_v7(), "projectId": project, "userId": other}),
                )
                .await?;
            }
        }
        for project in parting.leave {
            self.project_mutation(
                "project.leave",
                &json!({"requestId": Uuid::now_v7(), "projectId": project}),
            )
            .await?;
        }
        for invitation in parting.reject {
            self.project_mutation(
                "project.invitation.reject",
                &json!({"requestId": Uuid::now_v7(), "invitationId": invitation}),
            )
            .await?;
        }
        Ok(())
    }

    async fn listed_member(
        &self,
        credentials: &Credentials,
        project: Uuid,
        user: &str,
    ) -> Result<bool> {
        Ok(self
            .members_of(credentials, project)
            .await?
            .iter()
            .any(|member| member.user_id == user))
    }

    pub(crate) async fn project_members(&self, project: Uuid) -> Result<Vec<ProjectMember>> {
        self.members_of(&self.credentials()?, project).await
    }

    async fn members_of(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<Vec<ProjectMember>> {
        let detail: Value = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/projects/{project}"),
                credentials,
                None,
            )
            .await?;
        Ok(serde_json::from_value(detail["members"].clone())?)
    }

    async fn member_bundle(&self, credentials: &Credentials, user: &str) -> Result<IdentityBundle> {
        let bundle: IdentityBundle = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/users/{user}/identity"),
                credentials,
                None,
            )
            .await?;
        if bundle.user_id != user {
            return Err(invalid("The project identity belongs to another user."));
        }
        Ok(bundle)
    }

    pub(super) async fn trusted_member(
        &self,
        credentials: &Credentials,
        user: &str,
    ) -> Result<(IdentityBundle, VerifiedIdentity)> {
        let trusted = self.fetch_identity_with(credentials, user).await?.root;
        let bundle = self.member_bundle(credentials, user).await?;
        let identity = self.verify_bundle(&bundle, Some(trusted)).await?;
        Ok((bundle, identity))
    }

    pub(super) async fn project_standing(
        &self,
        credentials: &Credentials,
        previous: &VerifiedState,
        at_ms: u64,
        lookups: &mut Lookups,
    ) -> Result<Standing> {
        let mut standing = Standing {
            members: previous.state.members.clone(),
            identities: previous.identities.clone(),
            replaced: BTreeSet::new(),
        };
        for (user, known) in &previous.state.members {
            let current = match lookups.bundles.get(user) {
                Some(current) => Ok(current.clone()),
                None => self.member_bundle(credentials, user).await,
            };
            let current = match current {
                Ok(current) => {
                    lookups.bundles.insert(user.clone(), current.clone());
                    current
                }
                Err(Error::Backend { status: 400, .. }) => continue,
                Err(Error::Backend {
                    status: 404 | 409, ..
                }) => {
                    standing.replaced.insert(user.clone());
                    continue;
                }
                Err(error) => return Err(error),
            };
            if current == *known {
                continue;
            }
            let root = known.root()?;
            if current.root().is_ok_and(|current| current != root) {
                standing.replaced.insert(user.clone());
                continue;
            }
            let earlier = Some((known, previous.state.created_at_ms));
            match Pins::historical(&current, &root, at_ms, earlier) {
                Ok(identity) => {
                    standing.members.insert(user.clone(), current);
                    standing.identities.insert(user.clone(), identity);
                }
                Err(error) if *user == credentials.user_id => return Err(error),
                Err(error) => {
                    tracing::warn!(%error, "the project keeps the last identity of a member whose devices are not current");
                }
            }
        }
        Ok(standing)
    }

    pub(super) async fn is_speech_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        previous: Option<&VerifiedState>,
    ) -> Result<bool> {
        if previous.is_some_and(|p| p.state.no_recovery)
            || self.inner.projects.lock().await.hides(project) == Some(Hidden::Speech)
        {
            return Ok(true);
        }
        Ok(self.pinned_hidden(credentials, Hidden::Speech)? == Some(project))
    }

    pub(super) async fn project_recipients(
        &self,
        credentials: &Credentials,
        project: Uuid,
        previous: Option<&VerifiedState>,
        standing: &Standing,
        lookups: &mut Lookups,
    ) -> Result<Vec<RecipientKey>> {
        let speech = self
            .is_speech_project(credentials, project, previous)
            .await?;
        let mut recipients = Vec::new();
        for (user, identity) in &standing.identities {
            if speech && user != &credentials.user_id {
                return Err(invalid("Speech settings cannot be shared."));
            }
            if standing.replaced.contains(user) {
                continue;
            }
            let keys = if let Some(keys) = lookups.keys.get(user) {
                keys.clone()
            } else {
                let keys: Vec<RecipientKey> = self
                    .inner
                    .http
                    .device(
                        Method::GET,
                        &format!("api/users/{user}/project-keys"),
                        credentials,
                        None,
                    )
                    .await?;
                lookups.keys.insert(user.clone(), keys.clone());
                keys
            };
            for key in keys {
                if key.user_id != *user {
                    return Err(invalid("A project key belongs to another user."));
                }
                if speech && identity::recovery::is_recovery_device(&key.device_id) {
                    continue;
                }
                let Some(device) = identity.devices.get(&key.device_id) else {
                    continue;
                };
                let public = identity::pins::decode(&key.public_key, PROJECT_PUBLIC_BYTES)?;
                if public.len() != PROJECT_PUBLIC_BYTES {
                    continue;
                }
                let preimage = project_key_proof(user, &key.device_id, &public)?;
                let signature =
                    identity::pins::decode(&key.signature, identity::ML_DSA_65_SIGNATURE_LEN)?;
                if !crypto::verify(&device.sig_public_key, &preimage, &signature) {
                    return Err(invalid("The project recipient key is not authentic."));
                }
                recipients.push(key);
            }
        }
        Ok(recipients)
    }

    pub(crate) async fn verified_members(&self, project: Uuid) -> Result<Option<BTreeSet<String>>> {
        let credentials = self.credentials()?;
        Ok(self
            .project_keys(&credentials, project)
            .await?
            .states
            .last_key_value()
            .map(|(_, newest)| &newest.state.members)
            .filter(|members| members.contains_key(&credentials.user_id))
            .map(|members| members.keys().cloned().collect()))
    }

    pub(crate) async fn project_identity(
        &self,
        credentials: &Credentials,
        project: Uuid,
        user: &str,
    ) -> Result<VerifiedIdentity> {
        let cached = self.project_keys(credentials, project).await?;
        let state = &cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1
            .state;
        if !state.members.contains_key(&credentials.user_id) {
            return Err(invalid("This device's person is no longer in the project."));
        }
        let anchor = state
            .members
            .get(user)
            .ok_or_else(|| Error::Text(text!("This person is no longer in the project.")))?
            .root()?;
        if user != credentials.user_id {
            let friend = self.fetch_identity_with(credentials, user).await?;
            if friend.root != anchor {
                return Err(Error::Trust(text!(
                    "This friend has a new identity. Trust it in Friends before you share or connect."
                )));
            }
            return Ok(friend);
        }
        let bundle = self.member_bundle(credentials, user).await?;
        self.verify_bundle(&bundle, Some(anchor)).await
    }
}
