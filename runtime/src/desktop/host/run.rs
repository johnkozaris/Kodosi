//! One window that an agent uses: what is known of it, and what a mark on it shows.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use ::desktop::{Action, ImageFrame, Observation, Operation, Rect};
use kodosi_os::process::Identity;
use screen::{Binding, link::Window as Source};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Caller, Channel, live::Offered, route::Route, viewer::Viewer, words::Proposal};
use crate::desktop::{
    DesktopActivity as Activity, DesktopCode as Code, DesktopMarker as Marker,
    DesktopPhase as Phase, DesktopState as State,
};

const IDLE: Duration = Duration::from_mins(5);
const TOTAL: Duration = Duration::from_hours(1);

pub(super) struct Target {
    pub(super) process: Identity,
    pub(super) app: Option<Identity>,
    pub(super) binding: Binding,
}

impl Target {
    /// The window as it is now, as long as the same program shows it and the screen may be used.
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
        let same = |window: &&Source| window.identity() == self.binding.target;
        catalog.windows.iter().find(same).cloned()
    }
}

/// One turn of control over a window. It ends when the control changes hands or the window ends.
#[derive(Clone)]
pub(super) struct Grant {
    pub(super) run: String,
    pub(super) generation: u64,
    pub(super) ended: CancellationToken,
}

pub(super) struct WindowRun {
    pub(super) channel: Arc<Channel>,
    pub(super) program: Caller,
    pub(super) id: String,
    pub(super) state: State,
    /// Set for a window of another computer. That computer knows the rest.
    pub(super) route: Option<Route>,
    pub(super) target: Option<Target>,
    /// Who has the control instead of the agent.
    pub(super) owner: Option<Viewer>,
    pub(super) inflight: bool,
    /// The requests that were already carried out. None is carried out twice.
    pub(super) ledger: HashSet<String>,
    pub(super) view: Option<View>,
    pub(super) action_mark: Option<(Instant, Geometry)>,
    pub(super) offered: Option<Offered>,
    pub(super) active: Instant,
    pub(super) ends: Option<Code>,
    pub(super) stopped: CancellationToken,
    control: CancellationToken,
    created: Instant,
}

/// What was last read of a window. It counts only while the window stays where it was.
pub(super) struct View {
    pub(super) geometry: Geometry,
    pub(super) controls: HashMap<String, Option<Rect>>,
    image: Option<ImageFrame>,
    /// What the control began with, for the next one who asks.
    pub(super) handoff: Option<(Instant, Observation)>,
    pub(super) proposal: Option<Proposal>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Geometry(f64, f64, f64, f64, f64);

impl Geometry {
    pub(super) fn of(source: &Source) -> Self {
        Self(
            source.x,
            source.y,
            source.width,
            source.height,
            source.scale,
        )
    }
}

impl WindowRun {
    pub(super) fn new(channel: &Arc<Channel>, program: Caller, id: Uuid) -> Self {
        let (id, now) = (id.to_string(), Instant::now());
        Self {
            channel: Arc::clone(channel),
            program,
            state: State {
                phase: Phase::Starting,
                generation: 1,
                run: Some(id.clone()),
                ..State::default()
            },
            id,
            route: None,
            target: None,
            owner: None,
            inflight: false,
            ledger: HashSet::new(),
            view: None,
            action_mark: None,
            offered: None,
            active: now,
            ends: None,
            stopped: CancellationToken::new(),
            control: CancellationToken::new(),
            created: now,
        }
    }

    pub(super) fn is(&self, id: &str, generation: u64) -> bool {
        self.id == id && self.state.generation == generation
    }

    pub(super) fn grant(&self) -> Grant {
        Grant {
            run: self.id.clone(),
            generation: self.state.generation,
            ended: self.control.clone(),
        }
    }

    pub(super) fn source(&self) -> Option<Source> {
        self.target.as_ref()?.source()
    }

    pub(super) fn end(&mut self, reason: Code) -> CancellationToken {
        self.ends.get_or_insert(reason);
        self.stopped.clone()
    }

    pub(super) fn expired(&self) -> bool {
        let origin = self.channel.origin.as_ref();
        !self.program.live()
            || origin.is_some_and(|origin| origin.ended.is_cancelled())
            || self.created.elapsed() >= TOTAL
            || self.active.elapsed() >= IDLE
    }

    /// Takes the control from whoever has it.
    pub(super) fn retire(&mut self, phase: Phase) {
        std::mem::take(&mut self.control).cancel();
        self.state.generation += 1;
        self.state.phase = phase;
        self.state.activity = None;
        self.state.result = None;
        self.state.driver = None;
        self.owner = None;
        self.offered = None;
        self.inflight = false;
        self.active = Instant::now();
        self.forget_view();
    }

    pub(super) fn forget_view(&mut self) {
        self.view = None;
        self.clear_marker();
    }

    pub(super) fn clear_marker(&mut self) {
        self.state.marker = None;
        self.action_mark = None;
    }

