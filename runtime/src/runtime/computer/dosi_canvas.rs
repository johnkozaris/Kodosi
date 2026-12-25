//! Dosi's canvas on the computer where Dosi runs.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use tokio::sync::{broadcast, mpsc, watch};
use uuid::Uuid;

use super::Runtime;
use crate::{
    canvas::{Canvas, CanvasHandle, Place, SavedCanvas},
    network::{HostRequest, LocalPublication, PublishedFrame, PublishedStatus},
    protocol::SessionEntry,
    saver::Saver,
    terminal::{SessionChange, TerminalLook},
};

pub(super) const NAME: &str = "Dosi";

/// The canvas of Dosi. It is open while Dosi is on. What it showed last is kept, and it shows the
/// same when it opens again.
pub(super) struct DosiCanvas {
    open: Option<Box<Open>>,
    shown: SavedCanvas,
    saver: Saver,
}

struct Open {
    id: Uuid,
    place: Place,
    folder: PathBuf,
    /// The name of this computer. The list of sessions needs it at every change, and asking for it takes a moment.
    computer: String,
    /// What it shows, as the apps last heard.
    shows: Option<Canvas>,
    published: bool,
}

impl DosiCanvas {
    pub(super) fn load(data_root: &Path) -> Self {
        let (shown, saver) = Saver::load(
            data_root.join("dosi").join("canvas.json"),
            "what Dosi's canvas shows",
        );
        Self {
            open: None,
            shown,
            saver,
        }
    }

    pub(super) const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn id(&self) -> Option<Uuid> {
        self.open.as_ref().map(|open| open.id)
    }

    /// Whether Dosi's canvas has this id.
    pub(super) fn is(&self, id: Uuid) -> bool {
        self.id() == Some(id)
    }

