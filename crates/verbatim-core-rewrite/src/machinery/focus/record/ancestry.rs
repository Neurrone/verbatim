//! The focus ancestry's entries, and what a report tells of them.

use std::iter;

use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::{AppFailure, Identity, NodeApi, NodeWindow};

use super::{Ancestry, Instance, Kept};
use crate::features::announcement::{Presented, Reported, Shape};
use crate::features::{FocusRead, Placed};
use crate::machinery::control::ControlRef;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::object::Object;
use crate::machinery::settings::AppName;
use crate::objects::behaviours::{Behaviours, Composed, Is, Judged, Rules};

/// An ancestry as held, live or detached.
#[derive(Clone, Copy, Debug)]
pub(super) enum HeldAncestry<'a> {
    Live(&'a Ancestry<Kept>),
    Detached(&'a Ancestry<()>),
}

/// What was read of one control of the ancestry, its behaviours, and what was
/// said of it. It holds no reader's id, so it outlives the reader that read
/// it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) struct AncestryEntry {
    /// The API it was read through.
    pub(super) api: NodeApi,
    pub(super) identity: Option<Identity>,
    pub(super) window: NodeWindow,
    /// The name of the program serving its window, as of the commit.
    pub(super) app: AppName,
    /// What it reads as, as last read: by its commit, and each property since
    /// by the last change that told it whose read did not fail
    /// ([`Focus::read_again`](super::Focus::read_again)).
    pub(super) read: FocusRead,
    /// What its place alone reads.
    pub(super) placed: Placed,
    pub(super) composed: Composed,
    /// Whether it is a text that is not yet an edit field here
    /// ([`is_unported_text`]), chosen once, by its commit, as `composed` is.
    pub(super) unported_text: bool,
    pub(super) reported: Reported,
    /// Whether the walk of a later focus met it, so that an MSAA event of it is
    /// no longer the ancestor's: NVDA's walk made a second object of it, which
    /// took its place in `liveNVDAObjectTable`, though the first stays the
    /// focus ancestor (`api.py` 111 to 135).
    pub(super) met_again: bool,
}

/// The focus and its ancestors, nearest first, as reported.
#[derive(Clone, Debug)]
pub struct ReportedAncestry {
    /// The focus.
    pub(super) focus: ReportedFocus,
    /// Its ancestors, nearest first.
    pub(super) ancestors: Vec<ReportedEntry>,
}

/// What was read of the focus, as reported: what every entry has, and its
/// value.
#[derive(Clone, Debug)]
pub struct ReportedFocus {
    /// What every entry of the ancestry has.
    entry: ReportedEntry,
    /// Its value's read.
    value: Result<Option<String>, AppFailure>,
}

/// What was read of one control of the ancestry, as reported: each of its
/// role, name and states a read, a failure kept apart from none, as a
/// dumped node's are ([`crate::DumpedNode`]). An ancestor is reported
/// without its value.
#[derive(Clone, Debug)]
pub struct ReportedEntry {
    /// The API it was read through.
    api: NodeApi,
    /// Its role's read.
    role: Result<Option<Role>, AppFailure>,
    /// Its name's read.
    name: Result<Option<String>, AppFailure>,
    /// Its states' read.
    states: Result<Option<verbatim_model::StateSet>, AppFailure>,
    /// Its window.
    window: NodeWindow,
    /// Its program's name, as of the commit.
    app: AppName,
}

impl ReportedAncestry {
    /// A focus with two ancestors, each field set, each to a value no other
    /// field has, for a test of where each field goes.
    ///
    /// # Panics
    ///
    /// Never: the thread id it names is not 0.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    #[expect(clippy::expect_used, reason = "a test's thread id, not 0")]
    pub fn fixture() -> Self {
        use verbatim_model::{Pid, State, StateSet, ThreadId, WindowHandle};
        use verbatim_protocol::peer::{ProcessKey, ProcessRun, ProgramOf, ServedBy};

        let window = |handle, process| NodeWindow {
            handle,
            top_level: WindowHandle::of::<20>(),
            root_owner: WindowHandle::of::<21>(),
            process,
            program: ProgramOf::NotRead,
            thread: ThreadId::new(22).expect("not 0"),
        };
        let run = ProcessRun {
            pid: Pid::of::<11>(),
            created: 12,
        };
        Self {
            focus: ReportedFocus {
                entry: ReportedEntry {
                    api: NodeApi::Uia,
                    role: Ok(Some(Role::Button)),
                    name: Ok(Some("the focus's name".to_owned())),
                    states: Ok(Some(StateSet::new().with(State::Focused))),
                    window: window(
                        WindowHandle::of::<10>(),
                        ServedBy::Process(ProcessKey::Run(run)),
                    ),
                    app: AppName::of("the focus's app"),
                },
                value: Ok(Some("the focus's value".to_owned())),
            },
            ancestors: vec![
                ReportedEntry {
                    api: NodeApi::Msaa,
                    role: Ok(Some(Role::Pane)),
                    name: Ok(Some("the parent's name".to_owned())),
                    states: Ok(Some(StateSet::new().with(State::Focusable))),
                    window: window(
                        WindowHandle::of::<13>(),
                        ServedBy::Process(ProcessKey::Unopenable(Pid::of::<14>())),
                    ),
                    app: AppName::of("the parent's app"),
                },
                ReportedEntry {
                    api: NodeApi::Window,
                    role: Err(AppFailure::TimedOut),
                    name: Err(AppFailure::Unreadable),
                    states: Ok(None),
                    window: window(WindowHandle::of::<15>(), ServedBy::Plain),
                    app: AppName::NotRead,
                },
            ],
        }
    }