    pub(super) fn invalidate(&mut self) {
        self.offered = None;
        self.view = None;
        // A repaint invalidates input references, but the last action is still worth seeing.
        if self.action_mark.is_none() {
            self.state.marker = None;
        }
        if self.state.phase == Phase::Agent && !self.inflight {
            self.state.activity = None;
            self.state.result = Some(Code::StaleView);
        }
    }

    pub(super) fn remember(&mut self, observed: &Observation, source: &Source) {
        let controls = observed.controls.iter();
        let image = observed.image.as_ref();
        self.view = Some(View {
            geometry: Geometry::of(source),
            controls: controls.map(|c| (c.reference.clone(), c.frame)).collect(),
            image: image.map(|image| image.frame(&observed.view)),
            handoff: None,
            proposal: None,
        });
    }

    /// What was read of the window as it stands now.
    pub(super) fn view_of(&self, source: &Source) -> Option<&View> {
        self.view
            .as_ref()
            .filter(|view| view.geometry == Geometry::of(source))
    }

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

    pub(super) fn visible(&self, viewer: &Viewer, watchable: bool) -> State {
        let mut state = self.state.clone();
        state.revision = *self.channel.revision.borrow();
        if let Some(route) = &self.route {
            if !viewer.live() || route.held_by_another(viewer) {
                state.mine = false;
                state.input_generation = None;
                state.can_resume = false;
            }
            return state;
        }
        let local = matches!(viewer, Viewer::Local);
        let owner = self.owner.as_ref();
        state.watchable = watchable;
        state.mine = owner.is_some_and(|owner| owner.same(viewer));
        if local || watchable {
            state.input_generation = self.input_generation(viewer);
            state.can_resume = self.program != Caller::Takeover
                && Viewer::may_change(state.phase, owner, Phase::Agent, Some(viewer));
        }
        if !local {
            state.marker = None;
        } else if cfg!(target_os = "macos") {
            state.local_window = self.target.as_ref().map(|t| t.binding.target.id);
        }
        state
    }

    /// Names who looks at the window and who of them has the control.
    pub(super) fn watched_by(&mut self, watchers: &[(String, String)]) {
        let seat = self.owner.as_ref().and_then(Viewer::seat);
        let mut driver = None;
        self.state.watching = watchers
            .iter()
            .filter_map(|(id, name)| {
                let name: String = name.chars().filter(|c| !c.is_control()).take(96).collect();
                if name.trim().is_empty() {
                    return None;
                }
                if seat.as_ref() == Some(id) {
                    driver = Some(name.clone());
                }
                Some(name)
            })
            .collect();
        self.state.driver = driver;
    }

    /// Where in the window an action happens, in ten thousandths of its size.
    pub(super) fn marker(
        &self,
        op: &Operation,
        source: &Source,
        action: Activity,
    ) -> Result<Option<Marker>, Code> {
        let view = || self.view_of(source).ok_or(Code::StaleView);
        let frame = match op {
            Operation::Act { control, .. } => {
                match view()?.controls.get(control).ok_or(Code::StaleView)? {
                    Some(frame) => *frame,
                    None => return Ok(None),
                }
            }
            Operation::Crop {
                view: basis,
                region,
            } => {
                if !view()?
                    .image
                    .as_ref()
                    .is_some_and(|image| image.contains(basis, *region))
                {
                    return Err(Code::StaleView);
                }
                return Ok(None);
            }
            Operation::ClickAt { .. } | Operation::Drag { .. } => {
                let image = view()?.image.as_ref().ok_or(Code::StaleView)?;
                let at = op
                    .pixels_in(image)
                    .and_then(|path| path.first())
                    .ok_or(Code::StaleView)?;
                let (x, y) = image.window_point(*at);
                Rect {
                    x: source.x + x * source.width,
                    y: source.y + y * source.height,
                    width: 1.0,
                    height: 1.0,
                }
            }
            _ => return Ok(None),
        };
        let part = |v: f64, size: f64| (10_000.0 * v / size).round().clamp(0.0, 10_000.0) as u32;
        let scale = if cfg!(windows) && matches!(op, Operation::Act { .. }) {
            source.scale
        } else {
            1.0
        };
        let (width, height) = (source.width * scale, source.height * scale);
        let (left, top) = (frame.x - source.x, frame.y - source.y);
        let (x, y) = (part(left, width), part(top, height));
        let width = part(left + frame.width, width).saturating_sub(x);
        let height = part(top + frame.height, height).saturating_sub(y);
        let note = match op {
            Operation::Act {
                change: Action::Point { note },
                ..
            } => note.clone(),
            _ => None,
        };
        Ok((width > 0 && height > 0).then(|| Marker {
            x,
            y,
            width,
            height,
            action,
            step: u32::try_from(self.ledger.len() + 1).unwrap_or_default(),
            note,
            verified: false,
        }))
    }
}
