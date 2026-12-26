//! The focus ancestry, what it holds of its reader, and what a report tells of
//! it.

use std::collections::BTreeMap;
use std::iter;

use verbatim_model::Role;
use verbatim_protocol::peer::{AppFailure, NodeApi, NodeRef, NodeWindow};

use super::{Instance, LastSelection, Review};
use crate::features::FocusSlot;
use crate::features::announcement::Reported;
use crate::machinery::control::Reached;
use crate::machinery::focus::WhichControl;
use crate::machinery::object::Control;
use crate::machinery::settings::AppName;
use crate::machinery::tickets::Ticket;

/// The focus and its ancestors, nearest first. An ancestry cannot lack its
/// focus. What was read of them stands apart from their nodes, so that it is
/// kept when their reader ends.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Ancestry {
    pub(super) focus: AncestryEntry,
    /// Its ancestors.
    above: Vec<AncestryEntry>,
    /// Whether its walk ended at [`MOST_ANCESTORS`](super::MOST_ANCESTORS), so
    /// that the desktop is above its outermost entry, whatever that one's window.
    pub(super) limited: bool,
    /// `None` once the reader that kept one of them ended: it is detached.
    pub(super) nodes: Option<Nodes>,
}

/// What a live ancestry holds of its reader, and what goes with that.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Nodes {
    /// The focus's.
    pub(super) reach: Reach,
    /// The ancestors', nearest first. One past its end is not kept.
    above: Vec<Kept>,
    /// The late results begun for this focus, one place each.
    pub(super) late: BTreeMap<FocusSlot, Ticket>,
}

/// An ancestor's node, by which a later walk meets an MSAA ancestor, which
/// has no runtime id, by NVDA's equality (`api.py` 98 to 147).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum Kept {
    /// The program's outpost keeps it as this node.
    Node(#[serde(with = "crate::machinery::saved::held")] NodeRef),
    /// It was read by the listener, which keeps nothing for Core.
    Unkept,
}

/// Whether the program's node of the focus was found.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum Reach {
    /// It was, and is watched.
    Watched(Watched),
    /// Its program reports another element focused.
    Unfound,
    /// Its program stopped answering before it was found, so the next key asks
    /// for it again; with the ticket of the search that is out, if one is, which
    /// goes with this focus, and beside which none is begun.
    Unanswered(Option<Ticket>),
}

/// The focus's node, with what is kept of it while it is watched.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) struct Watched {
    #[serde(with = "crate::machinery::saved::held")]
    pub(in crate::machinery::focus) node: NodeRef,
    pub(in crate::machinery::focus) watch: Ticket,
    /// The review position in it.
    pub(in crate::machinery::focus) review: Review,
    /// The selection last read of its text, from its announcement on.
    pub(in crate::machinery::focus) selection: Option<LastSelection>,
}

/// One control of the ancestry, and what was said of it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct AncestryEntry {
    /// Which object it is. Another commit that keeps it keeps this, as a
    /// reattach does, being no focus of its own.
    instance: Instance,
    /// It as it was read.
    pub(super) control: Control,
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

    pub(super) fn of(focus: &Control) -> Self {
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

    pub(super) fn of(entry: &Control) -> Self {
        Self {
            api: entry.api(),
            role: entry.read.role().map(Option::<&_>::copied),
            name: entry.read.name().map(Option::<&_>::cloned),
            states: entry.read.states().map(Option::<&_>::copied),
            window: entry.window.clone(),
            app: entry.app().clone(),
        }
    }
}

