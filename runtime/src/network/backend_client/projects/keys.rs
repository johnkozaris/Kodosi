//! The signed states of a project and the keys that they hand on.

use super::*;

impl BackendClient {
    pub(in super::super) async fn register_project_key(
        &self,
        credentials: &Credentials,
    ) -> Result<()> {
        if self
            .inner
            .projects
            .lock()
            .await
            .current(credentials)
            .is_ok()
        {
            return Ok(());
        }
        let proof = project_key_proof(
            &credentials.user_id,
            &credentials.keys.device_id,
            credentials.keys.project_public(),
        )?;
        let signature = crypto::sign(credentials.keys.signing_key(), &proof)?;
        let _response: Value = self.inner.http.device(Method::PUT, "api/me/project-key", credentials,
            Some(json!({"publicKey":BASE64.encode(credentials.keys.project_public()),"signature":BASE64.encode(signature)}))).await?;
        let mut cache = self.inner.projects.lock().await;
        let current = self.credentials()?;
        if current.generation != credentials.generation
            || current.keys.device_id != credentials.keys.device_id
        {
            return Err(Error::Stale);
        }
        if cache.current(credentials).is_err() {
            *cache = ProjectCache::for_device(credentials);
        }
        Ok(())
    }

    fn wrap_project_state(
        credentials: &Credentials,
        state: &mut KeyState,
        recipients: &[RecipientKey],
        key: &Secret,
    ) -> Result<Value> {
        state.recipients = recipients
            .iter()
            .map(|recipient| {
                project_crypto::wrap(
                    state,
                    &recipient.user_id,
                    &recipient.device_id,
                    &identity::pins::decode(&recipient.public_key, PROJECT_PUBLIC_BYTES)?,
                    key,
                )
            })
            .collect::<Result<_>>()?;
        let (body, signature) =
            project_crypto::sign(project_crypto::STATE_DOMAIN, &credentials.keys, state)?;
        Ok(json!({"deviceId":credentials.keys.device_id,"body":body,"signature":signature}))
    }

