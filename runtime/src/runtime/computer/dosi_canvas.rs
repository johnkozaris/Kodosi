use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use tokio::sync::{broadcast, mpsc, watch};
use uuid::Uuid;

use super::{Here, Runtime, saver::Saver};
use crate::{
    canvas::{Canvas, CanvasHandle, Place, SavedCanvas},
    network::{HostRequest, LocalPublication, PublishedFrame, PublishedStatus},
    protocol::SessionEntry,
    terminal::TerminalLook,
};

pub(super) const NAME: &str = "Dosi";

pub(in crate::runtime) struct Kept {
    shown: SavedCanvas,
    saver: Saver,
}

impl Kept {
    pub(super) fn load(data_root: &Path) -> Self {
        let (shown, saver) = Saver::load(
            data_root.join("dosi").join("canvas.json"),
            "what Dosi's canvas shows",
        );
        Self { shown, saver }
    }

    fn keep(&mut self, shown: SavedCanvas) {
        if self.shown == shown {
            return;
        }
        self.saver.save_json(&shown);
        self.shown = shown;
    }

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

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

pub(in crate::runtime) struct DosiCanvas {
    pub(super) id: Uuid,
    pub(super) place: Place,
    folder: PathBuf,
    /// What it shows, as the apps last heard.
    shows: Option<Canvas>,
    pub(super) published: bool,
}

impl DosiCanvas {
    /// How the canvas stands beside the sessions. `owner` and `device` are this person and this computer.
    pub(super) fn entry(
        &self,
        owner: Option<String>,
        device: Option<String>,
        look: TerminalLook,
    ) -> SessionEntry {
        SessionEntry {
            id: self.id.to_string(),
            incarnation_id: self.place.incarnation_id.to_string(),
            name: NAME.to_owned(),
            dosi: true,
            is_owner: true,
            owner_user_id: owner,
            host_device_id: device,
            host_name: Some(crate::network::host_label()),
            working_dir: Some(self.folder.to_string_lossy().into_owned()),
            canvas: self.shows.clone(),
            look,
            ..SessionEntry::default()
        }
    }

    pub(super) fn publication(
        &self,
    ) -> (
        LocalPublication,
        mpsc::Sender<HostRequest>,
        broadcast::Receiver<PublishedFrame>,
        PublishedStatus,
    ) {
        (
            LocalPublication {
                session_id: self.id,
                incarnation_id: self.place.incarnation_id,
                name: NAME.to_owned(),
                project_id: None,
                project_sequence: 0,
                shared_with: BTreeSet::new(),
                restored_from: None,
                dosi: true,
            },
            self.place.host_requests.clone(),
            self.place.output(),
            watch::Sender::default().subscribe(),
        )
    }
}

impl Here {
    pub(super) fn stop_dosi_canvas(&self) -> impl Future<Output = ()> + use<> {
        let closing = self
            .dosi_canvas
            .as_ref()
            .map(|canvas| canvas.place.close(false));
        async move {
            if let Some(closing) = closing {
                closing.await;
            }
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn keep_dosi_canvas(&mut self) {
        match (self.dosi.is_on(), self.here.dosi_canvas.is_some()) {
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
        canvas.restore(self.here.dosi_shown.shown.clone(), id);
        let place = Place::open(id, folder.clone(), canvas, self.changes.clone());
        self.here.dosi_canvas = Some(Box::new(DosiCanvas {
            id,
            place,
            folder,
            shows: None,
            published: false,
        }));
        self.tell_dosi_canvases();
        self.publish_locals();
    }

    fn close_dosi_canvas(&mut self) {
        let Some(canvas) = self.here.dosi_canvas.take() else {
            return;
        };
        tokio::spawn(canvas.place.close(true));
        if canvas.published || self.publications.publishing.contains(&canvas.id) {
            self.publications.retiring.insert(canvas.id);
        }
        self.tell_dosi_canvases();
    }

    pub(super) fn sync_dosi_canvas(&mut self, id: Uuid) -> bool {
        let Some(canvas) = self
            .here
            .dosi_canvas
            .as_mut()
            .filter(|canvas| canvas.id == id)
        else {
            return false;
        };
        self.here.dosi_shown.keep(canvas.place.canvas.saved());
        let current = canvas.place.canvas.current();
        if canvas.shows != current {
            canvas.shows = current;
            self.tell_dosi_canvases();
        }
        true
    }

    pub(super) fn dosi_canvas_published(&mut self, id: Uuid, incarnation: Uuid) -> bool {
        let Some(canvas) = self
            .here
            .dosi_canvas
            .as_mut()
            .filter(|canvas| canvas.id == id && canvas.place.incarnation_id == incarnation)
        else {
            return false;
        };
        canvas.published = true;
        self.tell_dosi_canvases();
        true
    }
}
