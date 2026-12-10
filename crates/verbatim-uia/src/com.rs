//! Small COM helpers shared across the UIA client modules: multithreaded
//! apartment initialization and extraction of scalars from the `VARIANT`s and
//! `SAFEARRAY`s that UIA returns.

use verbatim_recording::raw::Raw;
use verbatim_recording::recorder::ObjectRef;
use windows::Win32::Foundation::{
    CO_E_OBJNOTCONNECTED, E_UNEXPECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED,
    RPC_E_SERVER_DIED_DNE,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, FADF_BSTR, FADF_DISPATCH,
    FADF_RECORD, FADF_UNKNOWN, FADF_VARIANT, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
    SafeArrayGetLBound, SafeArrayGetUBound,
};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VT_ARRAY, VT_BOOL, VT_BSTR, VT_EMPTY, VT_I4, VT_R8, VT_UNKNOWN,
    VariantToStringAlloc,
};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationElementArray, UIA_E_ELEMENTNOTAVAILABLE, UIA_E_TIMEOUT,
    UiaGetReservedMixedAttributeValue, UiaGetReservedNotSupportedValue,
};
use windows::core::{HRESULT, IUnknown, Interface};

/// The RPC server is unavailable, as an `HRESULT`: what a call answers once
/// the provider's process has exited.
const RPC_S_SERVER_UNAVAILABLE: HRESULT = HRESULT(0x8007_06BA_u32.cast_signed());

/// The remote procedure call failed, as an `HRESULT`.
const RPC_S_CALL_FAILED: HRESULT = HRESULT(0x8007_06BE_u32.cast_signed());

/// The remote procedure call failed and did not execute, as an `HRESULT`.
const RPC_S_CALL_FAILED_DNE: HRESULT = HRESULT(0x8007_06BF_u32.cast_signed());

/// Whether a failed call on an element says the element itself is gone: UIA
/// reports it no longer available, or the provider's process or proxy has
/// disconnected or become unreachable. Any other failure, a timeout from a busy provider above
/// all, says nothing about whether the element is still alive.
#[must_use]
pub fn element_is_gone(error: &windows::core::Error) -> bool {
    [
        HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed()),
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
        RPC_S_SERVER_UNAVAILABLE,
        RPC_S_CALL_FAILED,
        RPC_S_CALL_FAILED_DNE,
    ]
    .contains(&error.code())
}

/// Whether a failed call ended because the provider did not answer within
/// UIA's transaction timeout (`UIA_E_TIMEOUT`): a busy or stalled
/// application, which has said nothing about what was asked.
#[must_use]
pub fn timed_out(error: &windows::core::Error) -> bool {
    error.code() == HRESULT(UIA_E_TIMEOUT.cast_signed())
}

/// How a call into an application failed, parsed once from its error, so
/// that each caller decides what each failure means and none reads one as
/// an answer, such as a missing pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallFailure {
    /// The provider did not answer within UIA's transaction timeout
    /// ([`timed_out`]): it said nothing about what was asked.
    TimedOut(windows::core::Error),
    /// The element is gone ([`element_is_gone`]).
    Gone(windows::core::Error),
    /// Any other failure.
    Other(windows::core::Error),
}

impl CallFailure {
    /// The failure `error`, a failed call's, says.
    pub(crate) fn of(error: windows::core::Error) -> Self {
        if timed_out(&error) {
            Self::TimedOut(error)
        } else if element_is_gone(&error) {
            Self::Gone(error)
        } else {
            Self::Other(error)
        }
    }
}

impl From<CallFailure> for windows::core::Error {
    fn from(failure: CallFailure) -> Self {
        match failure {
            CallFailure::TimedOut(error) | CallFailure::Gone(error) | CallFailure::Other(error) => {
                error
            }
        }
    }
}

impl std::fmt::Display for CallFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, error) = match self {
            Self::TimedOut(error) => ("timed out", error),
            Self::Gone(error) => ("element gone", error),
            Self::Other(error) => ("failed", error),
        };
        write!(formatter, "{kind}: {error}")
    }
}

