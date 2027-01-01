//! An object's properties, from what its interface gives: each API's reads
//! of the property table ([`crate::api_reads`]), with NVDA's rules for
//! roles and states.

mod asked;
mod asked_window;
mod controls;
pub(crate) mod msaa_values;
pub(crate) mod roles;
pub(crate) mod uia_values;

use crate::api_reads::{MsaaRead, cached_read, msaa_read, plain_row, uia_read};
use crate::facts::PlainRule;
use crate::facts::header_text::Headers;
use crate::platform::{
    Access, Ancestor, Apis, Call, CallError, CallErrorExt as _, CallbackApis, GoneBy, MsaaObject,
    Platform, SeenWindow, Value,
};
use ::verbatim_log::{self as log};
use verbatim_log::Category;
use verbatim_model::objects::{CHILDID_SELF, ElementKey};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Rect, ThreadId, WindowHandle};
use verbatim_protocol::peer::{
    AppFailure, CachedId, CommonProperty, Ia2Property, MsaaProperty, NodeRef, PropertyRead,
    PropertyReads, ReadSet, UiaProperty,
};
use verbatim_rule_matcher::Answer;
use verbatim_window_facts::answers::thread_focus;
use verbatim_window_facts::{PlainFacts, Read, WindowNow, Windows, top};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{Missed, UiaCacheApi, Witnessed};
use verbatim_windows_calls::property_rows::{MsaaRow, WindowRead};

pub use asked::Asked;
pub(crate) use asked::alone;
pub(crate) use asked_window::AskedWindow;
pub(crate) use controls::{ControlReads, WindowsMet};
pub(crate) use msaa_values::is_client_object;
pub(crate) use msaa_values::{Msaa, beside};
pub(crate) use roles::states_of_msaa;
pub(crate) use uia_values::{Cached, Told, Uia, answered, flag_of, number_of, text_of};

/// UI Automation's numbers for the properties the rules name.
pub mod uia {
    pub use verbatim_windows_calls::api::uia::numbers::property::*;
    pub use verbatim_windows_calls::api::uia::numbers::{
        annotation, attribute, control_type, expand_state, live_setting, toggle_state,
    };
    pub use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
}

/// An object, in the interface it is read through.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
pub enum Object<P: Apis> {
    /// A UI Automation element.
    Uia(P::Element),
    /// An MSAA object.
    Msaa(#[serde(with = "crate::platform::saved_object")] MsaaObject<P>),
}

impl<P: Apis> Clone for Object<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Uia(element) => Self::Uia(element.clone()),
            Self::Msaa(object) => Self::Msaa(object.clone()),
        }
    }
}

/// The UI Automation properties cached to answer `set`: each property's
/// entry names the several ids its conversion reads, so the cache is made
/// from the entries, never one id per property.
#[must_use]
pub fn cache_for(set: &[UiaProperty]) -> Vec<UiaPropertyId> {
    let mut cache = vec![uia::NATIVE_WINDOW];
    // A property with no read (`uia_read`'s defect arm) adds nothing, and
    // its read then fails as the defect it is.
    for property in set {
        if let Some(read) = uia_read(*property) {
            cache.extend_from_slice(read.ids());
            cache.extend_from_slice(read.also());
        }
    }
    cache.sort_unstable();
    cache.dedup();
    cache
}

/// What a read reads from: an object, or a window alone.
pub enum Source<'a, P: Apis> {
    /// `set` of an object, what it asks of the object's API, a UI
    /// Automation one's from its cache ([`cache_for`]).
    Object(&'a Object<P>, &'a ReadSet<NodeRef>),
    /// The same of an MSAA object whose `accState`, this number, was read already.
    Stated(&'a MsaaObject<P>, i32, &'a ReadSet<NodeRef>),
    /// A set of a window's own facts, which needs no object.
    Window(&'a WindowSet),
}

impl<P: Apis> Clone for Source<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Apis> Copy for Source<'_, P> {}

/// The properties of `source` in `window`. A property whose read fails
/// carries its failure.
///
/// # Errors
///
/// [`CallError::Gone`] when the object or window is no longer there.
pub fn read<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    source: Source<'_, P>,
) -> Call<PropertyReads> {
    read_among(platform, window, source, &mut WindowsMet::default())
}

