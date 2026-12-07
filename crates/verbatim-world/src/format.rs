//! The world format: JSON Lines, one line kind per [`Line`] variant,
//! written as `{"<kind>": {<fields>}}`, the first line a [`Header`].
//!
//! Every field is required. A fact the recorder looked for and did not
//! find is written as one (`null`, `"none"`, `false`); a fact it did not
//! look for is written as `"unrecorded"` or an incomplete list, or its
//! name is left out of a map, and reading it is a miss, but for a property
//! named in an element's [`Element::unread`]. The fields that may
//! be left out are [`Property::remote`], [`Header::defaults`],
//! [`Element::unread`],
//! [`Process::refused`], [`Element::of`], [`TextLine::selects`], the `began` of a read that
//! began at its `t0` and the `ended` of a line with one time.
//!
//! A line that a read found has that read's own times: its start is when the
//! event that caused it arrived, or when it began for one that no event did.
//!
//! An element's name is its runtime id's numbers with dots between them in
//! a captured world, so that whatever watched the reader can name what the
//! reader acted on (Claude, 2026-12-04). An element with no runtime id is
//! named by how the recorder came to it, and one that raises events under
//! its window's runtime id by its class too (Claude, 2026-12-04).
//!
//! Where the design's line kinds left a detail open, the form here was
//! chosen (Claude, 2026-12-04): the `act`, `focus` and `thread` lines,
//! [`Key::passed`], [`Act::event`], [`Foreground::tid`],
//! [`MessageLine::sent`], [`Gone`] naming a window or an MSAA object as well
//! as an element, [`TextLine::embedded`], [`TextLine::end`],
//! [`Header::defaults`], [`Value::Other`], [`Signal::Structure`],
//! [`Boundaries::Part`], and a UI Automation event's sender and what arrived
//! with it sitting inside its kind.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The format version this code reads; no other is accepted.
pub const FORMAT: u32 = 4;

/// A time on the recording's clock, in microseconds since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorldTime(pub u64);

/// The recording's own name for one UI Automation element.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ElementId(pub String);

/// A window handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Hwnd(pub u64);

/// An MSAA object, as a `WinEvent` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectId {
    /// The window.
    pub hwnd: Hwnd,
    /// The object id, such as 0 for the window and -4 for its client area.
    pub object: i32,
    /// The child id, 0 for the object itself.
    pub child: i32,
}

/// Reads a field whose `null` is a recorded "none", so that leaving the
/// field out is refused rather than read as `null`.
fn required<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(from)
}

/// One line of a world.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// The first line.
    Header(Box<Header>),
    /// A process started or exited.
    Process(Process),
    /// A window's facts, at its creation and at each change.
    Window(Window),
    /// The foreground window changed, or its thread's GUI state did.
    Foreground(Foreground),
    /// The state of a thread other than the foreground window's.
    Thread(Thread),
    /// The input desktop.
    Desktop(Desktop),
    /// One read of a UI Automation element.
    Element(Box<Element>),
    /// What UI Automation answered as the focused element.
    Focus(Focus),
    /// Something that answered "not available" when read again.
    Gone(Gone),
    /// One read of an MSAA object.
    Msaa(Box<Msaa>),
    /// An element's text.
    Text(Box<TextLine>),
    /// A window message a reader sends, with its answer.
    Message(MessageLine),
    /// An event.
    Event(Event),
    /// A key reaching the keyboard hook.
    Key(Key),
    /// An action of the reader that ran, whose reaction follows it.
    Act(Act),
    /// A scenario step's input being sent.
    Step(Step),
    /// A scenario step's end.
    End(StepEnd),
    /// The recorder's read at the end of a step that read nothing began.
    Resumed(Resumed),
    /// The reader started, became ready, or exited.
    Reader(Reader),
    /// Speech the reader requested.
    Say(Say),
    /// An utterance the reader's synthesizer was given.
    Speech(Speech),
    /// The clipboard changed.
    Clipboard(Clipboard),
}

