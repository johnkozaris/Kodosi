use std::borrow::Cow;

use super::{Document, External, send_to};
use crate::{
    contract::{Rev, ToClient},
    format::Format,
    live::{Effect, Live as _},
};

const MOST_SAVED_STATES: usize = 32;
/// Who makes the changes that follow from a save.
const ITSELF: &str = "document";

impl<F: Format> Document<F> {
    pub(super) fn file_changed(&mut self, file: &[u8], writer: &str, whole: bool) -> Vec<Effect> {
        let mut assets = self.assets.clone();
        // The program can be in the middle of its write.
        let Ok(mut new) = F::read(file, &mut assets) else {
            return Vec::new();
        };
        let merged = if whole {
            None
        } else {
            self.nearest_changes(&mut new)
        };
        let merged = merged.or_else(|| {
            F::match_ids(&mut new, &F::file_ids(&self.model));
            let changes = F::compare(&self.model, &new);
            (whole || changes.is_empty()).then_some((self.rev, changes))
        });
        let Some((saved, changes)) = merged else {
            return self.ask();
        };
        if changes.is_empty() {
            let mut effects = self.taken();
            let before = std::mem::replace(&mut self.saved_rev, saved);
            if before < saved && saved == self.rev {
                effects.extend(self.saved(saved));
            } else if before == self.rev && saved < self.rev {
                // Replacing the disk with an older save leaves no edit to broadcast,
                // but that copy no longer contains the current revision.
                effects.push(Effect::Unsaved);
            }
            return effects;
        }
        let mut staged = (changes.len() > 1).then(|| self.model.clone());
        let model = staged.as_mut().unwrap_or(&mut self.model);
        let Ok(accepted) = changes
            .into_iter()
            .map(|change| F::apply(model, change, &[], &mut assets))
            .collect::<Result<Vec<_>, _>>()
        else {
            return self.ask();
        };
        if let Some(model) = staged {
            self.model = model;
        }
        let mut effects = self.taken();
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

    /// The write goes in, so nobody has to choose any more.
    fn taken(&mut self) -> Vec<Effect> {
        self.follow_up = None;
        let mut effects = vec![Effect::FileTaken];
        if std::mem::take(&mut self.asks) {
            effects.push(self.tell(&self.waiting_to_save()));
        }
        effects
    }

    /// The write does not go together with what was changed here, so someone has to choose.
    fn ask(&mut self) -> Vec<Effect> {
        if self.asks {
            return Vec::new();
        }
        (self.waits, self.asks) = (true, true);
        vec![self.tell(&self.waiting_to_save())]
    }

    fn tell(&self, message: &ToClient) -> Effect {
        send_to(self.joined_pipes().collect(), message)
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
            // Who read the file before a save does not know what followed from that.
            let is_known = since.iter().all(|ordered| ordered.client != ITSELF);
            // Saved revisions are oldest first. A conflict in the closest
            // version must not make us apply a diff from a less likely base.
            nearest = (!has_local
                || (is_known && F::can_merge(base, &self.model, new, &changes, since)))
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
        let follow_up = self.follow_up.take();
        let follow_up = follow_up
            .and_then(|change| F::apply(&mut self.model, change, &[], &mut self.assets).ok());
        let (mut effects, rev) = match follow_up {
            Some(change) => {
                let (author, client) = ("The document".to_owned(), ITSELF.to_owned());
                let mut effects = self.ordered(change, author, client, 0, None, None);
                // The file has it already.
                effects.retain(|effect| *effect != Effect::Unsaved);
                (effects, self.rev)
            }
            None => (Vec::new(), rev),
        };
        self.remember_save(rev);
        (self.waits, self.asks) = (false, false);
        effects.push(self.tell(&ToClient::Saved {
            rev,
            waits: false,
            asks: false,
        }));
        effects
    }

    pub(super) fn save_waits(&mut self) -> Vec<Effect> {
        if self.waits {
            return Vec::new();
        }
        self.waits = true;
        vec![self.tell(&self.waiting_to_save())]
    }

    pub(super) fn waiting_to_save(&self) -> ToClient {
        ToClient::Saved {
            rev: self.saved_rev,
            waits: true,
            asks: self.asks,
        }
    }

    pub(super) fn rebased(&mut self, file: Vec<u8>, epoch: u64) -> Vec<Effect> {
        if let Some(hash) = F::base_asset(&self.model) {
            self.assets.retain_only(&hash);
        }
        // The new journal does not know what changed before it.
        if let Cow::Owned(model) = self.with_results() {
            self.model = model;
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
