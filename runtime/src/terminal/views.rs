//! The views of one terminal, and which of them decides its size.

use std::{collections::HashMap, hash::Hash};

use tokio_util::sync::CancellationToken;

use super::ViewSize;
use crate::{Error, Result};

// A view can resize without focusing. Both belong to the same connection
// and must retire together even if its final disconnect message is lost.
pub(super) struct View {
    pub(super) lifetime: CancellationToken,
    pub(super) focused: bool,
    pub(super) wanted: Option<ViewSize>,
    turn: u64,
}

pub(super) struct Views<Id> {
    views: HashMap<Id, View>,
    size_holder: Option<Id>,
}

impl<Id> Default for Views<Id> {
    fn default() -> Self {
        Self {
            views: HashMap::new(),
            size_holder: None,
        }
    }
}

impl<Id: Copy + Eq + Hash> Views<Id> {
    pub(super) fn entry(&mut self, id: Id, lifetime: &CancellationToken) -> &mut View {
        self.views.entry(id).or_insert_with(|| View {
            lifetime: lifetime.clone(),
            focused: false,
            wanted: None,
            turn: 0,
        })
    }

    pub(super) fn wanted(&self, id: Id) -> Option<ViewSize> {
        self.views.get(&id)?.wanted
    }

    pub(super) fn focused(&self) -> bool {
        self.views.values().any(|view| view.focused)
    }

    pub(super) fn gone(&self) -> Vec<Id> {
        let gone = |(_, view): &(&Id, &View)| view.lifetime.is_cancelled();
        self.views.iter().filter(gone).map(|(id, _)| *id).collect()
    }

    pub(super) fn remove(&mut self, id: Id) -> Option<View> {
        self.size_holder.take_if(|holder| *holder == id);
        self.views.remove(&id)
    }

    pub(super) const fn size_holder(&self) -> Option<Id> {
        self.size_holder
    }

    pub(super) const fn free_size(&mut self) {
        self.size_holder = None;
    }

    pub(super) fn may_resize(&self, id: Id, claim: bool) -> Result<()> {
        let another = self
            .size_holder
            .filter(|holder| *holder != id)
            .and_then(|holder| self.views.get(&holder))
            .is_some_and(|view| !view.lifetime.is_cancelled());
        (claim || !another).ok_or_else(|| {
            Error::Refused(text!(
                "Another terminal view controls the size. Focus this view to resize it."
            ))
        })
    }

    pub(super) fn take_size(&mut self, id: Id) {
        let turns = self.views.values().map(|view| view.turn);
        let turn = turns.max().unwrap_or_default() + 1;
        if let Some(view) = self.views.get_mut(&id) {
            view.turn = turn;
        }
        self.size_holder = Some(id);
    }

    /// The focused view that had the size last gets it back.
    pub(super) fn next_holder(&self) -> Option<(Id, &View)> {
        self.views
            .iter()
            .filter(|(_, view)| {
                view.focused && view.wanted.is_some() && !view.lifetime.is_cancelled()
            })
            .max_by_key(|(_, view)| view.turn)
            .map(|(id, view)| (*id, view))
    }
}
