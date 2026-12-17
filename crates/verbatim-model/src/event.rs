//! The ids of processes, threads and windows, what Core tells the keyboard
//! hook of the window in front, and the small vocabularies of what Core is
//! told and what it does.

use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};

use crate::shell::ShellItemKind;

/// A Windows process identifier, used to name the application an outpost
/// watches and to key supervisor state. Never 0, which Windows and UI
/// Automation give for none, so what can have no process says so with an
/// `Option` or a variant of its own.
///
/// ```compile_fail,E0423
/// let none = verbatim_model::Pid(0);
/// ```
///
/// ```compile_fail,E0080
/// let none = verbatim_model::Pid::of::<0>();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Pid(NonZeroU32);

impl Pid {
    /// The process an id Windows or UI Automation gave names, `None` for
    /// 0, which names none: the one parse of a process id.
    #[must_use]
    pub const fn known(id: u32) -> Option<Self> {
        match NonZeroU32::new(id) {
            Some(id) => Some(Self(id)),
            None => None,
        }
    }

    /// The process `ID`, an id written in the code; 0 does not compile.
    #[must_use]
    pub const fn of<const ID: u32>() -> Self {
        Self(const { NonZeroU32::new(ID).expect("a process is never 0") })
    }

    /// Its id.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<u32> for Pid {
    type Error = &'static str;

    fn try_from(id: u32) -> Result<Self, Self::Error> {
        Self::known(id).ok_or("a process is never 0")
    }
}

impl From<NonZeroU32> for Pid {
    fn from(id: NonZeroU32) -> Self {
        Self(id)
    }
}

impl From<Pid> for NonZeroU32 {
    fn from(pid: Pid) -> Self {
        pid.0
    }
}

impl From<Pid> for u32 {
    fn from(pid: Pid) -> Self {
        pid.get()
    }
}

impl std::fmt::Display for Pid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A thread Windows names, never 0, which Windows gives for none: a window
/// whose owner thread it does not name is a window not found
/// (`docs/design/protocol.md`, change 16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct ThreadId(NonZeroU32);

impl ThreadId {
    /// The thread `id` names, `None` for 0.
    #[must_use]
    pub const fn new(id: u32) -> Option<Self> {
        match NonZeroU32::new(id) {
            Some(id) => Some(Self(id)),
            None => None,
        }
    }

    /// Its id.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<u32> for ThreadId {
    type Error = &'static str;

    fn try_from(id: u32) -> Result<Self, Self::Error> {
        Self::new(id).ok_or("a thread is never 0")
    }
}

impl From<NonZeroU32> for ThreadId {
    fn from(id: NonZeroU32) -> Self {
        Self(id)
    }
}

impl From<ThreadId> for u32 {
    fn from(thread: ThreadId) -> Self {
        thread.get()
    }
}

/// A native window handle, as an opaque number. Never 0, which Windows
/// gives for none, so what can have no window says so with an `Option` or a
/// variant of its own.
///
/// Window handles are the one identity that means the same thing in every
/// process, so they are how windows are compared across outposts (node ids
/// are per outpost).
///
/// ```compile_fail,E0423
/// let none = verbatim_model::WindowHandle(0);
/// ```
///
/// ```compile_fail,E0080
/// let none = verbatim_model::WindowHandle::of::<0>();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct WindowHandle(NonZeroU64);

impl WindowHandle {
    /// The window a handle Windows gave names, its bits kept whole; `None`
    /// for 0, which names none: the one parse of a window handle.
    #[must_use]
    pub const fn new(window: isize) -> Option<Self> {
        Self::numbered(u64::from_ne_bytes(window.to_ne_bytes()))
    }

    /// The window `HANDLE`, a handle written in the code; 0 does not
    /// compile.
    #[must_use]
    pub const fn of<const HANDLE: u64>() -> Self {
        Self(const { NonZeroU64::new(HANDLE).expect("a window is never 0") })
    }

    /// The window `handle`, the number [`Self::get`] gives, names; `None`
    /// for 0.
    const fn numbered(handle: u64) -> Option<Self> {
        match NonZeroU64::new(handle) {
            Some(handle) => Some(Self(handle)),
            None => None,
        }
    }

