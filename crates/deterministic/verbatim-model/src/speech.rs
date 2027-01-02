//! Structured utterances.
//!
//! The reducer composes announcements from tokens, not display text, so it
//! stays free of localization; the speech pipeline renders tokens to
//! localized words at its boundary (via `verbatim-i18n`) just before
//! dictionary and symbol processing.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};

use crate::TraceId;
use crate::format::{BulletStyle, LineStyle};
use crate::tree::{Rect, Role, State};

/// How long each synthesizer of a list has to start, all but the last, from
/// when it is tried: one not started with its saved settings by then is given
/// up for the next (Claude, 2026-12-27). `OneCore`'s longest cold starts measured took 3.8
/// seconds on a machine with every processor busy and about 5 on GitHub's
/// runners, x64 and ARM64; nearly all take under 2.
pub const SYNTH_START_LIMIT: Duration = Duration::from_secs(5);

/// How long the last synthesizer of a list has to start, from when it is
/// tried. Longer, since without it Verbatim has no speech (Claude,
/// 2026-12-23).
pub const LAST_SYNTH_START_LIMIT: Duration = Duration::from_secs(7);

/// Identifies one utterance from the moment the speech pipeline accepts it
/// until its single ending (decision D17). Unlike a [`TraceId`], which names
/// the event behind speech and can be shared by several utterances, an
/// utterance id is never reused within a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UtteranceId(pub u64);

impl fmt::Display for UtteranceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "u{}", self.0)
    }
}

impl UtteranceId {
    /// The first id the speech pipeline mints for the utterances it names
    /// itself (its own `speak` and its sounds). Every id below it is one a
    /// caller of the pipeline minted ([`CallerUtteranceId`]), so the two
    /// minters' ids never meet.
    pub const PIPELINE_FIRST: Self = Self(1 << 63);

    /// The caller's id this is, or `None` when the speech pipeline minted
    /// it itself.
    #[must_use]
    pub const fn caller(self) -> Option<CallerUtteranceId> {
        if self.0 < Self::PIPELINE_FIRST.0 {
            Some(CallerUtteranceId(self.0))
        } else {
            None
        }
    }
}

/// An utterance id a caller of the speech pipeline mints, the rewrite's
/// Core: from 1, always below [`UtteranceId::PIPELINE_FIRST`], where the
/// pipeline's own ids begin. Only [`CallerUtteranceId::FIRST`],
/// [`CallerUtteranceId::next`] and [`UtteranceId::caller`] make one, so no
/// id of the pipeline's can be named as a caller's. Reading one back from a
/// recording does not check it.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct CallerUtteranceId(u64);

impl CallerUtteranceId {
    /// A caller's first id.
    pub const FIRST: Self = Self(1);

    /// The id after this one. The last a caller has, `2^63 - 1`, is given
    /// again rather than one of the pipeline's: a run would take centuries
    /// at a million utterances a second to reach it.
    #[must_use]
    pub const fn next(self) -> Self {
        match self.0.checked_add(1) {
            Some(next) if next < UtteranceId::PIPELINE_FIRST.0 => Self(next),
            Some(_) | None => self,
        }
    }

    /// The utterance id it is.
    #[must_use]
    pub const fn id(self) -> UtteranceId {
        UtteranceId(self.0)
    }
}

impl fmt::Display for CallerUtteranceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.id().fmt(f)
    }
}

/// How an utterance ended (decision D17). Every utterance the speech
/// pipeline accepts ends exactly once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UtteranceEnding {
    /// The audio device played all of the utterance's audio. An utterance
    /// that produced no audio completes when the audio before it has played.
    Completed,
    /// The utterance was cut off or dropped before all of it was heard: by
    /// speech that interrupts, a synthesizer switch, or shutdown.
    Cancelled,
    /// Synthesis or audio output failed; the text says why.
    Failed(String),
}

/// Priority lane for an utterance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechPriority {
    /// Cancel current and queued speech, then speak.
    Interrupt,
    /// Speak after the current utterance, ahead of the queue.
    Next,
    /// Append to the queue.
    Queued,
}