/// The recording machine's facts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// The format version, [`FORMAT`].
    pub format: u32,
    /// The Windows build.
    pub windows_build: u32,
    /// The display version, such as `25H2`.
    pub display_version: String,
    /// The update build revision.
    pub revision: u32,
    /// The UI Automation core's version.
    pub uia_core: String,
    /// The recorder's commit.
    pub recorder: String,
    /// The high-resolution clock's frequency in hertz.
    pub clock_frequency: u64,
    /// The DPI.
    pub dpi: u32,
    /// Each monitor's left, top, right and bottom.
    pub monitors: Vec<[i32; 4]>,
    /// The keyboard layout's identifier.
    pub keyboard_layout: String,
    /// Whether sticky keys was on.
    pub sticky_keys: bool,
    /// The locale's name.
    pub locale: String,
    /// The locale's time format.
    pub time_format: String,
    /// The locale's date format.
    pub date_format: String,
    /// The recording machine's ids of custom UI Automation properties, by
    /// GUID.
    pub custom_properties: BTreeMap<String, i32>,
    /// The same for custom annotation types.
    pub custom_annotations: BTreeMap<String, i32>,
    /// What a property left out of an element's `props` or an event's
    /// `cached` is: the value, read of the desktop's element, of a property
    /// an event's sender comes with that the element does not support. A
    /// property left out and not named here was not read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub defaults: BTreeMap<String, Property>,
}

/// A process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// The process id.
    pub pid: u32,
    /// What Windows answered when the recorder opened the process, as an
    /// `HRESULT`, left out when it did not refuse. Of a process it refused,
    /// the system says only the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<i32>,
    /// The system's creation time, telling a reused id apart; `null` for a
    /// process that was refused.
    #[serde(deserialize_with = "required")]
    pub created: Option<u64>,
    /// The executable's path, or its name for a process that was refused.
    pub image: String,
    /// The application's identity.
    pub identity: String,
    /// Whether it started or exited.
    pub event: ProcessEvent,
    /// Whether the in-process helper registered there.
    pub helper: Helper,
    /// The product name, `null` when the file has none.
    #[serde(deserialize_with = "required")]
    pub product: Option<String>,
    /// The product version, `null` when the file has none.
    #[serde(deserialize_with = "required")]
    pub version: Option<String>,
    /// The architecture, `null` for a process that was refused.
    #[serde(deserialize_with = "required")]
    pub architecture: Option<String>,
}

/// What happened to a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessEvent {
    /// It started, or was running as the recording started.
    Start,
    /// It exited.
    Exit,
}

/// Whether the in-process helper registered in a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Helper {
    /// It did.
    Registered,
    /// It did not.
    Absent,
}

/// A window's facts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one window function's answer"
)]
pub struct Window {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// The window.
    pub hwnd: Hwnd,
    /// Its class.
    pub class: String,
    /// Its text.
    pub text: String,
    /// Its style.
    pub style: u32,
    /// Its extended style.
    pub exstyle: u32,
    /// Its control id.
    pub control_id: i32,
    /// Its parent, the desktop for a top-level window; `null` only for the
    /// desktop itself.
    #[serde(deserialize_with = "required")]
    pub parent: Option<Hwnd>,
    /// Its owner.
    #[serde(deserialize_with = "required")]
    pub owner: Option<Hwnd>,
    /// Its process.
    pub pid: u32,
    /// Its thread.
    pub tid: u32,
    /// Whether it is visible.
    pub visible: bool,
    /// Whether it is enabled.
    pub enabled: bool,
    /// Its left, top, right and bottom.
    pub rect: [i32; 4],
    /// Whether Windows calls it hung.
    pub hung: bool,
    /// Whether it has a server-side UI Automation provider.
    pub uia_server_side: bool,
    /// Its ghost window, when Windows shows one.
    #[serde(deserialize_with = "required")]
    pub ghost: Option<Hwnd>,
}

/// The foreground window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Foreground {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// The window, `null` when there is none.
    #[serde(deserialize_with = "required")]
    pub hwnd: Option<Hwnd>,
    /// Its thread, `null` when there is no window.
    #[serde(deserialize_with = "required")]
    pub tid: Option<u32>,
    /// Its thread's GUI state.
    pub gui_thread: GuiThread,
}

