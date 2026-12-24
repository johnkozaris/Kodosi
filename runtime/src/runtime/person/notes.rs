//! The notebook and the account that it belongs to, and the pictures of canvases that a note can
//! take.

use notes::{Answer, Artwork, ArtworkRequest, Reach, ToView};
use uuid::Uuid;

use crate::runtime::{Runtime, sessions::entry::reachable};
use crate::{
    EventBody,
    canvas::{CanvasAnswer, CanvasItem, CanvasKind, CanvasRequest},
    network::{Over, SavedSignIn},
};

const MOST_CHOICES: usize = 24;
const MOST_ARTWORK_BYTES: u64 = 160 * 1024;

struct Choice {
    artwork: Artwork,
    session: Uuid,
    item: CanvasItem,
}

impl Runtime {
    pub(in crate::runtime) fn notes_account(&mut self) {
        let before = self.notes.state();
        let (account, reach) = self.notes_signed();
        self.notes.follow(account, reach, &self.network);
        if self.notes.state() != before {
            self.emit(self.notes_state());
        }
    }

    /// The notes of an account that is deleted stay on this device.
    pub(in crate::runtime) fn notes_orphan(&mut self) {
        let Some(ended) = self.network.ended() else {
            return;
        };
        let user = ended.user.and_then(|user| Uuid::parse_str(&user).ok());
        if ended.over == Over::Deleted && self.notes.orphan(user) {
            self.emit(self.notes_state());
        }
    }

    fn notes_signed(&self) -> (Option<Uuid>, Reach) {
        let signed = self.network.identity().and_then(|identity| {
            Some((Uuid::parse_str(&identity.user_id).ok()?, identity.enrolled))
        });
        let reach = match signed {
            _ if self.network.needs_update() => Reach::Update,
            Some((_, false)) => Reach::Approval,
            Some(_) if self.online => Reach::Synced,
            Some(_) => Reach::Offline,
            None => match self.network.saved_sign_in() {
                SavedSignIn::Settled => Reach::SignIn,
                SavedSignIn::Waits(None) => Reach::Synced,
                SavedSignIn::Waits(Some(_)) => Reach::Offline,
            },
        };
        (signed.map(|(user, _)| user), reach)
    }

    pub(in crate::runtime) fn notes_state(&self) -> EventBody {
        EventBody::NotesState {
            notebook: self.notes.state(),
        }
    }

    pub(in crate::runtime) fn notes_send(&self, notebook: u64, frame: &str) {
        self.notes.frame(notebook, frame);
    }

    pub(in crate::runtime) fn notes_answer(&mut self, answer: Answer) {
        for frame in answer.frames {
            self.emit(EventBody::NotesFrame { frame });
        }
        if let Some(request) = answer.artwork {
            self.artwork(request);
        }
    }

    fn gallery(&self) -> Vec<Choice> {
        let mut choices = Vec::new();
        let canvases = self.dosi_canvases();
        for entry in self.session_entries().chain(canvases) {
            if !entry.is_owner || (!entry.dosi && entry.hidden) || !reachable(&entry) {
                continue;
            }
            let (Some(canvas), Ok(session)) = (&entry.canvas, Uuid::parse_str(&entry.id)) else {
                continue;
            };
            if self.canvas_target(session).is_err() {
                continue;
            }
            for item in &canvas.items {
                if item.kind != CanvasKind::Picture
                    || item.missing
                    || !(1..=MOST_ARTWORK_BYTES).contains(&item.bytes)
                {
                    continue;
                }
                let revision = format!(
                    "{session}:{}:{}:{}",
                    entry.incarnation_id, item.revision, item.key
                );
                choices.push(Choice {
                    artwork: Artwork {
                        id: crate::hex::sha256_hex(revision.as_bytes()),
                        name: item.name.clone(),
                        source: entry.name.clone(),
                    },
                    session,
                    item: item.clone(),
                });
            }
        }
        choices.sort_by_key(|choice| std::cmp::Reverse(choice.item.changed));
        choices.truncate(MOST_CHOICES);
        choices
    }

    fn artwork(&mut self, request: ArtworkRequest) {
        let choices = self.gallery();
        let Some(id) = &request.id else {
            self.notes_reply(&ToView::Gallery {
                to: request.view,
                request: request.request,
                items: choices.into_iter().map(|choice| choice.artwork).collect(),
            });
            return;
        };
        // Never turn a name from a note into a file read. Only the exact revision
        // still offered by the person's own canvas can cross into Notes.
        let Some(notebook) = self.notes.state() else {
            return;
        };
        let Some(choice) = choices.into_iter().find(|choice| choice.artwork.id == *id) else {
            return self.artwork_answer(request, None);
        };
        let Ok(target) = self.canvas_target(choice.session) else {
            return self.artwork_answer(request, None);
        };
        if self.job_capacity().is_err() {
            return self.artwork_answer(request, None);
        }
        let item = choice.item;
        let read = target.ask(CanvasRequest::Read {
            preview: false,
            key: item.key.clone(),
            revision: item.revision,
            offset: 0,
        });
        let read = async move {
            match read.await {
                Ok(CanvasAnswer::Part {
                    kind: CanvasKind::Picture,
                    key,
                    revision,
                    offset: 0,
                    total,
                    data,
                    ..
                }) if key == item.key
                    && revision == item.revision
                    && total == item.bytes
                    && data.len() as u64 == total.div_ceil(3) * 4 =>
                {
                    Some(data)
                }
                _ => None,
            }
        };
        self.spawn_for_person(read, move |runtime, data| {
            if runtime.notes.state() == Some(notebook) {
                runtime.artwork_answer(request, data);
            }
        });
    }

    fn artwork_answer(&mut self, request: ArtworkRequest, data: Option<String>) {
        let data = data.filter(|_| {
            self.gallery()
                .iter()
                .any(|choice| Some(&choice.artwork.id) == request.id.as_ref())
        });
        self.notes_reply(&ToView::Artwork {
            to: request.view,
            request: request.request,
            data,
        });
    }

    fn notes_reply(&mut self, reply: &ToView) {
        if let Ok(frame) = serde_json::to_string(reply) {
            self.emit(EventBody::NotesFrame { frame });
        }
    }
}
