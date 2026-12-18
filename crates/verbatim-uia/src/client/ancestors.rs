//! An element's ancestors, read together and walked until one stops the walk.

use verbatim_log::{self as log, Category};
use verbatim_model::{NodeSnapshot, Tenths};

use super::Uia;
use verbatim_windows_calls::failure::{Call, CallError};

use crate::registry::Interning;
use crate::shape::{Ancestor, Cached, Direction, Live, Request};

/// Told of an ancestor a walk steps to, by its runtime id and its own
/// window, if it has one ([`AncestorStops::visited`]).
pub type Visited<'a> = &'a dyn Fn(&[i32], Option<isize>);

/// Where an ancestor walk ([`Uia::ancestors`]) stops short of the root.
#[derive(Clone, Copy)]
pub struct AncestorStops<'a> {
    /// Whether a window is read through the other API: the walk stops at
    /// its root element and returns its handle.
    pub read_by_other_api: &'a dyn Fn(isize) -> bool,
    /// Whether a reported ancestor is already known: the walk stops there.
    pub known: &'a dyn Fn(verbatim_model::NodeId) -> bool,
    /// Whether the walk's time is up, checked before each hop and after a
    /// hop that fails: it then gives up, reporting the chain as incomplete.
    pub out_of_time: Option<&'a dyn Fn() -> bool>,
    /// Told of each ancestor the walk steps to, nearest first, reported or
    /// not, by its runtime id and its own window, if it has one, unless it is
    /// the root of a window read through the other API: the raw view's
    /// chain, by which an element is found again from a window
    /// down its runtime ids.
    pub visited: Option<Visited<'a>>,
}

/// How an ancestor walk ended ([`Uia::ancestors`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AncestorWalk {
    /// It reached the root, a window read through the other API, or the
    /// process boundary.
    Complete,
    /// It reached this known ancestor, the outermost one in the chain.
    MetKnown(verbatim_model::NodeId),
    /// It ran out of time, or it reached its hop limit with ancestors left:
    /// the chain is completed by plain windows from this window, included:
    /// the outermost element's nearest window, or its parent window when
    /// that element is the window's own
    /// ([`plain_windows_start`](verbatim_win32::provider::plain_windows_start)), `None` when not
    /// known (`books/dev/src/reference/adr/0001-focus.md`, "When an application's call fails").
    Cut(Option<isize>),
    /// A step to a parent failed this way from an element below the root,
    /// UIA's transaction timeout among the ways: in the raw view a
    /// top-level window's parent is the root, so a missing parent below it
    /// is abnormal, and the chain goes on from this window's own object,
    /// the parent window of the outermost element's nearest window, as
    /// NVDA reads the window hierarchy when its parent read fails
    /// (`NVDAObjects/UIA/__init__.py` 2142 to 2145,
    /// `NVDAObjects/window/__init__.py` 287 to 293); `None` for none.
    Failed(FailedHop, Option<isize>),
}

/// What an activation did ([`Uia::activate`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activation {
    /// A pattern's method was called: with the action's name, "invoke"
    /// for `Invoke` and none for the others.
    Performed(Option<verbatim_model::ActionName>),
    /// The element supports none of the three patterns, NVDA's
    /// `NotImplementedError`, after which its review activate tries the
    /// parent.
    NoAction,
}

/// How a walk's step to a parent failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailedHop {
    /// The step failed so, UIA's transaction timeout among the ways.
    Error(CallError),
    /// The step answered no parent. (A provider whose own `Navigate` fails
    /// with `E_FAIL` reaches the client as no parent, verified against
    /// mockapp's `answer-parent`.)
    NoParent,
}

/// One ancestor as another process read it from its cached element
/// ([`Uia::ancestor_chain_from_parts`]): its parts, its own native window
/// handle, if it has one, and whether UIA counts it both a control and
/// content ([`Ancestor::is_control_and_content`]).
#[derive(Clone, Debug, PartialEq)]
pub struct AncestorParts {
    /// The ancestor's cached parts.
    pub parts: crate::map::CachedUiaParts,
    /// Its own native window handle, `None` for an element that is not a
    /// window.
    pub hwnd: Option<isize>,
    /// Whether it is both a control and content element.
    pub content: bool,
}