/// A thread's GUI state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuiThread {
    /// The active window.
    #[serde(deserialize_with = "required")]
    pub active: Option<Hwnd>,
    /// The window with the keyboard focus.
    #[serde(deserialize_with = "required")]
    pub focus: Option<Hwnd>,
    /// The window that captured the mouse.
    #[serde(deserialize_with = "required")]
    pub capture: Option<Hwnd>,
    /// The window showing the caret.
    #[serde(deserialize_with = "required")]
    pub caret: Option<Hwnd>,
    /// The window that owns the open menu.
    #[serde(deserialize_with = "required")]
    pub menu_owner: Option<Hwnd>,
    /// The state's flags.
    pub flags: u32,
}

/// A thread other than the foreground window's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// The thread.
    pub tid: u32,
    /// Its GUI state.
    pub gui_thread: GuiThread,
}

/// The input desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Desktop {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// Its name.
    pub input_desktop: String,
    /// Whether the session is locked.
    pub locked: bool,
}

/// A value as the API gave it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    /// An empty variant, or a null string or interface.
    Empty,
    /// A Boolean.
    Bool(bool),
    /// A 32-bit integer.
    I4(i32),
    /// A double.
    R8(Double),
    /// A string.
    Text(String),
    /// An array of integers.
    I4s(Vec<i32>),
    /// An array of doubles.
    R8s(Vec<Double>),
    /// An element.
    Element(ElementId),
    /// An array of elements.
    Elements(Vec<ElementId>),
    /// UI Automation's reserved not-supported value.
    NotSupported,
    /// UI Automation's reserved mixed-attribute value.
    Mixed,
    /// The call failed with this `HRESULT`.
    Failed(i32),
    /// A variant of another type, by its `VARTYPE`, its contents not kept.
    Other(u16),
}

/// A double. One that is not finite, which JSON has no number for, is written
/// as a string: `"NaN"`, `"inf"` or `"-inf"`. Each equals itself, so that what
/// did not change is not written again.
#[derive(Clone, Copy, Debug)]
pub struct Double(pub f64);

impl PartialEq for Double {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 || (self.0.is_nan() && other.0.is_nan())
    }
}

impl Serialize for Double {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if self.0.is_finite() {
            to.serialize_f64(self.0)
        } else {
            to.collect_str(&self.0)
        }
    }
}

impl<'de> Deserialize<'de> for Double {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        enum Infinite {
            #[serde(rename = "NaN")]
            NotANumber,
            #[serde(rename = "inf")]
            Positive,
            #[serde(rename = "-inf")]
            Negative,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            Finite(f64),
            Infinite(Infinite),
        }
        Ok(Self(match Written::deserialize(from)? {
            Written::Finite(number) => number,
            Written::Infinite(Infinite::NotANumber) => f64::NAN,
            Written::Infinite(Infinite::Positive) => f64::INFINITY,
            Written::Infinite(Infinite::Negative) => f64::NEG_INFINITY,
        }))
    }
}

/// A property's value on each access path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Property {
    /// The ordinary read's value, with UI Automation's substituted default
    /// where the element does not support the property.
    pub plain: Value,
    /// The value of a read that ignores the default.
    pub ex: Value,
    /// A remote program's value, left out where it is the ordinary one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<Value>,
}

/// Something there may be none of, such as an element's parent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link<T> {
    /// The recorder did not read it.
    Unrecorded,
    /// Asking for it was answered with "not available".
    Gone,
    /// There is none.
    None,
    /// This one.
    Is(T),
}

/// A list, with whether the recorder read all of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List<T> {
    /// Whether these are all of them. Reading an incomplete list is a miss.
    pub complete: bool,
    /// The items, in order.
    pub items: Vec<T>,
}

/// Which views hold an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Views {
    /// `IsControlElement`.
    pub control: bool,
    /// `IsContentElement`.
    pub content: bool,
}

