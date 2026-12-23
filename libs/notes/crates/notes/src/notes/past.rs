use std::collections::{BTreeMap, VecDeque};

use crate::{
    body::Body,
    book::{List, PAGES},
};

const MOST_BODIES: usize = 96;
const MOST_BODIES_OF_LEAF: usize = 12;
const MOST_LISTS: usize = 16;

/// The last states of every page and of the list, by number, so that a view can go on from one that it has.
#[derive(Debug, Default)]
pub(super) struct Past {
    revs: BTreeMap<String, u32>,
    bodies: VecDeque<(String, u32, Body)>,
    lists: VecDeque<(u32, List)>,
}

impl Past {
    pub(super) fn rev(&self, of: &str) -> u32 {
        self.revs.get(of).copied().unwrap_or(1)
    }

    pub(super) fn body(&self, leaf: &str, rev: u32) -> Option<&Body> {
        self.bodies
            .iter()
            .rev()
            .find(|(of, at, _)| of == leaf && *at == rev)
            .map(|(_, _, body)| body)
    }

    pub(super) fn list(&self, rev: u32) -> Option<&List> {
        let (_, list) = self.lists.iter().find(|(at, _)| *at == rev)?;
        Some(list)
    }

    pub(super) fn turn(&mut self, leaf: &str, before: Body, after: Body) {
        let rev = self.rev(leaf);
        if self.body(leaf, rev).is_none() {
            self.remember(leaf, rev, before);
        }
        self.revs.insert(leaf.to_owned(), rev + 1);
        self.remember(leaf, rev + 1, after);
    }

    pub(super) fn turn_list(&mut self, before: List) {
        let rev = self.rev(PAGES);
        if self.lists.len() == MOST_LISTS {
            self.lists.pop_front();
        }
        self.lists.push_back((rev, before));
        self.revs.insert(PAGES.to_owned(), rev + 1);
    }

    fn remember(&mut self, leaf: &str, rev: u32, body: Body) {
        let of_leaf = self.bodies.iter().filter(|(of, ..)| of == leaf).count();
        let oldest = if of_leaf >= MOST_BODIES_OF_LEAF {
            self.bodies.iter().position(|(of, ..)| of == leaf)
        } else {
            (self.bodies.len() >= MOST_BODIES).then_some(0)
        };
        if let Some(oldest) = oldest {
            self.bodies.remove(oldest);
        }
        self.bodies.push_back((leaf.to_owned(), rev, body));
    }
}
