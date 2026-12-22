//! One window that an agent uses: what is known of it, and what a mark on it shows.

use super::*;

const IDLE: Duration = Duration::from_mins(5);

const TOTAL: Duration = Duration::from_secs(3600);

pub(super) struct Target {
    pub(super) process: Identity,
    pub(super) app: Option<Identity>,
    pub(super) binding: Binding,
}

impl Target {
    pub(super) fn source(&self) -> Option<Source> {
        let listing = &self.binding.listing.current;
        if listing.has_changed().is_err()
            || !self.process.live()
            || self.app.is_some_and(|app| !app.live())
        {
            return None;
        }
        let catalog = listing.borrow();
        if !catalog.access.screen || !catalog.access.input || catalog.away.is_some() {
            return None;
        }
        catalog
            .windows
            .iter()
            .find(|s| s.identity() == self.binding.target)
            .cloned()
    }
}

pub(super) struct WindowRun {
    pub(super) channel: Arc<Channel>,
    pub(super) program: Caller,
    pub(super) route: Option<remote::Route>,
    pub(super) state: State,
    pub(super) id: String,
    pub(super) created: Instant,
    pub(super) active: Instant,
    pub(super) target: Option<Target>,
    pub(super) owner: Option<Viewer>,
    pub(super) cancellation: CancellationToken,
    pub(super) inflight: bool,
    pub(super) ledger: HashSet<String>,
    pub(super) controls: HashMap<String, Option<Rect>>,
    pub(super) live_controls: Option<live::Proposal>,
    pub(super) handoff: Option<(Instant, Observation)>,
    pub(super) markers: watch::Sender<Option<Marker>>,
    pub(super) geometry: Option<Geometry>,
    pub(super) image: Option<(String, u32, u32)>,
    pub(super) stopped: CancellationToken,
}

type Geometry = (f64, f64, f64, f64, f64);

pub(super) fn geometry(source: &Source) -> Geometry {
    (
        source.x,
        source.y,
        source.width,
        source.height,
        source.scale,
    )
}

impl WindowRun {
    pub(super) fn input_generation(&self, viewer: &Viewer) -> Option<u64> {
        if self.owner.as_ref().is_some_and(|owner| !owner.same(viewer)) {
            return None;
        }
        match self.state.phase {
            Phase::Human | Phase::Pausing if self.owner.is_some() => Some(self.state.generation),
            Phase::Agent | Phase::Live | Phase::Paused => self.state.generation.checked_add(1),
            _ => None,
        }
    }

    pub(super) fn new(channel: &Arc<Channel>, program: Caller, id: Uuid) -> Self {
        let id = id.to_string();
        let now = Instant::now();
        Self {
            channel: Arc::clone(channel),
            program,
            route: None,
            state: State {
                phase: Phase::Starting,
                generation: 1,
                run: Some(id.clone()),
                ..State::default()
            },
            id,
            created: now,
            active: now,
            target: None,
            owner: None,
            cancellation: CancellationToken::new(),
            inflight: false,
            ledger: HashSet::new(),
            controls: HashMap::new(),
            live_controls: None,
            handoff: None,
            markers: watch::channel(None).0,
            geometry: None,
            image: None,
            stopped: CancellationToken::new(),
        }
    }

    pub(super) fn changed(&self) {
        self.markers.send_if_modified(|previous| {
            if *previous == self.state.marker {
                return false;
            }
            previous.clone_from(&self.state.marker);
            true
        });
        self.channel.changed();
    }

    pub(super) fn expired(&self) -> bool {
        !self.program.live()
            || self
                .channel
                .origin
                .as_ref()
                .is_some_and(|origin| origin.ended.is_cancelled())
            || self.created.elapsed() >= TOTAL
            || self.active.elapsed() >= IDLE
    }