/// One read of a UI Automation element.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    /// When the read began: for a read an event caused, the event's `t`.
    pub t0: WorldTime,
    /// When the calls into the application began, left out for `t0`. A
    /// reader's read takes as long as these did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub began: Option<WorldTime>,
    /// When it ended.
    pub t1: WorldTime,
    /// The element.
    pub id: ElementId,
    /// The window whose handle gave it, left out for one that was come to
    /// otherwise. Two elements may say they are one window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Hwnd>,
    /// Its runtime id, empty for one with none.
    pub runtime_id: Vec<i32>,
    /// The views it is in.
    pub view: Views,
    /// Its parent in the raw view.
    pub raw_parent: Link<ElementId>,
    /// Its children in the raw view.
    pub raw_children: List<ElementId>,
    /// Its properties, by UI Automation's name, such as `Name`, and a custom
    /// one by its GUID.
    pub props: BTreeMap<String, Property>,
    /// The properties this read did not ask for, each answered by the
    /// element's line whose read ended last before this one's did, whatever
    /// its date. None is in `props` or [`Header::defaults`]. Left out when
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
    /// Whether it supports each pattern, by UI Automation's name without the
    /// word "Pattern", such as `Text` and `Text2`.
    pub patterns: BTreeMap<String, bool>,
}

/// The focused element.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// The element.
    pub id: ElementId,
}

/// Something that went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gone {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// What.
    pub what: Subject,
}

/// What a [`Gone`] line or an action names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    /// A UI Automation element.
    Element(ElementId),
    /// An MSAA object.
    Object(ObjectId),
    /// A window.
    Window(Hwnd),
}

/// One read of an MSAA object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Msaa {
    /// When the read began, as [`Element::t0`].
    pub t0: WorldTime,
    /// As [`Element::began`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub began: Option<WorldTime>,
    /// When it ended.
    pub t1: WorldTime,
    /// The object.
    pub id: ObjectId,
    /// Its fields.
    pub props: MsaaProps,
    /// Its parent.
    pub parent: Link<ObjectId>,
    /// Its children.
    pub children: List<ObjectId>,
    /// Its focused object, itself when it has the focus.
    pub focus: Link<ObjectId>,
}

/// An MSAA object's fields, each as its call answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MsaaProps {
    /// The role.
    pub role: Value,
    /// The state bits.
    pub states: Value,
    /// The name.
    pub name: Value,
    /// The value.
    pub value: Value,
    /// The description.
    pub description: Value,
    /// The help text.
    pub help: Value,
    /// The keyboard shortcut.
    pub shortcut: Value,
    /// The default action.
    pub default_action: Value,
    /// The left, top, width and height.
    pub location: Value,
}

/// Part of a text: its start and end, in UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span(pub u32, pub u32);

/// An element's text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextLine {
    /// When the read began, as [`Element::t0`].
    pub t0: WorldTime,
    /// When it ended.
    pub t1: WorldTime,
    /// The element.
    pub element: ElementId,
    /// Which API it was read through.
    pub model: TextModel,
    /// What the text says can be selected in it, by UI Automation's number,
    /// left out when it was not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selects: Option<i32>,
    /// The whole text.
    pub content: String,
    /// The attribute runs, in order.
    pub runs: Vec<Run>,
    /// The selected ranges; an insertion point is an empty range.
    pub selection: List<Span>,
    /// The caret.
    pub caret: Link<Caret>,
    /// The visible ranges.
    pub visible: List<Span>,
    /// Where each unit the provider was asked for begins.
    pub boundaries: BTreeMap<Unit, Boundaries>,
    /// Whether an insertion point can reach the text's end.
    pub end: TextEnd,
    /// The elements embedded in the text, an outer one before its inner
    /// ones.
    pub embedded: List<Embedded>,
}

/// The API a text was read through. A model the server lacks cannot be
/// written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextModel {
    /// UI Automation's text pattern.
    Uia,
}

/// Text with the same attributes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// Where.
    pub span: Span,
    /// The attributes, by UI Automation's name, such as `FontWeight`.
    pub attributes: BTreeMap<String, Value>,
}

/// The caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Caret {
    /// Its offset.
    pub at: u32,
    /// Whether the text has the keyboard focus.
    pub active: bool,
}

/// A text unit, smallest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// A character.
    Character,
    /// Text with one format.
    Format,
    /// A word.
    Word,
    /// A line.
    Line,
    /// A paragraph.
    Paragraph,
    /// A page.
    Page,
    /// The whole document.
    Document,
}