    /// Its handle's bits, as a message or a log writes them.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl TryFrom<u64> for WindowHandle {
    type Error = &'static str;

    fn try_from(handle: u64) -> Result<Self, Self::Error> {
        Self::numbered(handle).ok_or("a window is never 0")
    }
}

impl From<WindowHandle> for u64 {
    fn from(window: WindowHandle) -> Self {
        window.get()
    }
}

/// The window a handle names, as Windows names it.
impl From<WindowHandle> for isize {
    fn from(window: WindowHandle) -> Self {
        isize::from_ne_bytes(window.get().to_ne_bytes())
    }
}

/// A window that may be none, written as its handle with 0 for none: the
/// readers' messages' form of an object's window
/// ([`EventIds`](crate::objects::EventIds)).
pub(crate) mod window_or_zero {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::WindowHandle;

    #[expect(
        clippy::ref_option,
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes the field by reference"
    )]
    pub(crate) fn serialize<S: Serializer>(
        window: &Option<WindowHandle>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        window.map_or(0, WindowHandle::get).serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<WindowHandle>, D::Error> {
        u64::deserialize(deserializer).map(WindowHandle::numbered)
    }
}

/// What the keyboard hook needs to know of the foreground window, decided
/// by Core from the foreground report the focus listener sent, and
/// read by the hook from a lock-free snapshot (`books/dev/src/explanation/architecture.md`, "Standing rules without a number"). The
/// hook applies it only while `window` is still the foreground window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookForeground {
    /// The foreground window this was decided for.
    pub window: WindowHandle,
    /// Whether the hook may hold keys back for this window: not when its
    /// process has higher integrity than Verbatim's, or either cannot be
    /// read, since Windows drops a key Verbatim sends again to such a
    /// window (`books/dev/src/explanation/design/key-holding.md`, "Elevated windows").
    pub holds_keys: bool,
    /// Whether the focus has text whose caret Verbatim reads, and whether
    /// that is a terminal's, so that the hook holds its caret keys back
    /// while `holds_keys` lets it, and Enter outside a terminal
    /// (`books/dev/src/explanation/design/key-holding.md`).
    pub focus_text: FocusTextKind,
    /// The thread whose keyboard layout translates the keys typed into
    /// this window, when it is not the thread Windows names as the
    /// window's owner: a console host window's own thread
    /// (`books/dev/src/reference/crates/verbatim-input-windows.md`, "Typed text").
    pub keyboard_thread: Option<u32>,
    /// The view's desktop part: how many times Core has handled a switch
    /// away from the user's input desktop. The hook gets no release of a
    /// key down before such a switch, so when the number changes it
    /// clears its modifier record and its unsent keys, as Core drops its held
    /// keys in the same step (`books/dev/src/reference/crates/verbatim-core.md`, "The secure
    /// desktop and the lock state").
    #[serde(default)]
    pub desktop_switches: u32,
}

/// What text the focus has, as the keyboard hook holds keys for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusTextKind {
    /// None whose caret Verbatim reads: no key is held.
    #[default]
    None,
    /// A text field other than a terminal: the caret keys and Enter are
    /// held.
    Field,
    /// A terminal: the caret keys are held, and Enter, which a terminal
    /// takes as typed text, is not (NVDA's terminals announce no new
    /// line).
    Terminal,
}

impl FocusTextKind {
    /// Whether the focus has text whose caret Verbatim reads.
    #[must_use]
    pub fn has_text(self) -> bool {
        self != Self::None
    }
}

/// A toast's identity: its UIA runtime id, which Core compares with the
/// last toast's to drop a repeat, as NVDA compares the runtime id itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastId(pub crate::property::RuntimeId);

/// What kind of change a UI Automation notification reports: UIA's
/// `NotificationKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationKind {
    /// An item was added.
    ItemAdded,
    /// An item was removed.
    ItemRemoved,
    /// An action completed.
    ActionCompleted,
    /// An action was aborted.
    ActionAborted,
    /// Any other kind of notification.
    Other,
}

