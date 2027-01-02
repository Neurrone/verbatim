//! Where a provider call starts. An object that a client holds keeps its node as a
//! [`Node`], which gives the tree to a call that has begun alone, and begins none on a
//! node that is gone (`disconnect`). Most methods begin with [`Node::call`]. The table,
//! range value, drag and `IAccessible2` objects', and most of the grid item and
//! legacy pattern objects', begin with [`Node::plain_call`], and are neither slowed
//! nor held. The `slow`
//! command's delay is applied here, each call answered that much later ([`set_delay`]); and
//! the `hold` command's hold: the next call, or the next message a client
//! sends the edit control, announces itself as `held <method>` and waits
//! until `release` ([`hold_next`], [`release`]); and a `disconnect` that
//! waits for a call ([`run_in`]).

use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

use serde::Deserialize;
use windows::Win32::Foundation::RPC_E_DISCONNECTED;
use windows::Win32::UI::Accessibility::UIA_E_ELEMENTNOTAVAILABLE;
use windows::core::{HRESULT, Result as WinResult};

use crate::stdin::TreeCommand;
use crate::tree::SharedTree;

/// A node, as an object that a client holds keeps it.
#[derive(Clone)]
pub(crate) struct Node {
    tree: SharedTree,
    index: usize,
    /// How a call on it fails once it is gone.
    gone: HRESULT,
}

/// A call that has begun on a node that is there.
pub(crate) struct Call<'a> {
    pub(crate) tree: &'a SharedTree,
    /// The node's index in the tree.
    pub(crate) index: usize,
}

impl Node {
    /// The node `index`, as UI Automation's objects keep it.
    pub(crate) fn of_uia(tree: SharedTree, index: usize) -> Self {
        Self {
            tree,
            index,
            gone: HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed()),
        }
    }

    /// The node `index`, as MSAA's objects keep it.
    pub(crate) fn of_msaa(tree: SharedTree, index: usize) -> Self {
        Self {
            tree,
            index,
            gone: RPC_E_DISCONNECTED,
        }
    }

    /// Begins a call to `method` ([`hit`]), which fails on a node that is gone by then.
    pub(crate) fn call(&self, method: Method) -> WinResult<Call<'_>> {
        hit(method);
        self.plain_call()
    }

    /// Begins a call that no command slows, holds or waits for.
    pub(crate) fn plain_call(&self) -> WinResult<Call<'_>> {
        let dead = self
            .tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nodes[self.index]
            .dead;
        if dead {
            return Err(self.gone.into());
        }
        Ok(Call {
            tree: &self.tree,
            index: self.index,
        })
    }
}