impl Ancestry {
    /// The ancestry of `focus`, reached by `reach`: above it what its walk took,
    /// `walked`, nearest first, then what `held` has from the place `met` on,
    /// where the walk met it. `most` is whether the walk took the most ancestors.
    /// This alone joins the two lists, so that a node stays at its entry's place.
    /// The late results stay with a focus that is the same control.
    pub(super) fn join(
        (focus, reach): (AncestryEntry, Reach),
        walked: Vec<(AncestryEntry, Kept)>,
        most: bool,
        held: Option<Self>,
        met: Option<usize>,
    ) -> Self {
        let (mut above, mut kept): (Vec<_>, Vec<_>) = walked.into_iter().unzip();
        let mut limited = most;
        let mut late = BTreeMap::new();
        if let Some(held) = held {
            // A focus that was itself in the ancestry held is met first, and
            // NVDA's walk goes no further.
            let is_focus = |held: &AncestryEntry| held.control.is_same_as(&focus.control);
            let met_again = !held.entries().any(is_focus);
            let same = is_focus(&held.focus);
            if let Some(met) = met {
                limited = held.limited;
                let mut entries = iter::once(held.focus).chain(held.above).skip(met);
                above.extend(entries.next().map(|mut entry| {
                    entry.met_again |= met_again;
                    entry
                }));
                above.extend(entries);
            }
            if let Some(nodes) = held.nodes {
                // The old focus's node, its watch dropped, stays its entry's
                // if the new ancestry keeps it.
                let node = match nodes.reach {
                    Reach::Watched(watched) => Kept::Node(watched.node),
                    Reach::Unfound | Reach::Unanswered(_) => Kept::Unkept,
                };
                if let Some(met) = met {
                    kept.extend(iter::once(node).chain(nodes.above).skip(met));
                }
                if same {
                    late = nodes.late;
                    late.retain(|slot, _| slot.outlives_a_repeat());
                }
            }
        }
        let nodes = Some(Nodes {
            reach,
            above: kept,
            late,
        });
        Self {
            focus,
            above,
            limited,
            nodes,
        }
    }

    /// Its entries, the focus first, then each ancestor, nearest first.
    pub(super) fn entries(&self) -> impl DoubleEndedIterator<Item = &AncestryEntry> {
        iter::once(&self.focus).chain(&self.above)
    }

    /// The same, to change.
    pub(super) fn entries_mut(&mut self) -> impl Iterator<Item = &mut AncestryEntry> {
        iter::once(&mut self.focus).chain(&mut self.above)
    }

    /// Whether its focus's node was found, `None` while it is detached.
    pub(super) fn reach(&self) -> Option<&Reach> {
        self.nodes.as_ref().map(|nodes| &nodes.reach)
    }

    /// The node of the entry at `place`, while one is kept.
    pub(super) fn node(&self, place: usize) -> Option<&NodeRef> {
        self.nodes.as_ref()?.each().nth(place)?
    }
}

impl Nodes {
    /// Those of a focus attached again, reached by `reach`: its ancestors keep
    /// none.
    pub(super) const fn reattached(reach: Reach) -> Self {
        Self {
            reach,
            above: Vec::new(),
            late: BTreeMap::new(),
        }
    }

    /// Each node kept, by the places of the ancestry's entries.
    pub(super) fn each(&self) -> impl Iterator<Item = Option<&NodeRef>> {
        let focus = match &self.reach {
            Reach::Watched(watched) => Some(&watched.node),
            Reach::Unfound | Reach::Unanswered(_) => None,
        };
        let above = self.above.iter().map(|kept| match kept {
            Kept::Node(node) => Some(node),
            Kept::Unkept => None,
        });
        iter::once(focus).chain(above)
    }
}

impl Reach {
    /// The focus's node, as a handle to it has it.
    pub(super) fn found(&self) -> Reached {
        match self {
            Self::Watched(watched) => Some(watched.node.clone()).into(),
            Self::Unfound => Reached::NoNode,
            Self::Unanswered(_) => Reached::Unanswered,
        }
    }
}

impl AncestryEntry {
    /// The object `instance`, read as `control`, of which nothing was said yet.
    pub(super) fn new(instance: Instance, control: Control) -> Self {
        Self {
            instance,
            control,
            reported: Reported::default(),
            met_again: false,
        }
    }

    /// Which object it is.
    pub(super) const fn instance(&self) -> Instance {
        self.instance
    }

    /// Which control it is.
    pub(crate) fn which(&self) -> WhichControl {
        WhichControl::object(self.instance, self.control.identity.clone())
    }

    /// It as it was read.
    pub(crate) const fn control(&self) -> &Control {
        &self.control
    }

    /// What was last said of it.
    pub(crate) const fn reported(&self) -> &Reported {
        &self.reported
    }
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