impl Uia {
    /// Walks the chain of ancestors of `element`, each read as an
    /// [`Ancestor`] filled by `request`: its node for the report, and its
    /// description whatever the theme, for the layout judgment. One hop at
    /// a time over the raw view, each hop its own cross-process round trip
    /// (`GetParentElementBuildCache`), the per-hop walk NVDA shipped for
    /// years; the outpost reads a focus's ancestors in one remote operation
    /// instead (`verbatim_uia_rops::focus_ancestry`, then
    /// [`ancestors_from`](Self::ancestors_from)) and keeps this walk for
    /// windows read the classic way. Capped at `max_hops` ancestors;
    /// returned outermost first. Cross-process; the outpost's worker only,
    /// guarded by the caller's deadline, since a hung provider can stall
    /// any hop.
    ///
    /// The walk stops at an ancestor that is the root element of a window
    /// `stops.read_by_other_api` claims, and returns that window's handle
    /// with the chain below it, so the caller can continue through the
    /// other API, as NVDA switches API when a walk crosses into a window
    /// read through it (`correctAPIForRelation`). It also stops at the
    /// first reported ancestor `stops.known` recognizes, from the previous
    /// focus's chain, with that ancestor outermost, as NVDA's focus
    /// ancestry stops where it meets the previous focus's ancestors; and
    /// when `stops.out_of_time` says its time is up, or a step past the hop
    /// limit finds a parent, reporting the chain as cut
    /// ([`AncestorWalk::Cut`]); and at a hop that fails, by UIA's
    /// transaction timeout or otherwise, or finds no parent, from an
    /// element below the root, reporting where the chain goes on
    /// ([`AncestorWalk::Failed`]): only the root ends a complete walk, the
    /// root itself unreported. Every ancestor below it is reported, with
    /// whether UI Automation counts it a control and content, for Core to
    /// judge ([`verbatim_model::NodeDetails::uia_layout`]).
    /// `nearest` is `element`'s nearest window, from which the outermost
    /// element's is followed ([`outermost_nearest_window`](verbatim_win32::provider::outermost_nearest_window)),
    /// `None` when not known.
    ///
    /// The walk never steps across the process boundary: before each hop,
    /// from an element whose own window, `element_window` for `element`
    /// and the cached handle for an ancestor, has a parent window, or a
    /// visible owner for a top-level window, that another process serves
    /// ([`parent_across_process_boundary`](verbatim_win32::provider::parent_across_process_boundary)),
    /// it stops and returns that parent or owner window as the window to
    /// continue through the other API, local calls only
    /// (`books/dev/src/explanation/design/listener-without-connections.md`, section 4.3).
    ///
    /// The automation id of the walk's first step, `element`'s raw-view
    /// parent, is put in `parent_automation_id` when the step finds it,
    /// whether or not the parent is reported, for Core's rules for an
    /// application's elements (decision D6); it is left as it is
    /// otherwise.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the tree walker itself cannot be created;
    /// a hop that fails or finds no parent is not an error, it ends the
    /// walk as above.
    pub fn ancestors(
        &self,
        (element, element_window, nearest): (&Live, Option<isize>, Option<isize>),
        request: &Request<Ancestor>,
        registry: &dyn Interning,
        (max_hops, parent_automation_id): (u32, &mut Option<String>),
        stops: &AncestorStops<'_>,
    ) -> Call<(Vec<NodeSnapshot>, Option<isize>, AncestorWalk)> {
        let out_of_time = stops.out_of_time;
        let walker = self.raw_view_walker()?;
        let mut chain = Vec::new();
        let mut current = element.clone();
        let mut current_window = element_window;
        // The outermost element's nearest window, followed as the walk goes.
        let mut trail = vec![element_window];
        let outermost = |trail: &[Option<isize>]| {
            verbatim_win32::provider::outermost_nearest_window(nearest, trail.iter().copied())
        };
        let cut_from = |trail: &[Option<isize>]| {
            verbatim_win32::provider::plain_windows_start(nearest, trail.iter().copied())
        };
        let started = std::time::Instant::now();
        let mut hops = 0u32;
        let log = |hops: u32, ending: &str| {
            log::debug!(
                Category::Uia,
                hops,
                ending,
                elapsed_ms = %Tenths::of(started.elapsed()),
                "UIA ancestor walk"
            );
        };
        let ran_out = |hops: u32| {
            log::handled!(
                Category::Uia,
                hops,
                elapsed_ms = %Tenths::of(started.elapsed()),
                "UIA ancestor walk ran out of time"
            );
        };
        let out_of_time = || out_of_time.is_some_and(|out_of_time| out_of_time());
        loop {
            if out_of_time() {
                chain.reverse();
                ran_out(hops);
                return Ok((chain, None, AncestorWalk::Cut(cut_from(&trail))));
            }
            if let Some(across) =
                current_window.and_then(verbatim_win32::provider::parent_across_process_boundary)
            {
                chain.reverse();
                log(hops, "below the process boundary");
                return Ok((chain, Some(across), AncestorWalk::Complete));
            }
            hops = hops.saturating_add(1);
            let step = match current.walk(&walker, Direction::Parent, request) {
                Ok(Some(parent)) => Ok(parent),
                Ok(None) => Err(FailedHop::NoParent),
                Err(error) => Err(FailedHop::Error(error)),
            };
            let parent = match step {
                Ok(parent) => parent,
                // A hop that ran past the deadline is an incomplete chain.
                // The root has no parent, which ends the chain as known;
                // any other failed hop, UIA's transaction timeout among
                // them, or one that finds no parent, from an element below
                // the root leaves the chain unknown, as NVDA's parent read
                // falls back to the window hierarchy when it fails, whatever
                // the error. Telling the root is local, and asked only here.
                Err(hop) => {
                    chain.reverse();
                    if out_of_time() {
                        ran_out(hops);
                        return Ok((chain, None, AncestorWalk::Cut(cut_from(&trail))));
                    }
                    let at_root = self
                        .root_element()
                        .and_then(|root| crate::com::runtime_id(&root))
                        .is_ok_and(|root| root == current.runtime_id());
                    if at_root {
                        log(hops, "root");
                        return Ok((chain, None, AncestorWalk::Complete));
                    }
                    log::handled!(
                        Category::Uia,
                        hops,
                        ?hop,
                        elapsed_ms = %Tenths::of(started.elapsed()),
                        "UIA ancestor walk ended at a failed step below the root"
                    );
                    let onward =
                        outermost(&trail).and_then(verbatim_win32::provider::parent_window);
                    return Ok((chain, None, AncestorWalk::Failed(hop, onward)));
                }
            };
            // A parent past the hop limit is an ancestor left: the chain is
            // cut, the parent not taken.
            if hops > max_hops {
                chain.reverse();
                log(hops, "hop limit");
                return Ok((chain, None, AncestorWalk::Cut(cut_from(&trail))));
            }
            let read = parent.read();
            current_window = read.node.role.hwnd;
            trail.push(current_window);
            if hops == 1 {
                *parent_automation_id = read.automation_id;
            }
            match take_shaped_ancestor(&parent, registry, stops, &mut chain) {
                Taken::Continue => current = parent.live().clone(),
                Taken::Crossed(hwnd) => {
                    chain.reverse();
                    log(hops, "crossed into MSAA");
                    return Ok((chain, Some(hwnd), AncestorWalk::Complete));
                }
                Taken::Known(id) => {
                    chain.reverse();
                    log(hops, "met a known ancestor");
                    return Ok((chain, None, AncestorWalk::MetKnown(id)));
                }
                Taken::Desktop => {
                    chain.reverse();
                    log(hops, "root");
                    return Ok((chain, None, AncestorWalk::Complete));
                }
            }
        }
    }