/// The same, of a node among others whose windows' facts are `met`.
///
/// # Errors
///
/// [`read`]'s.
pub(crate) fn read_among<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    source: Source<'_, P>,
    met: &mut WindowsMet,
) -> Call<PropertyReads> {
    let read = match source {
        Source::Object(Object::Uia(element), set) => {
            let mut headers = Headers::none();
            let set = set.of_uia();
            headers.read(platform, window, std::iter::once(element), &set)?;
            // One reader for the whole set, so that its role is judged once.
            let mut uia = Uia {
                platform,
                element,
                window,
                told: Told::none(),
                headers: &headers,
                selectable: None,
            };
            answers(set.into_iter().map(|p| (p.id(), p)), |p| {
                met.once(window, p.id(), || uia.read(p))
            })
        }
        Source::Object(Object::Msaa(object), set) => {
            read_msaa(platform, window, (object, None), set, met)
        }
        Source::Stated(object, state, set) => {
            read_msaa(platform, window, (object, Some(state)), set, met)
        }
        Source::Window(set) => {
            let mut asked = AskedWindow::of(window);
            answers(set.0.iter().copied(), |fact| match fact {
                WindowAnswer::Fact(fact) => read_window(platform, &mut asked, fact),
                WindowAnswer::Address => Ok(Some(client_address(window))),
            })
        }
    };
    read.map_err(CallError::from)
}

/// `set` of an MSAA object, whose `accState` is `state` where that was read already.
fn read_msaa<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    (object, state): (&MsaaObject<P>, Option<i32>),
    set: &ReadSet<NodeRef>,
    met: &mut WindowsMet,
) -> Result<PropertyReads, Unread> {
    // One reader for the whole set, so that a field two of its
    // properties judge, and what Windows says of its window, are read once.
    let mut msaa = Msaa {
        platform,
        object,
        window: AskedWindow::of(window),
        role_field: None,
        state_field: state.map(|state| Ok(Some(state))),
        place: None,
        tree_item: None,
        attributes: None,
    };
    let of_msaa = set.of_msaa().into_iter().map(MsaaPart::Msaa);
    let ia2 = if object.is_ia2() { set.of_ia2() } else { &[] };
    let of_ia2 = ia2.iter().copied().map(MsaaPart::Ia2);
    let parts = of_msaa.chain(of_ia2).map(|part| (part.id(), part));
    answers(parts, |part| match part {
        MsaaPart::Msaa(property) => met.once(window, property.id(), || msaa.read(property)),
        MsaaPart::Ia2(property) => msaa.read_ia2(property),
    })
}

/// The properties `set` of a window as NVDA's plain `Window` reads them
/// from `facts`, with calls to Windows alone (`NVDAObjects/window/__init__.py`
/// 190 to 194, 299 to 306): its name its text, none when empty; the window
/// role, or the edit field's by its class ([`plain_field`]); invisible and
/// unavailable from its style; its window's facts as a
/// window's own object reads them, but no provider probe, so no
/// `WM_GETOBJECT` is sent; and no other property. It is asked the common
/// properties alone, those both APIs read.
///
/// # Errors
///
/// [`CallError`] when a read of its window's facts was refused.
pub(crate) fn read_plain<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    (facts, says_focus): (&PlainFacts, SaysFocus),
    set: impl IntoIterator<Item = CommonProperty>,
) -> Call<PropertyReads> {
    // One reader for the whole set, so that its edit field and what Windows says of
    // its window are read once.
    let mut plain = Plain {
        platform,
        window: AskedWindow::of(window),
        facts,
        says_focus,
        field: None,
    };
    let read = answers(set.into_iter().map(|p| (p.id(), p)), |property| {
        let id = property.id();
        if let Some(rule) = PlainRule::of(id) {
            return rule.read(&mut plain);
        }
        match plain_row(id) {
            Some(fact) => read_window(plain.platform, &mut plain.window, fact),
            None => Ok(None),
        }
    });
    read.map_err(CallError::from)
}

