//! The decisions a walk or a focus event's read makes from facts already
//! read, with no call of their own.

use verbatim_model::objects::{MsaaIds, ProviderAnswer, objid};
use verbatim_model::window::Same;
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::batch::Verdict;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{NoAnswer, ServedBy};

use crate::platform::Value;

/// `ROLE_SYSTEM_LIST`.
const ROLE_LIST: i32 = 33;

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
    /// Neither its class nor Core's verdict decides: a probe of its
    /// provider does ([`probed`]).
    Probe,
}

/// The API of `window`, in NVDA's order (`NVDAObjects/window/__init__.py`
/// 84 to 121): a hung window's is plain; then its class decides,
/// `by_class`; then Core's standing verdict on it among `verdicts`; and with
/// neither, a probe of it.
pub(crate) fn api_of(
    window: WindowHandle,
    hung: bool,
    by_class: Option<Backend>,
    verdicts: &[Verdict],
) -> ApiChoice {
    if hung {
        return ApiChoice::Plain;
    }
    if let Some(backend) = by_class {
        return ApiChoice::Of(backend);
    }
    let verdict = verdicts.iter().find(|verdict| verdict.window == window);
    verdict.map_or(ApiChoice::Probe, |verdict| ApiChoice::Of(verdict.backend))
}

/// The API a probe decides.
pub(crate) fn probed(answer: ProviderAnswer) -> Backend {
    answer.backend()
}

/// Whether NVDA uses the provider of a window of `class`
/// (`UIAHandler/__init__.py` 1344 to 1361): a list view's only from Windows
/// Forms, whose list views have no MSAA implementation.
pub(crate) fn provider_used(class: &str) -> bool {
    verbatim_window_classes::normalize(class) != "SysListView32"
        || class.starts_with("WindowsForms10.")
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
    /// The window's client object, by the window's event ids.
    Client,
}

/// What a step into a window of API `api` reaches, from `reached`, the
/// object the step reached with the API it was read through, `None` for a
/// step by window: that object when it is in the window's API already, else
/// the window's own element, or its client object
/// (`NVDAObjects/IAccessible/__init__.py` 564 to 578, which gives it the
/// event ids it was made by). The listener's walk stops at a window read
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
        (Api::Of(Backend::Msaa), _) => Into::Client,
    }
}

/// Whether a focus event's object's role is read for the list redirect:
/// only a child 0's decides it ([`names_a_list`]).
pub(crate) const fn list_role_read(ids: MsaaIds) -> bool {
    ids.child == 0
}

/// Whether a focus event on `ids` may be about a list's focused child
/// (`IAccessibleHandler/__init__.py` 740 to 742): one at child 0 whose role
/// is a list, or a client object of a window whose class contains
/// `SysListView32`. `role` is the object's, read when [`list_role_read`]
/// says; `class` its window's, `None` for a window gone.
pub(crate) fn names_a_list(ids: MsaaIds, role: Option<&Value>, class: Option<&str>) -> bool {
    let list = list_role_read(ids) && role == Some(&Value::I4(ROLE_LIST));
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
    /// A hung window, read by plain calls, served by `process`.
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

/// A walk up's next step, from a subject served by `from`, whose last node
/// taken (the subject, before any) is in `window`, of top-level window
/// `top`. NVDA's walk goes up every container to the top
/// (`nvda/source/api.py` 109 to 147); the rewrite's ends at the desktop, at
/// the edge of the subject's process, past which the window is the top or
/// the chain goes on by plain windows, at a hung window, and for the
/// listener's walk at a window read through MSAA, which the outpost goes on
/// from (ADR 0003, "A UI Automation focus read").
pub(crate) fn walk_step<N>(
    from: ServedBy,
    (window, top): (WindowHandle, WindowHandle),
    above: Above<N>,
) -> WalkStep<N> {
    let process = match &above {
        // The top, or the desktop's own node, whose window no program
        // serves.
        Above::Node {
            process: ServedBy::Plain,
            ..
        }
        | Above::Top => return WalkStep::End(ReaderCrossingWalkEnd::Exhausted),
        Above::Node { process, .. }
        | Above::Msaa { process, .. }
        | Above::Plain { process, .. } => *process,
    };
    // A process that cannot be read is no known edge's: the walk ends there.
    let crossed = match from.same_process(process) {
        Same::Yes => false,
        Same::No | Same::Unknown => true,
    };
    if crossed {
        let end = if window == top {
            ReaderCrossingWalkEnd::Exhausted
        } else {
            ReaderCrossingWalkEnd::ProcessBoundary
        };
        return WalkStep::End(end);
    }
    match above {
        Above::Node { node, .. } => WalkStep::Take(node),
        Above::Msaa { at, .. } => WalkStep::End(ReaderCrossingWalkEnd::Msaa(at)),
        Above::Plain { at, .. } => WalkStep::End(ReaderCrossingWalkEnd::PlainFrom(at)),
        Above::Top => WalkStep::End(ReaderCrossingWalkEnd::Exhausted),
    }
}

/// Where a walk ends whose read of the parent of its last node failed, `None`
/// when it fails with the read: one that has taken a node, or whose last
/// node is below its top-level window, goes on from `parent`, the parent
/// window of the last node's window, as NVDA's chain goes on from the window
/// when an object's parent cannot be read; with no parent window, it has
/// none to go on from. Either end carries `why` the read had no answer.
/// `parent` is read only for a walk that goes on.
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
