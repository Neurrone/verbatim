//! The decisions a walk or a focus event's read makes from facts already
//! read, with no call of their own.

use verbatim_model::objects::{CHILDID_SELF, MsaaIds, ProviderAnswer, objid};
use verbatim_model::window::Same;
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::batch::Verdict;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, NoAnswer, ServedBy};

use crate::platform::Value;
use verbatim_windows_calls::api::msaa::numbers::role;

/// The API a window's objects are read through: NVDA's
/// `getPossibleAPIClasses` (`NVDAObjects/window/__init__.py` 84 to 121).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Api {
    /// Plain calls to Windows alone.
    Plain,
    /// One of the two.
    Of(Backend),
}

/// The decision of a window's API before any call into its application
/// ([`api_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApiChoice {
    /// Plain calls to Windows alone.
    Plain,
    /// One of the two.
    Of(Backend),
    /// Neither the rules nor Core's verdict decides: a probe of its
    /// provider does ([`probed`]).
    Probe,
}

/// The API of `window`, in NVDA's order (`NVDAObjects/window/__init__.py`
/// 84 to 121): a hung window's is plain; then the rules decide,
/// `by_rules`; then Core's standing verdict on it among `verdicts`; and with
/// neither, a probe of it.
pub(crate) fn api_of(
    window: WindowHandle,
    hung: bool,
    by_rules: Option<Backend>,
    verdicts: &[Verdict],
) -> ApiChoice {
    if hung {
        return ApiChoice::Plain;
    }
    if let Some(backend) = by_rules {
        return ApiChoice::Of(backend);
    }
    let verdict = verdicts.iter().find(|verdict| verdict.window == window);
    verdict.map_or(ApiChoice::Probe, |verdict| ApiChoice::Of(verdict.backend))
}

/// The API a probe decides.
pub(crate) fn probed(answer: ProviderAnswer) -> Backend {
    answer.backend()
}

/// What a step into another window reaches ([`into_window`]), from an
/// object `O`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Into<O> {
    /// The window, read by plain calls.
    Plain,
    /// The object the step reached, in the window's API already.
    Reached(O),
    /// The window's own element.
    Element,
    /// Nothing: the listener's walk stops at a window read through MSAA.
    Stop,
    /// The window's own MSAA object, by the window's event ids.
    Object,
}

/// What a step into a window of API `api` reaches, from `reached`, the
/// object the step reached with the API it was read through, `None` for a
/// step by window: that object when it is in the window's API already, else
/// the window's own element, or its own MSAA object, which the step says. The listener's walk stops at a window read
/// through MSAA (ADR 0003, "A UI Automation focus read").
pub(crate) fn into_window<O>(
    api: Api,
    reached: Option<(Backend, O)>,
    stops_at_msaa: bool,
) -> Into<O> {
    match (api, reached) {
        (Api::Plain, _) => Into::Plain,
        (Api::Of(Backend::Uia), Some((Backend::Uia, object)))
        | (Api::Of(Backend::Msaa), Some((Backend::Msaa, object))) => Into::Reached(object),
        (Api::Of(Backend::Uia), _) => Into::Element,
        (Api::Of(Backend::Msaa), _) if stops_at_msaa => Into::Stop,
        (Api::Of(Backend::Msaa), _) => Into::Object,
    }
}

/// Whether a focus event's object's role is read for the list redirect:
/// only a child 0's decides it ([`names_a_list`]).
pub(crate) const fn list_role_read(ids: MsaaIds) -> bool {
    ids.child == CHILDID_SELF
}

/// Whether a focus event on `ids` may be about a list's focused child
/// (`IAccessibleHandler/__init__.py` 740 to 742): one at child 0 whose role
/// is a list, or a client object of a window whose class contains
/// `SysListView32`. `role` is the object's, read when [`list_role_read`]
/// says; `class` its window's, `None` for a window gone.
pub(crate) fn names_a_list(ids: MsaaIds, role: Option<&Value>, class: Option<&str>) -> bool {
    let list = list_role_read(ids) && role == Some(&Value::I4(role::LIST));
    let list_view =
        ids.object == objid::CLIENT && class.is_some_and(|class| class.contains("SysListView32"));
    list || list_view
}

/// A list's focused object, as its `accFocus` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Focused {
    /// The child id it is held at: an object of its own is held at child 0.
    pub(crate) child: i32,
    /// Its window, `None` when that read failed.
    pub(crate) window: Option<WindowHandle>,
}

