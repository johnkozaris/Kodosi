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
        let Some(id) = &request.id else {
            let choices = self.pictures().into_iter().take(MOST_CHOICES);
            let gallery = ToView::Gallery {
                to: request.view,
                request: request.request,
                items: choices.map(|choice| choice.artwork).collect(),
            };
            return self.notes.tell(notebook, gallery);
        };
        // It came with an answer, so it is here already.
        if let Some(bytes) = self.asks.picture(id) {
            let data = BASE64.encode(bytes);
            return self.bring_artwork(notebook, request, Some(data));
        }
        // Never turn a name from a note into a file read. Only the exact revision
        // still offered by the person's own canvas can cross into Notes.
        let mut choices = self.pictures().into_iter();
        let chosen = choices.find(|choice| choice.artwork.id == *id);
        let reading = chosen.and_then(|choice| self.read_picture(choice));
        let Some(reading) = reading.filter(|_| self.job_capacity().is_ok()) else {
            return self.bring_artwork(notebook, request, None);
        };
        self.spawn_for_person(reading, move |runtime, bytes| {
            let offered = |choice: Choice| Some(choice.artwork.id) == request.id;
            let bytes = bytes.filter(|_| runtime.pictures().into_iter().any(offered));
            let data = bytes.map(|bytes| BASE64.encode(bytes));
            runtime.bring_artwork(notebook, request, data);
        });
    }

    /// All of a picture, while its canvas is in reach.
    pub(super) fn read_picture(
        &self,
        choice: Choice,
    ) -> Option<impl Future<Output = Option<Vec<u8>>> + Send + use<>> {
        Some(whole(self.canvas_target(choice.session).ok()?, choice.item))
    }

    /// What of these files a note can take from a canvas, a drawing before a picture and the newest first. Nothing
    /// is known of a canvas that is not in reach.
    pub(super) fn picture_of(&self, canvas: Uuid, shown: &[String]) -> Option<Option<Choice>> {
        let id = canvas.to_string();
        let canvases = self.dosi_canvases();
        let mut entries = self.session_entries().chain(canvases);
        entries.find(|entry| entry.id == id && entry.canvas.is_some())?;
        let pictures = self.pictures().into_iter();
        let there =
            pictures.filter(|choice| choice.session == canvas && shown.contains(&choice.item.key));
        Some(there.min_by_key(|choice| !is_drawing(&choice.artwork.name)))
    }

    fn bring_artwork(&self, notebook: u64, request: ArtworkRequest, data: Option<String>) {
        let artwork = ToView::Artwork {
            to: request.view,
            request: request.request,
            data,
        };
        self.notes.tell(notebook, artwork);
    }
}

/// A sketch whose paths a note can take in. Another picture goes in as it is.
fn is_drawing(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".ink.svg")
}