/// A window's properties as NVDA's plain `Window` reads them ([`read_plain`]).
pub(crate) struct Plain<'a, P: Apis> {
    pub(crate) platform: &'a mut Platform<P>,
    window: AskedWindow,
    /// What the window's style and text say.
    pub(crate) facts: &'a PlainFacts,
    says_focus: SaysFocus,
    /// The edit field it is, once read: its role and its states are both judged
    /// from it.
    field: Option<PlainField>,
}

/// Whether a plain window's states say that it has the keyboard focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SaysFocus {
    /// They do not, as NVDA's plain `Window`'s do not (`NVDAObjects/window/__init__.py`
    /// 299 to 306): the read of a hung focus, and every walk but the one below.
    #[default]
    No,
    /// They do, in a walk past the edge of a program, where NVDA has the window's
    /// own object, which says so, and the walk asks that program nothing.
    Yes,
}

impl<P: Apis> Plain<'_, P> {
    /// Whether its states are to say that it has the keyboard focus, and it has it
    /// on its own thread: a window gone has none. No call into the application.
    pub(crate) fn says_it_is_focused(&mut self) -> Call<bool> {
        if self.says_focus == SaysFocus::No {
            return Ok(false);
        }
        let Some(thread) = self.window.if_there(self.platform)?.map(|now| now.thread) else {
            return Ok(false);
        };
        has_focus(self.platform, self.window.handle(), thread)
    }

    /// The edit field it is to NVDA, if one.
    pub(crate) fn field(&mut self) -> Call<PlainField> {
        if let Some(field) = self.field {
            return Ok(field);
        }
        let read = plain_field(self.platform, &mut self.window)?;
        self.field = Some(read);
        Ok(read)
    }
}

/// An edit field NVDA makes of a plain window by its class alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlainField {
    /// An `EditBase`, multiline by its style (`NVDAObjects/window/edit.py` 1021
    /// to 1034; `akelEdit.py` 146).
    Edit,
    /// A `Scintilla`, always multiline (`NVDAObjects/window/scintilla.py` 331
    /// to 339).
    Scintilla,
    /// None: any other window.
    NoField,
}

/// The edit field `window` is to NVDA, which adds its window classes to a plain
/// `Window` too (`Window.findOverlayClasses`,
/// `NVDAObjects/window/__init__.py` 123 to 143): none for a window gone, which
/// has no class.
// TODO(port): a window of another class that holds its thread's caret, NVDA's
// `DisplayModelEditableText` (149 to 157; `docs/parity/focus-events.md`,
// "Reads of the focus NVDA makes itself").
fn plain_field<P: Apis>(platform: &mut Platform<P>, window: &mut AskedWindow) -> Call<PlainField> {
    let Some(seen) = window.seen_if_there(platform)? else {
        return Ok(PlainField::NoField);
    };
    Ok(match seen.class().name() {
        Some(
            "Edit" | "RichEdit" | "RichEdit20" | "REComboBox20W" | "RICHEDIT50W" | "AkelEditW"
            | "AkelEditA",
        ) => PlainField::Edit,
        Some("Scintilla" | "TScintilla") => PlainField::Scintilla,
        _ => PlainField::NoField,
    })
}

/// The properties `set` of a UI Automation element from its cache, as an
/// event's callback reads its sender, with its nearest window `nearest`:
/// a property of a nearest window the callback did not read is a defect of
/// the reader's sets.
///
/// # Errors
///
/// [`Unread`] when the element or a window read is no longer there, or a
/// call was refused.
pub(crate) fn read_element<A: CallbackApis + Witnessed>(
    api: &mut A,
    element: &A::Element,
    nearest: Nearest,
    set: &[CachedId],
) -> Result<PropertyReads, Unread> {
    let mut cached = Cached {
        api,
        element,
        nearest,
        role: None,
    };
    answers(set.iter().map(|&id| (id.id(), id)), |id| {
        cached.read(cached_read(id).ok_or(CallError::Defect)?)
    })
}