/// Where a unit begins, as the provider has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Boundaries {
    /// Each Unicode code point is one unit.
    CodePoints,
    /// The whole text is one unit.
    Whole,
    /// The units' starts, the first at 0.
    Starts(Vec<u32>),
    /// The starts of the units in one part of the text. A read that leaves
    /// the part is a miss.
    Part {
        /// The part, which begins and ends where a unit does.
        span: Span,
        /// The starts, the first at the part's.
        starts: Vec<u32>,
    },
}

/// A provider's rule for the end of its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextEnd {
    /// An insertion point can reach it.
    Reachable,
    /// The text ends in a paragraph mark an insertion point cannot pass.
    FinalMark,
}

/// An element embedded in a text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Embedded {
    /// The element.
    pub element: ElementId,
    /// The text it covers.
    pub span: Span,
}

/// A window message and its answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageLine {
    /// When.
    pub t: WorldTime,
    /// When the read that found it ended, left out for `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<WorldTime>,
    /// The window.
    pub hwnd: Hwnd,
    /// The message.
    pub msg: u32,
    /// Its first parameter, 0 for a pointer.
    pub wparam: u64,
    /// Its second parameter, 0 for a pointer.
    pub lparam: i64,
    /// The structure its pointer names, as sent and with its own pointers 0;
    /// `null` for a message that sends none.
    #[serde(deserialize_with = "required")]
    pub sent: Option<Vec<u8>>,
    /// Its answer.
    pub answer: i64,
    /// The bytes it wrote to the sender's buffer, or to the two its
    /// parameters name one after the other, `null` for a message with
    /// none.
    #[serde(deserialize_with = "required")]
    pub buffer: Option<Vec<u8>>,
}

/// An event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// When it arrived.
    pub t: WorldTime,
    /// What it was.
    pub kind: EventKind,
}

/// An event's kind, with its source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EventKind {
    /// A UI Automation event.
    Uia {
        /// Which.
        signal: Signal,
        /// Its sender.
        sender: ElementId,
        /// The properties that arrived with it.
        cached: BTreeMap<String, Property>,
        /// Whether the sender supports each pattern that arrived with it.
        patterns: BTreeMap<String, bool>,
    },
    /// A `WinEvent`.
    Win {
        /// Its number.
        event: u32,
        /// Its object.
        object: ObjectId,
        /// The thread that raised it.
        thread: u32,
        /// The system's own time of it, in milliseconds.
        time: u32,
    },
}

/// A UI Automation event's identity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Signal {
    /// An automation event, by UI Automation's name, such as
    /// `AutomationFocusChanged`.
    Event(String),
    /// A property changed.
    Property {
        /// The property's name.
        name: String,
        /// Its new value.
        value: Value,
    },
    /// The element's structure changed.
    Structure {
        /// How, by UI Automation's number.
        change: i32,
        /// The runtime id that came with it, of the child it is about.
        runtime_id: Vec<i32>,
    },
    /// A notification.
    Notification {
        /// Its kind.
        kind: i32,
        /// How it is to be processed.
        processing: i32,
        /// Its text.
        text: String,
        /// Its activity id.
        activity: String,
    },
}

/// A key reaching the keyboard hook.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// When it was injected.
    pub t: WorldTime,
    /// Its virtual key code.
    pub vk: u16,
    /// Its scan code.
    pub scan: u16,
    /// The hook's flags: 1 extended, 0x10 injected, 0x80 released.
    pub flags: u32,
    /// Whether a program injected it.
    pub injected: bool,
    /// The characters it types under the recorded layout.
    pub chars: String,
    /// The lock key's state after it, `null` for any other key.
    #[serde(deserialize_with = "required")]
    pub toggled: Option<bool>,
    /// When the reader that ran passed it to the application, `null` for a
    /// key it kept, as a reader gesture. The application's reaction follows
    /// from this time.
    #[serde(deserialize_with = "required")]
    pub passed: Option<WorldTime>,
}

/// An action of the reader that ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Act {
    /// When.
    pub t: WorldTime,
    /// What it did.
    pub action: Action,
    /// When its target first raised an event after it (for a click, the
    /// element at the point), `null` when it raised none in the step. A
    /// reader that acts then or later is too late.
    #[serde(deserialize_with = "required")]
    pub event: Option<WorldTime>,
}

