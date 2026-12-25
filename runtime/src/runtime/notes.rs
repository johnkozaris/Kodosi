use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine as _;
use notes::{Answer, Artwork, ArtworkRequest, Reach, ToView};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Completion, Runtime, reachable};
use crate::canvas::{
    BASE64, CanvasAnswer, CanvasItem, CanvasKind, CanvasRequest, PART_BYTES, append_part,
};

const MOST_CHOICES: usize = 24;
const MOST_SVG_ARTWORK_BYTES: u64 = 160 * 1024;
const MOST_PICTURE_ARTWORK_BYTES: u64 = 4 * 1024 * 1024;
const VIEW_PART_BYTES: usize = 512 * 1024;
static ARTWORK_REPLY_ID: AtomicU32 = AtomicU32::new(1 << 30);

fn artwork_byte_limit(name: &str) -> u64 {
    if name.to_ascii_lowercase().ends_with(".svg") {
        MOST_SVG_ARTWORK_BYTES
    } else {
        MOST_PICTURE_ARTWORK_BYTES
    }
}

struct Choice {
    artwork: Artwork,
    session: Uuid,
    item: CanvasItem,
}

impl Runtime {
    pub(super) fn notes_account(&mut self) {
        let before = self.notes.state();
        let (account, reach) = self.notes_signed();
        self.notes.follow(account, reach, &self.network);
        if self.notes.state() != before {
            self.emit(self.notes_state());
        }
    }

    pub(super) fn notes_orphan(&mut self) {
        let deleted = self
            .network
            .deleted_account()
            .and_then(|account| Uuid::parse_str(&account).ok());
        if self.notes.orphan(deleted) {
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
            None => self
                .network
                .restoring_event()
                .map_or(Reach::SignIn, |restoring| {
                    if restoring["reason"].is_string() {
                        Reach::Offline
                    } else {
                        Reach::Synced
                    }
                }),
        };
        (signed.map(|(user, _)| user), reach)
    }

    pub(super) fn notes_state(&self) -> Value {
        self.notes.state().map_or_else(
            || json!({"type":"notes.state"}),
            |notebook| json!({"type":"notes.state","notebook":notebook}),
        )
    }

    pub(super) fn notes_send(&self, notebook: u64, frame: &str) {
        self.notes.frame(notebook, frame);
    }

    pub(super) fn notes_changed(&self, notice: &Value) {
        self.notes
            .project_changed(notice.get("sequence").and_then(Value::as_u64));
    }

    pub(super) fn notes_answer(&mut self, answer: Answer) {
        for frame in answer.frames {
            self.emit(json!({"type":"notes.frame","frame":frame}));
        }
        if let Some(request) = answer.artwork {
            self.artwork(request);
        }
    }

    fn gallery(&self) -> Vec<Choice> {
        let dosi = self.dosi_canvases();
        let mut choices = Vec::new();
        for entry in self.session_entries().chain(&dosi) {
            if !entry.is_owner || (!entry.dosi && entry.hidden) || !reachable(entry) {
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
                    || !(1..=artwork_byte_limit(&item.name)).contains(&item.bytes)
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
        self.spawn(async move {
            let total = item.bytes;
            let data = if total <= PART_BYTES as u64 {
                match target
                    .canvas(CanvasRequest::Read {
                        key: item.key.clone(),
                        revision: item.revision,
                        offset: 0,
                    })
                    .await
                {
                    Ok(CanvasAnswer::Part {
                        kind: CanvasKind::Picture,
                        key,
                        revision,
                        offset: 0,
                        total: part_total,
                        data,
                        ..
                    }) if key == item.key
                        && revision == item.revision
                        && part_total == total
                        && data.len() as u64 == total.div_ceil(3) * 4 =>
                    {
                        Some(data)
                    }
                    _ => None,
                }
            } else {
                let limit = total as usize;
                let mut bytes = Vec::with_capacity(limit);
                let mut failed = false;
                while bytes.len() < limit {
                    let expected_offset = bytes.len() as u64;
                    let Ok(CanvasAnswer::Part {
                        kind: CanvasKind::Picture,
                        key,
                        revision,
                        offset,
                        total: part_total,
                        data,
                        ..
                    }) = target
                        .canvas(CanvasRequest::Read {
                            key: item.key.clone(),
                            revision: item.revision,
                            offset: expected_offset,
                        })
                        .await
                    else {
                        failed = true;
                        break;
                    };
                    if key != item.key
                        || revision != item.revision
                        || offset != expected_offset
                        || part_total != total
                        || data.is_empty()
                    {
                        failed = true;
                        break;
                    }
                    let before = bytes.len();
                    if append_part(&data, &mut bytes, limit).is_err() || bytes.len() <= before {
                        failed = true;
                        break;
                    }
                }
                if !failed && bytes.len() == limit {
                    Some(BASE64.encode(&bytes))
                } else {
                    None
                }
            };
            Completion::NoteArtwork {
                notebook,
                request,
                data,
            }
        });
    }

    pub(super) fn artwork_answer(&self, request: ArtworkRequest, data: Option<String>) {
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

    fn notes_reply(&self, reply: &ToView) {
        let Ok(json) = serde_json::to_string(reply) else {
            return;
        };
        if json.len() <= VIEW_PART_BYTES {
            self.emit(json!({"type":"notes.frame","frame":json}));
            return;
        }
        let mut rest = json.as_str();
        let mut parts = Vec::new();
        while !rest.is_empty() {
            let cut = rest.floor_char_boundary(VIEW_PART_BYTES.min(rest.len()));
            let (part, tail) = rest.split_at(cut);
            parts.push(part);
            rest = tail;
        }
        let total = parts.len();
        let id = ARTWORK_REPLY_ID.fetch_add(1, Ordering::Relaxed);
        for (index, part) in parts.into_iter().enumerate() {
            if let Ok(frame) = serde_json::to_string(&ToView::Part {
                id,
                index,
                total,
                part: part.to_owned(),
            }) {
                self.emit(json!({"type":"notes.frame","frame":frame}));
            }
        }
    }
}