    pub(super) fn retire(&mut self, phase: Phase) {
        self.cancellation.cancel();
        self.channel.live.clear();
        self.state.generation += 1;
        self.state.phase = phase;
        self.state.activity = None;
        self.state.result = None;
        self.owner = None;
        self.state.driver = None;
        self.clear_view();
        self.changed();
    }

    pub(super) fn clear_view(&mut self) {
        self.controls.clear();
        self.live_controls = None;
        self.handoff = None;
        self.image = None;
        self.geometry = None;
        self.state.marker = None;
    }

    pub(super) fn invalidate(&mut self) {
        self.channel.live.clear();
        self.clear_view();
        if self.state.phase == Phase::Agent && !self.inflight {
            self.state.activity = None;
            self.state.result = Some("stale_view".into());
        }
        self.changed();
    }

    pub(super) fn remember(&mut self, observed: &Observation, source: &Source) {
        self.controls = observed
            .controls
            .iter()
            .map(|c| (c.reference.clone(), c.frame))
            .collect();
        self.image = observed
            .image
            .as_ref()
            .map(|image| (observed.view.clone(), image.width, image.height));
        self.geometry = Some(geometry(source));
    }

    pub(super) fn presence(&mut self, watchers: &[(String, String)]) -> bool {
        let writer = self.owner.as_ref().and_then(Viewer::seat);
        let mut driver = None;
        let watching: Vec<_> = watchers
            .iter()
            .filter_map(|(id, name)| {
                let name: String = name.chars().filter(|c| !c.is_control()).take(96).collect();
                if name.trim().is_empty() {
                    return None;
                }
                if writer.as_ref() == Some(id) {
                    driver = Some(name.clone());
                }
                Some(name)
            })
            .collect();
        let changed = self.state.watching != watching || self.state.driver != driver;
        self.state.watching = watching;
        self.state.driver = driver;
        changed
    }

    pub(super) fn marker(
        &self,
        op: &Operation,
        source: &Source,
        action: Activity,
    ) -> Result<Option<Marker>, &'static str> {
        let frame = match op {
            Operation::Act { control, .. } => {
                if self.geometry != Some(geometry(source)) {
                    return Err("stale_view");
                }
                let Some(frame) = self.controls.get(control).ok_or("stale_view")? else {
                    return Ok(None);
                };
                *frame
            }
            Operation::ClickAt { view, at } | Operation::Drag { view, from: at, .. } => {
                let Some((basis, width, height)) = &self.image else {
                    return Err("stale_view");
                };
                if view != basis
                    || self.geometry != Some(geometry(source))
                    || at.x >= *width
                    || at.y >= *height
                    || matches!(op, Operation::Drag { to, .. } if to.x >= *width || to.y >= *height)
                {
                    return Err("stale_view");
                }
                Rect {
                    x: source.x + f64::from(at.x) * source.width / f64::from(*width),
                    y: source.y + f64::from(at.y) * source.height / f64::from(*height),
                    width: 1.0,
                    height: 1.0,
                }
            }
            _ => return Ok(None),
        };
        let part = |v: f64, size: f64| (10000.0 * v / size).round().clamp(0.0, 10000.0) as u32;
        let scale = if cfg!(windows) && matches!(op, Operation::Act { .. }) {
            source.scale
        } else {
            1.0
        };
        let width = source.width * scale;
        let height = source.height * scale;
        let x = part(frame.x - source.x, width);
        let y = part(frame.y - source.y, height);
        let width = part(frame.x - source.x + frame.width, width).saturating_sub(x);
        let height = part(frame.y - source.y + frame.height, height).saturating_sub(y);
        Ok((width > 0 && height > 0).then(|| Marker {
            x,
            y,
            width,
            height,
            action,
            step: u32::try_from(self.ledger.len() + 1).unwrap_or_default(),
            note: match op {
                Operation::Act {
                    change: Action::Point { note },
                    ..
                } => note.clone(),
                _ => None,
            },
            verified: false,
        }))
    }
}
