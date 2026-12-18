// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2025 NV Access Limited, Łukasz Golonka, Leonard de Ruijter
// This file is covered by the GNU General Public License.
// See the file COPYING for more details.

//! The group box a window is in, NVDA's `findGroupboxObject`
//! (`nvda/source/IAccessibleHandler/__init__.py` 1137 to 1164).

use verbatim_model::WindowHandle;

use super::{Finder, client_ids};
use crate::arena::Node;
use crate::platform::{Apis, Call, CallError, CallErrorExt as _, Field, MsaaObject, Value};
use crate::values::Object;

/// `ROLE_SYSTEM_GROUPING`.
const ROLE_GROUPING: i32 = 20;

/// Where an object is on the screen, as `accLocation` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Rect {
    /// A location's, `None` for a value that is none.
    fn of(location: &Value) -> Option<Self> {
        let Value::I4s(edges) = location else {
            return None;
        };
        let &[left, top, width, height] = edges.as_slice() else {
            return None;
        };
        let (left, top) = (i64::from(left), i64::from(top));
        Some(Self {
            left,
            top,
            right: left.saturating_add(i64::from(width)),
            bottom: top.saturating_add(i64::from(height)),
        })
    }

    /// Whether `inner` is inside it, their edges shared or not.
    const fn holds(self, inner: Self) -> bool {
        inner.left >= self.left
            && inner.right <= self.right
            && inner.top >= self.top
            && inner.bottom <= self.bottom
    }
}

/// A call's answer, `None` where it gave none, logged as `taken`.
///
/// # Errors
///
/// A refused call, which ends the step, a defect, which ends the walk with
/// what it read, and a replay's miss.
fn given<T>(call: Call<T>, taken: &'static str) -> Call<Option<T>> {
    match call {
        Ok(answer) => Ok(Some(answer)),
        Err(error @ (CallError::Refused | CallError::Defect | CallError::Missed(_))) => Err(error),
        Err(error @ (CallError::Gone(_) | CallError::Failed(_))) => {
            error.log_taken(taken);
            Ok(None)
        }
    }
}

impl<P: Apis> Finder<'_, P> {
    /// The group box that holds `window`, whose own object is `object`: the
    /// client object of the nearest window before it among its siblings that
    /// [may be one](crate::platform::Platform::may_be_group_box), is one by
    /// its object's role, and whose place holds `object`'s. `None` when there
    /// is none, and as NVDA has it, with the windows before left untried,
    /// when a window that may be one is hung, which NVDA does not check, or
    /// either place or that window's object cannot be read.
    ///
    /// Each window costs calls to Windows alone, and one that may be a group
    /// box the calls that make its object and read its place and role;
    /// `object`'s own place is read once, for the first of them. The loop ends
    /// at the first sibling, at a window that is its own previous one, as
    /// NVDA's does, or at one destroyed meanwhile, which has no previous.
    /// Windows moved meanwhile are read where they are, so a window can be met
    /// twice, and the loop goes on only as long as they are moved.
    ///
    /// # Errors
    ///
    /// A refused call and a defect.
    pub(super) fn group_box(
        &mut self,
        object: &MsaaObject<P>,
        window: WindowHandle,
    ) -> Call<Option<Node<P>>> {
        let mut held = None;
        let mut at = window;
        while let Some(before) = self.platform.previous_window(at)? {
            if before == at {
                break;
            }
            at = before;
            if !self.platform.may_be_group_box(before)? {
                continue;
            }
            // Its object is asked of its program, which can be another than
            // the walk's, so its hung state is checked first, as for a
            // window stepped into.
            if self.platform.hung(before)? {
                return Ok(None);
            }
            let made = self.platform.object(client_ids(before));
            let Some(group) = given(made, "a group box's object gives none")? else {
                return Ok(None);
            };
            let inner = match held {
                Some(inner) => inner,
                None => match self.rect(object)? {
                    Some(inner) => *held.insert(inner),
                    None => return Ok(None),
                },
            };
            let Some(outer) = self.rect(&group)? else {
                return Ok(None);
            };
            let role = self.platform.field(&group, Field::Role);
            let role = given(role, "a group box's role read")?;
            if role == Some(Value::I4(ROLE_GROUPING)) && outer.holds(inner) {
                return self.node_in(Object::Msaa(group), before).map(Some);
            }
        }
        Ok(None)
    }

    /// Where `object` is, `None` when it gives no place.
    fn rect(&mut self, object: &MsaaObject<P>) -> Call<Option<Rect>> {
        let read = self.platform.field(object, Field::Location);
        let read = given(read, "a group box search's place read")?;
        Ok(read.as_ref().and_then(Rect::of))
    }
}
