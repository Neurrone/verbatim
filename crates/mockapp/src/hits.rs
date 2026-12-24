//! Where every provider call starts: the `slow` command's delay is
//! applied here, each call answered that much later ([`set_delay`]); and
//! the `hold` command's hold: the next call, or the next message a client
//! sends the edit control, announces itself as `held <method>` and waits
//! until `release` ([`hold_next`], [`release`]).
//!
//! The registrations UIA reports to the fragment root
//! (`IRawElementProviderAdviseEvents`) are counted here, per event, and
//! read with [`WM_ADVISED_READ`]: `wParam` is the event's id, and the
//! result is how many registrations for it are live, added less removed.
//! The message is answered by the window thread, so the read is in order
//! with every provider call. UIA reports a removal to the provider on
//! mockapp's window thread some time after the client's removal has
//! returned, so a test that expects a count to fall waits for it with the
//! `await-advised` command ([`await_advised`]) rather than reading it once.
//!
//! The tests compile this file into their own shared module, for the
//! message number, so the two sides cannot disagree.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Reads how many registrations for one event are live: `wParam` is the
/// event's id.
pub(crate) const WM_ADVISED_READ: u32 = WM_APP + 4;

/// A provider method, named as its interface names it, which a held call
/// is announced by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
/// client's call is in progress and decides when it ends.
pub(crate) fn hit(method: Method) {
    if take_hold() {
        held(&format!("{method:?}"));
    }
    let delay = DELAY_MS.load(Ordering::Relaxed);
    if delay > 0 {
        std::thread::sleep(std::time::Duration::from_millis(delay));
    }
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

/// Says `applied` on stdout and then waits until [`release`]: the `hang`
/// command, on the window thread, which handles no message meanwhile.
pub(crate) fn hang() {
    let mut released = RELEASED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *released = false;
    // Said with the lock held, so that a `release` sent on hearing it comes
    // after the wait has begun.
    print_line("applied");
    let _released = RELEASED
        .1
        .wait_while(released, |released| !*released)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

/// The live registrations per event, by event id, and the condition
/// [`await_advised`] waits on, notified at each change.
static ADVISED: (Mutex<BTreeMap<i32, i64>>, Condvar) =
    (Mutex::new(BTreeMap::new()), Condvar::new());

/// Counts a registration UIA reported added (`added`) or removed for event
/// `event`.
pub(crate) fn advise(event: i32, added: bool) {
    let mut advised = ADVISED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *advised.entry(event).or_default() += if added { 1 } else { -1 };
    ADVISED.1.notify_all();
}

/// The live registrations for event `event`.
pub(crate) fn advised(event: i32) -> i64 {
    ADVISED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&event)
        .copied()
        .unwrap_or(0)
}

/// Waits until event `event` has `count` live registrations, at most
/// `timeout`: the `await-advised` command, which the stdin thread applies
/// itself, since UIA reports a removal on the window thread
/// ([`advise`]) some time after the client's removal has returned. On
/// the timeout, answers the count it last saw.
pub(crate) fn await_advised(
    event: i32,
    count: i64,
    timeout: std::time::Duration,
) -> Result<(), i64> {
    let advised = ADVISED
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (advised, _) = ADVISED
        .1
        .wait_timeout_while(advised, timeout, |advised| {
            advised.get(&event).copied().unwrap_or(0) != count
        })
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let seen = advised.get(&event).copied().unwrap_or(0);
    if seen == count { Ok(()) } else { Err(seen) }
}

/// Makes every provider call from now on wait `ms` milliseconds before it
/// is answered; 0 answers at once again.
pub(crate) fn set_delay(ms: u64) {
    DELAY_MS.store(ms, Ordering::Relaxed);
}