/// The child a focus event on a list is redirected to: the one the list's
/// `accFocus` names, an integer child above 0 other than the event's, in the
/// event's window (`IAccessibleHandler/__init__.py` 744 to 757). A focus
/// that could not be read redirects nothing, as NVDA's bare `except` takes
/// it.
pub(crate) fn redirected(ids: MsaaIds, focused: Option<Focused>) -> Option<i32> {
    let focused = focused?;
    let here = focused.window == Some(ids.window);
    (here && focused.child > 0 && focused.child != ids.child).then_some(focused.child)
}

/// What a walk up found one step above its last node, `N`: the facts
/// [`walk_step`] decides by.
#[derive(Clone, Debug)]
pub(crate) enum Above<N> {
    /// A node, in a window served by `process`, which is plain for the
    /// desktop's.
    Node { node: N, process: ServedBy },
    /// Nothing: the top.
    Top,
    /// A window read through MSAA, at which the listener's walk stops,
    /// served by `process`.
    Msaa { at: WindowHandle, process: ServedBy },
    /// A window whose element the listener does not hold, served by `process`.
    Unheld { at: WindowHandle, process: ServedBy },
    /// A window read by plain calls, hung or one the walk does not ask, served by
    /// `process`.
    Plain { at: WindowHandle, process: ServedBy },
}

/// Whether a walk up takes the node above, or where it ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WalkStep<N> {
    /// It takes this node, and goes on from it.
    Take(N),
    /// It ends here.
    End(ReaderCrossingWalkEnd),
}

/// Whether a window that `process` serves is past the edge of the program `from`
/// names: one that cannot be read is not known to be of any.
pub(crate) fn crosses(from: ServedBy, process: ServedBy) -> bool {
    match from.same_process(process) {
        Same::Yes => false,
        Same::No | Same::Unknown => true,
    }
}

/// A walk up's next step, whose last node taken (the subject, before any) is in
/// `window`, of top-level window `top`. NVDA's walk goes up every container to
/// the top (`nvda/source/api.py` 109 to 147); the rewrite's ends at the desktop,
/// at the edge of the process that `from` names, past which the window is the top or
/// the chain goes on by plain windows (a walk that goes on there itself does not come
/// here), at a hung window, and for the
/// listener's walk at a window read through MSAA, which the outpost goes on
/// from (ADR 0003, "A UI Automation focus read"), and at one whose element it does
/// not hold.
pub(crate) fn walk_step<N>(
    from: ServedBy,
    (window, top): (WindowHandle, WindowHandle),
    above: Above<N>,
) -> WalkStep<N> {
    let (process, inside) = match above {
        // The top, or the desktop's own node, whose window no program
        // serves.
        Above::Node {
            process: ServedBy::Plain,
            ..
        }
        | Above::Top => return WalkStep::End(ReaderCrossingWalkEnd::Exhausted),
        Above::Node { node, process } => (process, WalkStep::Take(node)),
        Above::Msaa { at, process } => (process, WalkStep::End(ReaderCrossingWalkEnd::Msaa(at))),
        // The application gave no parent, and the listener asks for no other.
        Above::Unheld { at, process } => {
            let end = ReaderCrossingWalkEnd::ParentFailed {
                why: NoAnswer::Failed(AppFailure::Unreadable),
                from: Some(at),
            };
            (process, WalkStep::End(end))
        }
        Above::Plain { at, process } => {
            let end = ReaderCrossingWalkEnd::PlainFrom(at);
            (process, WalkStep::End(end))
        }
    };
    if !crosses(from, process) {
        return inside;
    }
    WalkStep::End(if window == top {
        ReaderCrossingWalkEnd::Exhausted
    } else {
        ReaderCrossingWalkEnd::ProcessBoundary
    })
}

/// Where a walk ends whose step up from its last node failed with nothing to go
/// on by, such as a time-out, `None` when it fails with the step: one that has
/// taken a node, or whose last node is below its top-level window, ends naming
/// `parent`, the parent window of the last node's window, `None` when that has
/// none. Either end carries `why` the step had no answer. `parent` is read only
/// for a walk that ends so.
pub(crate) fn after_failed_parent<E>(
    taken: usize,
    (window, top): (WindowHandle, WindowHandle),
    why: NoAnswer,
    parent: impl FnOnce() -> Result<Option<WindowHandle>, E>,
) -> Result<Option<ReaderCrossingWalkEnd>, E> {
    if taken > 0 || window != top {
        return Ok(Some(ReaderCrossingWalkEnd::ParentFailed {
            why,
            from: parent()?,
        }));
    }
    Ok(None)
}