/// Runs the body of the UIA event handler `handler`, catching a panic, which
/// would otherwise abort the whole process at the COM boundary: a panic is
/// logged and the event dropped, as the outpost's worker drops an entry
/// whose handling panicked. A sender the `callback` line named that the
/// body did not take ([`delivered_sender`]), as for an event the callback
/// drops before it wraps its sender, is released here, so that every
/// object a callback names has its release.
pub(crate) fn guarded(handler: &str, body: impl FnOnce()) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        // A failed lock check is never hidden by the catch.
        verbatim_win32::held_locks::abort_if_lock_check(&*payload);
        tracing::error!(target: verbatim_model::DEFECT_TARGET,
            handler,
            "a UIA event callback panicked; the event is dropped"
        );
    }
    verbatim_recording::recorder::get().release(delivered_sender());
}

/// Joins this thread to the process multithreaded apartment (architecture
/// section 4: UIA client threads live in the MTA).
///
/// Each successful call adds one to this thread's COM initialization count,
/// and none is ever undone: `CoIncrementMTAUsage` keeps the MTA alive for
/// the life of the process (see the client's first-time setup), so an
/// unbalanced initialization costs nothing, and calling this again on the
/// same thread is harmless.
///
/// # Errors
///
/// Returns the COM error if apartment initialization fails, including
/// `RPC_E_CHANGED_MODE` on a thread already in a single-threaded apartment,
/// where a UIA client would be bound to that apartment and need its message
/// pump.
pub fn init_mta() -> windows::core::Result<()> {
    // SAFETY: CoInitializeEx with no reserved pointer is always sound; the
    // returned HRESULT is inspected rather than assumed successful.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()
}

/// Leaves COM on the calling thread, balancing one successful
/// [`init_mta`] (or [`crate::Uia::new`], which calls it). A thread that is
/// done with UIA for good calls it once, after releasing every UIA object
/// it holds, as an outpost's threads do when it shuts down. A thread that
/// joined more than once is still in the apartment afterwards, which costs
/// nothing: the apartment ends only once every thread has left it and the
/// process's own hold is given back ([`crate::release_mta_usage`]).
pub fn leave_mta() {
    // SAFETY: balances an earlier successful CoInitializeEx on this
    // thread, which every caller has made.
    unsafe { CoUninitialize() };
}

/// Reads a `VARIANT` as text, returning `None` for empty or absent values
/// so downstream `Option<String>` fields stay faithful. A number or boolean
/// is converted to its text, as `VariantToStringAlloc` converts it.
#[must_use]
pub fn variant_string(value: &VARIANT) -> Option<String> {
    // SAFETY: `value` is a valid VARIANT, as every `&VARIANT` the `windows`
    // crate hands out is; the call only reads it.
    let raw = unsafe { VariantToStringAlloc(value) }.ok()?;
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is the non-null, null-terminated string just allocated.
    let text = unsafe { raw.to_string() }.ok();
    // SAFETY: `raw` was allocated with the COM task allocator for this
    // caller, which frees it once, here, after its last read.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    text.filter(|s| !s.is_empty())
}

/// Reads a `VARIANT` integer property (control type, process id, enum
/// states), `None` when it does not convert to one.
#[must_use]
pub fn variant_i32(value: &VARIANT) -> Option<i32> {
    i32::try_from(value).ok()
}

/// Reads a `VARIANT` boolean property, `None` when the value is not a
/// boolean, as UIA's "not supported" sentinel is not.
#[must_use]
pub fn variant_optional_bool(value: &VARIANT) -> Option<bool> {
    (value.vt() == VT_BOOL).then(|| bool::try_from(value).unwrap_or(false))
}

/// Reads a `VARIANT` floating-point property, `None` when the value is not a
/// number.
#[must_use]
pub fn variant_f64(value: &VARIANT) -> Option<f64> {
    (value.vt() == VT_R8)
        .then(|| f64::try_from(value).ok())
        .flatten()
}

/// Reads a `VARIANT` holding 32-bit integers, an array of them (a text
/// range's annotation types) or a single one, `None` when it holds anything
/// else, as UIA's "not supported" and "mixed" sentinels do, or a malformed
/// array. The array stays the variant's.
#[must_use]
pub fn variant_i32_array(value: &VARIANT) -> Option<Vec<i32>> {
    if value.vt() == VT_I4 {
        return variant_i32(value).map(|single| vec![single]);
    }
    if value.vt() != VARENUM(VT_ARRAY.0 | VT_I4.0) {
        return None;
    }
    // SAFETY: every initialized variant holds its type tag and value in this
    // member of the outer union.
    let tagged = unsafe { &value.Anonymous.Anonymous };
    // SAFETY: the variant's type says this union holds a SAFEARRAY pointer,
    // which the variant owns and keeps alive while it is borrowed.
    let array = unsafe { tagged.Anonymous.parray };
    // SAFETY: `array` is the variant's valid SAFEARRAY (or null), only read.
    unsafe { read_safearray::<i32>(array.cast()) }.ok()
}