    async fn initialize_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        owner: &str,
        participants: &[String],
    ) -> Result<()> {
        if owner != credentials.user_id {
            return Err(invalid(
                "The project owner needs to open this project once to prepare its conversation.",
            ));
        }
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
        let mut users = participants.to_vec();
        if users.is_empty() {
            for member in detail["members"]
                .as_array()
                .ok_or_else(|| invalid("Project members are missing."))?
            {
                users.push(wire::text(member, "userId")?.to_owned());
            }
        }
        let created = identity::now_ms();
        let mut standing = Standing {
            members: BTreeMap::new(),
            identities: BTreeMap::new(),
            replaced: BTreeSet::new(),
        };
        for user in users {
            let (bundle, identity) = self.trusted_member(credentials, &user).await?;
            standing.identities.insert(user.clone(), identity);
            standing.members.insert(user, bundle);
        }
        let speech = self.is_speech_project(credentials, project, None).await?;
        let recipients = self
            .project_recipients(
                credentials,
                project,
                None,
                &standing,
                &mut Lookups::default(),
            )
            .await?;
        let mut state = KeyState {
            project_id: project,
            owner_user_id: owner.to_owned(),
            author_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            version: 1,
            epoch: 1,
            created_at_ms: created,
            previous_hash: String::new(),
            members: standing.members,
            recipients: Vec::new(),
            previous_key: None,
            no_recovery: speech,
        };
        let body = Self::wrap_project_state(
            credentials,
            &mut state,
            &recipients,
            &project_crypto::secret()?,
        )?;
        let result = self
            .inner
            .http
            .device::<Value>(
                Method::PUT,
                &format!("api/projects/{project}/keys"),
                credentials,
                Some(body),
            )
            .await;
        if !matches!(result, Err(Error::Backend { status: 409, .. })) {
            result?;
        }
        Ok(())
    }

    async fn project_anchor(
        &self,
        credentials: &Credentials,
        project: Uuid,
        cached: &CachedProject,
        owner: &str,
    ) -> Result<identity::pins::Root> {
        if let Some((_, first)) = cached.states.first_key_value() {
            return first
                .state
                .members
                .get(owner)
                .ok_or_else(|| invalid("Project owner identity is missing."))?
                .root();
        }
        // A private project belongs to the current identity, even on a device that
        // remembers its history from before the owner started fresh.
        if self.inner.projects.lock().await.hides(project).is_none()
            && let Some(saved) = self
                .project_heads()?
                .1
                .get(&credentials.user_id)
                .and_then(|projects| projects.get(&project))
                .and_then(|head| head.owner_root)
        {
            return Ok(saved);
        }
        let pinned = self
            .inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .root(owner);
        match pinned {
            Some(pinned) => Ok(pinned),
            None => Ok(self.fetch_identity_with(credentials, owner).await?.root),
        }
    }

    pub(super) async fn project_keys(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<CachedProject> {
        self.register_project_key(credentials).await?;
        let mut initialization_attempts = 0;
        let mut cached = self
            .inner
            .projects
            .lock()
            .await
            .projects
            .get(&project)
            .cloned()
            .unwrap_or_default();
        loop {
            let after = cached
                .states
                .last_key_value()
                .map_or(0, |(version, _)| *version);
            let history: KeyHistory = self
                .inner
                .http
                .device(
                    Method::GET,
                    &format!("api/projects/{project}/keys?afterVersion={after}"),
                    credentials,
                    None,
                )
                .await?;
            if history.version < after {
                return Err(invalid("The server returned an older project."));
            }
            if history.version == 0 {
                initialization_attempts += 1;
                if initialization_attempts > 3 {
                    return Err(Error::Text(text!(
                        "The project changed during setup. Open it again."
                    )));
                }
                let alone = self.inner.projects.lock().await.hides(project).is_some();
                let members = if alone {
                    std::slice::from_ref(&credentials.user_id)
                } else {
                    &history.members
                };
                self.initialize_project(credentials, project, &history.owner_user_id, members)
                    .await?;
                continue;
            }
            let anchor = self
                .project_anchor(credentials, project, &cached, &history.owner_user_id)
                .await?;
            if history.states.is_empty() && history.version > after {
                return Err(invalid("Project key history is incomplete."));
            }
            for signed in history.states {
                let verified = project_crypto::verify_state(
                    &signed,
                    project,
                    &history.owner_user_id,
                    &anchor,
                    cached.states.last_key_value().map(|(_, state)| state),
                );
                if matches!(verified, Err(Error::Trust(_)))
                    && cached.states.is_empty()
                    && history.owner_user_id == credentials.user_id
                    && self.inner.projects.lock().await.hides(project).is_none()
                {
                    return Err(invalid(
                        "You made this project before you started fresh. Delete it and make a new project.",
                    ));
                }
                let verified = verified?;
                if let Ok(key) =
                    project_crypto::unwrap(&verified.state, &credentials.user_id, &credentials.keys)
                {
                    cached.keys.insert(verified.state.epoch, key);
                }
                cached.states.insert(signed.version, verified);
            }
            if cached
                .states
                .last_key_value()
                .is_some_and(|(version, _)| *version == history.version)
            {
                break;
            }
            if cached.states.len() > 16_384 {
                return Err(invalid("The project key history exceeds its limit."));
            }
        }
        self.remember_project(credentials, project, cached).await
    }

    fn project_heads(&self) -> Result<(std::path::PathBuf, Heads)> {
        let path = self.inner.config.data_root.join("network/room-heads.json");
        let heads = match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= 1024 * 1024 => serde_json::from_slice(&bytes)?,
            Ok(_) => return Err(invalid("Saved project history exceeds its limit.")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error.into()),
        };
        Ok((path, heads))
    }

    pub(super) async fn remember_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        mut cached: CachedProject,
    ) -> Result<CachedProject> {
        let mut cache = self.inner.projects.lock().await;
        cache.current(credentials)?;
        let current = cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1;
        if let Some(newer) = cache.projects.get(&project).filter(|kept| {
            kept.states
                .last_key_value()
                .is_some_and(|(version, _)| *version > current.state.version)
                && kept
                    .states
                    .get(&current.state.version)
                    .is_some_and(|state| state.hash == current.hash)
        }) {
            return Ok(newer.clone());
        }
        let (path, mut heads) = self.project_heads()?;
        let known = heads.entry(credentials.user_id.clone()).or_default();
        if known.get(&project).is_some_and(|head| {
            head.version > current.state.version
                || cached
                    .states
                    .get(&head.version)
                    .is_some_and(|state| state.hash != head.hash)
        }) {
            return Err(invalid("The project history changed unexpectedly."));
        }
        known.insert(
            project,
            Head {
                version: current.state.version,
                hash: current.hash.clone(),
                owner_root: cached
                    .states
                    .first_key_value()
                    .and_then(|(_, first)| first.state.members.get(&first.state.owner_user_id))
                    .and_then(|owner| owner.root().ok()),
            },
        );
        kodosi_os::fs::write_private(&path, &serde_json::to_vec(&heads)?)?;
        for state in cached.states.values().rev() {
            if state.state.previous_key.is_some()
                && let Some(current) = cached.keys.get(&state.state.epoch)
            {
                let previous = project_crypto::open_previous(&state.state, current)?;
                cached.keys.insert(state.state.epoch - 1, previous);
            }
        }
        if let Some(existing) = cache.projects.get(&project) {
            #[cfg(feature = "host")]
            {
                cached.issues_checked = cached.issues_checked.max(existing.issues_checked);
            }
            cached.members_checked = cached.members_checked.max(existing.members_checked);
        }
        cache.projects.insert(project, cached.clone());
        drop(cache);
        Ok(cached)
    }

    pub(in super::super) async fn prepare_project_membership(
        &self,
        credentials: &Credentials,
        project: Uuid,
        add: Option<&str>,
        remove: Option<&str>,
    ) -> Result<Value> {
        let cached = self.project_keys(credentials, project).await?;
        self.next_project_state(
            credentials,
            project,
            &cached,
            add,
            remove,
            &mut Lookups::default(),
        )
        .await?
        .ok_or_else(|| invalid("The project membership did not change."))
    }

    pub(in super::super) async fn apply_own_state(
        &self,
        credentials: &Credentials,
        project: Uuid,
        written: &Value,
    ) -> Result<()> {
        let body = wire::text(written, "body")?;
        let state: KeyState =
            serde_json::from_slice(&identity::pins::decode(body, 3 * 1024 * 1024)?)?;
        let mut cached = self
            .inner
            .projects
            .lock()
            .await
            .projects
            .get(&project)
            .cloned()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        let anchor = self
            .project_anchor(credentials, project, &cached, &state.owner_user_id)
            .await?;
        let verified = project_crypto::verify_state(
            &SignedState {
                version: state.version,
                body: body.to_owned(),
                signature: wire::text(written, "signature")?.to_owned(),
            },
            project,
            &state.owner_user_id,
            &anchor,
            cached.states.last_key_value().map(|(_, previous)| previous),
        )?;
        if let Ok(key) =
            project_crypto::unwrap(&verified.state, &credentials.user_id, &credentials.keys)
        {
            cached.keys.insert(verified.state.epoch, key);
        }
        cached.states.insert(state.version, verified);
        self.remember_project(credentials, project, cached).await?;
        Ok(())
    }

    pub(super) async fn next_project_state(
        &self,
        credentials: &Credentials,
        project: Uuid,
        cached: &CachedProject,
        add: Option<&str>,
        remove: Option<&str>,
        lookups: &mut Lookups,
    ) -> Result<Option<Value>> {
        let previous = cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1;
        let prior_key = cached
            .keys
            .get(&previous.state.epoch)
            .ok_or(Error::ProjectKeysPending)?;
        let created = identity::now_ms().max(previous.state.created_at_ms);
        let mut standing = self
            .project_standing(credentials, previous, created, lookups)
            .await?;
        let mut returned = false;
        if previous.state.owner_user_id == credentials.user_id {
            for user in standing.replaced.clone() {
                if remove == Some(user.as_str()) {
                    continue;
                }
                match self.trusted_member(credentials, &user).await {
                    Ok((bundle, identity)) => {
                        standing.identities.insert(user.clone(), identity);
                        standing.members.insert(user.clone(), bundle);
                        standing.replaced.remove(&user);
                        returned = true;
                    }
                    Err(error) if error.unanswered() => return Err(error),
                    Err(error) => {
                        tracing::info!(%error, "a project member with a new identity waits for the trust of the owner");
                    }
                }
            }
        }
        if let Some(user) = add {
            let (bundle, identity) = self.trusted_member(credentials, user).await?;
            standing.identities.insert(user.to_owned(), identity);
            standing.members.insert(user.to_owned(), bundle);
        }
        if let Some(user) = remove {
            standing.identities.remove(user);
            standing.members.remove(user);
        }
        let recipients = self
            .project_recipients(credentials, project, Some(previous), &standing, lookups)
            .await?;
        let old = previous
            .state
            .recipients
            .iter()
            .map(|r| (&r.user_id, &r.device_id))
            .collect::<BTreeSet<_>>();
        let new = recipients
            .iter()
            .map(|r| (&r.user_id, &r.device_id))
            .collect::<BTreeSet<_>>();
        let rotate = cached.key_maker_left();
        if add.is_none() && remove.is_none() && !returned && !rotate && old == new {
            return Ok(None);
        }
        let mut state = previous.state.clone();
        state.version += 1;
        state.previous_hash.clone_from(&previous.hash);
        state.author_id.clone_from(&credentials.user_id);
        state.device_id.clone_from(&credentials.keys.device_id);
        state.created_at_ms = created;
        state.members = standing.members;
        let key = if remove.is_some() || returned || rotate || old.difference(&new).next().is_some()
        {
            state.epoch += 1;
            let key = project_crypto::secret()?;
            state.previous_key = Some(project_crypto::seal_previous(
                project,
                state.epoch,
                &key,
                prior_key,
            )?);
            key
        } else {
            prior_key.clone()
        };
        Self::wrap_project_state(credentials, &mut state, &recipients, &key).map(Some)
    }

    pub(super) async fn recover_owner_project_state(
        &self,
        credentials: &Credentials,
        cached: &CachedProject,
        lookups: &mut Lookups,
    ) -> Result<Option<Value>> {
        let previous = cached
            .states
            .last_key_value()
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
            .1;
        if previous.state.owner_user_id != credentials.user_id || previous.state.members.len() != 1
        {
            return Ok(None);
        }
        let created = identity::now_ms().max(previous.state.created_at_ms);
        let standing = self
            .project_standing(credentials, previous, created, lookups)
            .await?;
        let recipients = self
            .project_recipients(
                credentials,
                previous.state.project_id,
                Some(previous),
                &standing,
                lookups,
            )
            .await?;
        if recipients.is_empty() || !previous.state.can_start_fresh(&standing.identities) {
            return Ok(None);
        }
        let mut state = previous.state.clone();
        state.version += 1;
        state.epoch += 1;
        state.previous_hash.clone_from(&previous.hash);
        state.author_id.clone_from(&credentials.user_id);
        state.device_id.clone_from(&credentials.keys.device_id);
        state.created_at_ms = created;
        state.members = standing.members;
        state.previous_key = None;
        let key = project_crypto::secret()?;
        Self::wrap_project_state(credentials, &mut state, &recipients, &key).map(Some)
    }

    pub(in super::super) async fn refresh_project_keys(
        &self,
        credentials: &Credentials,
        project: Uuid,
        force: bool,
        lookups: &mut Lookups,
    ) -> Result<()> {
        if !force && self.members_checked(credentials, project).await {
            self.ensure_project_keys(credentials, project, None).await?;
            if !self.inner.projects.lock().await.key_maker_left(project) {
                return Ok(());
            }
        }
        let mut attempts = 0;
        loop {
            let cached = self.project_keys(credentials, project).await?;
            let current = &cached
                .states
                .last_key_value()
                .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?
                .1
                .state;
            if !current.members.contains_key(&credentials.user_id) {
                return Ok(());
            }
            let body = if cached.keys.contains_key(&current.epoch) {
                self.next_project_state(credentials, project, &cached, None, None, lookups)
                    .await?
            } else {
                self.recover_owner_project_state(credentials, &cached, lookups)
                    .await?
            };
            let Some(body) = body else {
                if cached.keys.contains_key(&current.epoch) {
                    self.mark_members_checked(credentials, project).await;
                }
                return Ok(());
            };
            let stored = self
                .inner
                .http
                .device::<Value>(
                    Method::PUT,
                    &format!("api/projects/{project}/keys"),
                    credentials,
                    Some(body),
                )
                .await;
            attempts += 1;
            match stored {
                // The server knows newer keys or devices than this device looked up.
                Err(Error::Backend { status: 409, .. }) if attempts < 3 => {
                    *lookups = Lookups::default();
                }
                Err(error) => return Err(error),
                Ok(_) => {
                    self.project_keys(credentials, project).await?;
                    self.mark_members_checked(credentials, project).await;
                    return Ok(());
                }
            }
        }
    }

    async fn members_checked(&self, credentials: &Credentials, project: Uuid) -> bool {
        let cache = self.inner.projects.lock().await;
        cache.current(credentials).is_ok()
            && cache
                .projects
                .get(&project)
                .and_then(|cached| cached.members_checked)
                .is_some_and(|checked| checked.elapsed() < MEMBER_CHECK)
    }

    async fn mark_members_checked(&self, credentials: &Credentials, project: Uuid) {
        let mut cache = self.inner.projects.lock().await;
        if cache.current(credentials).is_ok()
            && let Some(cached) = cache.projects.get_mut(&project)
        {
            cached.members_checked = Some(tokio::time::Instant::now());
        }
    }

    pub(super) async fn ensure_project_keys(
        &self,
        credentials: &Credentials,
        project: Uuid,
        version: Option<u64>,
    ) -> Result<()> {
        {
            let cache = self.inner.projects.lock().await;
            if cache.current(credentials).is_ok()
                && let Some(cached) = cache.projects.get(&project)
                && let Some((&latest, _)) = cached.states.last_key_value()
                && version.is_none_or(|version| latest >= version)
            {
                return Ok(());
            }
        }
        self.project_keys(credentials, project).await.map(|_| ())
    }

    pub(in super::super) async fn project_history(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<String> {
        self.project_keys(credentials, project)
            .await?
            .states
            .last_key_value()
            .map(|(_, newest)| newest.hash.clone())
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))
    }

    #[cfg(feature = "host")]
    pub(in super::super) async fn project_holds(
        &self,
        credentials: &Credentials,
        project: Uuid,
        hash: &str,
    ) -> Result<bool> {
        Ok(self
            .project_keys(credentials, project)
            .await?
            .states
            .values()
            .any(|state| state.hash == hash))
    }

    pub(in super::super) async fn drop_recovery_project_key(&self, credentials: &Credentials) {
        if credentials.enrolled
            && credentials.keys.recovery().is_some()
            && let Err(error) = self.keep_recovery_project_key(credentials, None).await
        {
            tracing::debug!(%error, "the recovery project key stays until the next project refresh");
        }
    }
}
