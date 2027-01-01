// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Babbage B.V., Bill Dengler, Cyrille Bougot, Leonard de Ruijter, Christopher Proß
// This file is covered by the GNU General Public License.
// See the file COPYING for more details.

//! The relations NVDA takes by window: those of its plain `Window`
//! (`nvda/source/NVDAObjects/window/__init__.py` 255 to 293), a window's own
//! object's siblings, and a window's own object that an application's
//! `accParent` skips.

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, objid};
use verbatim_model::{Backend, Role, WindowHandle};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::walk::StepMove;
use verbatim_windows_calls::api::msaa::NavDir;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::gone::RPC_E_CALL_CANCELED;

use super::choice::Api;
use super::{Asks, Crossing, Finder, Parent, Relative, client_ids};
use crate::arena::Node;
use crate::platform::{
    Ancestor, Apis, Call, CallError, CallErrorExt as _, Field, MsaaObject, Value,
};
use crate::values::Object;
use verbatim_window_facts::{Read, Windows as _};
use verbatim_windows_calls::api::msaa::numbers::role;

/// Which of a window's own MSAA objects a step into the window reaches, by
/// the step's relation (`NVDAObjects/IAccessible/__init__.py` 564 to 578,
/// which gives it the event ids it was made by).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Own {
    /// Its client object, for a parent.
    Client,
    /// Its window object, NVDA's `WindowRoot`, for any other relation.
    Root,
}

impl Own {
    /// The ids of `window`'s.
    pub(super) const fn ids(self, window: WindowHandle) -> MsaaIds {
        match self {
            Self::Client => client_ids(window),
            Self::Root => MsaaIds {
                window,
                object: objid::WINDOW,
                child: CHILDID_SELF,
            },
        }
    }
}

impl<P: Apis> Parent<P> {
    /// What a relation that reached it answers, `None` for nothing.
    pub(super) fn relative(self) -> Option<Relative<P>> {
        match self {
            Self::Node(node) => Some(Relative::Node(node)),
            Self::Top => None,
            Self::Desktop(window) | Self::Plain(window) | Self::Unread(window) => {
                Some(Relative::Window(window))
            }
            Self::Msaa(window, _) => Some(Relative::Msaa(window)),
            Self::Unheld(window) => Some(Relative::Unheld(window)),
        }
    }
}

/// The direction of `step`, `None` for the parent.
pub(super) const fn navigation(step: StepMove) -> Option<NavDir> {
    match step {
        StepMove::Parent => None,
        StepMove::Next => Some(NavDir::Next),
        StepMove::Previous => Some(NavDir::Previous),
        StepMove::FirstChild => Some(NavDir::FirstChild),
        StepMove::LastChild => Some(NavDir::LastChild),
    }
}

/// A call's answer, `None` where it gave none, logged as `taken`.
///
/// # Errors
///
/// A refused call, which ends the step, a defect, a replay's miss, and a call
/// the application did not answer in time, since it answers no later one
/// either: UI Automation's time-out, and a call cancelled as its worker was
/// given up, which is how an MSAA call that hangs ends.
pub(crate) fn given<T>(call: Call<T>, taken: &'static str) -> Call<Option<T>> {
    match call {
        Ok(answer) => Ok(Some(answer)),
        Err(error) if error.code() == Some(RPC_E_CALL_CANCELED) => Err(error),
        Err(
            error @ (CallError::Gone(_)
            | CallError::Failed(AppFailure::Unreadable | AppFailure::Code(_))),
        ) => {
            error.log_taken(taken);
            Ok(None)
        }
        Err(
            error @ (CallError::Refused
            | CallError::Defect
            | CallError::Missed(_)
            | CallError::Failed(AppFailure::TimedOut)),
        ) => Err(error),
    }
}