/// A provider method, named as its interface names it, which a held call
/// is announced by.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub(crate) enum Method {
    /// `WM_GETOBJECT`, answered by the host window.
    GetObject,
    /// `IRawElementProviderSimple::ProviderOptions`.
    ProviderOptions,
    /// `IRawElementProviderSimple::GetPatternProvider`.
    GetPatternProvider,
    /// `IRawElementProviderSimple::GetPropertyValue`.
    GetPropertyValue,
    /// `IRawElementProviderSimple::HostRawElementProvider`.
    HostRawElementProvider,
    /// `IRawElementProviderFragment::Navigate`.
    Navigate,
    /// `IRawElementProviderFragment::GetRuntimeId`.
    GetRuntimeId,
    /// `IGridItemProvider::ContainingGrid`.
    ContainingGrid,
    /// `IRawElementProviderFragment::BoundingRectangle`.
    BoundingRectangle,
    /// `IRawElementProviderFragment::GetEmbeddedFragmentRoots`.
    GetEmbeddedFragmentRoots,
    /// `IRawElementProviderFragment::SetFocus`.
    SetFocus,
    /// `IRawElementProviderFragment::FragmentRoot`.
    FragmentRoot,
    /// `IRawElementProviderFragmentRoot::ElementProviderFromPoint`.
    ElementProviderFromPoint,
    /// `IRawElementProviderFragmentRoot::GetFocus`.
    GetFocus,
    /// `IInvokeProvider::Invoke`.
    Invoke,
    /// `IToggleProvider::Toggle`.
    Toggle,
    /// `IToggleProvider::ToggleState`.
    ToggleState,
    /// `IExpandCollapseProvider::Expand`.
    Expand,
    /// `IExpandCollapseProvider::Collapse`.
    Collapse,
    /// `IExpandCollapseProvider::ExpandCollapseState`.
    ExpandCollapseState,
    /// `IValueProvider::SetValue`.
    SetValue,
    /// `IValueProvider::Value`.
    Value,
    /// `IValueProvider::IsReadOnly`.
    IsReadOnly,
    /// `ISelectionItemProvider::Select`.
    Select,
    /// `ISelectionItemProvider::AddToSelection`.
    AddToSelection,
    /// `ISelectionItemProvider::RemoveFromSelection`.
    RemoveFromSelection,
    /// `ISelectionItemProvider::IsSelected`.
    IsSelected,
    /// `ISelectionItemProvider::SelectionContainer`.
    SelectionContainer,
    /// `ISelectionProvider::GetSelection`.
    GetSelection,
    /// `ISelectionProvider::CanSelectMultiple`.
    CanSelectMultiple,
    /// `ISelectionProvider::IsSelectionRequired`.
    IsSelectionRequired,
    /// `ISelectionProvider2::FirstSelectedItem`.
    FirstSelectedItem,
    /// `ISelectionProvider2::LastSelectedItem`.
    LastSelectedItem,
    /// `ISelectionProvider2::CurrentSelectedItem`.
    CurrentSelectedItem,
    /// `ISelectionProvider2::ItemCount`.
    ItemCount,
    /// `IAccessible::accParent`.
    AccParent,
    /// `IAccessible::accChildCount`.
    AccChildCount,
    /// `IAccessible::get_accChild`.
    AccChild,
    /// `IAccessible::get_accName`.
    AccName,
    /// `IAccessible::get_accValue`.
    AccValue,
    /// `IAccessible::get_accDescription`.
    AccDescription,
    /// `IAccessible::get_accRole`.
    AccRole,
    /// `IAccessible::get_accState`.
    AccState,
    /// `IAccessible::get_accHelp`.
    AccHelp,
    /// `IAccessible::get_accHelpTopic`.
    AccHelpTopic,
    /// `IAccessible::get_accKeyboardShortcut`.
    AccKeyboardShortcut,
    /// `IAccessible::accFocus`.
    AccFocus,
    /// `IAccessible::accSelection`.
    AccSelection,
    /// `IAccessible::get_accDefaultAction`.
    AccDefaultAction,
    /// `IAccessible::accSelect`.
    AccSelect,
    /// `IAccessible::accLocation`.
    AccLocation,
    /// `IAccessible::accNavigate`.
    AccNavigate,
    /// `IAccessible::accHitTest`.
    AccHitTest,
    /// `IAccessible::accDoDefaultAction`.
    AccDoDefaultAction,
    /// `IAccessible::put_accName`.
    PutAccName,
    /// `IAccessible::put_accValue`.
    PutAccValue,
    /// `IDispatch::GetTypeInfoCount`.
    GetTypeInfoCount,
    /// `IDispatch::GetTypeInfo`.
    GetTypeInfo,
    /// `IDispatch::GetIDsOfNames`.
    GetIdsOfNames,
    /// `IDispatch::Invoke`.
    DispatchInvoke,
    /// `ITextProvider::GetSelection`.
    TextGetSelection,
    /// `ITextProvider::GetVisibleRanges`.
    TextGetVisibleRanges,
    /// `ITextProvider::RangeFromChild`.
    TextRangeFromChild,
    /// `ITextProvider::SupportedTextSelection`.
    TextSupportedTextSelection,
    /// `ITextProvider::DocumentRange`.
    TextDocumentRange,
    /// `ITextProvider2::GetCaretRange`.
    TextGetCaretRange,
    /// `ITextRangeProvider::Clone`.
    RangeClone,
    /// `ITextRangeProvider::Compare`.
    RangeCompare,
    /// `ITextRangeProvider::CompareEndpoints`.
    RangeCompareEndpoints,
    /// `ITextRangeProvider::ExpandToEnclosingUnit`.
    RangeExpandToEnclosingUnit,
    /// `ITextRangeProvider::FindText`.
    RangeFindText,
    /// `ITextRangeProvider::GetAttributeValue`.
    RangeGetAttributeValue,
    /// `ITextRangeProvider::GetBoundingRectangles`.
    RangeGetBoundingRectangles,
    /// `ITextRangeProvider::GetChildren`.
    RangeGetChildren,
    /// `ITextRangeProvider::GetEnclosingElement`.
    RangeGetEnclosingElement,
    /// `ITextRangeProvider::GetText`.
    RangeGetText,
    /// `ITextRangeProvider::Move`.
    RangeMove,
    /// `ITextRangeProvider::MoveEndpointByUnit`.
    RangeMoveEndpointByUnit,
    /// `ITextRangeProvider::MoveEndpointByRange`.
    RangeMoveEndpointByRange,
    /// `ITextRangeProvider::Select`.
    RangeSelect,
}

