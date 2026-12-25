//! The pictures and drawings on the canvases of a person, which a note can take.

use std::sync::Arc;

use base64::Engine as _;
use notes::{Artwork, ArtworkRequest, ToView};
use uuid::Uuid;

use crate::runtime::{Runtime, sessions::entry::reachable};
use crate::{
    canvas::{CanvasAnswer, CanvasItem, CanvasKind, CanvasRequest},
    pipe::{BASE64, append_part},
    terminal::Board,
};

const MOST_CHOICES: usize = 24;
const MOST_DRAWING_BYTES: u64 = 160 * 1024;
const MOST_PICTURE_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct Choice {
    pub(super) artwork: Artwork,
    pub(super) session: Uuid,
    item: CanvasItem,
}

/// Whether a note can take it. A drawing goes into the page itself, and a picture gets smaller first.
fn fits(item: &CanvasItem) -> bool {
    let drawing = item.name.to_ascii_lowercase().ends_with(".svg");
    let most = if drawing {
        MOST_DRAWING_BYTES
    } else {
        MOST_PICTURE_BYTES
    };
    item.kind == CanvasKind::Picture && !item.missing && (1..=most).contains(&item.bytes)
}

/// All of an item, as long as it stays as it was offered.
async fn whole(canvas: Arc<dyn Board>, item: CanvasItem) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < item.bytes {
        let read = CanvasRequest::Read {
            preview: false,
            key: item.key.clone(),
            revision: item.revision,
            offset: bytes.len() as u64,
        };
        let Ok(CanvasAnswer::Part { total, data }) = canvas.ask(read).await else {
            return None;
        };
        let had = bytes.len();
        if total != item.bytes
            || append_part(&data, &mut bytes, item.bytes as usize).is_err()
            || bytes.len() == had
        {
            return None;
        }
    }
    Some(bytes)
}

impl Runtime {
    /// Every picture and drawing that lies on a canvas of the person, the newest first.
    pub(super) fn pictures(&self) -> Vec<Choice> {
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
                if !fits(item) {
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
        choices
    }

    pub(super) fn artwork(&mut self, request: ArtworkRequest) {
        let Some(notebook) = self.notes.state() else {
            return;
        };
        let choices = self.pictures().into_iter();
        let Some(id) = &request.id else {
            let gallery = ToView::Gallery {
                to: request.view,
                request: request.request,
                items: choices
                    .take(MOST_CHOICES)
                    .map(|choice| choice.artwork)
                    .collect(),
            };
            return self.notes.tell(notebook, gallery);
        };
        // Never turn a name from a note into a file read. Only the exact revision
        // still offered by the person's own canvas can cross into Notes.
        let chosen = choices
            .into_iter()
            .find(|choice| choice.artwork.id == *id)
            .and_then(|choice| Some((self.canvas_target(choice.session).ok()?, choice.item)))
            .filter(|_| self.job_capacity().is_ok());
        let Some((canvas, item)) = chosen else {
            return self.bring_artwork(notebook, request, None);
        };
        self.spawn_for_person(whole(canvas, item), move |runtime, bytes| {
            runtime.bring_artwork(notebook, request, bytes);
        });
    }

    fn bring_artwork(&self, notebook: u64, request: ArtworkRequest, bytes: Option<Vec<u8>>) {
        let offered = |choice: Choice| Some(choice.artwork.id) == request.id;
        let bytes = bytes.filter(|_| self.pictures().into_iter().any(offered));
        let artwork = ToView::Artwork {
            to: request.view,
            request: request.request,
            data: bytes.map(|bytes| BASE64.encode(bytes)),
        };
        self.notes.tell(notebook, artwork);
    }
}
