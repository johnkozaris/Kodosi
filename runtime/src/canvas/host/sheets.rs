//! What people draw together on the things of a canvas. A sheet is there from the first stroke on it to the
//! last one, and only in the memory of this computer.

use std::collections::{BTreeMap, HashSet};

use bytes::Bytes;
use notes::{FromSheet, MOST_SHEET_BYTES, Mark, Place, Sheet, Stroke, StrokeId, ToSheet};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use super::{handle::CanvasHandle, task::Task};
use crate::{
    canvas::CanvasMarks,
    clock::now_ms,
    pipe::{self, PIPE_QUEUE, PipeEnds},
};

#[cfg(test)]
mod tests;

const MOST_STILLS: usize = 128;

/// The tables, by the key of the thing that people draw on there.
#[derive(Default)]
pub(super) struct Sheets(BTreeMap<String, Table>);

/// The sheet comes with the first stroke, and goes with the last one.
#[derive(Default)]
struct Table {
    seats: Vec<Seat>,
    sheet: Option<Drawing>,
}

struct Seat {
    view: Uuid,
    person: Person,
    hears: mpsc::Sender<Bytes>,
}

#[derive(Clone)]
struct Person {
    id: String,
    name: String,
}

struct Drawing {
    id: String,
    place: Place,
    /// Each one as it goes out.
    stills: Vec<Bytes>,
    strokes: Vec<Drawn>,
    /// What was taken off. A device that lost its connection can say such a stroke again.
    gone: HashSet<StrokeId>,
    /// When somebody began to draw, the last time that nobody was there before.
    at: u64,
    /// Nobody was there for a while since the last stroke.
    rested: bool,
}

struct Drawn {
    stroke: Stroke,
    by: Person,
}

impl Drawn {
    fn bytes(&self) -> usize {
        size_of::<Self>() + size_of_val(&*self.stroke.points)
    }

    fn told_to(&self, person: &Person) -> Mark {
        let own = self.by.id == person.id;
        Mark {
            stroke: self.stroke.clone(),
            by: (!own).then(|| self.by.name.clone()),
        }
    }
}

impl Drawing {
    fn has(&self, id: StrokeId) -> bool {
        self.strokes.iter().any(|drawn| drawn.stroke.id == id)
    }

    fn has_room(&self, bytes: usize) -> bool {
        let stills = self.stills.iter().map(Bytes::len);
        let strokes = self.strokes.iter().map(Drawn::bytes);
        stills.chain(strokes).sum::<usize>() + bytes <= MOST_SHEET_BYTES
    }

    fn put(&mut self, drawn: Drawn) {
        let id = drawn.stroke.id;
        if self.gone.contains(&id) || self.has(id) || !self.has_room(drawn.bytes()) {
            return;
        }
        if std::mem::take(&mut self.rested) {
            self.at = now_ms().max(self.at + 1);
        }
        self.strokes.push(drawn);
    }

    fn take_off(&mut self, strokes: Vec<StrokeId>) {
        self.gone.extend(strokes);
        self.strokes
            .retain(|drawn| !self.gone.contains(&drawn.stroke.id));
    }

    fn told_to(&self, person: &Person) -> Sheet {
        let marks = self.strokes.iter().map(|drawn| drawn.told_to(person));
        Sheet {
            id: self.id.clone(),
            place: self.place.clone(),
            stills: self.stills.len(),
            marks: marks.collect(),
        }
    }
}

fn frame(said: &FromSheet) -> Bytes {
    serde_json::to_vec(said).unwrap_or_default().into()
}

/// Tells each device what it has to hear. One that does not keep up loses its line, and hears all of it over
/// the next one.
fn tell<S: IntoIterator<Item = Bytes>>(seats: &mut Vec<Seat>, says: impl Fn(&Seat) -> S) {
    seats.retain(|seat| {
        let mut said = says(seat).into_iter();
        said.all(|frame| seat.hears.try_send(frame).is_ok())
    });
}

impl Table {
    fn leave(&mut self, view: Uuid) {
        self.seats.retain(|seat| seat.view != view);
        if let Some(sheet) = &mut self.sheet {
            sheet.rested |= self.seats.is_empty();
        }
    }

    /// Tells all that is there. `has` says who hears it, and how many of the pictures that device has already.
    fn show(&mut self, has: impl Fn(&Seat) -> Option<usize>) {
        let sheet = self.sheet.as_ref();
        tell(&mut self.seats, |seat| {
            let Some(has) = has(seat) else {
                return Vec::new();
            };
            let told = sheet.map(|sheet| sheet.told_to(&seat.person));
            let mut said = vec![frame(&FromSheet::Sheet { sheet: told })];
            said.extend(
                sheet
                    .iter()
                    .flat_map(|sheet| sheet.stills.iter().skip(has).cloned()),
            );
            said
        });
    }