/// How long each provider call waits before it is answered, in
/// milliseconds: the `slow` command's delay, 0 for none.
static DELAY_MS: AtomicU64 = AtomicU64::new(0);

/// Starts a call to `method`: waits the `slow` command's delay, so the
/// call is answered that much later, as by an application busy
/// building a window; or, when the `hold` command asked for it, says
/// `held <method>` on stdout and waits until `release`, so a test knows a
/// client's call is in progress and decides when it ends. What [`run_in`]
/// left for the method is done first.
fn hit(method: Method) {
    let left = LEFT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take_if(|(of, _)| *of == method);
    if let Some((_, work)) = left {
        work();
    }
    if take_hold() {
        held(&format!("{method:?}"));
    }
    let delay = DELAY_MS.load(Ordering::Relaxed);
    if delay > 0 {
        std::thread::sleep(std::time::Duration::from_millis(delay));
    }
}

/// Starts a client's `WM_GETOBJECT`, which asks the window and no node.
pub(crate) fn window_asked() {
    hit(Method::GetObject);
}

/// What is left to do in a provider call.
type Work = Box<dyn FnOnce() + Send>;

/// What the next call to a method does before it answers, if anything.
static LEFT: Mutex<Option<(Method, Work)>> = Mutex::new(None);

/// Leaves `work` for the next provider call to `method`, which does it
/// before it answers: the application's own change in the middle of a
/// client's call, as no command reaches the window thread while a remote
/// program runs on it.
pub(crate) fn run_in(method: Method, work: Work) {
    *LEFT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((method, work));
}

/// Whether the next provider call, or the next message a client sends the
/// edit control, is held ([`hold_next`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether a hold is armed, which this disarms: the call or message that
/// asks first is the one held.
pub(crate) fn take_hold() -> bool {
    HOLD.swap(false, Ordering::Relaxed)
}

/// Writes `line` to stdout, where `ready` went, and flushes it at once:
/// an acknowledgement, or `held <method>`.
pub(crate) fn print_line(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

/// Whether a held call may go on, and the condition it waits on.
static RELEASED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Holds the next provider call, whichever it is, or the next message a
/// client sends the edit control (`edit`), whichever comes first, until
/// [`release`]: the `hold` command.
pub(crate) fn hold_next() {
    *RELEASED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
    HOLD.store(true, Ordering::Relaxed);
}

/// Says `held <call>` on stdout and waits until [`release`], so a test
/// knows a client's call is in progress and decides when it ends.
pub(crate) fn held(call: &str) {
    // Printed as the window thread's acknowledgements are, where `ready`
    // went.
    print_line(&format!("held {call}"));
    let released = RELEASED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _released = RELEASED
        .1
        .wait_while(released, |released| !*released)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
}

/// Whether a `hang` holds the window thread, and the command that thread is to
/// apply next while it does (`while-hung`).
static HUNG: Mutex<(bool, Option<TreeCommand>)> = Mutex::new((false, None));

/// The `hang` command, on the window thread, which handles no message
/// meanwhile: says `applied` on stdout, and then waits until [`release`],
/// giving `apply` each command of [`hand_to_hung`].
pub(crate) fn hang(mut apply: impl FnMut(TreeCommand)) {
    fn hung() -> std::sync::MutexGuard<'static, (bool, Option<TreeCommand>)> {
        HUNG.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    let mut released = RELEASED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *released = false;
    *hung() = (true, None);
    // Said with the lock held, so that a `release` sent on hearing it comes
    // after the wait has begun.
    print_line("applied");
    while !*released {
        let command = hung().1.take();
        if let Some(command) = command {
            // Applied without the lock, which a held provider call takes.
            drop(released);
            apply(command);
            released = RELEASED
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        } else {
            released = RELEASED
                .1
                .wait(released)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
    *hung() = (false, None);
}

/// Has the window thread that [`hang`] holds apply `command`; false when none
/// hangs.
pub(crate) fn hand_to_hung(command: TreeCommand) -> bool {
    // Held, so that the thread is not between its look and its wait.
    let _released = RELEASED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut hung = HUNG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !hung.0 {
        return false;
    }
    hung.1 = Some(command);
    RELEASED.1.notify_all();
    true
}

/// Lets a held call go on: the `release` command, which the stdin thread
/// applies itself, since the window thread is the one held.
pub(crate) fn release() {
    *RELEASED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    RELEASED.1.notify_all();
}

/// Makes every provider call from now on wait `ms` milliseconds before it
/// is answered; 0 answers at once again.
pub(crate) fn set_delay(ms: u64) {
    DELAY_MS.store(ms, Ordering::Relaxed);
}
