//! The MSAA events that the drain queues, each made here alone, of an event it heard and
//! of its window as it read it.

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Identity, ProcessKey, ProgramOf, WinEvent};
use verbatim_rule_types::ProgramName;

use super::ordered_win_event_limiter::Heard;
use super::sorted::Other;
use crate::control_behaviours::behaviours::Is;
use crate::core::Core;
use crate::machinery::commands_and_events::commands::AncestryNode;
use crate::machinery::commands_and_events::event::{EventMsaa, EventObject, ToldIn};
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::commands_and_events::event_judging::{HookWindow, RuleEvent};
use crate::machinery::cx::Cx;
use crate::machinery::focus::WhichFocus;
use crate::machinery::processes::question_subject::{Thing, served};
use crate::machinery::reducer::{Decision, Dropped};
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// A window of an accepted event as the drain read it: its facts, the process that serves
/// it, as Core records it, and the program that owns it, which the read of a hung window
/// does not say.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Seen {
    pub(super) facts: Box<WindowFacts>,
    pub(super) serving: ProcessKey,
    pub(super) owner: ProgramOf,
}

impl Seen {
    /// The program's object in this window, which no reader keeps.
    pub(super) fn thing(&self) -> Thing {
        Thing::in_window(&self.facts, self.serving, self.owner.clone())
    }

    /// Its handle.
    pub(super) const fn handle(&self) -> WindowHandle {
        self.facts.window.handle
    }
}

/// An MSAA event of the object it names.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct MsaaEvent {
    event: Other,
    object: i32,
    child: i32,
    seen: Seen,
}

impl MsaaEvent {
    /// The event `heard`, sorted as `event`, in the window `seen`.
    pub(super) const fn drained(heard: &Heard, event: Other, seen: Seen) -> Self {
        let ids = heard.tell().ids;
        Self {
            event,
            object: ids.object,
            child: ids.child,
            seen,
        }
    }

    /// What happened.
    pub(in crate::machinery) const fn event(&self) -> WinEvent {
        self.event.event()
    }

    /// Its window, and the process that serves it.
    pub(in crate::machinery) const fn told_in(&self) -> ToldIn<'_> {
        (Ok(Some(&self.seen.facts)), self.seen.serving)
    }

    /// It as the rules of `by` see it, whose control's window is of `program`. `None` for a
    /// kind that no rule can name.
    pub(in crate::machinery) fn for_rules<'a>(
        &'a self,
        program: Option<&'a ProgramName>,
        by: &'a Generation,
    ) -> Option<RuleEvent<'a>> {
        let facts = &self.seen.facts;
        let window = HookWindow::Read { facts, program };
        RuleEvent::msaa(self.event(), self.ids(), window, by)
    }

    const fn ids(&self) -> MsaaIds {
        MsaaIds {
            window: self.seen.handle(),
            object: self.object,
            child: self.child,
        }
    }

    /// Which object it names.
    pub(in crate::machinery) const fn identity(&self) -> Identity {
        Identity::object(self.ids())
    }

    /// The object it names, as its window's program is asked for it.
    fn object(&self) -> EventMsaa {
        let Seen {
            facts,
            serving,
            owner,
        } = &self.seen;
        let window = served(facts, *serving, owner.clone());
        EventMsaa::of(window, *serving, self.object, self.child)
    }

    /// The control it is about: the focus or the ancestor of it that its
    /// ids name ([`FocusView::named_by`](crate::machinery::focus::FocusView::named_by)), if
    /// a handler acts on its kind there, and else its object. The drain made an object of
    /// the ids, as `winEventToNVDAEvent` does, where NVDA finds the object it holds already
    /// (`IAccessibleHandler/__init__.py` 583 to 594, 681 to 691).
    pub(in crate::machinery) fn on(&self, cx: &Cx) -> On {
        let object = self.object();
        match held(cx, self.event(), &object) {
            Some(node) => On::from(node),
            None => On::Element(EventObject::Msaa(object)),
        }
    }
}