/// The runtime id of an event's sender, as its key, from the event's cache,
/// whose request always holds it ([`crate::event::uia_cache`]): what
/// `GetRuntimeId` answers, with no call, since UI Automation's own copy of an
/// element's runtime id lapses. `None` for a sender that has none, as a
/// simple MSAA child whose parent cannot be read has none.
///
/// # Errors
///
/// The read's own ([`Asked::or_fail`]).
pub(crate) fn cached_runtime_id<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
) -> Call<Option<ElementKey>> {
    Ok(match cached(api, element, uia::RUNTIME_ID).or_fail()? {
        Value::I4s(id) => crate::platform::element_key(id).ok(),
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    })
}

/// An element's nearest window, as the reader that reads it knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nearest {
    /// This window.
    Known(WindowHandle),
    /// Not read: the element names no window of its own, and the caller
    /// was told none.
    Unread,
}

impl Nearest {
    /// The window the caller was told, else the element's own.
    #[must_use]
    pub fn of(told: Option<WindowHandle>, own: Option<WindowHandle>) -> Self {
        match told.or(own) {
            Some(window) => Self::Known(window),
            None => Self::Unread,
        }
    }
}

/// Why a set of properties was not read: a property whose read merely
/// failed carries its failure instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// What was read is no longer there ([`CallError::Gone`]).
    Gone(GoneBy),
    /// A call was not made ([`CallError::Refused`]).
    Refused,
    /// The reader broke its own rule ([`CallError::Defect`]), logged where
    /// it was found.
    Defect,
    /// The replay's recording does not answer a call
    /// ([`CallError::Missed`]); never live.
    Missed(Missed),
}

impl From<Unread> for CallError {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Gone(by) => Self::Gone(by),
            Unread::Refused => Self::Refused,
            Unread::Defect => Self::Defect,
            Unread::Missed(miss) => Self::Missed(miss),
        }
    }
}

/// Each property's value by `value`: a read that fails carries its
/// failure, logged here with the property's id, its taker; one gone, not
/// made, or a defect fails the whole.
fn answers<T>(
    items: impl IntoIterator<Item = (PropertyId, T)>,
    mut value: impl FnMut(T) -> Call<Option<PropertyValue>>,
) -> Result<PropertyReads, Unread> {
    let mut values = Vec::new();
    for (id, item) in items {
        let value = match value(item) {
            Ok(value) => Ok(value),
            Err(CallError::Failed(why)) => {
                log::handled!(
                    Category::Uia,
                    ?id,
                    ?why,
                    "a property's read failed; it is sent as failed"
                );
                Err(why)
            }
            // A call not made says nothing of the value: the read fails.
            Err(CallError::Gone(by)) => return Err(Unread::Gone(by)),
            Err(CallError::Refused) => return Err(Unread::Refused),
            Err(CallError::Defect) => return Err(Unread::Defect),
            Err(CallError::Missed(miss)) => return Err(Unread::Missed(miss)),
        };
        values.push(PropertyRead { id, value });
    }
    Ok(PropertyReads(values))
}

/// A property an MSAA object is read for: MSAA's, or one of `IAccessible2`'s
/// own, which an object without it is not asked.
#[derive(Clone, Copy)]
enum MsaaPart {
    Msaa(MsaaProperty),
    Ia2(Ia2Property),
}

impl MsaaPart {
    const fn id(self) -> PropertyId {
        match self {
            Self::Msaa(property) => property.id(),
            Self::Ia2(property) => property.id(),
        }
    }
}

/// A set read through MSAA of a window's own object whose every property
/// is a fact of the window or the object's address, so that it needs no
/// object. An empty set needs none.
#[derive(Debug)]
pub struct WindowSet(Vec<(PropertyId, WindowAnswer)>);

/// How a window's own object answers a property with no object.
#[derive(Clone, Copy, Debug)]
enum WindowAnswer {
    /// A fact of the window.
    Fact(WindowRead),
    /// The address the object is named at ([`client_address`]).
    Address,
}