/// The content of one utterance segment: a semantic span, per decision D12.
///
/// Spans stay typed all the way to the presentation stage at the end of the
/// speech pipeline, where a theme flattens them — to plain words in the
/// default theme, or (the audio themes phase) to earcons and voice changes
/// keyed by exactly these span kinds. The reducer never pre-flattens: a
/// control's label travels as [`Label`](Self::Label), never as anonymous text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SegmentContent {
    /// Literal text with no more specific meaning: typed characters, a
    /// spoken time, free-form message text.
    Text(String),
    /// A control's accessible name or label.
    Label(String),
    /// A control's current value — slider position, combo selection.
    Value(String),
    /// A control's accessible description, when it adds information beyond
    /// the label.
    Description(String),
    /// The keyboard shortcut a control advertises (an access key or
    /// accelerator), spoken after the description in NVDA's property order.
    Shortcut(String),
    /// A role, rendered to its localized spoken name.
    Role(Role),
    /// A state, rendered to its localized spoken name.
    State(State),
    /// The absence of a state that is worth announcing, rendered to its
    /// localized negative form — "not checked" for an unchecked check box.
    NegatedState(State),
    /// Position within a set — "2 of 5" — from the node's reported
    /// position-in-set and set-size details.
    Position {
        /// One-based position within the set.
        position: u32,
        /// Set size, when reported; a position can arrive without one.
        set_size: Option<u32>,
    },
    /// One-based nesting level (tree items, headings).
    Level(u32),
    /// The one-based row of a table cell, "row 3", from the node's
    /// reported row.
    Row(u32),
    /// The one-based column of a table cell, "column 2", from the node's
    /// reported column.
    Column(u32),
    /// A fixed reader message, rendered to its localized wording — the
    /// D12-conformant way for the reducer to say something that is not a
    /// property of any node (a navigation edge, for instance) without
    /// pre-flattening text.
    Message(Message),
    /// An uppercase character spoken while spelling, or while reading a
    /// single character: a theme speaks it at a raised pitch, as NVDA does
    /// (`nvda/source/speech/speech.py` 389 to 434,
    /// `_getSpellingCharAddCapNotification`).
    SpelledCapital(String),
    /// One character spoken on its own, as caret and review movement by
    /// character and spelling speak it: by its name from the character
    /// table of the segment's language when it has one ("comma",
    /// "space"), raised in pitch when it is a capital letter, and as itself
    /// otherwise.
    Character(String),
    /// A key of a keyboard shortcut that is one character: said as
    /// [`Character`](Self::Character) is, but never told of as a capital
    /// (`nvda/source/speech/shortcutKeys.py` 86 to 105, `_getKeySpeech`).
    ShortcutKey(char),
    /// One character's description from the character table of the
    /// segment's language ("Alpha" for a), spoken when the current
    /// character is asked for twice or a word is spelled with
    /// descriptions; a character with no description is spoken as
    /// [`Character`](Self::Character) is.
    CharacterDescription(String),
    /// The description of a character that was just spoken as
    /// [`Character`](Self::Character), after a pause, for NVDA's "Delayed
    /// descriptions for characters on cursor movement"
    /// (`nvda/source/speech/speech.py` 558 to 594,
    /// `getSingleCharDescription`). It is an utterance of its own, and a
    /// character with no description has neither the pause nor the utterance.
    DelayedDescription(String),
    /// A reader message with values in it, rendered to its localized
    /// wording ("selected hello").
    Phrase(Phrase),
    /// A change of formatting at this point of text being read: a spelling
    /// or grammar error starting or ending, or a font or color. How
    /// it is reported, if at all, is the theme's indication for it
    /// (`verbatim_themes::Indication`).
    Format(TextFormat),
}