impl<P: Apis> Finder<'_, P> {
    /// The object one step from the plain window `window`: its parent as
    /// [`Self::window_above`] takes it, and any other as
    /// [`Self::window_beside`] does.
    pub(crate) fn window_moved(
        &mut self,
        window: WindowHandle,
        step: StepMove,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        match navigation(step) {
            Some(direction) => self.window_beside(window, direction, crossing, cache),
            None => Ok(self
                .window_above(window, Asks::Every, crossing, cache)?
                .relative()),
        }
    }

    /// The parent of `window` in its own API, for a step that asks `asks`, the desktop's being none
    /// (`NVDAObjects/window/__init__.py` 287 to 293).
    pub(super) fn window_above(
        &mut self,
        window: WindowHandle,
        asks: Asks,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Parent<P>> {
        match self.platform.ancestor(window, Ancestor::Parent)? {
            Some(parent) => self.in_window((parent, Own::Client), None, asks, crossing, cache),
            None => Ok(Parent::Top),
        }
    }

    /// The usable window in `direction` from `window`
    /// ([`Self::usable_window`]), in its own API, `None` for none.
    pub(super) fn window_beside(
        &mut self,
        window: WindowHandle,
        direction: NavDir,
        crossing: &mut Crossing<'_, P>,
        cache: &[UiaPropertyId],
    ) -> Call<Option<Relative<P>>> {
        let Some(to) = self.usable_window(window, direction)? else {
            return Ok(None);
        };
        let to = self.in_window((to, Own::Root), None, Asks::Every, crossing, cache)?;
        Ok(to.relative())
    }

    /// The first window in `direction` from `window` that NVDA would step to
    /// ([`WindowReads::usable`](verbatim_window_facts::WindowReads::usable)):
    /// among its siblings, or among its children from the first or the last
    /// (`NVDAObjects/window/__init__.py` 255 to 285). Every call is to
    /// Windows alone.
    fn usable_window(
        &mut self,
        window: WindowHandle,
        direction: NavDir,
    ) -> Read<Option<WindowHandle>> {
        let (mut at, forward) = match direction {
            NavDir::Next => (self.sibling(window, true)?, true),
            NavDir::Previous => (self.sibling(window, false)?, false),
            NavDir::FirstChild => (self.platform.top_child(window)?, true),
            NavDir::LastChild => {
                let mut last = self.platform.top_child(window)?;
                while let Some(child) = last
                    && let Some(next) = self.sibling(child, true)?
                {
                    last = Some(next);
                }
                (last, false)
            }
        };
        while let Some(window) = at {
            if self.platform.usable(window)? {
                break;
            }
            at = self.sibling(window, forward)?;
        }
        Ok(at)
    }

    /// The window after or before `window` among its siblings, `None` for a
    /// window that is its own sibling, as NVDA's group box search meets
    /// (`nvda/source/IAccessibleHandler/__init__.py` 1142 to 1144) and its
    /// search here would not end at.
    fn sibling(&mut self, window: WindowHandle, forward: bool) -> Read<Option<WindowHandle>> {
        let beside = if forward {
            self.platform.next_window(window)?
        } else {
            self.platform.previous_window(window)?
        };
        Ok(beside.filter(|beside| *beside != window))
    }

    /// The own object of `node`'s window where `above`, the `accParent` of
    /// `node`'s object and in `window`, skips it, as Skype's and iTunes' do:
    /// `window` is the parent of `node`'s, `node`'s object is no window, and
    /// the window object above it is there and has `above` as its parent
    /// (`NVDAObjects/IAccessible/__init__.py` 1245 to 1255). `None` where one
    /// of these does not hold or cannot be read, or the step, which asks `asks`, does
    /// not ask one of the two windows.
    ///
    /// NVDA's tests are made cheapest first: an object of Windows Forms that is
    /// its window's own but does not say so by its address is told by its role,
    /// which a walk has read, and an application whose `accParent` gives another
    /// object of the parent window, as a browser's document does, is asked for
    /// that window's client object alone.
    pub(super) fn skipped(
        &mut self,
        (node, object): (&Node<P>, &MsaaObject<P>),
        (above, window): (&MsaaObject<P>, WindowHandle),
        asks: Asks,
        crossing: &mut Crossing<'_, P>,
    ) -> Call<Option<Node<P>>> {
        let own = node.window.handle;
        let role = crossing.role.take();
        if role == Some(Role::Window) {
            return Ok(None);
        }
        // The desktop is a plain `Window`, so never the object `accParent` gives.
        if self.platform.desktop()? == Some(window)
            || self.platform.ancestor(own, Ancestor::Parent)? != Some(window)
            || (role.is_none() && self.is_a_window(object)?)
        {
            return Ok(None);
        }
        for each in [own, window] {
            let api = given(
                self.api(each, asks, crossing),
                "a skipped window's API read",
            )?;
            if !matches!(api, Some((Api::Of(Backend::Msaa), _))) {
                return Ok(None);
            }
        }
        let client = self.platform.object(client_ids(window));
        let Some(client) = given(client, "a skipped window's parent read")? else {
            return Ok(None);
        };
        if !self.equal((&client, window), (above, window))? {
            return Ok(None);
        }
        let root = self.platform.object(Own::Root.ids(own));
        let Some(root) = given(root, "a skipped window's object read")? else {
            return Ok(None);
        };
        if !self.is_a_window(&root)? {
            return Ok(None);
        }
        crossing.client = Some((window, client));
        self.node_in(Object::Msaa(root), own).map(Some)
    }

    /// Whether `object`'s role is a window's.
    fn is_a_window(&mut self, object: &MsaaObject<P>) -> Call<bool> {
        let role = self.platform.field(object, Field::Role);
        Ok(given(role, "a skipped window's role read")? == Some(Value::I4(role::WINDOW)))
    }
}
