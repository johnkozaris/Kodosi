use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use crate::{
    body::{self, Body, DONE, OPEN},
    book::{List, PageEntry},
    diff,
    ink::{Ink, PAGE, Stroke},
};

/// The result when only one side changed something, or both did the same.
fn one_sided<'a, T: PartialEq + ?Sized>(
    base: Option<&T>,
    mine: &'a T,
    theirs: &'a T,
) -> Option<&'a T> {
    if base == Some(mine) || mine == theirs {
        Some(theirs)
    } else {
        (base == Some(theirs)).then_some(mine)
    }
}

/// The side that changed it, and mine when both did.
fn pick<T: PartialEq + Clone>(base: Option<&T>, mine: &T, theirs: &T) -> T {
    one_sided(base, mine, theirs).unwrap_or(mine).clone()
}

pub(crate) fn text(base: &str, mine: &str, theirs: &str) -> String {
    if let Some(one) = one_sided(Some(base), mine, theirs) {
        return one.to_owned();
    }
    let (base, mine, theirs) = (body::lines(base), body::lines(mine), body::lines(theirs));
    let (my, their) = (diff::changed(&base, &mine), diff::changed(&base, &theirs));
    let mut merged: Vec<String> = Vec::new();
    let (mut at, mut next_my, mut next_their) = (0, 0, 0);
    while next_my < my.len() || next_their < their.len() {
        let (first_my, first_their) = (next_my, next_their);
        let mut stretch = match (my.get(next_my), their.get(next_their)) {
            (Some((mine, _)), Some((theirs, _))) if comes_first(mine, theirs) => {
                next_my += 1;
                mine.clone()
            }
            (Some((mine, _)), None) => {
                next_my += 1;
                mine.clone()
            }
            (_, Some((theirs, _))) => {
                next_their += 1;
                theirs.clone()
            }
            (None, None) => break,
        };
        loop {
            if let Some((old, _)) = my.get(next_my)
                && overlaps(old, &stretch)
            {
                stretch = stretch.start.min(old.start)..stretch.end.max(old.end);
                next_my += 1;
            } else if let Some((old, _)) = their.get(next_their)
                && overlaps(old, &stretch)
            {
                stretch = stretch.start.min(old.start)..stretch.end.max(old.end);
                next_their += 1;
            } else {
                break;
            }
        }
        merged.extend(
            base[at..stretch.start]
                .iter()
                .map(|line| (*line).to_owned()),
        );
        let was = &base[stretch.clone()];
        let mine_there = side(&base, &mine, &my[first_my..next_my], &stretch);
        let theirs_there = side(&base, &theirs, &their[first_their..next_their], &stretch);
        if first_my == next_my {
            settle(was, was, &theirs_there, &mut merged);
        } else if first_their == next_their {
            settle(was, &mine_there, was, &mut merged);
        } else {
            settle(was, &mine_there, &theirs_there, &mut merged);
        }
        at = stretch.end;
    }
    merged.extend(base[at..].iter().map(|line| (*line).to_owned()));
    merged.join("\n")
}

fn comes_first(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start < other.start || (one.start == other.start && one.is_empty())
}

fn overlaps(one: &Range<usize>, other: &Range<usize>) -> bool {
    match (one.is_empty(), other.is_empty()) {
        (true, true) => one.start == other.start,
        (true, false) => (other.start + 1..other.end).contains(&one.start),
        (false, true) => (one.start + 1..one.end).contains(&other.start),
        (false, false) => one.start < other.end && other.start < one.end,
    }
}

fn side<'a>(
    base: &[&'a str],
    lines: &[&'a str],
    changes: &[(Range<usize>, Range<usize>)],
    stretch: &Range<usize>,
) -> Vec<&'a str> {
    let mut there = Vec::new();
    let mut at = stretch.start;
    for (old, new) in changes {
        there.extend(&base[at..old.start]);
        there.extend(&lines[new.clone()]);
        at = old.end;
    }
    there.extend(&base[at..stretch.end]);
    there
}