    /// The focus.
    #[must_use]
    pub const fn focus(&self) -> &ReportedFocus {
        &self.focus
    }

    /// Its ancestors, nearest first.
    #[must_use]
    pub fn ancestors(&self) -> &[ReportedEntry] {
        &self.ancestors
    }
}

impl ReportedFocus {
    /// What every entry of the ancestry has.
    #[must_use]
    pub const fn entry(&self) -> &ReportedEntry {
        &self.entry
    }

    /// Its value's read.
    #[must_use]
    pub const fn value(&self) -> &Result<Option<String>, AppFailure> {
        &self.value
    }

    pub(super) fn of(focus: &AncestryEntry) -> Self {
        Self {
            entry: ReportedEntry::of(focus),
            value: focus.read.value().map(Option::<&_>::cloned),
        }
    }
}

impl ReportedEntry {
    /// The API it was read through.
    #[must_use]
    pub const fn api(&self) -> NodeApi {
        self.api
    }

    /// Its role's read.
    #[must_use]
    pub const fn role(&self) -> &Result<Option<Role>, AppFailure> {
        &self.role
    }

    /// Its name's read.
    #[must_use]
    pub const fn name(&self) -> &Result<Option<String>, AppFailure> {
        &self.name
    }

    /// Its states' read.
    #[must_use]
    pub const fn states(&self) -> &Result<Option<verbatim_model::StateSet>, AppFailure> {
        &self.states
    }

    /// Its window.
    #[must_use]
    pub const fn window(&self) -> &NodeWindow {
        &self.window
    }

    /// Its program's name, as of the commit.
    #[must_use]
    pub const fn app(&self) -> &AppName {
        &self.app
    }

    pub(super) fn of(entry: &AncestryEntry) -> Self {
        Self {
            api: entry.api,
            role: entry.read.role().map(Option::<&_>::copied),
            name: entry.read.name().map(Option::<&_>::cloned),
            states: entry.read.states().map(Option::<&_>::copied),
            window: entry.window.clone(),
            app: entry.app.clone(),
        }
    }
}

impl<'a> HeldAncestry<'a> {
    /// Its focus.
    pub(super) const fn focus(self) -> &'a AncestryEntry {
        match self {
            Self::Live(ancestry) => &ancestry.focus,
            Self::Detached(ancestry) => &ancestry.focus,
        }
    }

    /// Which focus it is.
    pub(super) const fn instance(self) -> Instance {
        match self {
            Self::Live(ancestry) => ancestry.instance,
            Self::Detached(ancestry) => ancestry.instance,
        }
    }

    /// Whether the desktop is above its outermost entry since its walk took
    /// the most ancestors it may.
    pub(super) const fn limited(self) -> bool {
        match self {
            Self::Live(ancestry) => ancestry.limited,
            Self::Detached(ancestry) => ancestry.limited,
        }
    }

    /// Its entries, the focus first, then each ancestor, nearest first.
    pub(super) fn entries(self) -> Box<dyn Iterator<Item = &'a AncestryEntry> + 'a> {
        match self {
            Self::Live(ancestry) => {
                let ancestors = ancestry.ancestors.iter().map(|(entry, _)| entry);
                Box::new(iter::once(&ancestry.focus).chain(ancestors))
            }
            Self::Detached(ancestry) => {
                let ancestors = ancestry.ancestors.iter().map(|(entry, ())| entry);
                Box::new(iter::once(&ancestry.focus).chain(ancestors))
            }
        }
    }

    /// Each entry's program's name, the focus's first, then each
    /// ancestor's, nearest first.
    pub(super) fn names(self) -> impl Iterator<Item = &'a AppName> {
        self.entries().map(|entry| &entry.app)
    }

    /// Whether `control` is its focus or one of its ancestors.
    pub(super) fn holds(self, control: &Identity) -> bool {
        let mut entries = self.entries();
        entries.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(control)))
    }
}