impl SegmentContent {
    /// The text it holds, as it was given; none for content that the
    /// presentation stage words by itself.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text)
            | Self::Label(text)
            | Self::Value(text)
            | Self::Description(text)
            | Self::Shortcut(text)
            | Self::SpelledCapital(text)
            | Self::Character(text)
            | Self::CharacterDescription(text)
            | Self::DelayedDescription(text) => Some(text),
            Self::Role(_)
            | Self::State(_)
            | Self::NegatedState(_)
            | Self::Position { .. }
            | Self::Level(_)
            | Self::Row(_)
            | Self::Column(_)
            | Self::Message(_)
            | Self::ShortcutKey(_)
            | Self::Phrase(_)
            | Self::Format(_) => None,
        }
    }

    /// Whether it is said as words, as all is but one character said on its
    /// own, by its name, its description or as itself.
    #[must_use]
    pub const fn is_words(&self) -> bool {
        match self {
            Self::SpelledCapital(_)
            | Self::Character(_)
            | Self::CharacterDescription(_)
            | Self::ShortcutKey(_) => false,
            Self::Text(_)
            | Self::Label(_)
            | Self::Value(_)
            | Self::Description(_)
            | Self::Shortcut(_)
            | Self::Role(_)
            | Self::State(_)
            | Self::NegatedState(_)
            | Self::Position { .. }
            | Self::Level(_)
            | Self::Row(_)
            | Self::Column(_)
            | Self::Message(_)
            | Self::DelayedDescription(_)
            | Self::Phrase(_)
            | Self::Format(_) => true,
        }
    }
}

/// A formatting fact at a point in text, named by
/// [`SegmentContent::Format`]. Formatting is reported as it changes, as
/// NVDA does: "spelling error" where an error starts and "out of spelling
/// error" where it ends (`nvda/source/speech/speech.py` 2620 to 3120,
/// `getFormatFieldSpeech`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextFormat {
    /// A spelling error starts here.
    SpellingError,
    /// A spelling error ends here.
    NotSpellingError,
    /// A grammar error starts here.
    GrammarError,
    /// A grammar error ends here.
    NotGrammarError,
    /// The text from here is in this font.
    FontName(String),
    /// The text from here is this size, as the application words it.
    FontSize(String),
    /// The text from here is this color, as the application words it.
    Color(String),
    /// Bold text starts here.
    Bold,
    /// Bold text ends here.
    NotBold,
    /// Italic text starts here.
    Italic,
    /// Italic text ends here.
    NotItalic,
    /// Underlined text starts here.
    Underline,
    /// Underlined text ends here.
    NotUnderline,
    /// The text from here has this background color, as the application
    /// words it: "light grey background".
    BackgroundColor(String),
    /// The text from here has this background color, following a change of
    /// its color in the same place: "on light grey", completing "dark red".
    OnBackgroundColor(String),
    /// The text from here is underlined this way, or, with
    /// [`LineStyle::None`], no longer underlined.
    UnderlineStyle(LineStyle),
    /// The text from here is struck through this way, or, with
    /// [`LineStyle::None`], no longer struck through.
    Strikethrough(LineStyle),
    /// The line is a list item with this bullet.
    Bullet(BulletStyle),
    /// A link starts here.
    Link,
    /// A link ends here.
    NotLink,
}

/// A mark Core places in an utterance ([`Piece::Mark`]), by its
/// number there; the speech pipeline reports it back when playback reaches
/// it, as the same type. Core numbers an utterance's marks in order, from
/// [`SpeechMark::FIRST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SpeechMark(pub u32);

impl SpeechMark {
    /// An utterance's first mark.
    pub const FIRST: Self = Self(0);

    /// The mark after this one. The last, `u32::MAX`, is given again: an
    /// utterance with that many marks does not fit in memory.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Text named in a selection announcement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionText {
    /// Text, spoken as it is.
    Text(String),
    /// A single character, spoken by its name as
    /// [`SegmentContent::Character`] is.
    Character(String),
    /// Too much text to speak (512 characters or more, as NVDA counts):
    /// spoken as the number of characters.
    Characters(u32),
}