    /// The same result as [`ancestors`](Self::ancestors), from `parents`
    /// already fetched as [`Ancestor`]s, nearest first, as one remote
    /// operation returns them: the same stops at a window read through the
    /// other API and at a known ancestor, and the same filtering of what is
    /// reported. A fetch cut short by a depth limit, or ended by a failed
    /// step, is reported as complete up to there: the caller, which knows
    /// how the fetch ended, completes the chain.
    #[must_use]
    pub fn ancestors_from(
        parents: &[Cached<Ancestor>],
        registry: &dyn Interning,
        stops: &AncestorStops<'_>,
    ) -> (Vec<NodeSnapshot>, Option<isize>, AncestorWalk) {
        chain_of(parents, |parent, chain| {
            take_shaped_ancestor(parent, registry, stops, chain)
        })
    }

    /// The same result as [`Uia::ancestors_from`], from ancestors
    /// another process read and sent as their parts ([`AncestorParts`]),
    /// nearest first: the focus listener reads a focus's ancestors from the
    /// event's own element, and the outpost, which cannot receive that
    /// element (`books/dev/src/reference/adr/0001-focus.md`, "Who reads a UI Automation focus"),
    /// reports them
    /// from this. Each node is minted from its runtime id with no element
    /// kept; the same stops and the same filtering apply.
    #[must_use]
    pub fn ancestor_chain_from_parts(
        parents: &[AncestorParts],
        registry: &dyn Interning,
        stops: &AncestorStops<'_>,
    ) -> (Vec<NodeSnapshot>, Option<isize>, AncestorWalk) {
        chain_of(parents, |parent, chain| {
            take_ancestor_parts(parent, registry, stops, chain)
        })
    }
}

/// What one ancestor did to a walk ([`take_shaped_ancestor`]).
enum Taken {
    /// The walk goes on to the next parent.
    Continue,
    /// The ancestor is the root of a window read through the other API.
    Crossed(isize),
    /// The ancestor was reported and is already known.
    Known(verbatim_model::NodeId),
    /// The ancestor is the desktop's root, which ends the chain unreported,
    /// since a focus's chain ends below the desktop.
    Desktop,
}