/// Of which controls of the focus ancestry a handler acts on an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActsOn {
    /// The focus and its ancestors.
    Ancestry,
    /// The focus alone, as NVDA says these of it alone (`NVDAObjects/__init__.py` 1403 to
    /// 1419).
    Focus,
    /// The same, unless its text changed, of which nothing is said.
    FocusButText,
    /// None.
    Nothing,
}

impl ActsOn {
    const fn of(event: WinEvent) -> Self {
        match event {
            WinEvent::StateChange
            | WinEvent::Selection
            | WinEvent::SelectionAdd
            | WinEvent::SelectionRemove
            | WinEvent::SelectionWithin => Self::Ancestry,
            WinEvent::NameChange | WinEvent::DescriptionChange => Self::Focus,
            WinEvent::ValueChange => Self::FocusButText,
            WinEvent::Focus
            | WinEvent::Foreground
            | WinEvent::MenuStart
            | WinEvent::MenuEnd
            | WinEvent::PopupStart
            | WinEvent::PopupEnd
            | WinEvent::SwitchEnd
            | WinEvent::DesktopSwitch { .. }
            | WinEvent::ScrollingStart
            | WinEvent::Alert
            | WinEvent::Show
            | WinEvent::Hide
            | WinEvent::Destroy
            | WinEvent::SystemCaret
            | WinEvent::LiveRegionChange
            | WinEvent::Ia2CaretMoved
            | WinEvent::Ia2DocumentLoadComplete
            | WinEvent::Ia2AttributeChanged
            | WinEvent::Ia2PageChanged => Self::Nothing,
        }
    }
}

/// The focus or the ancestor of it that `object` is, where a handler acts on `event`
/// there.
fn held(cx: &Cx, event: WinEvent, object: &EventMsaa) -> Option<AncestryNode> {
    let acts_on = ActsOn::of(event);
    if acts_on == ActsOn::Nothing {
        return None;
    }
    let ids = object.ids().event_ids();
    let by = |core: &Core, ids: &verbatim_model::objects::EventIds| core.focus().named_by(*ids);
    let node = cx.read_for(by, ids)?;
    if acts_on != ActsOn::Ancestry && matches!(node, AncestryNode::Ancestor(_)) {
        return None;
    }
    let is_text = acts_on == ActsOn::FocusButText
        && cx.read(|core| {
            let focused = core.focus().focused();
            focused.is_some_and(|focus| focus.composed().has(Is::UnportedText))
        });
    (!is_text).then_some(node)
}

/// An MSAA caret event, sent to the last queued focus as NVDA's `processGenericWinEvent`
/// queues `caret` on it (`IAccessibleHandler/__init__.py` 634 to 667).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct MsaaCaret {
    to: WhichFocus,
    seen: Seen,
}

impl MsaaCaret {
    /// One in the window `seen`, sent to the focus `to`.
    pub(super) const fn drained(to: WhichFocus, seen: Seen) -> Self {
        Self { to, seen }
    }

    /// The focus it was sent to.
    pub(in crate::machinery) const fn to(&self) -> &WhichFocus {
        &self.to
    }

    /// Its window, and the process that serves it.
    pub(in crate::machinery) const fn told_in(&self) -> ToldIn<'_> {
        (Ok(Some(&self.seen.facts)), self.seen.serving)
    }

    /// The focus it was sent to: at its turn every focus queued before it has been committed
    /// or refused, and it runs on the committed focus if that is the same control
    /// ([`FocusView::is_control`](crate::machinery::focus::FocusView::is_control)), as
    /// NVDA's caret handlers act only on the focus object. Else it is dropped.
    pub(in crate::machinery) fn on(&self, cx: &Cx) -> Option<On> {
        let focused = |core: &Core, to: &WhichFocus| {
            let focus = core.focus();
            focus.handle().filter(|_| focus.is_control(to))
        };
        let focus = cx.read_for(focused, self.to.clone());
        if focus.is_none() {
            cx.note(Decision::Dropped(Dropped::NotFocus));
        }
        focus.map(On::Focus)
    }
}