/// How urgently a UI Automation notification should be processed: UIA's
/// `NotificationProcessing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationProcessing {
    /// Important; process every notification of this kind.
    ImportantAll,
    /// Important; only the most recent notification of this kind matters.
    ImportantMostRecent,
    /// Process every notification of this kind.
    All,
    /// Only the most recent notification of this kind matters.
    MostRecent,
    /// Process the current notification, then only the most recent of any
    /// further ones that arrive while it is being processed.
    CurrentThenMostRecent,
}

/// What to fetch: one object-navigation step from a node to a neighbor
/// (roadmap M3). Later milestones add text ranges and subtree queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryKind {
    /// The node's parent.
    Parent,
    /// The node's next sibling in tree order.
    NextSibling,
    /// The node's previous sibling in tree order.
    PreviousSibling,
    /// The node's first child.
    FirstChild,
}

/// A progress bar's percentage, 0 to 100, kept in hundredths of a percent
/// and always in range: made only by parsing a bar's value at the boundary
/// (`docs/nvda/object-model.md`, "How a progress bar reports its value"), so what
/// receives one has nothing left to check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Percent(u16);

impl TryFrom<u16> for Percent {
    type Error = String;

    fn try_from(hundredths: u16) -> Result<Self, String> {
        if hundredths <= Self::FULL {
            Ok(Self(hundredths))
        } else {
            Err(format!("{hundredths} hundredths is past 100 percent"))
        }
    }
}

impl From<Percent> for u16 {
    fn from(percent: Percent) -> u16 {
        percent.0
    }
}

impl Percent {
    /// 100 percent, in hundredths of a percent.
    const FULL: u16 = 10_000;

    /// The percentage `fraction` is of the whole, in hundredths, held
    /// between 0 and 100; `None` for one that is not a finite number.
    fn of_fraction(fraction: f64) -> Option<Self> {
        if !fraction.is_finite() {
            return None;
        }
        let hundredths = (fraction * f64::from(Self::FULL)).round();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::as_conversions,
            reason = "clamped to 0 and 10,000 just before, so the conversion is exact"
        )]
        let hundredths = hundredths.clamp(0.0, f64::from(Self::FULL)) as u16;
        Some(Self(hundredths))
    }

    /// The percentage `value` is along the range from `minimum` to
    /// `maximum`, rounded to a whole percent, as NVDA's progress bar overlay
    /// reads a UIA bar's range value; with no range, `value` itself, as the
    /// pattern gave it, as that overlay uses it. `None` for values that are
    /// not finite numbers.
    #[must_use]
    pub fn of_range(value: f64, minimum: f64, maximum: f64) -> Option<Self> {
        #[expect(
            clippy::float_cmp,
            reason = "an exact comparison, as NVDA's overlay compares them"
        )]
        let percentage = if minimum == maximum {
            value
        } else {
            (value - minimum) / (maximum - minimum) * 100.0
        };
        Self::of_fraction(percentage.round() / 100.0)
    }

    /// The percentage a bar's text value says, as NVDA reads it: a number
    /// once any percent signs and null characters at either end are
    /// removed, held between 0 and 100. `None` for anything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let number = text
            .trim_matches(|c| c == '%' || c == '\0')
            .trim()
            .parse::<f64>()
            .ok()?;
        Self::of_fraction(number / 100.0)
    }

    /// The percentage in hundredths of a percent.
    #[must_use]
    pub fn hundredths(self) -> u32 {
        u32::from(self.0)
    }

    /// The percentage as a whole number, rounded down.
    #[must_use]
    pub fn whole(self) -> u8 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::as_conversions,
            reason = "at most 100, by the type's invariant"
        )]
        let whole = (self.0 / 100) as u8;
        whole
    }
}

/// What a gesture's script runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Script {
    /// Open the Verbatim menu.
    ShowMenu,
    /// Report the time, or the date on a quick second press.
    ReportTime,
    /// List the system tray's items, or the taskbar's on a quick second
    /// press.
    ShellList,
}

/// A window the reducer asks the GUI to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuiRequest {
    /// The Verbatim menu.
    Menu,
    /// The list of the shell surface's items.
    ShellList(ShellItemKind),
}