    /// Whether this is the canvas as it runs now, and none that was open before.
    pub(super) fn runs(&self, id: Uuid, incarnation: Uuid) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| open.id == id && open.place.incarnation_id == incarnation)
    }

    pub(super) fn canvas(&self) -> Option<&CanvasHandle> {
        self.open.as_ref().map(|open| &open.place.canvas)
    }

    /// The canvas, if a session with this id means Dosi's.
    pub(super) fn canvas_of(&self, id: Uuid) -> Option<&CanvasHandle> {
        self.canvas().filter(|_| self.is(id))
    }

    /// How the canvas stands beside the sessions. `owner` and `device` are this person and this computer.
    pub(super) fn entry(
        &self,
        owner: Option<String>,
        device: Option<String>,
        look: TerminalLook,
    ) -> Option<SessionEntry> {
        let open = self.open.as_ref()?;
        Some(SessionEntry {
            id: open.id.to_string(),
            incarnation_id: open.place.incarnation_id.to_string(),
            name: NAME.to_owned(),
            dosi: true,
            is_owner: true,
            owner_user_id: owner,
            host_device_id: device,
            host_name: Some(open.computer.clone()),
            working_dir: Some(open.folder.to_string_lossy().into_owned()),
            canvas: open.shows.clone(),
            look,
            ..SessionEntry::default()
        })
    }

    /// The canvas that the server does not list yet.
    pub(super) fn unpublished(&self) -> Option<Uuid> {
        let open = self.open.as_ref()?;
        (!open.published).then_some(open.id)
    }

    pub(super) fn publication(
        &self,
    ) -> Option<(
        LocalPublication,
        mpsc::Sender<HostRequest>,
        broadcast::Receiver<PublishedFrame>,
        PublishedStatus,
    )> {
        let open = self.open.as_ref()?;
        Some((
            LocalPublication {
                session_id: open.id,
                incarnation_id: open.place.incarnation_id,
                name: NAME.to_owned(),
                project_id: None,
                project_sequence: 0,
                shared_with: BTreeSet::new(),
                restored_from: None,
                dosi: true,
            },
            open.place.host_requests.clone(),
            open.place.output(),
            watch::Sender::default().subscribe(),
        ))
    }

    /// The server lists this run of the canvas now. False if it is another one that it lists.
    fn published(&mut self, id: Uuid, incarnation: Uuid) -> bool {
        let runs = self.runs(id, incarnation);
        if let Some(open) = self.open.as_mut().filter(|_| runs) {
            open.published = true;
        }
        runs
    }

    /// Another account is signed in, and its server lists nothing of this computer yet.
    pub(super) fn forget_publication(&mut self) {
        if let Some(open) = &mut self.open {
            open.published = false;
        }
    }

    /// Opens the canvas in this folder, with what it showed last.
    fn open(
        &mut self,
        id: Uuid,
        folder: PathBuf,
        canvas: CanvasHandle,
        changes: mpsc::Sender<SessionChange>,
    ) {
        canvas.restore(self.shown.clone(), id);
        let place = Place::open(id, folder.clone(), canvas, changes);
        self.open = Some(Box::new(Open {
            id,
            place,
            folder,
            computer: crate::network::host_label(),
            shows: None,
            published: false,
        }));
    }

    /// Closes the canvas for good. Gives its id and whether the server lists it.
    fn close(&mut self) -> Option<(Uuid, bool)> {
        let open = self.open.take()?;
        tokio::spawn(open.place.close(true));
        Some((open.id, open.published))
    }

    /// Takes over what the canvas shows now, if a session with this id means Dosi's. Says whether
    /// the apps have something new to hear.
    fn sync(&mut self, id: Uuid) -> Option<bool> {
        let open = self.open.as_mut().filter(|open| open.id == id)?;
        let shown = open.place.canvas.saved();
        let current = open.place.canvas.current();
        let news = open.shows != current;
        open.shows = current;
        self.keep(shown);
        Some(news)
    }

    fn keep(&mut self, shown: SavedCanvas) {
        if self.shown == shown {
            return;
        }
        self.saver.save_json(&shown);
        self.shown = shown;
    }

    /// The file is gone, so the canvas does not show it the next time.
    pub(super) fn forget(&mut self, file: &Path) {
        let mut shown = self.shown.clone();
        if let Some(at) = shown.paths.iter().position(|path| Path::new(path) == file) {
            shown.paths.remove(at);
            shown.preferred = shown
                .preferred
                .filter(|&i| i != at)
                .map(|i| i - usize::from(at < i));
        }
        self.keep(shown);
    }

    /// Ends the canvas with the host. It opens again with the next one.
    pub(super) fn stop(&self) -> impl Future<Output = ()> + use<> {
        let closing = self.open.as_ref().map(|open| open.place.close(false));
        async move {
            if let Some(closing) = closing {
                closing.await;
            }
        }
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

impl Runtime {
    pub(in crate::runtime) fn keep_dosi_canvas(&mut self) {
        match (self.dosi.is_on(), self.here.dosi_canvas.is_open()) {
            (true, false) => self.open_dosi_canvas(),
            (false, true) => self.close_dosi_canvas(),
            _ => {}
        }
    }

    fn open_dosi_canvas(&mut self) {
        let folder = match self.dosi.folder() {
            Ok(folder) => folder,
            Err(error) => {
                tracing::warn!(%error, "Dosi's folder is not ready, so Dosi has no canvas yet");
                return;
            }
        };
        let id = Uuid::now_v7();
        let canvas = CanvasHandle::spawn(
            id,
            &self.here.config.data_root.join("dosi").join("canvas"),
            self.here.services.clone(),
        );
        canvas
            .desktop
            .decide_with(&self.here.launcher, self.dosi.desktop_decisions());
        let changes = self.changes.clone();
        self.here.dosi_canvas.open(id, folder, canvas, changes);
        self.tell_dosi_canvases();
        self.publish_locals();
    }

    fn close_dosi_canvas(&mut self) {
        let Some((id, published)) = self.here.dosi_canvas.close() else {
            return;
        };
        self.publications.retire(id, published);
        self.tell_dosi_canvases();
    }

    pub(super) fn sync_dosi_canvas(&mut self, id: Uuid) -> bool {
        let Some(news) = self.here.dosi_canvas.sync(id) else {
            return false;
        };
        if news {
            self.tell_dosi_canvases();
        }
        true
    }

    pub(super) fn dosi_canvas_published(&mut self, id: Uuid, incarnation: Uuid) -> bool {
        let published = self.here.dosi_canvas.published(id, incarnation);
        if published {
            self.tell_dosi_canvases();
        }
        published
    }
}