/// The address of `window`'s client object, which needs no object. MSAA
/// names an object by the ids it was asked with, as NVDA keeps them
/// (`NVDAObjects/IAccessible/__init__.py` 79 to 93, `event_windowHandle`,
/// `event_objectID` and `event_childID`): here (window, `OBJID_CLIENT`,
/// `CHILDID_SELF`), `CHILDID_SELF` being 0. Asked with `CHILDID_SELF`,
/// `AccessibleObjectFromEvent` gives the object that generated the event
/// itself, not its parent (Microsoft's documentation of the function,
/// `ppacc`), so it is held as itself, child 0.
fn client_address(window: WindowHandle) -> PropertyValue {
    PropertyValue::MsaaAddress(crate::node::client_ids(window).held_at(CHILDID_SELF))
}

impl WindowSet {
    /// What of `set` an MSAA object is read for, `None` when a property in it
    /// needs the object, as each of `IAccessible2`'s own does.
    #[must_use]
    pub fn of<R>(set: &ReadSet<R>) -> Option<Self> {
        if !set.of_ia2().is_empty() {
            return None;
        }
        let facts = set
            .of_msaa()
            .into_iter()
            .map(|property| match msaa_read(property)? {
                MsaaRead::Row(MsaaRow::OfWindow(fact)) => {
                    Some((property.id(), WindowAnswer::Fact(fact)))
                }
                MsaaRead::Row(MsaaRow::Address) => Some((property.id(), WindowAnswer::Address)),
                MsaaRead::Rule(_) | MsaaRead::Row(MsaaRow::Text(_) | MsaaRow::Location) => None,
            });
        facts.collect::<Option<_>>().map(Self)
    }
}

/// A window handle as UI Automation's native window property gives it,
/// `None` for its 0.
fn window_of(handle: i32) -> Option<WindowHandle> {
    WindowHandle::try_from(u64::from(handle.cast_unsigned())).ok()
}

/// The window an element is, from its cache, as an event's callback reads
/// its sender: `None` when it is none, or its read failed, which is logged.
///
/// # Errors
///
/// [`Missed`], a replay's alone.
pub fn own_window<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
) -> Read<Option<WindowHandle>> {
    match own_window_read(api, element) {
        Ok(window) => Ok(window),
        // Logged as a defect where it was read.
        Err(CallError::Defect) => Ok(None),
        Err(CallError::Missed(miss)) => Err(miss),
        Err(error @ (CallError::Gone(_) | CallError::Failed(_) | CallError::Refused)) => {
            error.log_taken("an element's own window read is none");
            Ok(None)
        }
    }
}

/// The one read of the window an element is, from its cache.
fn own_window_read<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
) -> Call<Option<WindowHandle>> {
    Ok(match cached(api, element, uia::NATIVE_WINDOW).or_fail()? {
        Value::I4(handle) => window_of(handle),
        Value::Absent
        | Value::Bool(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    })
}

/// A property from an element's cache, which its request filled: a local
/// read, with no call into the application, opened by saying what its failure
/// costs ([`Asked`]). A property the request did not hold is a defect, logged
/// where it is read.
fn cached<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
    property: UiaPropertyId,
) -> Asked {
    crate::platform::cached(api, element, property, Access::AbsentIfLacking)
}

/// What Windows says of `window`.
///
/// # Errors
///
/// [`CallError::Gone`] when it does not exist.
pub(crate) fn facts<P: Windows>(platform: &mut P, window: WindowHandle) -> Call<WindowNow> {
    platform
        .window(window)
        .map_err(|miss| CallError::Missed(miss.into()))?
        .ok_or(CallError::Gone(GoneBy::Check))
}

/// `window` with the class it is seen as by the rules for the program that owns
/// it, which is read only where what `platform` runs does not know it.
///
/// # Errors
///
/// As [`facts`]'s.
pub(crate) fn seen<P: Apis>(platform: &mut Platform<P>, window: WindowHandle) -> Call<SeenWindow> {
    AskedWindow::of(window).seen(platform)
}