/// Hands to the macro `$then` the phrases that are a text of `verbatim-i18n` with their
/// plain values in it, each with that text. A row does not compile without its text, nor,
/// where it has values, if the text's variables are not their names here. A row with no
/// values whose text has a variable fails a test of `verbatim-i18n`.
#[macro_export]
macro_rules! worded_phrases {
    ($then:ident) => {
        $then! {
            /// A text position's place on the screen: NVDA's "Positioned at 10,
            /// 20".
            Positioned {
                /// Screen x, in pixels.
                x: i32,
                /// Screen y, in pixels.
                y: i32,
            } "phrase-positioned",
            /// Terminal output was skipped, but how many lines is not known (the
            /// scrollback overflowed past what the reader could track): "skipped
            /// lines". Marked like [`Phrase::SkippedLines`].
            SkippedUncountedLines "phrase-skipped-uncounted-lines",
            /// The built-in module of this name was refused as Verbatim started:
            /// "Built-in module Excel failed to load", for NVDA's "Error in appModule
            /// excel" as it meets the program.
            BuiltInModuleFailed(module: String) "built-in-module-failed",
            /// The folder of the built-in modules could not be read as Verbatim
            /// started: "Built-in modules failed to load". NVDA has none.
            BuiltInModulesFailed "built-in-modules-failed",
            /// The rules of extensions were read again and none changed: "Reloaded".
            /// NVDA has none for a reload.
            RulesReloaded "rules-reloaded",
            /// The module of this name was read again, or is gone: "Reloaded Excel".
            ModuleReloaded(module: String) "module-reloaded",
            /// A module's file was refused as it was read again, so its version before
            /// goes on: "Reload of Excel failed: " and the reason.
            ModuleReloadFailed {
                /// The module.
                module: String,
                /// The first line of the first reason.
                reason: String,
            } "module-reload-failed",
            /// The modules could not be read again: "Reload failed: " and the reason.
            ReloadFailed(reason: String) "reload-failed",
        }
    };
}