/// Whether `value` is UIA's "not supported" sentinel, which a read that
/// ignores defaults answers for a property the element does not support.
/// Local: the sentinel is UIA's own object in this process.
#[must_use]
pub fn is_not_supported(value: &VARIANT) -> bool {
    // SAFETY: a local call that returns UIA's process-wide sentinel.
    let Ok(sentinel) = (unsafe { UiaGetReservedNotSupportedValue() }) else {
        return false;
    };
    IUnknown::try_from(value).is_ok_and(|unknown| unknown == sentinel)
}

/// Whether `value` is UIA's "mixed" sentinel, which a text attribute read
/// answers when the attribute's value varies across the range. Local: the
/// sentinel is UIA's own object in this process.
#[must_use]
pub fn is_mixed(value: &VARIANT) -> bool {
    // SAFETY: a local call that returns UIA's process-wide sentinel.
    let Ok(sentinel) = (unsafe { UiaGetReservedMixedAttributeValue() }) else {
        return false;
    };
    IUnknown::try_from(value).is_ok_and(|unknown| unknown == sentinel)
}

/// Reads a `VARIANT` holding an element (`VT_UNKNOWN`), `None` when it holds
/// none: null, empty, UIA's "not supported" sentinel, or another type.
#[must_use]
pub fn variant_element(value: &VARIANT) -> Option<IUIAutomationElement> {
    IUnknown::try_from(value)
        .ok()
        .and_then(|unknown| unknown.cast().ok())
}

/// How many elements a `VARIANT` holding an element array (`VT_UNKNOWN`,
/// as UIA gives a cached `ControllerFor`) names, 0 when it holds no array:
/// empty, UIA's "not supported" sentinel, or another type. Local: reading
/// the array's length does not reach the application.
#[must_use]
pub(crate) fn variant_element_count(value: &VARIANT) -> i32 {
    IUnknown::try_from(value)
        .ok()
        .and_then(|unknown| unknown.cast::<IUIAutomationElementArray>().ok())
        // SAFETY: `array` is a live element array, whose length is read
        // in this process.
        .map_or(0, |array| unsafe { array.Length() }.unwrap_or(0))
}

/// Reads a `VARIANT` boolean property, defaulting to `false` when the value is
/// absent or not a boolean (an unsupported property reads as "not set").
#[must_use]
pub fn variant_bool(value: &VARIANT) -> bool {
    bool::try_from(value).unwrap_or(false)
}

/// What a `VARIANT` UI Automation or MSAA answered holds, parsed once, so
/// that no caller reads its union.
#[derive(Clone, Debug, PartialEq)]
pub enum Variant {
    /// Nothing (`VT_EMPTY`).
    Empty,
    /// UI Automation's "not supported" sentinel.
    NotSupported,
    /// UI Automation's "mixed" sentinel, of a text attribute that varies
    /// over its range.
    Mixed,
    /// A Boolean.
    Bool(bool),
    /// A 32-bit integer.
    I4(i32),
    /// A double.
    R8(f64),
    /// A string, empty included.
    Text(String),
    /// An array of 32-bit integers.
    I4s(Vec<i32>),
    /// An array of doubles.
    R8s(Vec<f64>),
    /// An object, such as an element or an element array.
    Unknown(IUnknown),
    /// Any other type, by its `VARTYPE`.
    Other(u16),
}