fn settle(base: &[&str], mine: &[&str], theirs: &[&str], merged: &mut Vec<String>) {
    if let Some(one) = one_sided(Some(base), mine, theirs) {
        merged.extend(one.iter().map(|line| (*line).to_owned()));
    } else if base.len() == mine.len() && mine.len() == theirs.len() {
        for ((base, mine), theirs) in base.iter().zip(mine).zip(theirs) {
            line(base, mine, theirs, merged);
        }
    } else {
        let mut kept: Vec<String> = theirs
            .iter()
            .filter(|line| !base.contains(line) || mine.contains(line))
            .map(|line| (*line).to_owned())
            .collect();
        for line in mine {
            if base.contains(line) || theirs.contains(line) {
                continue;
            }
            let twin = body::task(line).and_then(|task| {
                let twin = kept.iter_mut().find(|other| {
                    body::task(other).is_some_and(|other| other.words == task.words)
                })?;
                Some((task.done, twin))
            });
            match twin {
                Some((done, twin)) if done || base.contains(&twin.as_str()) => {
                    (*line).clone_into(twin);
                }
                Some(_) => {}
                None => kept.push((*line).to_owned()),
            }
        }
        merged.extend(kept);
    }
}

fn line(base: &str, mine: &str, theirs: &str, merged: &mut Vec<String>) {
    let parts = |line| {
        body::task(line).map_or(("", None, line), |task| {
            (task.indent, Some(task.done), task.words)
        })
    };
    let (was, my, their) = (parts(base), parts(mine), parts(theirs));
    let indent = pick(Some(&was.0), &my.0, &their.0);
    let state = pick(Some(&was.1), &my.1, &their.1);
    let Some(words) = one_sided(Some(was.2), my.2, their.2) else {
        merged.push(theirs.to_owned());
        merged.push(mine.to_owned());
        return;
    };
    merged.push(match state {
        None => words.to_owned(),
        Some(false) => format!("{indent}{OPEN}{words}"),
        Some(true) => format!("{indent}{DONE}{words}"),
    });
}

pub(crate) fn body(base: &Body, mine: &Body, theirs: &Body) -> Body {
    let mut files = theirs.files.clone();
    files.extend(mine.files.clone());
    let mut merged = Body {
        text: text(&base.text, &mine.text, &theirs.text),
        ink: BTreeMap::new(),
        files,
    };
    for (id, ink) in mine.ink.iter().chain(&theirs.ink) {
        // One side took the drawing away while the other went on with it.
        if !overlay(id) && adds(ink, base.ink.get(id)) && !shows(&merged.text, id) {
            let gap = if merged.text.is_empty() { "" } else { "\n" };
            merged.text += &format!("{gap}![](ink:{id})");
        }
    }
    let ids: BTreeSet<&String> = mine.ink.keys().chain(theirs.ink.keys()).collect();
    for id in ids {
        let was = base.ink.get(id);
        let mut ink = match (mine.ink.get(id), theirs.ink.get(id)) {
            (Some(mine), Some(theirs)) => drawing(was, mine, theirs),
            (Some(only), None) | (None, Some(only)) if overlay(id) && was.is_some() => {
                drawing(was, only, &Ink::default())
            }
            (Some(only), None) | (None, Some(only)) => only.clone(),
            (None, None) => continue,
        };
        if id == PAGE && mine.text != theirs.text && !ink.strokes.is_empty() {
            let mut anchors = BTreeMap::new();
            for source in [mine, theirs] {
                let Some(layer) = source.ink.get(PAGE) else {
                    continue;
                };
                let rows =
                    (source.text != merged.text).then(|| diff::rows(&source.text, &merged.text));
                for stroke in &layer.strokes {
                    if let Some(row) = stroke.row {
                        if let Some(moved) = &rows {
                            anchors.entry(stroke.id).or_insert_with(|| moved(row));
                        } else {
                            anchors.insert(stroke.id, row);
                        }
                    }
                }
            }
            for stroke in &mut ink.strokes {
                stroke.row = anchors.get(&stroke.id).copied();
            }
        }
        merged.ink.insert(id.clone(), ink);
    }
    merged.tidy();
    merged
}

/// Ink that lies over the page or a picture and has no line of its own.
fn overlay(id: &str) -> bool {
    id == PAGE || id.starts_with("file:")
}

fn shows(text: &str, id: &str) -> bool {
    text.lines().any(|line| body::drawing(line) == Some(id))
}

fn adds(ink: &Ink, was: Option<&Ink>) -> bool {
    let old: BTreeSet<_> = was
        .into_iter()
        .flat_map(|was| &was.strokes)
        .map(|s| s.id)
        .collect();
    ink.strokes.iter().any(|stroke| !old.contains(&stroke.id))
        || (ink.sketch.is_some() && ink.sketch != was.and_then(|was| was.sketch.clone()))
}

