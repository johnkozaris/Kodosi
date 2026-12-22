//! What this device holds of each project.

use super::*;

impl ContentPage {
    pub(super) fn read_through(&self, after: u64) -> Result<u64> {
        let last = self.items.last().map(|item| item.sequence);
        if self.has_more {
            last.filter(|last| *last > after)
                .ok_or_else(|| invalid("Project history did not advance."))
        } else {
            Ok(last.unwrap_or(after).max(self.sequence))
        }
    }
}

impl CachedProject {
    pub(super) fn key_maker_left(&self) -> bool {
        let Some((_, current)) = self.states.last_key_value() else {
            return false;
        };
        self.states
            .values()
            .find(|state| state.state.epoch == current.state.epoch)
            .is_some_and(|opener| !current.state.members.contains_key(&opener.state.author_id))
    }
}

impl ProjectCache {
    pub(super) fn for_device(credentials: &Credentials) -> Self {
        Self {
            generation: credentials.generation,
            registered: Some(credentials.keys.device_id.clone()),
            ..Self::default()
        }
    }

    pub(super) fn current(&self, credentials: &Credentials) -> Result<()> {
        (self.generation == credentials.generation
            && self.registered.as_ref() == Some(&credentials.keys.device_id))
        .ok_or(Error::Stale)
    }

    pub(super) fn sequence(&self, credentials: &Credentials, project: Uuid) -> Result<Option<u64>> {
        self.current(credentials)?;
        Ok(self.contents.get(&project).map(|content| content.sequence))
    }

    pub(super) fn decrypt(
        &self,
        credentials: &Credentials,
        project: Uuid,
        content: &mut Content,
        items: &[Item],
    ) -> Result<()> {
        self.current(credentials)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        items
            .iter()
            .try_for_each(|item| content.take(cached, project, item, &credentials.user_id))
    }

    pub(super) fn install_pages(
        &mut self,
        credentials: &Credentials,
        project: Uuid,
        replacing: Option<u64>,
        pages: [(bool, Vec<ContentPage>); 3],
    ) -> Result<bool> {
        if self.sequence(credentials, project)? != replacing {
            return Ok(false);
        }
        let mut content = Content::default();
        let mut first = None;
        for (is_message, pages) in pages {
            for page in pages {
                first = Some(first.map_or(page.sequence, |seen: u64| seen.min(page.sequence)));
                content.history_trimmed |= page.history_trimmed;
                content.clear(page.cleared_position);
                self.decrypt(credentials, project, &mut content, &page.items)?;
                if is_message {
                    content.has_older = page.has_more;
                }
            }
        }
        content.sequence = first.unwrap_or_default();
        self.contents.insert(project, content);
        Ok(true)
    }

    pub(super) fn merge(
        &mut self,
        credentials: &Credentials,
        project: Uuid,
        page: &ContentPage,
        sequence: u64,
    ) -> Result<bool> {
        self.current(credentials)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        let content = self.contents.get_mut(&project).ok_or(Error::Stale)?;
        let cleared = content.clear(page.cleared_position);
        for item in &page.items {
            content.take(cached, project, item, &credentials.user_id)?;
        }
        content.sequence = content.sequence.max(sequence);
        content.history_trimmed |= page.history_trimmed;
        content.trim();
        Ok(cleared)
    }

    pub(super) fn absorb(&mut self, credentials: &Credentials, project: Uuid, item: &Item) {
        if self.current(credentials).is_ok()
            && let (Some(cached), Some(content)) =
                (self.projects.get(&project), self.contents.get_mut(&project))
            && item.sequence == content.sequence + 1
            && content
                .take(cached, project, item, &credentials.user_id)
                .is_ok()
        {
            content.sequence = item.sequence;
        }
    }

    pub(super) fn show(&mut self, credentials: &Credentials, project: Uuid) -> Result<Snapshot> {
        self.current(credentials)?;
        Ok(self
            .contents
            .get_mut(&project)
            .ok_or_else(|| Error::Text(text!("The project is not loaded.")))?
            .show(project))
    }

    pub(super) fn view(&self, credentials: &Credentials, project: Uuid) -> Result<Snapshot> {
        self.current(credentials)?;
        let content = self
            .contents
            .get(&project)
            .ok_or_else(|| Error::Text(text!("The project is not loaded.")))?;
        Ok(content.view(project, Vec::new(), Vec::new(), content.has_older))
    }

    pub(super) fn message(
        &self,
        credentials: &Credentials,
        project: Uuid,
        id: &str,
    ) -> Result<Option<projects::Message>> {
        self.current(credentials)?;
        Ok(self.contents.get(&project).and_then(|content| {
            content
                .messages
                .values()
                .find(|message| message.id == id)
                .cloned()
        }))
    }

    pub(super) fn remember_older(&mut self, project: Uuid, older: &Content) {
        if let Some(content) = self.contents.get_mut(&project) {
            for message in older.messages.values() {
                content.remember_shown(message);
            }
        }
    }

    pub(super) fn key_maker_left(&self, project: Uuid) -> bool {
        self.projects
            .get(&project)
            .is_some_and(CachedProject::key_maker_left)
    }

    pub(super) fn writing_key(
        &self,
        credentials: &Credentials,
        project: Uuid,
    ) -> Result<(u64, u64, Secret)> {
        self.current(credentials)?;
        self.projects
            .get(&project)
            .filter(|cached| !cached.key_maker_left())
            .and_then(|cached| {
                let (_, state) = cached.states.last_key_value()?;
                let key = cached.keys.get(&state.state.epoch)?.clone();
                Some((state.state.version, state.state.epoch, key))
            })
            .ok_or(Error::ProjectKeysPending)
    }
}

