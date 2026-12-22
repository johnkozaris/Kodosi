//! The encrypted items of a project: read, shown, written and refreshed.

use super::*;

impl BackendClient {
    pub(super) fn project_payload(
        cached: &CachedProject,
        project: Uuid,
        item: &Item,
    ) -> Result<Payload> {
        Self::read_project_payload(cached, project, item, crate::protocol::PROJECT_ITEM_BYTES)
    }

    pub(super) fn verify_project_content<'a>(
        cached: &'a CachedProject,
        project: Uuid,
        item: &Item,
        limit: usize,
    ) -> Result<(&'a VerifiedState, project_crypto::Content, usize)> {
        let bytes = identity::pins::decode(&item.body, limit)?;
        let content: project_crypto::Content = serde_json::from_slice(&bytes)?;
        if content.project_id != project
            || content.id != item.id
            || content.kind != item.kind
            || content.version != item.version
            || content.key_version != item.key_version
            || content.author_id != item.user_id
            || content.device_id != item.device_id
        {
            return Err(invalid("Project content has inconsistent identity."));
        }
        let state = cached
            .states
            .get(&content.key_version)
            .ok_or_else(|| invalid("Project content keys are missing."))?;
        if state.state.epoch != content.epoch {
            return Err(invalid("Project content refers to another key."));
        }
        let author = state
            .identities
            .get(&content.author_id)
            .and_then(|identity| identity.devices.get(&content.device_id))
            .ok_or_else(|| invalid("The project content author is unavailable."))?;
        project_crypto::verify_signature(
            project_crypto::CONTENT_DOMAIN,
            &bytes,
            &item.signature,
            &author.sig_public_key,
        )?;
        Ok((state, content, bytes.len()))
    }

    pub(super) fn read_project_payload(
        cached: &CachedProject,
        project: Uuid,
        item: &Item,
        limit: usize,
    ) -> Result<Payload> {
        let (_, content, len) = Self::verify_project_content(cached, project, item, limit)?;
        let key = cached
            .keys
            .get(&content.epoch)
            .ok_or(Error::ProjectKeysPending)?;
        Ok(serde_json::from_slice(&content.decrypt(key, len)?)?)
    }

    pub(super) async fn read_page(
        &self,
        credentials: &Credentials,
        project: Uuid,
        query: &str,
    ) -> Result<ContentPage> {
        let page: ContentPage = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/projects/{project}/content?{query}"),
                credentials,
                None,
            )
            .await?;
        self.ensure_project_keys(credentials, project, Some(page.key_version))
            .await?;
        Ok(page)
    }

    async fn load_kind(
        &self,
        credentials: &Credentials,
        project: Uuid,
        kind: &str,
    ) -> Result<Vec<ContentPage>> {
        let mut pages = Vec::new();
        let mut after = 0;
        loop {
            let query = if kind == "message" {
                format!("kind=message&limit={SHOWN_MESSAGES}&before={}", i64::MAX)
            } else {
                format!("kind={kind}&limit={PAGE_LIMIT}&after={after}")
            };
            let page = self.read_page(credentials, project, &query).await?;
            let has_more = page.has_more;
            let next = page.items.last().map_or(after, |item| item.sequence);
            pages.push(page);
            if kind == "message" || !has_more {
                break;
            }
            if next <= after {
                return Err(invalid("Project history did not advance."));
            }
            after = next;
        }
        Ok(pages)
    }

    pub(super) async fn load_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        replacing: Option<u64>,
    ) -> Result<bool> {
        let (messages, tasks, repositories) = tokio::try_join!(
            self.load_kind(credentials, project, "message"),
            self.load_kind(credentials, project, "task"),
            self.load_kind(credentials, project, "repository"),
        )?;
        self.inner.projects.lock().await.install_pages(
            credentials,
            project,
            replacing,
            [(true, messages), (false, tasks), (false, repositories)],
        )
    }

    pub(super) async fn sync_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
    ) -> Result<bool> {
        self.ensure_project_keys(credentials, project, None).await?;
        let mut changed = false;
        loop {
            let known = self
                .inner
                .projects
                .lock()
                .await
                .sequence(credentials, project)?;
            let Some(after) = known else {
                if self.load_project(credentials, project, None).await? {
                    return Ok(true);
                }
                continue;
            };
            if !changed && wanted.is_some_and(|wanted| after >= wanted) {
                return Ok(false);
            }
            let page = self
                .read_page(
                    credentials,
                    project,
                    &format!("limit={PAGE_LIMIT}&after={after}"),
                )
                .await?;
            if page.sequence < after {
                if self.load_project(credentials, project, Some(after)).await? {
                    return Ok(true);
                }
                continue;
            }
            let next = page.read_through(after)?;
            let mut cache = self.inner.projects.lock().await;
            if cache.sequence(credentials, project)? != known {
                continue;
            }
            let cleared = cache.merge(credentials, project, &page, next)?;
            changed |= cleared || !page.items.is_empty();
            if !page.has_more {
                return Ok(changed);
            }
        }
    }

    pub(super) async fn show_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<Snapshot> {
        self.inner.projects.lock().await.show(credentials, project)
    }

    pub(super) async fn project_view(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<Snapshot> {
        self.inner.projects.lock().await.view(credentials, project)
    }

    pub(super) async fn older_messages(
        &self,
        credentials: &Credentials,
        project: Uuid,
        before: u64,
    ) -> Result<Snapshot> {
        let query = format!("kind=message&limit={SHOWN_MESSAGES}&before={before}");
        for _ in 0..2 {
            let page = self.read_page(credentials, project, &query).await?;
            let mut cache = self.inner.projects.lock().await;
            cache.current(credentials)?;
            let current = cache.contents.get(&project).ok_or(Error::Stale)?;
            // A deletion can arrive before we know which messages this reader
            // will see. Re-read once if the page predates that deletion.
            if page.sequence < current.last_deletion {
                continue;
            }
            let cleared = current.cleared_position.max(page.cleared_position);
            let mut older = Content::default();
            cache.decrypt(credentials, project, &mut older, &page.items)?;
            older.clear(cleared);
            cache.remember_older(project, &older);
            let mut view = cache.view(credentials, project)?;
            view.cleared_position = cleared;
            view.has_older = page.has_more && !older.messages.is_empty();
            view.history_trimmed |= page.history_trimmed;
            view.messages = older.messages.into_values().collect();
            return Ok(view);
        }
        Err(Error::Busy)
    }

    pub(in super::super) fn listed_projects(catalog: &Value) -> Result<(BTreeSet<Uuid>, bool)> {
        let mut listed = BTreeSet::new();
        for project in catalog["projects"].as_array().into_iter().flatten() {
            listed.insert(wire::id(project, "id")?);
        }
        Ok((listed, catalog["projectsTruncated"] != true))
    }

    pub(in super::super) async fn forget_project(&self, credentials: &Credentials, project: Uuid) {
        let mut cache = self.inner.projects.lock().await;
        if cache.current(credentials).is_err() {
            return;
        }
        cache.projects.remove(&project);
        cache.contents.remove(&project);
        cache
            .hidden
            .retain(|kind, kept| *kind == Hidden::Speech || *kept != project);
    }

    pub(super) async fn forget_hidden_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<()> {
        let mut cache = self.inner.projects.lock().await;
        cache.current(credentials)?;
        cache.projects.remove(&project);
        cache.contents.remove(&project);
        cache.hidden.retain(|_, kept| *kept != project);
        Ok(())
    }

    pub(in super::super) async fn refresh_project(
        &self,
        credentials: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
        force: bool,
        lookups: &mut Lookups,
    ) -> Result<Option<NetworkEvent>> {
        let hidden = self.inner.projects.lock().await.hides(project).or_else(|| {
            (self
                .pinned_hidden(credentials, Hidden::Speech)
                .ok()
                .flatten()
                == Some(project))
            .then_some(Hidden::Speech)
        });
        if let Some(hidden) = hidden {
            return self
                .refresh_hidden(credentials, project, hidden, wanted, force, lookups)
                .await;
        }
        let refreshed = async {
            self.refresh_project_keys(credentials, project, force, lookups)
                .await?;
            self.sync_project(credentials, project, wanted).await
        }
        .await;
        match refreshed {
            Ok(changed) if changed || force => Ok(Some(
                json!({"type":"project.snapshot","content":self.show_project(credentials, project).await?}).into(),
            )),
            Ok(_) => Ok(None),
            Err(Error::Backend {
                status: 403 | 404, ..
            }) => {
                self.forget_project(credentials, project).await;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) async fn project_write(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: Uuid,
        kind: &str,
        expected: u64,
        payload: &Payload,
    ) -> Result<u64> {
        self.ensure_project_keys(credentials, project, None).await?;
        let mut key = self.writing_key(credentials, project).await?;
        let mut written = self
            .put_project_item(credentials, project, id, kind, expected, payload, &key)
            .await;
        if matches!(written, Err(Error::Backend { status: 409, .. })) {
            self.project_keys(credentials, project).await?;
            let newer = self.writing_key(credentials, project).await?;
            if newer.0 > key.0 {
                key = newer;
                written = self
                    .put_project_item(credentials, project, id, kind, expected, payload, &key)
                    .await;
            }
        }
        let item = written?;
        self.inner
            .projects
            .lock()
            .await
            .absorb(credentials, project, &item);
        Ok(item.sequence)
    }

    pub(super) async fn writing_key(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<(u64, u64, Secret)> {
        if self.inner.projects.lock().await.key_maker_left(project) {
            self.refresh_project_keys(credentials, project, true, &mut Lookups::default())
                .await?;
        }
        self.inner
            .projects
            .lock()
            .await
            .writing_key(credentials, project)
    }

    async fn put_project_item(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: Uuid,
        kind: &str,
        expected: u64,
        payload: &Payload,
        (version, epoch, key): &(u64, u64, Secret),
    ) -> Result<Item> {
        let mut content = project_crypto::Content {
            project_id: project,
            id,
            kind: kind.into(),
            version: expected + 1,
            key_version: *version,
            epoch: *epoch,
            author_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            nonce: String::new(),
            ciphertext: String::new(),
        };
        if matches!(payload, Payload::Speech { .. }) {
            self.inner
                .projects
                .lock()
                .await
                .check_speech(credentials, project)?;
        }
        content.encrypt(key, &Zeroizing::new(serde_json::to_vec(payload)?))?;
        let (body, signature) =
            project_crypto::sign(project_crypto::CONTENT_DOMAIN, &credentials.keys, &content)?;
        let mut request =
            json!({"expectedVersion": expected, "deviceId": credentials.keys.device_id});
        request["body"] = Value::String(body);
        request["signature"] = Value::String(signature);
        self.inner
            .http
            .device(
                Method::PUT,
                &format!("api/projects/{project}/content/{id}"),
                credentials,
                Some(request),
            )
            .await
    }

    pub(in super::super) async fn projects_to_refresh(
        &self,
        listed: BTreeSet<Uuid>,
        scope: Option<&BTreeSet<Uuid>>,
    ) -> BTreeSet<Uuid> {
        let mut projects = listed;
        {
            let cache = self.inner.projects.lock().await;
            projects.extend(cache.projects.keys().copied());
            projects.extend(cache.hidden.values().copied());
        }
        if let Some(scope) = scope {
            projects.retain(|project| scope.contains(project));
        }
        projects
    }
}
