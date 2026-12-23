use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
};

use serde::{Deserialize, Serialize};

use crate::{
    block::{Block, FRAGMENT, Open, SEAL_AT},
    body::Body,
    book::Unit,
    ink::{Ink, Stroke, StrokeId},
    store::Replica,
};

const MAX_EXPANDED: usize = 64 * 1024 * 1024;

type Units = BTreeMap<String, Replica>;
type Blocks = Vec<(String, Unit)>;

/// Where the strokes of a drawing are: in the page itself, or some of a block that has a unit of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Part {
    Tail(Block),
    Run {
        block: String,
        first: u32,
        count: u32,
        row: Option<u32>,
    },
}

impl Unit {
    pub(crate) fn blocks(&self) -> impl Iterator<Item = &str> {
        let ink = self.bodies().flat_map(|body| body.ink.values());
        ink.flat_map(|ink| &ink.parts)
            .filter_map(|part| match part {
                Part::Run { block, .. } => Some(block.as_str()),
                Part::Tail(_) => None,
            })
    }

    pub(crate) fn missing_ink(&self, units: &Units) -> bool {
        self.blocks().any(|name| {
            !matches!(units.get(name).map(|r| &r.local), Some(Unit::Ink { block }) if !block.is_empty())
        })
    }

    pub(crate) fn expanded(&self, units: &Units) -> io::Result<Self> {
        let mut copy = self.clone();
        for body in copy.bodies_mut() {
            expand(body, units)?;
        }
        Ok(copy)
    }

    pub(crate) fn has_sketch(&self) -> bool {
        self.bodies()
            .any(|body| body.ink.values().any(|ink| ink.sketch.is_some()))
    }

    /// What counts against the room of a unit: words and attachments, and sketches when they are asked for.
    pub(crate) fn edit_content(&self, sketches: bool) -> Self {
        let mut content = self.clone();
        for body in content.bodies_mut() {
            body.ink.retain(|_, ink| sketches && ink.sketch.is_some());
            for ink in body.ink.values_mut() {
                *ink = Ink {
                    height: ink.height,
                    sketch: ink.sketch.take(),
                    ..Ink::default()
                };
            }
        }
        if let Self::Week { days } = &mut content {
            days.retain(|_, body| !body.is_blank());
        }
        content
    }
}

pub(crate) fn sealed(ink: &Ink) -> bool {
    ink.parts
        .iter()
        .any(|part| matches!(part, Part::Run { .. }))
}

pub(crate) fn references(replica: &Replica) -> impl Iterator<Item = &str> {
    std::iter::once(&replica.local)
        .chain(&replica.base)
        .chain(&replica.unanswered)
        .chain(replica.waiting.iter().map(|(_, unit)| unit))
        .flat_map(Unit::blocks)
}

pub(crate) fn referenced(replica: &Replica) -> BTreeSet<String> {
    references(replica).map(str::to_owned).collect()
}

pub(crate) fn random_name() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "incomplete ink")
}

fn charge(left: &mut usize, stroke: &Stroke) -> io::Result<()> {
    let len = stroke.points.len();
    if len == 0 || !len.is_multiple_of(3) {
        return Err(invalid());
    }
    let bytes = size_of_val(&*stroke.points) + len.div_ceil(FRAGMENT) * size_of::<Stroke>();
    *left = left.checked_sub(bytes).ok_or_else(invalid)?;
    Ok(())
}

pub(crate) fn fits(body: &Body) -> bool {
    let mut left = MAX_EXPANDED;
    body.ink
        .values()
        .flat_map(|ink| &ink.strokes)
        .all(|stroke| charge(&mut left, stroke).is_ok())
}

fn same_pen(one: &Stroke, other: &Stroke) -> bool {
    one.width == other.width
        && one.tool == other.tool
        && one.color == other.color
        && one.subunits == other.subunits
}

fn slice<'a>(part: &'a Part, units: &'a Units) -> io::Result<&'a [Stroke]> {
    let strokes = match part {
        Part::Tail(block) => Some(&*block.strokes),
        Part::Run {
            block,
            first,
            count,
            ..
        } => match units.get(block).map(|replica| &replica.local) {
            Some(Unit::Ink { block }) => first
                .checked_add(*count)
                .and_then(|end| block.strokes.get(*first as usize..end as usize)),
            _ => None,
        },
    };
    strokes
        .filter(|strokes| !strokes.is_empty())
        .ok_or_else(invalid)
}

/// The page with every stroke in its place instead of the blocks that they are kept in.
pub(crate) fn expanded(mut body: Body, units: &Units) -> io::Result<Body> {
    expand(&mut body, units)?;
    Ok(body)
}

fn expand(body: &mut Body, units: &Units) -> io::Result<()> {
    let mut left = MAX_EXPANDED;
    for ink in body.ink.values_mut() {
        if ink.parts.is_empty() {
            for stroke in &ink.strokes {
                charge(&mut left, stroke)?;
            }
            continue;
        }
        if !ink.strokes.is_empty() {
            return Err(invalid());
        }
        let mut joined = Vec::new();
        let mut goes_on = false;
        for part in std::mem::take(&mut ink.parts) {
            for stored in slice(&part, units)? {
                charge(&mut left, stored)?;
                let mut stroke = stored.clone();
                if let Part::Run { row, .. } = part {
                    stroke.row = row;
                }
                let long = stroke.points.len() == FRAGMENT;
                match ink.strokes.last_mut() {
                    Some(last) if last.id == stroke.id => {
                        if !goes_on || !same_pen(last, &stroke) || last.row != stroke.row {
                            return Err(invalid());
                        }
                        if joined.is_empty() {
                            joined.extend_from_slice(&last.points);
                        }
                        joined.extend_from_slice(&stroke.points);
                    }
                    last => {
                        if let Some(last) = last
                            && !joined.is_empty()
                        {
                            last.points = std::mem::take(&mut joined).into();
                        }
                        ink.strokes.push(stroke);
                    }
                }
                goes_on = long;
            }
        }
        if !joined.is_empty()
            && let Some(last) = ink.strokes.last_mut()
        {
            last.points = joined.into();
        }
    }
    Ok(())
}