impl Variant {
    /// What `value` holds. Local: the sentinels are UI Automation's own
    /// objects in this process.
    #[must_use]
    pub fn of(value: &VARIANT) -> Self {
        let vt = value.vt();
        if vt == VT_EMPTY {
            Self::Empty
        } else if vt == VT_BOOL {
            Self::Bool(bool::try_from(value).unwrap_or(false))
        } else if vt == VT_I4 {
            i32::try_from(value).map_or(Self::Other(vt.0), Self::I4)
        } else if vt == VT_R8 {
            f64::try_from(value).map_or(Self::Other(vt.0), Self::R8)
        } else if vt == VT_BSTR {
            windows::core::BSTR::try_from(value)
                .map_or(Self::Other(vt.0), |text| Self::Text(text.to_string()))
        } else if vt == VARENUM(VT_ARRAY.0 | VT_I4.0) {
            variant_i32_array(value).map_or(Self::Other(vt.0), Self::I4s)
        } else if vt == VARENUM(VT_ARRAY.0 | VT_R8.0) {
            // SAFETY: every initialized variant holds its type tag and value
            // in this member of the outer union.
            let tagged = unsafe { &value.Anonymous.Anonymous };
            // SAFETY: the variant's type says this union holds a SAFEARRAY
            // pointer, which the variant owns and keeps alive while it is
            // borrowed.
            let array = unsafe { tagged.Anonymous.parray };
            // SAFETY: `array` is the variant's valid SAFEARRAY (or null),
            // only read.
            unsafe { read_safearray::<f64>(array.cast()) }.map_or(Self::Other(vt.0), Self::R8s)
        } else if vt == VT_UNKNOWN {
            if is_not_supported(value) {
                Self::NotSupported
            } else if is_mixed(value) {
                Self::Mixed
            } else {
                IUnknown::try_from(value).map_or(Self::Empty, Self::Unknown)
            }
        } else {
            Self::Other(vt.0)
        }
    }
}

/// `value` as Windows gave it, for a recording's `answer` line: its type
/// tag and its payload, a string as its UTF-16 code units, UI
/// Automation's two sentinels named apart from another object, and an
/// object or a type the readers do not read as its tag alone
/// (`docs/design/recording.md`, section 3.1). Local, as [`Variant::of`].
#[must_use]
pub fn raw_variant(value: &VARIANT) -> Raw {
    use verbatim_recording::raw::{F64Bits, RawAnswer};
    use verbatim_recording::utf16::Utf16;
    let vt = value.vt();
    let v = if vt == VT_BSTR {
        windows::core::BSTR::try_from(value)
            .map_or(Raw::Null, |text| Raw::Str(Utf16::new(text.to_vec())))
    } else {
        match Variant::of(value) {
            Variant::Empty | Variant::Unknown(_) | Variant::Other(_) | Variant::Text(_) => {
                Raw::Null
            }
            Variant::NotSupported => Raw::Str(Utf16::from("not supported")),
            Variant::Mixed => Raw::Str(Utf16::from("mixed")),
            Variant::Bool(value) => Raw::Bool(value),
            Variant::I4(value) => Raw::Int(i64::from(value)),
            Variant::R8(value) => Raw::Float(F64Bits::of(value)),
            Variant::I4s(values) => Raw::List(
                values
                    .into_iter()
                    .map(|value| Raw::Int(i64::from(value)))
                    .collect(),
            ),
            Variant::R8s(values) => Raw::List(
                values
                    .into_iter()
                    .map(|value| Raw::Float(F64Bits::of(value)))
                    .collect(),
            ),
        }
    };
    Raw::Variant(Box::new(RawAnswer { vt: vt.0, v }))
}

/// What a UI Automation handler was invoked with, for its `callback` line:
/// the kind of event, the handler's registration, the event's or the
/// property's id (0 for a focus) and a changed property's new value.
pub(crate) struct Arrival<'a> {
    /// The kind of event, such as `focus` or `property`.
    pub(crate) event: &'static str,
    /// The registration the handler was made for.
    pub(crate) registration: u64,
    /// The event's id, the property's, or the change's type; 0 for a focus.
    pub(crate) id: i32,
    /// A changed property's new value, as UI Automation gave it.
    pub(crate) value: Option<&'a VARIANT>,
}

/// Logs, at debug, that a UIA event `arrival` from `element` was received,
/// the first thing each handler does, so its arrival time shows whatever
/// becomes of it. The runtime id is a local read. Also names the thread the
/// callback runs on, once (`name_callback_thread`).
pub(crate) fn log_arrival(arrival: &Arrival<'_>, element: &IUIAutomationElement) {
    name_callback_thread();
    let sender = verbatim_recording::recorder::get().mint();
    SENDER.set(sender);
    record_arrival(arrival, Some(sender));
    let Arrival { event, id, .. } = *arrival;
    if tracing::enabled!(tracing::Level::DEBUG) {
        tracing::debug!(event, id, runtime_id = ?runtime_id(element), "UIA event received");
    }
}