/// Makes [`Phrase`] of `worded_phrases!`'s list and of those whose words
/// `verbatim-i18n` chooses by what they hold.
macro_rules! phrases {
    ($(
        $(#[$doc:meta])*
        $phrase:ident
        $(($($value:ident: $of:ty),+))?
        $({$($(#[$field_doc:meta])* $field:ident: $field_of:ty,)+})?
        $text:literal,
    )+) => {
        /// A reader message with values in it, named by
        /// [`SegmentContent::Phrase`] and worded at the presentation stage, like
        /// [`Message`]. Wording matches NVDA's.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Phrase {
            /// A table's row and column counts, for Report Current Object:
            /// NVDA's "with 3 rows and 2 columns" (`speech.py`, `_rowAndColumnCountText`);
            /// a count that is 0 is not said, at least one is not 0.
            TableCounts {
                /// How many rows.
                rows: u32,
                /// How many columns.
                columns: u32,
            },
            /// Text became selected: NVDA's "hello selected".
            Selected(SelectionText),
            /// Text stopped being selected: NVDA's "hello unselected".
            Unselected(SelectionText),
            /// The selection that replaced one the text changed under: NVDA's
            /// "hello selected instead".
            SelectedInstead(SelectionText),
            /// Text an object already had selected when it was announced: NVDA's
            /// "selected hello", the word first as a warning that typing would
            /// replace it.
            Preselected(SelectionText),
            /// A place in text measured by character offsets: NVDA's "93%, at
            /// 608, 516", the offset as a percentage of the text's length, then
            /// the screen position when there is one.
            OffsetPositioned {
                /// The place's offset from the text's start.
                offset: u32,
                /// The text's length.
                length: u32,
                /// Screen x and y, in pixels.
                point: Option<(i32, i32)>,
            },
            /// The "Speak typed characters" setting's new value, after its toggle.
            SpeakTypedCharacters(crate::TypingEcho),
            /// The "Speak typed words" setting's new value, after its toggle.
            SpeakTypedWords(crate::TypingEcho),
            /// A terminal's output was too much to read, and this many lines of it
            /// were skipped: "skipped 120 lines". A theme can also mark it with a
            /// sound (`verbatim_themes::Indication::SkippedLines`).
            SkippedLines(u32),
            /// Terminal output was skipped past what the terminal's history keeps,
            /// so how many lines is known only to be more than this many: "skipped
            /// more than 9001 lines". Marked like [`Phrase::SkippedLines`].
            SkippedMoreThanLines(u32),
            /// Terminal output was skipped after a read that lost track of it, its
            /// count taken from text, so it may be off by a little: "skipped about
            /// 1941 lines". Marked like [`Phrase::SkippedLines`].
            SkippedAboutLines(u32),
            /// The number of items a tree view item holds, said once it has been
            /// expanded: NVDA's "1 item" and "52 items".
            Items(u32),
            /// The value of a property said plainly, in the words that its line of
            /// [`said_plainly!`](crate::said_plainly) names: its text, or its digits.
            Property(crate::property::Plain, String),
            /// A lock key's new state: NVDA's "caps lock on".
            LockKeyState {
                /// Which key.
                key: crate::LockKey,
                /// Whether it is now on.
                on: bool,
            },
            /// Text copied to the clipboard: NVDA's "Copied to clipboard: hello",
            /// or the number of characters for 1,024 or more.
            CopiedToClipboard(String),
            /// Verbatim started with another synthesizer than the one chosen: "eSpeak
            /// NG could not be started. Using Windows `OneCore` voices.". NVDA has
            /// none.
            SynthesizerNotStarted {
                /// The chosen one, which Verbatim may not have.
                chosen: crate::synth::SynthId,
                /// The one that speaks.
                used: crate::synth::SynthId,
            },
            /// One of the running synthesizer's settings with its value, as the
            /// commands of the synthesizer settings ring say it: NVDA's "Rate 55".
            SynthSetting {
                /// Which setting.
                id: crate::synth::SettingId,
                /// Its value.
                value: ShownValue,
            },
            $(
                $(#[$doc])*
                $phrase
                $(($($of),+))?
                $({$($(#[$field_doc])* $field: $field_of,)+})?,
            )+
        }
    };
}

worded_phrases!(phrases);

/// The value of a synthesizer's setting, as it is said: NVDA's
/// `_getReportValue` (`synthSettingsRing.py`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShownValue {
    /// A number.
    Number(i32),
    /// The display name of one of a list, such as a voice's.
    Named(String),
    /// On or off.
    Switch(bool),
}

/// The kinds of landmark a page has, NVDA's `aria.landmarkRoles` (`aria.py` 76
/// to 91).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Landmark {
    /// `banner`.
    Banner,
    /// `complementary`.
    Complementary,
    /// `contentinfo`.
    ContentInfo,
    /// `main`.
    Main,
    /// `navigation`.
    Navigation,
    /// `search`.
    Search,
    /// `form`.
    Form,
}

impl Landmark {
    /// The landmark an ARIA role makes, none for a role that makes none.
    #[must_use]
    pub fn of_aria_role(role: &str) -> Option<Self> {
        Some(match role {
            "banner" => Self::Banner,
            "complementary" => Self::Complementary,
            "contentinfo" => Self::ContentInfo,
            "main" => Self::Main,
            "navigation" => Self::Navigation,
            "search" => Self::Search,
            "form" => Self::Form,
            _ => return None,
        })
    }
}

/// Hands to the macro `$then` the fixed messages, each with the text of `verbatim-i18n`
/// that words it. A row does not compile without its text, and one whose text has a
/// variable fails a test of `verbatim-i18n`.
#[macro_export]
macro_rules! fixed_messages {
    ($then:ident) => {
        $then! {
            /// Object navigation found no next sibling — NVDA's "No next".
            NoNextObject "message-no-next-object",
            /// Object navigation found no previous sibling — NVDA's "No previous".
            NoPreviousObject "message-no-previous-object",
            /// Object navigation found no parent — NVDA's "No containing object".
            NoContainingObject "message-no-containing-object",
            /// Object navigation found no children — NVDA's "No objects inside".
            NoObjectsInside "message-no-objects-inside",
            /// NVDA's "Simple review mode on", from the command that turns it on.
            SimpleReviewModeOn "message-simple-review-mode-on",
            /// The same, off.
            SimpleReviewModeOff "message-simple-review-mode-off",
            /// NVDA's "focus moves navigator object on", from the command that turns it on.
            FocusMovesNavigatorOn "message-focus-moves-navigator-on",
            /// The same, off.
            FocusMovesNavigatorOff "message-focus-moves-navigator-off",
            /// The name of the desktop window, where a dead element's Parent lands
            /// — NVDA's "Desktop".
            Desktop "message-desktop",
            /// The review cursor is on the first line or word — NVDA's "Top".
            Top "message-top",
            /// The review cursor is on the last line or word — NVDA's "Bottom".
            Bottom "message-bottom",
            /// The review cursor is on the first character of the line — "Left".
            Left "message-left",
            /// The review cursor is on the last character of the line — "Right".
            Right "message-right",
            /// The unit under the review cursor is empty — NVDA's "blank".
            Blank "message-blank",
            /// The navigator returns to the focus — NVDA's "Move to focus".
            MoveToFocus "message-move-to-focus",
            /// A navigator command with no navigator — "No navigator object".
            NoNavigatorObject "message-no-navigator-object",
            /// Reporting the focus with nothing focused — NVDA's "No focus".
            NoFocus "message-no-focus",
            /// The navigator object was activated — NVDA's "Activate".
            Activate "message-activate",
            /// Nothing could be activated — NVDA's "No action".
            NoAction "message-no-action",
            /// UIA's Invoke pattern was performed — NVDA's "invoke".
            Invoke "message-invoke",
            /// A space, spelled — NVDA's symbol name "space".
            Space "message-space",
            /// The select-then-copy start marker was set — NVDA's "Start marked".
            StartMarked "message-start-marked",
            /// Select then copy with no start marker, or with the start marker in
            /// another object — NVDA's "No start marker set".
            NoStartMarker "message-no-start-marker",
            /// Select then copy pressed once again after a first press whose range
            /// is not yet copied — NVDA's "Press twice to copy or reset the start
            /// marker".
            PressTwiceToCopy "message-press-twice-to-copy",
            /// The review cursor now follows the caret — NVDA's "caret moves review
            /// cursor on".
            CaretMovesReview "message-caret-moves-review",
            /// The review cursor no longer follows the caret — NVDA's "caret moves
            /// review cursor off".
            CaretDoesNotMoveReview "message-caret-does-not-move-review",
            /// The text cannot do what was asked (no page unit, no selection, no
            /// screen position) — NVDA's "Not supported in this document".
            NotSupported "message-not-supported",
            /// Select then copy's first press could not select the text, which a
            /// second press still copies — NVDA's "Can't select text, press twice
            /// to copy".
            CannotSelect "message-cannot-select",
            /// A command that needs a caret found none — NVDA's "No caret".
            NoCaret "message-no-caret",
            /// The input desktop changed to one that is not the user's, such as
            /// the secure desktop — NVDA's "Secure Desktop".
            SecureDesktop "message-secure-desktop",
            /// New terminal output is spoken again, after Verbatim+5 — "report new
            /// output on" (NVDA's toggle on the same key says "report dynamic
            /// content changes on").
            ReportNewOutputOn "message-report-new-output-on",
            /// New terminal output is no longer spoken, after Verbatim+5 — "report
            /// new output off".
            ReportNewOutputOff "message-report-new-output-off",
            /// A terminal line longer than all the output Core keeps waiting was
            /// cut, and the rest of it is not spoken — "line cut".
            TerminalLineCut "message-terminal-line-cut",
            /// The selection went when the text changed under it — NVDA's
            /// "selection removed".
            SelectionRemoved "message-selection-removed",
            /// A copy to the clipboard failed — NVDA's "Unable to copy".
            UnableToCopy "clipboard-copy-failed",
            /// "Report status bar" in a terminal whose screen shows no text — "no
            /// status bar information".
            NoStatusBarInformation "message-no-status-bar-information",
            /// "Report status bar" outside a terminal Core reads — NVDA's "No
            /// status line found". Provisional until the review phase reads
            /// every application's status bar.
            NoStatusLineFound "message-no-status-line-found",
            /// A command of the synthesizer settings ring found no setting: NVDA's
            /// "No settings".
            NoSettings "message-no-settings",
            /// NVDA's "delayed character descriptions on", from the command that turns
            /// them on.
            DelayedCharacterDescriptionsOn "message-delayed-character-descriptions-on",
            /// The same, off.
            DelayedCharacterDescriptionsOff "message-delayed-character-descriptions-off",
            /// The command that saves the settings wrote their file: NVDA's
            /// "Configuration saved".
            ConfigurationSaved "message-configuration-saved",
            /// The settings dialog or Exit was refused while a modal message box
            /// is up — NVDA's "Action unavailable while a dialog requires a
            /// response".
            DialogRequiresResponse "message-dialog-requires-response",
            /// Core records at the `detailed` level, from its start or since asked: "Recording
            /// enabled". NVDA has none.
            RecordingEnabled "recording-enabled",
            /// The same at the `video` level: "Recording with
            /// screen and audio capture enabled".
            RecordingVideoEnabled "recording-video-enabled",
            /// The same where the video was asked and did not start
            /// or has stopped: "Screen and audio capture failed; recording without
            /// video".
            RecordingVideoFailed "recording-video-failed",
            /// A recording that was asked for could not start: "Recording
            /// failed to start".
            RecordingFailed "recording-failed",
            /// A recording ended early, with nobody asking: "Recording stopped".
            RecordingStopped "recording-stopped",
            /// A recording that was asked to stop, by a client or a quit, is being saved:
            /// "Saving recording".
            RecordingSaving "recording-saving",
            /// A recording that stopped is saved, whole: "Recording saved".
            RecordingSaved "recording-saved",
            /// It is saved and lacks something: "Recording saved, but part of it is missing".
            RecordingPartlySaved "recording-partly-saved",
            /// It is not saved: "Recording could not be saved".
            RecordingNotSaved "recording-not-saved",
            /// A quit waits for it no longer: "The recording is still being saved".
            RecordingStillSaving "recording-still-saving",
        }
    };
}

/// Makes [`Message`] of `fixed_messages!`'s list.
macro_rules! messages {
    ($($(#[$doc:meta])* $message:ident $text:literal,)+) => {
        /// A fixed reader message a [`SegmentContent::Message`] segment names.
        /// Localization happens at the presentation stage, like every other span.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Message {
            /// What kind of landmark an object is, said before its role, as in NVDA's
            /// "navigation landmark".
            Landmark(Landmark),
            $($(#[$doc])* $message,)+
        }
    };
}

fixed_messages!(messages);

/// What a segment is: a mark, which only who keeps its job makes, or something said.
/// It is written as what it holds, with no name of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ReadPiece")]
pub enum Piece {
    /// A point in the utterance to report when playback reaches it, which
    /// say-all moves its position by, as NVDA's say-all moves the caret
    /// when a line's callback is reached (`nvda/source/speech/sayAll.py`
    /// 330 to 336 and 372 to 376, `_TextReader.nextLine` and `lineReached`).
    /// Says nothing.
    Mark(SpeechMark),
    /// Something said.
    #[serde(untagged)]
    Said(SegmentContent),
}

/// A [`Piece`] as it is read: what is no mark keeps the error that names its unknown kind,
/// which serde drops where no variant matches.
#[derive(Deserialize)]
enum ReadPiece {
    Mark(SpeechMark),
    #[serde(untagged, deserialize_with = "said_or_why_not")]
    Said(Result<SegmentContent, String>),
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "serde calls it, and says what it returns"
)]
fn said_or_why_not<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<Result<SegmentContent, String>, D::Error> {
    Ok(SegmentContent::deserialize(from).map_err(|error| error.to_string()))
}

impl TryFrom<ReadPiece> for Piece {
    type Error = String;

    fn try_from(read: ReadPiece) -> Result<Self, String> {
        match read {
            ReadPiece::Mark(mark) => Ok(Self::Mark(mark)),
            ReadPiece::Said(content) => content.map(Self::Said),
        }
    }
}

impl From<SpeechMark> for Piece {
    fn from(mark: SpeechMark) -> Self {
        Self::Mark(mark)
    }
}

impl From<SegmentContent> for Piece {
    fn from(content: SegmentContent) -> Self {
        Self::Said(content)
    }
}

/// One segment of an utterance, with an optional language override.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UtteranceSegment {
    /// What to speak, or a mark.
    pub content: Piece,
    /// BCP 47 language tag for this segment, when it differs from the
    /// utterance default; utterances are multilingual end-to-end.
    pub language: Option<String>,
}

impl UtteranceSegment {
    /// A segment in the utterance's default language.
    #[must_use]
    pub fn new(content: impl Into<Piece>) -> Self {
        Self {
            content: content.into(),
            language: None,
        }
    }

    /// A literal-text segment in the utterance's default language.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::new(SegmentContent::Text(text.into()))
    }

    /// A label segment in the utterance's default language.
    #[must_use]
    pub fn label(text: impl Into<String>) -> Self {
        Self::new(SegmentContent::Label(text.into()))
    }

    /// A value segment in the utterance's default language.
    #[must_use]
    pub fn value(text: impl Into<String>) -> Self {
        Self::new(SegmentContent::Value(text.into()))
    }
}

/// The node an utterance describes, carried alongside its segments.
///
/// This exists for presentation themes (decision D12): an earcon theme keys
/// sounds off the source node's role, and a positional-audio theme (the
/// positional sound phase, in the audio-themes add-on tradition) pans them by
/// its screen rectangle. Core-originated speech with no source node — the
/// startup announcement, the spoken time — carries none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UtteranceSource {
    /// The described node's role.
    pub role: Role,
    /// Its bounding rectangle in screen coordinates, when reported.
    pub rect: Option<Rect>,
}

/// A structured utterance flowing from the reducer into the speech pipeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Utterance {
    /// The trace this speech belongs to, for end-to-end latency timelines.
    pub trace_id: TraceId,
    /// Priority lane.
    pub priority: SpeechPriority,
    /// Segments, spoken in order.
    pub segments: Vec<UtteranceSegment>,
    /// The node this utterance describes, when there is one, for
    /// presentation themes.
    pub source: Option<UtteranceSource>,
    /// Whether say-all is reading this utterance, so the theme's "play
    /// sounds during say all" setting decides whether its indications play
    /// their sounds or are spoken instead. `false` for every other utterance.
    pub say_all: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A caller's ids stay below the pipeline's first, its last given
    /// again rather than crossing; the pipeline's first is no caller's.
    #[test]
    fn a_callers_utterance_ids_never_reach_the_pipelines() {
        let last = UtteranceId(UtteranceId::PIPELINE_FIRST.0 - 1)
            .caller()
            .expect("the id below the pipeline's first is a caller's");
        assert_eq!(last.next(), last);
        assert_eq!(UtteranceId::PIPELINE_FIRST.caller(), None);
        assert_eq!(CallerUtteranceId::FIRST.id(), UtteranceId(1));
        assert_eq!(CallerUtteranceId::FIRST.next().id(), UtteranceId(2));
    }

    /// A mark and what is said are written side by side, neither under a name of
    /// [`Piece`]'s, and each is read back as itself.
    #[test]
    fn a_piece_is_written_as_what_it_holds() {
        for (piece, written) in [
            (Piece::from(SpeechMark(4)), r#"{"Mark":4}"#),
            (SegmentContent::Level(2).into(), r#"{"Level":2}"#),
        ] {
            assert_eq!(serde_json::to_string(&piece).unwrap(), written);
            assert_eq!(serde_json::from_str::<Piece>(written).unwrap(), piece);
        }
    }

    /// A kind of segment this version lacks is named by the error.
    #[test]
    fn an_unknown_kind_of_piece_is_named() {
        let error = serde_json::from_str::<Piece>(r#"{"Smell":4}"#).unwrap_err();
        assert!(
            error.to_string().starts_with("unknown variant `Smell`"),
            "{error}"
        );
    }
}