    fn hear(&mut self, view: Uuid, said: ToSheet) {
        let Some(seat) = self.seats.iter().find(|seat| seat.view == view) else {
            return;
        };
        let by = seat.person.clone();
        let drawn = |stroke| Drawn {
            stroke,
            by: by.clone(),
        };
        match said {
            ToSheet::Look { sheet, stills } => {
                let known = self.sheet.as_ref().map(|it| &it.id) == sheet.as_ref();
                let has = if known { stills } else { 0 };
                self.show(|seat| (seat.view == view).then_some(has));
            }
            ToSheet::Begin { place, still, add } if self.sheet.is_none() => {
                let mut begun = Drawing {
                    id: still.sheet.clone(),
                    place,
                    stills: vec![frame(&FromSheet::Still(still))],
                    strokes: Vec::new(),
                    gone: HashSet::new(),
                    at: now_ms(),
                    rested: false,
                };
                add.into_iter().for_each(|stroke| begun.put(drawn(stroke)));
                if !begun.strokes.is_empty() {
                    self.sheet = Some(begun);
                    self.show(|seat| Some(usize::from(seat.view == view)));
                }
            }
            // Somebody else was first, and this device has heard of that sheet.
            ToSheet::Begin { .. } => {}
            ToSheet::Still(still) => {
                let next =
                    |it: &&mut Drawing| it.id == still.sheet && it.stills.len() == still.index;
                let Some(drawing) = self.sheet.as_mut().filter(next) else {
                    return;
                };
                let still = frame(&FromSheet::Still(still));
                if drawing.stills.len() < MOST_STILLS && drawing.has_room(still.len()) {
                    drawing.stills.push(still.clone());
                    tell(&mut self.seats, |seat| {
                        (seat.view != view).then(|| still.clone())
                    });
                }
            }
            ToSheet::Want { sheet, line } => {
                let wish = frame(&FromSheet::Want { sheet, line });
                tell(&mut self.seats, |seat| {
                    (seat.view != view).then(|| wish.clone())
                });
            }
            ToSheet::Change { sheet, add, drop } => {
                self.change(&sheet, add.into_iter().map(drawn).collect(), drop);
            }
        }
    }

    fn change(&mut self, sheet: &str, add: Vec<Drawn>, drop: Vec<StrokeId>) {
        let Some(drawing) = self.sheet.as_mut().filter(|it| it.id == sheet) else {
            return;
        };
        let added = add.iter().map(|drawn| drawn.stroke.id);
        let named: Vec<_> = added.chain(drop.iter().copied()).collect();
        // What goes makes room for what comes.
        drawing.take_off(drop);
        add.into_iter().for_each(|drawn| drawing.put(drawn));
        if drawing.strokes.is_empty() {
            self.sheet = None;
            return self.show(|_| Some(0));
        }
        let (there, off): (Vec<_>, Vec<_>) = named.into_iter().partition(|id| drawing.has(*id));
        tell(&mut self.seats, |seat| {
            let marks = drawing
                .strokes
                .iter()
                .filter(|drawn| there.contains(&drawn.stroke.id));
            Some(frame(&FromSheet::Changed {
                sheet: drawing.id.clone(),
                add: marks.map(|drawn| drawn.told_to(&seat.person)).collect(),
                drop: off.clone(),
            }))
        });
    }
}

impl Sheets {
    pub(super) fn marks(&self) -> Vec<CanvasMarks> {
        let marks = self.0.iter().filter_map(|(key, table)| {
            Some(CanvasMarks {
                key: key.clone(),
                at: table.sheet.as_ref()?.at,
                open: !table.seats.is_empty(),
            })
        });
        marks.collect()
    }

    /// Lets go of what lies on things that left the canvas, and of empty tables.
    pub(super) fn keep(&mut self, holds: impl Fn(&str) -> bool) {
        let used = |table: &Table| !table.seats.is_empty() || table.sheet.is_some();
        self.0.retain(|key, table| holds(key) && used(table));
    }
}

impl Task {
    /// Every change comes through here, so the canvas always says which things have marks.
    fn at_table(&mut self, key: &str, change: impl FnOnce(&mut Table)) {
        if let Some(table) = self.sheets.0.get_mut(key) {
            change(table);
        }
        self.publish();
    }

    /// Lets a device draw on this thing with the others, for as long as it holds the line.
    pub(super) fn sit_down(
        &mut self,
        canvas: CanvasHandle,
        key: String,
        id: String,
        name: String,
    ) -> PipeEnds {
        let view = Uuid::now_v7();
        // Whoever comes hears all pictures at once.
        let (hears, heard) = mpsc::channel(MOST_STILLS + PIPE_QUEUE);
        let (sits, stood_up) = oneshot::channel();
        let person = Person { id, name };
        let table = self.sheets.0.entry(key.clone()).or_default();
        table.seats.push(Seat {
            view,
            person,
            hears,
        });
        self.publish();
        let line = Line {
            canvas,
            key: key.clone(),
            view,
            heard,
            _sits: sits,
        };
        self.jobs.start(stood_up, move |canvas, _| {
            canvas.at_table(&key, |table| table.leave(view))
        });
        pipe::carry(line)
    }

    /// Takes off what an agent has now.
    pub(super) fn erase(&mut self, key: &str, sheet: &str, strokes: Vec<StrokeId>) {
        self.at_table(key, |table| table.change(sheet, Vec::new(), strokes));
    }
}

/// What a device holds while it sits there.
struct Line {
    canvas: CanvasHandle,
    key: String,
    view: Uuid,
    heard: mpsc::Receiver<Bytes>,
    _sits: oneshot::Sender<()>,
}

impl pipe::Viewed for Line {
    async fn send(&self, message: Vec<u8>) -> bool {
        let Ok(said) = serde_json::from_slice(&message) else {
            return false;
        };
        let (key, view) = (self.key.clone(), self.view);
        let hear = move |canvas: &mut Task| canvas.at_table(&key, |table| table.hear(view, said));
        self.canvas.step(hear).await;
        true
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        self.heard.recv().await.map(|frame| frame.to_vec())
    }
}