/// Logs, at debug, that a UIA event `arrival` arrived with no sender and is
/// dropped, the handler's one other path.
pub(crate) fn log_no_sender(arrival: &Arrival<'_>) {
    name_callback_thread();
    SENDER.set(ObjectRef::Off);
    record_arrival(arrival, None);
    let Arrival { event, id, .. } = *arrival;
    tracing::debug!(
        event,
        id,
        "UIA event dropped as it arrived: UIA passed no sender"
    );
}

/// Writes a handler's invocation as a `callback` line, `uia <event>` with
/// its registration, its id, its sender's recording id, null for none, and
/// a changed property's new value raw (`docs/design/recording.md`, section
/// 3.2).
fn record_arrival(arrival: &Arrival<'_>, sender: Option<ObjectRef>) {
    let recorder = verbatim_recording::recorder::get();
    if matches!(recorder, verbatim_recording::recorder::Recorder::Off) {
        return;
    }
    recorder.callback(&format!("uia {}", arrival.event), || {
        let sender = match sender {
            Some(ObjectRef::Id(object)) => Raw::Object(object),
            Some(ObjectRef::Off) | None => Raw::Null,
        };
        let mut args = vec![
            Raw::Uint(arrival.registration),
            Raw::Int(i64::from(arrival.id)),
            sender,
        ];
        args.extend(arrival.value.map(raw_variant));
        args
    });
}

thread_local! {
    /// The recording id of the sender of the event this thread's handler
    /// is delivering, from its `callback` line to the callback's take of
    /// it ([`delivered_sender`]).
    static SENDER: std::cell::Cell<ObjectRef> = const { std::cell::Cell::new(ObjectRef::Off) };
}

/// The recording id the `callback` line gave the sender of the event this
/// thread is delivering, taken once by the callback that wraps the sender,
/// so that the calls on it name the object the line gave; `Off` when the
/// process does not record, or once taken.
#[must_use]
pub fn delivered_sender() -> ObjectRef {
    SENDER.replace(ObjectRef::Off)
}

/// The name the threads UI Automation runs Verbatim's event handlers on
/// are given, when they have none, so a trace of the CPU's scheduling
/// tells them from UI Automation's other threads
/// (`books/dev/src/explanation/design/wake-ups.md`).
const CALLBACK_THREAD_NAME: &str = "verbatim-uia-callback";

