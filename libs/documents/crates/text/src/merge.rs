use std::ops::Range;

/// This range of the base became that range.
pub type Hunk = (Range<usize>, Range<usize>);

/// Where another program's changes fall in a sequence that changed here since the program read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stretch {
    pub written: Range<usize>,
    pub base: Range<usize>,
    pub now: Range<usize>,
    /// What was inserted here at the same place.
    pub before: Range<usize>,
    /// It changed here as well.
    pub both: bool,
}

pub fn stretches<T>(here: Vec<Hunk>, written: &[(Range<usize>, T)]) -> Vec<Stretch> {
    let here = one_to_one(here);
    let mut stretches = Vec::new();
    let (mut passed_base, mut passed_now, mut next_here) = (0, 0, 0);
    let mut next = 0;
    while let Some((first, _)) = written.get(next) {
        let mut base = first.clone();
        while let Some((old, new)) = here.get(next_here)
            && old.end <= base.start
        {
            passed_base += old.len();
            passed_now += new.len();
            next_here += 1;
        }
        let before = here[..next_here]
            .last()
            .filter(|(old, _)| old.is_empty() && old.start == base.start)
            .map(|(_, new)| new.clone());
        let first_here = next_here;
        let mut last = next;
        loop {
            let mut grew = false;
            while let Some((old, _)) = here.get(next_here)
                && overlaps(old, &base)
            {
                base = base.start.min(old.start)..base.end.max(old.end);
                next_here += 1;
                grew = true;
            }
            while let Some((old, _)) = written.get(last + 1)
                && overlaps(old, &base)
            {
                base = base.start.min(old.start)..base.end.max(old.end);
                last += 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }
        let start = base.start - passed_base + passed_now;
        for (old, new) in &here[first_here..next_here] {
            passed_base += old.len();
            passed_now += new.len();
        }
        let end = base.end - passed_base + passed_now;
        stretches.push(Stretch {
            written: next..last + 1,
            base,
            now: start..end,
            before: before.unwrap_or(start..start),
            both: first_here < next_here,
        });
        next = last + 1;
    }
    stretches
}

/// Line by line where as many came as went, so that each change meets only the one in its own place.
pub fn one_to_one(hunks: Vec<Hunk>) -> Vec<Hunk> {
    hunks
        .into_iter()
        .flat_map(|(old, new)| {
            if old.len() == new.len() {
                old.zip(new)
                    .map(|(line, now)| (line..line + 1, now..now + 1))
                    .collect()
            } else {
                vec![(old, new)]
            }
        })
        .collect()
}

fn overlaps(one: &Range<usize>, other: &Range<usize>) -> bool {
    match (one.is_empty(), other.is_empty()) {
        (true, true) => false,
        (true, false) => (other.start + 1..other.end).contains(&one.start),
        (false, true) => (one.start + 1..one.end).contains(&other.start),
        (false, false) => one.start < other.end && other.start < one.end,
    }
}