impl AncestryEntry {
    /// A control read, of the program `app`, with its behaviours chosen, of
    /// which nothing was said yet.
    pub(in crate::machinery::focus) fn new(object: Object, app: AppName) -> Self {
        let Object {
            identity,
            window,
            read,
            placed,
            cell: _,
            class,
            behaviours,
        } = object;
        Self {
            api: class.api(),
            identity,
            window,
            app,
            unported_text: is_unported_text(class.api(), &read, behaviours),
            read,
            placed,
            composed: Composed::new(behaviours),
            reported: Reported::default(),
            met_again: false,
        }
    }

    /// Whether NVDA finds it equal to the node read through `api` in
    /// `window` as plain windows, which have no identity: two of one handle
    /// (`Window._isEqual`, `NVDAObjects/window/__init__.py` 187 to 188).
    pub(super) fn is_plain_window(&self, api: NodeApi, window: &NodeWindow) -> bool {
        self.api == NodeApi::Window && api == NodeApi::Window && self.window.handle == window.handle
    }

    /// Whether NVDA finds it equal to `other`, by identity, or as plain windows.
    pub(super) fn is_same_as(&self, other: &Self) -> bool {
        let identities = self.identity.as_ref().zip(other.identity.as_ref());
        identities.is_some_and(|(one, other)| one.is(other))
            || self.is_plain_window(other.api, &other.window)
    }

    /// Whether it is the desktop window.
    pub(super) fn is_desktop(&self) -> bool {
        self.composed.behaviours().has(Is::Desktop)
    }

    /// The control it is, with `node`.
    pub(super) fn control<N>(&self, node: N) -> ControlRef<N> {
        ControlRef::new(self.identity.clone(), self.window.clone(), node)
    }

    /// What the presentability rules read of it: by the API that read it, with UI Automation's content flag or MSAA's address and
    /// its window's system menu, a failed read of either taken as absent.
    pub(super) fn shape(&self) -> Shape {
        let flag = |read: Result<Option<&bool>, _>| read.or_empty() == Some(&true);
        let identity = self.identity.as_ref();
        match self.api {
            NodeApi::Msaa | NodeApi::Ia2 => Shape::Object {
                at: identity.and_then(Identity::event_ids),
                system_menu: flag(self.read.system_menu()),
                page: self.composed.has(Is::PageObject),
            },
            NodeApi::Uia if identity.is_some() => Shape::Element {
                content: flag(self.read.is_content()),
            },
            NodeApi::Uia | NodeApi::Window => Shape::Unknown,
        }
    }

    /// What it is presented as.
    pub(super) fn presented(&self) -> Presented {
        self.presented_as(&self.read)
    }

    /// What it is presented as when it reads as `read`.
    pub(super) fn presented_as(&self, read: &FocusRead) -> Presented {
        let behaviours = self.composed.behaviours();
        let behaviours = Judged::chosen(behaviours);
        Presented::of(read, &self.placed, behaviours, &Rules::loaded())
    }
}

/// Whether a control that `read` as this through `api`, with `behaviours`, is a
/// text read through MSAA that is not yet an edit field here: `IAccessible2`'s,
/// by its role or its editable state, as NVDA chooses
/// `EditableTextWithAutoSelectDetection` as it makes the object
/// (`NVDAObjects/IAccessible/__init__.py` 595 to 597), whose
/// `event_valueChange` says nothing (2019 to 2023); and any other of the edit
/// field's role.
// TODO(port): both as edit fields; and an MSAA edit field with neither
// `IAccessible2` nor a caret of its own (`UnidentifiedEdit`), whose value
// NVDA says.
fn is_unported_text(api: NodeApi, read: &FocusRead, behaviours: Behaviours) -> bool {
    let ia2 = api == NodeApi::Ia2;
    let editable = |states: &StateSet| states.contains(State::Editable);
    !behaviours.has(Is::EditableText)
        && (ia2 || api == NodeApi::Msaa)
        && (read.role().or_empty() == Some(&Role::EditableText)
            || (ia2 && read.states().or_empty().is_some_and(editable)))
}

/// An ancestry entry's fields, as
/// [`Focus::ancestry_fields`](super::Focus::ancestry_fields) gives them.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EntryFields {
    pub(crate) identity: Option<String>,
    pub(crate) window: u64,
    pub(crate) app: String,
    pub(crate) read: String,
    pub(crate) placed: String,
    pub(crate) composed: String,
    pub(crate) reported: String,
}