thread_local! {
    /// Whether this thread's name has been looked at.
    static CALLBACK_THREAD_NAMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Names the calling thread, one of UI Automation's running a Verbatim
/// handler, [`CALLBACK_THREAD_NAME`], unless it has a name already; once
/// per thread, so later callbacks cost a thread-local read.
fn name_callback_thread() {
    if CALLBACK_THREAD_NAMED.with(|named| named.replace(true)) {
        return;
    }
    // SAFETY: returns a pseudo-handle and has no preconditions.
    let thread = unsafe { windows::Win32::System::Threading::GetCurrentThread() };
    // SAFETY: the pseudo-handle of the calling thread; the description
    // returned is freed below.
    let unnamed = match unsafe { windows::Win32::System::Threading::GetThreadDescription(thread) } {
        Ok(description) => {
            // SAFETY: a NUL-terminated string the call allocated.
            let empty = unsafe { description.as_wide() }.is_empty();
            // SAFETY: allocated by GetThreadDescription, freed once.
            unsafe {
                let _ = windows::Win32::Foundation::LocalFree(Some(
                    windows::Win32::Foundation::HLOCAL(description.0.cast()),
                ));
            }
            empty
        }
        Err(_) => false,
    };
    if unnamed {
        // SAFETY: as above; the name is a HSTRING alive across the call.
        let _ = unsafe {
            windows::Win32::System::Threading::SetThreadDescription(
                thread,
                &windows::core::HSTRING::from(CALLBACK_THREAD_NAME),
            )
        };
    }
}

/// `element`'s runtime id. The array UIA returns is owned here and
/// destroyed once, so no caller handles it. Local: UIA keeps the runtime id
/// with the element.
///
/// # Errors
///
/// The COM error when the read fails, and `E_UNEXPECTED` naming the miss
/// when the array is not one of `i32`; neither is an element without a
/// runtime id ([`runtime_id_or_none`] makes it one, saying so).
pub fn runtime_id(element: &IUIAutomationElement) -> windows::core::Result<Vec<i32>> {
    // SAFETY: `element` is a live interface; the call returns a SAFEARRAY
    // the caller owns.
    unsafe { element.GetRuntimeId() }
        // SAFETY: the array was just returned to this caller, which hands
        // its ownership to the helper.
        .and_then(|array| Ok(unsafe { take_safearray::<i32>(array) }?))
}

/// `element`'s runtime id ([`runtime_id`]), a failed read taken as no
/// runtime id and logged at debug: the node registry mints such an element
/// an identity it never deduplicates, as it does one without an id
/// ([`crate::NodeIdRegistry::id_for`]). Local.
pub(crate) fn runtime_id_or_none(element: &IUIAutomationElement) -> Vec<i32> {
    runtime_id(element).unwrap_or_else(|error| {
        tracing::debug!(%error, "an element's runtime id could not be read: taken as none");
        Vec::new()
    })
}

/// Copies a `SAFEARRAY` of `f64` (a text range's bounding rectangles) into
/// a `Vec`, destroying the array afterward, checked as [`take_safearray`]
/// checks it.
///
/// # Safety
///
/// `array` must be null or a valid `SAFEARRAY` owned by the caller; this
/// function takes ownership and destroys it.
pub(crate) unsafe fn take_f64_safearray(array: *mut SAFEARRAY) -> Result<Vec<f64>, Malformed> {
    // SAFETY: the caller's guarantee.
    unsafe { take_safearray(array) }
}

/// Copies a one-dimensional `SAFEARRAY` of 4-byte integers into a `Vec`,
/// destroying the array afterward, as [`take_f64_safearray`] does for
/// 8-byte reals.
///
/// # Safety
///
/// `array` must be null or a valid `SAFEARRAY` owned by the caller; this
/// function takes ownership and destroys it.
pub(crate) unsafe fn take_i32_safearray(array: *mut SAFEARRAY) -> Result<Vec<i32>, Malformed> {
    // SAFETY: the caller's guarantee.
    unsafe { take_safearray(array) }
}

/// Copies a one-dimensional `SAFEARRAY` of `VARIANT`s (a text range's
/// attribute values, from `GetAttributeValues`) into a `Vec`, each element
/// copied as its own `VARIANT` (`SafeArrayGetElement` copies a variant
/// element with `VariantCopy`), and destroys the array afterward. An array
/// that is not one-dimensional or not of variants reads as empty.
///
/// # Safety
///
/// `array` must be null or a valid `SAFEARRAY` owned by the caller; this
/// function takes ownership and destroys it.
pub(crate) unsafe fn take_variant_safearray(array: *mut SAFEARRAY) -> Vec<VARIANT> {
    if array.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    // SAFETY: `array` is a valid SAFEARRAY (the caller's guarantee).
    let dimensions = unsafe { SafeArrayGetDim(array) };
    // SAFETY: as above.
    let element_size = unsafe { SafeArrayGetElemsize(array) };
    // SAFETY: as above; the descriptor's feature flags are a plain field.
    let features = unsafe { (*array).fFeatures.0 };
    let variants = features & FADF_VARIANT.0 != 0;
    if dimensions == 1 && variants && usize::try_from(element_size) == Ok(size_of::<VARIANT>()) {
        // SAFETY: as above, and the array has one dimension.
        let lower = unsafe { SafeArrayGetLBound(array, 1) };
        // SAFETY: as above.
        let upper = unsafe { SafeArrayGetUBound(array, 1) };
        if let (Ok(lower), Ok(upper)) = (lower, upper) {
            for index in lower..=upper {
                let mut element = VARIANT::default();
                // SAFETY: the index is within the bounds just read, and
                // `element` is an empty `VARIANT`, the element type checked
                // above, into which the call copies the element; the copy
                // is owned by `element` and freed when it drops.
                let read = unsafe {
                    SafeArrayGetElement(array, &raw const index, (&raw mut element).cast())
                };
                if read.is_ok() {
                    out.push(element);
                }
            }
        }
    }
    // SAFETY: the caller handed over ownership; the array is destroyed
    // exactly once, here, after its last read, which clears its own
    // variants and leaves the copies.
    let _ = unsafe { SafeArrayDestroy(array) };
    out
}

/// The element kinds of a `SAFEARRAY` whose elements own something (a
/// string, an interface, a nested `VARIANT`, or a record), which copying an
/// element out would duplicate rather than read.
const OWNING_ELEMENTS: u16 =
    FADF_BSTR.0 | FADF_UNKNOWN.0 | FADF_DISPATCH.0 | FADF_VARIANT.0 | FADF_RECORD.0;

/// Copies a one-dimensional `SAFEARRAY` of `T` into a `Vec`, destroying the
/// array afterward. The array comes from another process through UIA, so
/// its shape is checked rather than trusted: an array that is not
/// one-dimensional, whose elements are not exactly the size of `T`, or
/// whose elements own anything, is [`Malformed`], as is one with an element
/// that could not be read; a null array is empty.
///
/// # Safety
///
/// `array` must be null or a valid `SAFEARRAY` owned by the caller; this
/// function takes ownership and destroys it. `T` must be a plain value type
/// for which every bit pattern is valid.
unsafe fn take_safearray<T: Copy + Default>(array: *mut SAFEARRAY) -> Result<Vec<T>, Malformed> {
    if array.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: the caller's guarantee: `array` is valid.
    let out = unsafe { read_safearray(array) };
    // SAFETY: the caller handed over ownership; the array is destroyed
    // exactly once, here, after its last read.
    let _ = unsafe { SafeArrayDestroy(array) };
    out
}

/// Copies a one-dimensional `SAFEARRAY` of `T` into a `Vec`, checked as
/// [`take_safearray`] checks it, leaving the array to its owner.
///
/// # Safety
///
/// `array` must be null or a valid `SAFEARRAY`, alive for the call. `T`
/// must be a plain value type for which every bit pattern is valid.
unsafe fn read_safearray<T: Copy + Default>(array: *mut SAFEARRAY) -> Result<Vec<T>, Malformed> {
    if array.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: `array` is a valid SAFEARRAY (the caller's guarantee).
    let dimensions = unsafe { SafeArrayGetDim(array) };
    // SAFETY: as above.
    let element_size = unsafe { SafeArrayGetElemsize(array) };
    // SAFETY: as above; the descriptor's feature flags are a plain field.
    let features = unsafe { (*array).fFeatures.0 };
    if dimensions != 1 {
        return Err(Malformed("an array of more than one dimension"));
    }
    if features & OWNING_ELEMENTS != 0 {
        return Err(Malformed("an array whose elements own something"));
    }
    if usize::try_from(element_size) != Ok(size_of::<T>()) {
        return Err(Malformed("an array of elements of another size"));
    }
    // SAFETY: as above, and the array has one dimension.
    let lower = unsafe { SafeArrayGetLBound(array, 1) };
    // SAFETY: as above.
    let upper = unsafe { SafeArrayGetUBound(array, 1) };
    let (Ok(lower), Ok(upper)) = (lower, upper) else {
        return Err(Malformed("an array whose bounds could not be read"));
    };
    (lower..=upper)
        .map(|index| {
            let mut element = T::default();
            // SAFETY: the index is within the bounds just read, and
            // `element` is a `T`, exactly the element size checked above,
            // so the copy fills it and nothing more; the elements own
            // nothing, so the copy duplicates no resource.
            unsafe { SafeArrayGetElement(array, &raw const index, (&raw mut element).cast()) }
                .map(|()| element)
                .map_err(|windows::core::Error { .. }| {
                    Malformed("an element that could not be read")
                })
        })
        .collect()
}

/// A `SAFEARRAY` another process answered whose shape is not the one asked
/// for, or one of whose elements could not be read: never read as empty or
/// as the elements that could be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Malformed(&'static str);

impl From<Malformed> for windows::core::Error {
    fn from(Malformed(what): Malformed) -> Self {
        Self::new(E_UNEXPECTED, format!("a malformed array: {what}"))
    }
}

#[cfg(test)]
#[path = "com_tests.rs"]
mod tests;