impl Content {
    fn take(
        &mut self,
        cached: &CachedProject,
        project: Uuid,
        item: &Item,
        own: &str,
    ) -> Result<()> {
        let message = |author_name, agent, terminal_id, text, deleted| projects::Message {
            id: item.id.to_string(),
            position: item.position,
            author_id: item.user_id.clone(),
            author_name,
            agent,
            terminal_id,
            text,
            deleted,
            created_at: item.created_at.clone(),
        };
        match BackendClient::project_payload(cached, project, item)? {
            Payload::Message {
                text,
                author_name,
                agent,
                terminal_id,
            } if item.kind == "message" => {
                self.keep(message(author_name, agent, terminal_id, text, false));
            }
            Payload::DeletedMessage { agent } if item.kind == "message" => {
                self.last_deletion = self.last_deletion.max(item.sequence);
                self.keep(message(String::new(), agent, None, String::new(), true));
            }
            Payload::Task { mut task } if item.kind == "task" => {
                task.id = item.id.to_string();
                task.version = item.version;
                if self
                    .tasks
                    .get(&task.id)
                    .is_none_or(|known| known.version <= task.version)
                {
                    self.tasks.insert(task.id.clone(), task);
                }
            }
            Payload::Repository { mut repository } if item.kind == "repository" => {
                repository.id = item.id.to_string();
                if projects::providers::linkable(&repository, item.user_id == own) {
                    self.repositories.insert(repository.id.clone(), repository);
                } else {
                    tracing::warn!(item = %item.id, "a project repository names another address than its own, so Kodosi leaves it out");
                }
            }
            Payload::Dosi { .. }
            | Payload::DosiInstructions { .. }
            | Payload::DosiMemory { .. }
            | Payload::Speech { .. }
            | Payload::Note { .. } => {}
            _ => return Err(invalid("Project content has a different type.")),
        }
        Ok(())
    }

    pub(super) fn keep(&mut self, message: projects::Message) {
        let position = message.position;
        if position <= self.cleared_position {
            return;
        }
        let same = |id: &str, author: &str| id == message.id && author == message.author_id;
        if let Some(kept) = self.messages.get(&position) {
            if message.deleted && same(&kept.id, &kept.author_id) {
                if position <= self.shown {
                    self.replacements.insert(position, message.clone());
                }
                self.messages.insert(position, message);
            }
            return;
        }
        if !self.has_older
            || self
                .messages
                .first_key_value()
                .is_none_or(|(&oldest, _)| position >= oldest)
        {
            self.messages.insert(position, message);
        } else if message.deleted
            && self
                .shown_older
                .get(&position)
                .is_some_and(|(id, author)| same(id, author))
        {
            self.replacements.insert(position, message);
        }
    }

    fn remember_shown(&mut self, message: &projects::Message) {
        self.shown_older.insert(
            message.position,
            (message.id.clone(), message.author_id.clone()),
        );
        while self.shown_older.len() > KEPT_MESSAGES {
            self.shown_older.pop_first();
        }
    }

    pub(super) fn clear(&mut self, position: u64) -> bool {
        if position <= self.cleared_position {
            return false;
        }
        self.cleared_position = position;
        let after = position.saturating_add(1);
        let kept = self.messages.split_off(&after);
        if !self.messages.is_empty() {
            self.has_older = false;
        }
        self.messages = kept;
        self.replacements = self.replacements.split_off(&after);
        self.shown_older = self.shown_older.split_off(&after);
        true
    }

    pub(super) fn trim(&mut self) {
        while self.messages.len() > KEPT_MESSAGES
            && let Some((&oldest, _)) = self.messages.first_key_value()
            && oldest <= self.shown
        {
            if let Some(message) = self.messages.remove(&oldest) {
                self.remember_shown(&message);
            }
            self.has_older = true;
        }
    }

    fn view(
        &self,
        project: Uuid,
        messages: Vec<projects::Message>,
        replacements: Vec<projects::Message>,
        has_older: bool,
    ) -> Snapshot {
        Snapshot {
            project_id: project.to_string(),
            messages,
            replacements,
            cleared_position: self.cleared_position,
            tasks: self.tasks.values().cloned().collect(),
            repositories: self.repositories.values().cloned().collect(),
            sequence: self.sequence,
            has_older,
            history_trimmed: self.history_trimmed,
        }
    }

    pub(super) fn show(&mut self, project: Uuid) -> Snapshot {
        let newest = self
            .messages
            .keys()
            .rev()
            .nth(SHOWN_MESSAGES - 1)
            .copied()
            .unwrap_or_default();
        let floor = if self.shown == 0 {
            newest
        } else {
            newest.min(self.shown + 1)
        };
        let messages = self
            .messages
            .range(floor..)
            .map(|(_, message)| message.clone())
            .collect();
        let replacements = std::mem::take(&mut self.replacements)
            .into_iter()
            .filter(|(position, _)| *position < floor || !self.messages.contains_key(position))
            .map(|(_, message)| message)
            .collect();
        let has_older = self.has_older || self.messages.range(..floor).next().is_some();
        if let Some((&last, _)) = self.messages.last_key_value() {
            self.shown = self.shown.max(last);
        }
        self.view(project, messages, replacements, has_older)
    }
}