/// A lock key whose state Verbatim announces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LockKey {
    /// Caps Lock.
    CapsLock,
    /// Num Lock.
    NumLock,
    /// Scroll Lock.
    ScrollLock,
}

/// The name of an action an activation performed, which NVDA speaks after
/// performing it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionName {
    /// UIA's Invoke pattern, which NVDA names "invoke".
    Invoke,
    /// The application's own name for an object's default action (MSAA's
    /// default action, such as "Press"), spoken as it is.
    Named(String),
}

/// A review-cursor or object-navigation command (roadmap M3), the
/// model-level vocabulary the keyboard layer's scripts map onto so the
/// reducer never depends on input-crate types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewCommand {
    /// Report the current navigator object (spell on the second press in a
    /// streak, copy its name and value on the third).
    ReportObject,
    /// Move the navigator object to its parent.
    Parent,
    /// Move the navigator object to its next sibling.
    NextSibling,
    /// Move the navigator object to its previous sibling.
    PreviousSibling,
    /// Move the navigator object to its first child.
    FirstChild,
    /// Move the navigator object (and review cursor) back to the focus.
    ToFocus,
    /// Activate the current navigator object (invoke, toggle, or default
    /// action).
    Activate,
    /// Move the review cursor to the first line of the navigator object.
    ReviewTop,
    /// Move the review cursor to the previous line.
    ReviewPreviousLine,
    /// Report the review cursor's current line: spelled on a second press,
    /// spelled with character descriptions on a third.
    ReviewCurrentLine,
    /// Move the review cursor to the next line.
    ReviewNextLine,
    /// Move the review cursor to the previous word.
    ReviewPreviousWord,
    /// Report the review cursor's current word.
    ReviewCurrentWord,
    /// Move the review cursor to the next word.
    ReviewNextWord,
    /// Move the review cursor to the start of the current line.
    ReviewStartOfLine,
    /// Move the review cursor to the previous character.
    ReviewPreviousCharacter,
    /// Report the review cursor's current character.
    ReviewCurrentCharacter,
    /// Move the review cursor to the next character.
    ReviewNextCharacter,
    /// Move the review cursor to the end of the current line.
    ReviewEndOfLine,
    /// Move the review cursor to the last line of the navigator object.
    ReviewBottom,
    /// Move the review cursor to the previous page, where the text has
    /// pages.
    ReviewPreviousPage,
    /// Move the review cursor to the next page.
    ReviewNextPage,
    /// Move the review cursor to the first character of the selection.
    ReviewSelectionStart,
    /// Move the review cursor to the last character of the selection.
    ReviewSelectionEnd,
    /// Read from the review cursor to the end, moving it as speech goes.
    SayAllFromReview,
    /// Read from the caret to the end, moving the caret as speech goes.
    SayAllFromCaret,
    /// Mark the review cursor's position as the start of a select then copy.
    SetStartMarker,
    /// Move the review cursor to the start marker.
    MoveToStartMarker,
    /// Select from the start marker to the review cursor; on a second press,
    /// copy that text to the clipboard.
    SelectThenCopy,
    /// Toggle whether the review cursor follows the caret.
    ToggleFollowCaret,
    /// Cycle the "Speak typed characters" setting.
    ToggleTypedCharacters,
    /// Cycle the "Speak typed words" setting.
    ToggleTypedWords,
    /// Toggle "Report new output" in terminals.
    ToggleReportNewOutput,
    /// Report where the caret is on the screen.
    ReportCaretLocation,
    /// Report where the review cursor is on the screen.
    ReportReviewLocation,
    /// Report the focus object, wherever the navigator is: spell its name
    /// on the second press in a streak, with character descriptions on the
    /// third and later.
    ReportFocus,
    /// Report the status bar: in a terminal, its footer
    /// (`books/dev/src/explanation/design/terminal-model.md`, "Features and settings"); spelled
    /// on the second press in a streak, copied to the clipboard on the
    /// third.
    ReportStatusBar,
    /// Move the review cursor to the previous command mark in a terminal
    /// and speak its line (`books/dev/src/explanation/design/terminal-model.md`, "Features and
    /// settings").
    PreviousCommandMark,
    /// Move the review cursor to the next command mark in a terminal.
    NextCommandMark,
}

