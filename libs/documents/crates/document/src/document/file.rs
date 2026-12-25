use super::{Document, External, send_to};
use crate::{
    contract::{Rev, ToClient},
    format::Format,
    live::{Effect, Live as _},
};

const MOST_SAVED_STATES: usize = 32;

impl<F: Format> Document<F> {
    pub(super) fn file_changed(&mut self, file: &[u8], writer: &str) -> Vec<Effect> {
        let mut assets = self.assets.clone();
        let Ok(mut new) = F::read(file, &mut assets) else {
            return Vec::new();
        };
        let Some((saved, changes)) = self.nearest_changes(&mut new) else {
            return Vec::new();
        };
        if changes.is_empty() {
            // Replacing the disk with an older save leaves no edit to broadcast,
            // but that copy no longer contains the current revision.
            let was_saved = std::mem::replace(&mut self.saved_rev, saved) == self.rev;
            if was_saved && saved < self.rev {
                return vec![Effect::FileTaken, Effect::Unsaved];
            }
            return vec![Effect::FileTaken];
        }
        let mut staged = (changes.len() > 1).then(|| self.model.clone());
        let model = staged.as_mut().unwrap_or(&mut self.model);
        let Ok(accepted) = changes
            .into_iter()
            .map(|change| F::apply(model, change, &[], &mut assets))
            .collect::<Result<Vec<_>, _>>()
        else {
            return Vec::new();
        };
        if let Some(model) = staged {
            self.model = model;
        }
        let mut effects = vec![Effect::FileTaken];
        let last = accepted.len() - 1;
        for (index, change) in accepted.into_iter().enumerate() {
            effects.extend(self.ordered(
                change,
                writer.to_owned(),
                format!("file:{writer}"),
                0,
                Some(saved),
                (index == last).then_some(file),
            ));
        }
        self.assets = assets;
        self.saved_rev = saved;
        self.external = Some(External { saved, model: new });
        effects
    }

    fn nearest_changes(&mut self, new: &mut F::Model) -> Option<(Rev, Vec<F::Change>)> {
        let mut assets = self.assets.clone();
        let mut state = F::read(&self.original, &mut assets).ok()?;
        F::match_ids(&mut state, &self.original_ids);
        let mut applied = self.first_rev;
        let mut distance = usize::MAX;
        let mut nearest = None;
        let mut log = self.log.iter();
        for &saved in &self.saved_states {
            while applied < saved {
                let ordered = log.next()?;
                F::apply(&mut state, ordered.change.clone(), &[], &mut assets).ok()?;
                applied = ordered.rev;
            }
            let since = log.as_slice();
            let has_local = since.iter().any(|ordered| !ordered.from_file());
            let base = if !has_local {
                &self.model
            } else if let Some(ext) = self.external.as_mut().filter(|ext| ext.saved == saved) {
                F::match_ids(&mut ext.model, &F::file_ids(&state));
                &ext.model
            } else {
                &state
            };
            F::match_ids(new, &F::file_ids(base));
            let changes = F::compare(base, new);
            let cost = F::distance(&changes);
            if cost > distance {
                continue;
            }
            // Saved revisions are oldest first. A conflict in the closest
            // version must not make us apply a diff from a less likely base.
            nearest = (!has_local || F::can_merge(base, &self.model, new, &changes, since))
                .then_some((saved, changes));
            distance = cost;
        }
        nearest
    }

    pub(super) fn remember_save(&mut self, rev: Rev) {
        self.saved_rev = rev;
        if self.saved_states.last() != Some(&rev) {
            self.saved_states.push(rev);
        }
        if self.saved_states.len() > MOST_SAVED_STATES {
            self.saved_states.remove(1);
        }
    }

    pub(super) fn saved(&mut self, rev: Rev) -> Vec<Effect> {
        self.remember_save(rev);
        self.waits = false;
        let saved = ToClient::Saved { rev, waits: false };
        vec![send_to(self.joined_pipes().collect(), &saved)]
    }

    pub(super) fn save_waits(&mut self) -> Vec<Effect> {
        if self.waits {
            return Vec::new();
        }
        self.waits = true;
        vec![send_to(
            self.joined_pipes().collect(),
            &self.waiting_to_save(),
        )]
    }

    pub(super) fn waiting_to_save(&self) -> ToClient {
        ToClient::Saved {
            rev: self.saved_rev,
            waits: true,
        }
    }

    pub(super) fn rebased(&mut self, file: Vec<u8>, epoch: u64) -> Vec<Effect> {
        if let Some(hash) = F::base_asset(&self.model) {
            self.assets.retain_only(&hash);
        }
        self.original = file;
        self.original_ids = self.file_ids();
        self.external = None;
        self.first_rev = self.rev;
        self.log.clear();
        self.saved_states = vec![self.rev];
        self.saved_rev = self.rev;
        self.epoch = epoch;
        Vec::new()
    }
}