/// The chain of ancestors already read, `parents`, nearest first, each
/// taken by `take` ([`take_shaped_ancestor`] or [`take_ancestor_parts`]):
/// the walk ends at a window read through the other API, at a known
/// ancestor, or with the last parent; the chain is returned outermost
/// first. No call is made.
fn chain_of<T>(
    parents: &[T],
    mut take: impl FnMut(&T, &mut Vec<NodeSnapshot>) -> Taken,
) -> (Vec<NodeSnapshot>, Option<isize>, AncestorWalk) {
    let mut chain = Vec::new();
    let mut ending = (None, AncestorWalk::Complete);
    for parent in parents {
        match take(parent, &mut chain) {
            Taken::Continue => {}
            Taken::Crossed(hwnd) => {
                ending = (Some(hwnd), AncestorWalk::Complete);
                break;
            }
            Taken::Known(id) => {
                ending = (None, AncestorWalk::MetKnown(id));
                break;
            }
            Taken::Desktop => break,
        }
    }
    chain.reverse();
    (chain, ending.0, ending.1)
}

/// One ancestor of a walk, nearest first, read as an [`Ancestor`]: the
/// stop at a window read through the other API, the end at the desktop's
/// root (Claude, 2026-11-21), then the report, and the stop at a known
/// ancestor. Every ancestor below the desktop is reported, with whether UI
/// Automation counts it both a control and content
/// ([`verbatim_model::NodeDetails::uia_layout`]): Core alone judges which
/// ancestors are focus context, over the whole chain, as NVDA's focus
/// ancestry holds every object and only its speech filters them
/// (`api.py` 104 to 147; `eventHandler.py` 418).
fn take_shaped_ancestor(
    parent: &Cached<Ancestor>,
    registry: &dyn Interning,
    stops: &AncestorStops<'_>,
    chain: &mut Vec<NodeSnapshot>,
) -> Taken {
    let read = parent.read();
    let hwnd = read.node.role.hwnd;
    if let Some(hwnd) = hwnd.filter(|hwnd| (stops.read_by_other_api)(*hwnd)) {
        return Taken::Crossed(hwnd);
    }
    if let Some(visited) = stops.visited {
        visited(&parent.runtime_id(), hwnd);
    }
    if is_desktop(hwnd) {
        return Taken::Desktop;
    }
    take_reported(parent.ancestor_snapshot(registry), stops.known, chain)
}

/// Whether `text` is there and not blank.
pub(crate) fn has_text(text: Option<&str>) -> bool {
    text.is_some_and(|text| !text.trim().is_empty())
}

/// Whether `hwnd` is the desktop window, whose element is UI Automation's
/// root. Local.
fn is_desktop(hwnd: Option<isize>) -> bool {
    hwnd.is_some() && hwnd == verbatim_win32::window::desktop_window()
}

/// [`take_shaped_ancestor`] for an ancestor another process read
/// ([`AncestorParts`]): its node is minted from its runtime id, with no
/// element kept.
fn take_ancestor_parts(
    parent: &AncestorParts,
    registry: &dyn Interning,
    stops: &AncestorStops<'_>,
    chain: &mut Vec<NodeSnapshot>,
) -> Taken {
    if let Some(hwnd) = parent.hwnd.filter(|hwnd| (stops.read_by_other_api)(*hwnd)) {
        return Taken::Crossed(hwnd);
    }
    if let Some(visited) = stops.visited {
        visited(&parent.parts.runtime_id, parent.hwnd);
    }
    if is_desktop(parent.hwnd) {
        return Taken::Desktop;
    }
    let parts = &parent.parts;
    let mut details = parts.details.clone();
    details.uia_layout = !parent.content;
    details.described = has_text(parts.details.description.as_deref());
    let snapshot = NodeSnapshot {
        id: registry.id_for(&parts.runtime_id),
        backend: verbatim_model::Backend::Uia,
        role: parts.role,
        name: parts.name.clone(),
        value: parts.value.clone(),
        states: parts.states,
        details,
    };
    take_reported(snapshot, stops.known, chain)
}

/// The report of one ancestor and the stop at a known one: the part of
/// [`take_shaped_ancestor`] that does not depend on where the ancestor was
/// read.
fn take_reported(
    snapshot: NodeSnapshot,
    known: &dyn Fn(verbatim_model::NodeId) -> bool,
    chain: &mut Vec<NodeSnapshot>,
) -> Taken {
    let id = snapshot.id;
    chain.push(snapshot);
    if known(id) {
        return Taken::Known(id);
    }
    Taken::Continue
}