/// An event Verbatim indicates at once, outside the speech queue, named
/// semantically so the active theme decides how it is reported: a sound
/// played immediately on its own mixer source, words spoken, both, or
/// nothing (`books/dev/src/reference/crates/verbatim-config.md`, "Themes"). Each is an indication of the
/// catalogue's Events category (`verbatim_config::Indication::of_earcon`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Earcon {
    /// A deadline expired inside a cross-process accessibility call: the
    /// application is not responding and the reducer proceeded with stale
    /// data (`books/dev/src/explanation/architecture.md`, "Recovery", recovery ladder rung one).
    AppNotResponding,
    /// Verbatim has started.
    Start,
    /// Verbatim is exiting.
    Exit,
    /// An error was logged.
    Error,
    /// Browse mode was turned on.
    BrowseMode,
    /// Focus mode was turned on.
    FocusMode,
    /// A list of suggestions appeared for the focused field.
    SuggestionsOpened,
    /// The list of suggestions went away.
    SuggestionsClosed,
    /// A progress bar's value changed; the percentage, from 0 to 100, sets
    /// the pitch of its tone.
    Progress(u8),
}

#[cfg(test)]
mod percent_tests {
    use super::Percent;

    /// A UIA bar's range: a range of 0 to 1000 at 500 is 50 percent, and with
    /// no range the value itself stands, as NVDA's overlay reads it.
    #[test]
    fn a_ranged_value_is_made_a_percentage() {
        let of = |value, minimum, maximum| Percent::of_range(value, minimum, maximum);
        assert_eq!(of(500.0, 0.0, 1000.0), Percent::parse("50"));
        assert_eq!(of(50.0, 50.0, 50.0), Percent::parse("50"));
        assert_eq!(of(f64::NAN, 0.0, 100.0), None);
    }

    /// A value's text, within its percent signs, held between 0 and 100,
    /// and anything else refused.
    #[test]
    fn a_text_value_is_parsed_and_held_in_range() {
        assert_eq!(Percent::parse("41%").map(Percent::hundredths), Some(4100));
        assert_eq!(Percent::parse("250").map(Percent::hundredths), Some(10000));
        assert_eq!(Percent::parse("nearly"), None);
    }

    /// A value past 100 percent cannot be deserialized into one.
    #[test]
    fn a_percentage_past_100_is_refused_at_the_boundary() {
        assert!(Percent::try_from(10_001).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::{Pid, WindowHandle};

    /// A handle of 0 names no window; any other is kept whole, its bits
    /// those Windows gave.
    #[test]
    fn a_handle_of_zero_is_no_window() {
        assert_eq!(WindowHandle::new(0), None);
        assert_eq!(
            WindowHandle::new(0x1_0234),
            Some(WindowHandle::of::<0x1_0234>())
        );
        assert_eq!(
            WindowHandle::new(-1),
            Some(WindowHandle::of::<{ u64::MAX }>())
        );
        assert_eq!(isize::from(WindowHandle::of::<{ u64::MAX }>()), -1);
    }

    /// A window is written as its number, and 0 is refused when read.
    #[test]
    fn a_window_is_written_as_its_number_and_never_read_from_zero() {
        let window = WindowHandle::of::<7>();
        assert_eq!(serde_json::to_string(&window).unwrap(), "7");
        assert_eq!(serde_json::from_str::<WindowHandle>("7").unwrap(), window);
        assert!(serde_json::from_str::<WindowHandle>("0").is_err());
    }

    /// An id of 0 names no process.
    #[test]
    fn an_id_of_zero_is_no_process() {
        assert_eq!(Pid::known(0), None);
        assert_eq!(Pid::known(7), Some(Pid::of::<7>()));
    }

    /// A process is written as its number, and 0 is refused when read.
    #[test]
    fn a_process_is_written_as_its_number_and_never_read_from_zero() {
        let pid = Pid::of::<7>();
        assert_eq!(serde_json::to_string(&pid).unwrap(), "7");
        assert_eq!(serde_json::from_str::<Pid>("7").unwrap(), pid);
        assert!(serde_json::from_str::<Pid>("0").is_err());
    }
}