/// Leaves only the strokes that are new as they are, when the others stand before them as they did.
pub(crate) fn reuse(next: &mut Body, was: &Body, stored: &Body) {
    for (key, ink) in &mut next.ink {
        if let Some(previous) = was.ink.get(key)
            && let Some(old) = stored.ink.get(key)
            && !old.parts.is_empty()
            && ink.strokes.starts_with(&previous.strokes)
        {
            ink.parts.clone_from(&old.parts);
            ink.strokes = ink.strokes.split_off(previous.strokes.len());
        }
    }
}

type Index<'a> = HashMap<(StrokeId, usize), (&'a str, u32, &'a Stroke)>;

/// Where each piece of a stroke is kept already.
fn index<'a>(sources: &[&'a Unit], units: &'a Units) -> io::Result<Index<'a>> {
    let mut known = HashMap::new();
    for ink in sources
        .iter()
        .flat_map(|unit| unit.bodies())
        .flat_map(|body| body.ink.values())
    {
        let mut previous = None;
        let mut fragment = 0;
        for part in &ink.parts {
            for (at, stroke) in slice(part, units)?.iter().enumerate() {
                fragment = if previous == Some(stroke.id) {
                    fragment + 1
                } else {
                    0
                };
                previous = Some(stroke.id);
                if let Part::Run { block, first, .. } = part {
                    known.insert(
                        (stroke.id, fragment),
                        (block.as_str(), first + at as u32, stroke),
                    );
                }
            }
        }
    }
    Ok(known)
}

fn run(parts: &mut Vec<Part>, key: &str, at: u32, row: Option<u32>) {
    if let Some(Part::Run {
        block,
        first,
        count,
        row: previous,
    }) = parts.last_mut()
        && block == key
        && *first + *count == at
        && *previous == row
    {
        *count += 1;
        return;
    }
    parts.push(Part::Run {
        block: key.to_owned(),
        first: at,
        count: 1,
        row,
    });
}

fn compact(ink: &mut Ink, known: &Index<'_>) -> io::Result<()> {
    if ink.strokes.is_empty() {
        return Ok(());
    }
    let mut open = Open::default();
    if let Some(Part::Tail(block)) = ink.parts.last() {
        open = Open::resume(block).ok_or_else(invalid)?;
        ink.parts.pop();
    }
    for stroke in std::mem::take(&mut ink.strokes) {
        for (fragment, points) in stroke.points.chunks(FRAGMENT).enumerate() {
            if let Some(&(key, at, stored)) = known.get(&(stroke.id, fragment))
                && same_pen(stored, &stroke)
                && (std::ptr::eq(stored.points.as_ref(), points)
                    || stored.points.as_ref() == points)
            {
                ink.parts.extend(open.close().map(Part::Tail));
                run(&mut ink.parts, key, at, stroke.row);
                continue;
            }
            let mut piece = stroke.clone();
            if stroke.points.len() > FRAGMENT {
                piece.points = points.into();
            }
            open.add(piece);
            if open.is_full() {
                ink.parts.extend(open.close().map(Part::Tail));
            }
        }
    }
    ink.parts.extend(open.close().map(Part::Tail));
    Ok(())
}

fn seal(ink: &mut Ink, cutoff: usize, new: &mut Blocks) -> io::Result<()> {
    for part in std::mem::take(&mut ink.parts) {
        let Part::Tail(block) = part else {
            ink.parts.push(part);
            continue;
        };
        if block.bytes() < cutoff {
            ink.parts.push(Part::Tail(block));
            continue;
        }
        let key = format!("ink:{}", random_name()?);
        for (at, stroke) in block.strokes.iter().enumerate() {
            run(&mut ink.parts, &key, at as u32, stroke.row);
        }
        new.push((key, Unit::Ink { block }));
    }
    Ok(())
}

/// Packs the strokes of a unit, and gives the blocks that need a unit of their own.
pub(crate) fn archive(unit: &mut Unit, sources: &[&Unit], units: &Units) -> io::Result<Blocks> {
    let loose = |ink: &Ink| !ink.strokes.is_empty() && ink.parts.is_empty();
    let known = if unit.bodies().any(|body| body.ink.values().any(loose)) {
        index(sources, units)?
    } else {
        HashMap::new()
    };
    let mut sizes = Vec::new();
    for body in unit.bodies_mut() {
        if !fits(body) {
            return Err(invalid());
        }
        for ink in body.ink.values_mut() {
            compact(ink, &known)?;
            sizes.extend(ink.parts.iter().filter_map(|part| match part {
                Part::Tail(block) => Some(block.bytes()),
                Part::Run { .. } => None,
            }));
        }
    }
    let mut new = Vec::new();
    sizes.sort_unstable();
    let mut used = 0;
    let cutoff = sizes.into_iter().find(|size| {
        used += size;
        *size >= SEAL_AT || used > 2 * SEAL_AT
    });
    if let Some(cutoff) = cutoff {
        for ink in unit.bodies_mut().flat_map(|body| body.ink.values_mut()) {
            seal(ink, cutoff, &mut new)?;
        }
    }
    Ok(new)
}
