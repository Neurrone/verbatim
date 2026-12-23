//! A queue that holds at least one item.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// A queue of at least one item, in order.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct NonEmpty<T> {
    first: T,
    rest: VecDeque<T>,
}

impl<T> NonEmpty<T> {
    pub(super) const fn of(first: T) -> Self {
        Self {
            first,
            rest: VecDeque::new(),
        }
    }

    pub(super) const fn first(&self) -> &T {
        &self.first
    }

    pub(super) const fn first_mut(&mut self) -> &mut T {
        &mut self.first
    }

    pub(super) fn len(&self) -> usize {
        self.rest.len().saturating_add(1)
    }

    pub(super) fn push(&mut self, item: T) {
        self.rest.push_back(item);
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.first).chain(&self.rest)
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        std::iter::once(&mut self.first).chain(&mut self.rest)
    }

    /// Without its first item: what is left, if anything is.
    pub(super) fn without_first(mut self) -> Option<Self> {
        let first = self.rest.pop_front()?;
        Some(Self {
            first,
            rest: self.rest,
        })
    }

    /// Cut before the first item after the front that `at` says: that item,
    /// which goes with all after it.
    pub(super) fn cut(&mut self, at: impl FnMut(&T) -> bool) -> Option<T> {
        let index = self.rest.iter().position(at)?;
        self.rest.split_off(index).pop_front()
    }
}