pub(crate) fn shared(one: &Body, other: &Body) -> Body {
    let (ones, others) = (one.lines(), other.lines());
    let both: Vec<&str> = diff::kept(&ones, &others)
        .into_iter()
        .map(|(line, _)| ones[line])
        .collect();
    Body {
        text: both.join("\n"),
        ink: BTreeMap::new(),
        files: BTreeMap::new(),
    }
}

fn drawing(base: Option<&Ink>, mine: &Ink, theirs: &Ink) -> Ink {
    if let Some(one) = one_sided(base, mine, theirs) {
        return one.clone();
    }
    let ids = |strokes: &[Stroke]| strokes.iter().map(|s| s.id).collect::<BTreeSet<_>>();
    let old = base.map(|b| ids(&b.strokes)).unwrap_or_default();
    let my = ids(&mine.strokes);
    let their = ids(&theirs.strokes);
    let mut before = BTreeMap::new();
    let mut pending = Vec::new();
    for stroke in &mine.strokes {
        if their.contains(&stroke.id) {
            if !pending.is_empty() {
                before.insert(stroke.id, std::mem::take(&mut pending));
            }
        } else if !old.contains(&stroke.id) {
            pending.push(stroke.clone());
        }
    }
    let mut strokes = Vec::new();
    for stroke in &theirs.strokes {
        if let Some(new) = before.remove(&stroke.id) {
            strokes.extend(new);
        }
        if !old.contains(&stroke.id) || my.contains(&stroke.id) {
            strokes.push(stroke.clone());
        }
    }
    strokes.extend(pending);
    let bare = Ink::default();
    let was = base.unwrap_or(&bare);
    Ink {
        height: mine.height.max(theirs.height),
        strokes,
        parts: Vec::new(),
        sketch: pick(Some(&was.sketch), &mine.sketch, &theirs.sketch),
        paper: pick(Some(&was.paper), &mine.paper, &theirs.paper),
    }
}

pub(crate) fn list(base: &List, mine: &List, theirs: &List) -> List {
    List {
        pages: pages(&base.pages, &mine.pages, &theirs.pages),
        categories: categories(&base.categories, &mine.categories, &theirs.categories),
    }
}

fn pages(base: &[PageEntry], mine: &[PageEntry], theirs: &[PageEntry]) -> Vec<PageEntry> {
    if let Some(one) = one_sided(Some(base), mine, theirs) {
        return one.to_vec();
    }
    fn find<'a>(list: &'a [PageEntry], id: &str) -> Option<&'a PageEntry> {
        list.iter().find(|page| page.id == id)
    }
    let mut merged = Vec::new();
    for their in theirs {
        let was = find(base, &their.id);
        let Some(my) = find(mine, &their.id) else {
            if was != Some(their) {
                merged.push(their.clone());
            }
            continue;
        };
        merged.push(PageEntry {
            id: my.id.clone(),
            name: pick(was.map(|was| &was.name), &my.name, &their.name),
            kind: pick(was.map(|was| &was.kind), &my.kind, &their.kind),
            created_at: match (my.created_at, their.created_at) {
                (0, other) | (other, 0) => other,
                (a, b) => a.min(b),
            },
            updated_at: my.updated_at.max(their.updated_at),
            pinned: pick(was.map(|was| &was.pinned), &my.pinned, &their.pinned),
            category: pick(was.map(|was| &was.category), &my.category, &their.category),
        });
    }
    for (at, my) in mine.iter().enumerate() {
        if find(&merged, &my.id).is_some() || find(base, &my.id) == Some(my) {
            continue;
        }
        let place = mine[..at]
            .iter()
            .rev()
            .find_map(|before| merged.iter().position(|page| page.id == before.id))
            .map_or(if at == 0 { 0 } else { merged.len() }, |before| before + 1);
        merged.insert(place, my.clone());
    }
    merged
}

fn categories(base: &[String], mine: &[String], theirs: &[String]) -> Vec<String> {
    if let Some(one) = one_sided(Some(base), mine, theirs) {
        return one.to_vec();
    }
    let mut merged: Vec<String> = theirs
        .iter()
        .filter(|name| !base.contains(name) || mine.contains(name))
        .cloned()
        .collect();
    for name in mine {
        if !merged.contains(name) && !base.contains(name) {
            merged.push(name.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests;