/// What a reader does to an application other than passing it a key, with
/// its target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Sets the keyboard focus.
    SetFocus(Subject),
    /// Invokes, or does the default action.
    Invoke(Subject),
    /// Selects text; an empty span moves the caret.
    SelectText {
        /// The text's element.
        element: ElementId,
        /// The text.
        span: Span,
    },
    /// Clicks at a point on the screen.
    Click {
        /// The horizontal coordinate.
        x: i32,
        /// The vertical coordinate.
        y: i32,
    },
    /// Brings a window to the foreground.
    SetForeground(Hwnd),
}

/// A scenario step's input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// When its input was sent.
    pub t: WorldTime,
    /// Its number, from 1.
    pub n: u32,
    /// The scenario's part it is in.
    pub part: Part,
    /// Its verb.
    pub action: String,
    /// Its argument.
    pub target: String,
    /// Its evidence, `null` for a setup or teardown step without `until`.
    #[serde(deserialize_with = "required")]
    pub until: Option<String>,
}

impl Step {
    /// Whether the recorder reads nothing while it runs, and reads what it
    /// changed at its end: a step that holds a key down, since reading
    /// beside NVDA as Windows repeats the key held the application's thread
    /// NVDA waited on, and NVDA skipped focuses (Dickson, 2026-12-05).
    #[must_use]
    pub fn reads_nothing(&self) -> bool {
        self.action == "hold"
    }
}

/// A part of a scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Before the body.
    Setup,
    /// The part whose speech is compared.
    Body,
    /// After the body.
    Teardown,
}

/// A step's end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepEnd {
    /// When.
    pub t: WorldTime,
    /// The step.
    pub n: u32,
    /// When its evidence held.
    pub evidence_t: WorldTime,
    /// When the reader that ran reported it handled.
    pub handled_t: WorldTime,
}

/// The read of what a step that read nothing ([`Step::reads_nothing`])
/// named, which the recorder begins once the step ends and dates from this
/// start: until then, what the step's events changed is not known.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resumed {
    /// When the read began.
    pub t: WorldTime,
    /// The step.
    pub n: u32,
}

/// The reader that ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reader {
    /// When.
    pub t: WorldTime,
    /// Which reader.
    pub reader: String,
    /// What happened to it.
    pub event: ReaderEvent,
}

/// What happened to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderEvent {
    /// It started.
    Started,
    /// It was ready.
    Ready,
    /// It exited.
    Exited,
}

/// Speech the reader that ran requested, as it asked for it: before its
/// speech dictionaries and symbol processing reword it for the synthesizer
/// (Claude, 2026-12-06). It becomes the utterances whose `of` names it, none
/// when it was dropped before the synthesizer was given it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    /// When it was requested.
    pub t: WorldTime,
    /// Its number, counted from 1 in the run.
    pub n: u32,
    /// Its text: every piece of text in it, joined by a space.
    pub text: String,
}

/// The request an utterance was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Of {
    /// The `say` of this number, and the utterance that holds its end: it
    /// was heard in full only if this was. One interrupted by more urgent
    /// speech is given again, so a request can have this twice.
    Ends(u32),
    /// The `say` of this number, an utterance before the one that ends it.
    Say(u32),
    /// None: speech with no text, which has no `say`, such as the end of
    /// NVDA's say-all.
    NoSay,
}

/// An utterance the reader that ran gave its synthesizer, with when it was
/// heard to its end: a reference synthesizer says it for as long as it took
/// from `t` to `heard` (Claude, 2026-12-06).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speech {
    /// When the synthesizer was given it.
    pub t: WorldTime,
    /// The request it was made from.
    pub of: Of,
    /// Its text: every piece of text in it, joined as given.
    pub text: String,
    /// When the synthesizer reached its end, `null` when it was cut off
    /// first.
    #[serde(deserialize_with = "required")]
    pub heard: Option<WorldTime>,
}

/// The clipboard's text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clipboard {
    /// When it changed.
    pub t: WorldTime,
    /// Its text, `"none"` when it holds none, and `"unrecorded"` for a
    /// change that another followed before the recorder read it.
    pub text: Link<String>,
}