/// The class name of `window`'s `ancestor`, its parent or its top-level
/// window, `None` when it has none, or that has gone. The desktop is its own
/// top-level window, as [`top`] says for an event's window.
///
/// # Errors
///
/// [`CallError::Gone`] when `window` does not exist.
fn class_above<P: Windows>(
    platform: &mut P,
    window: &mut AskedWindow,
    ancestor: Ancestor,
) -> Call<Option<String>> {
    let miss = |miss: P::Miss| CallError::Missed(miss.into());
    let handle = window.handle();
    let above = match ancestor {
        Ancestor::Parent => platform.ancestor(handle, ancestor),
        Ancestor::Root | Ancestor::RootOwner => top(platform, handle, ancestor),
    };
    let Some(above) = above.map_err(miss)? else {
        // Windows answers a window gone so too, which fails the read.
        return window.read_again(platform).map(|()| None);
    };
    let above = platform.window(above).map_err(miss)?;
    Ok(above.map(|above| above.raw.class.into_text()))
}

/// Whether `window` has the keyboard focus on `thread`, its own.
fn has_focus<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    thread: ThreadId,
) -> Call<bool> {
    let focus = thread_focus(platform.api(), Some(thread));
    let focus = focus.map_err(|miss| CallError::Missed(miss.into()))?;
    Ok(focus == Some(window))
}

/// `fact` of `window`, read from the window alone.
fn read_window<P: Apis>(
    platform: &mut Platform<P>,
    window: &mut AskedWindow,
    fact: WindowRead,
) -> Call<Option<PropertyValue>> {
    Ok(match fact {
        WindowRead::Handle => Some(PropertyValue::Window(window.handle())),
        // A window gone fails the read, as its probe's does: it is never
        // read as one with no class or process.
        WindowRead::Process => match window.facts(platform)?.process {
            ServingProcess::Process(pid) => Some(PropertyValue::Process(pid)),
            ServingProcess::UnreadConsole => {
                return Err(CallError::Failed(AppFailure::Unreadable));
            }
        },
        WindowRead::Class => Some(PropertyValue::Text(
            window.facts(platform)?.raw.class.clone().into_text(),
        )),
        WindowRead::Shown => Some(PropertyValue::Flag(window.facts(platform)?.visible)),
        WindowRead::SystemMenu => Some(PropertyValue::Flag(
            window.facts(platform)?.style.system_menu(),
        )),
        WindowRead::Raw => Some(PropertyValue::RawWindow(
            window.facts(platform)?.raw.clone(),
        )),
        WindowRead::ParentClass => {
            class_above(platform, window, Ancestor::Parent)?.map(PropertyValue::Text)
        }
        WindowRead::TopLevelClass => {
            class_above(platform, window, Ancestor::Root)?.map(PropertyValue::Text)
        }
        // Asked of the window's own thread, where NVDA asks the one in front:
        // Core refuses a focus that is not in front anyway.
        WindowRead::Focused => {
            let thread = window.facts(platform)?.thread;
            let focused = has_focus(platform, window.handle(), thread)?;
            Some(PropertyValue::Flag(focused))
        }
        WindowRead::ProgramVersion => {
            let owner = window.facts(platform)?.program;
            let program = platform.program(owner).map_err(CallError::Missed)?;
            let unreadable = CallError::Failed(AppFailure::Unreadable);
            let Some(run) = program.and_then(|program| program.key.run()) else {
                return Err(unreadable);
            };
            match platform.version(run)? {
                Answer::Is(version) => version.map(PropertyValue::Version),
                Answer::Unreadable => return Err(unreadable),
            }
        }
        // A window gone has no probe, and fails the read.
        WindowRead::Provider => {
            let window = window.seen(platform)?;
            let (probe, _) = crate::node::probe(platform, &window)?;
            Some(PropertyValue::Probe(probe))
        }
    })
}

/// A screen coordinate in whole pixels: `side` rounded, saturating at
/// `i32`'s bounds, and 0 for a value that is not a number.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the crate's one float-to-integer conversion, saturating as Rust's `as` from a float does"
)]
fn pixels(side: f64) -> i32 {
    side.round() as i32
}

fn rect(sides: &[f64]) -> Option<Rect> {
    let [left, top, width, height] = sides else {
        return None;
    };
    Some(Rect {
        left: pixels(*left),
        top: pixels(*top),
        width: pixels(*width),
        height: pixels(*height),
    })
}

#[cfg(test)]
pub(crate) mod tests;
