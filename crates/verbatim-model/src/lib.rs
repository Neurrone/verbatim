//! Normalized accessibility model.
//!
//! Verbatim's own vocabulary — roles, states, properties, the ids objects
//! are known by, events, structured utterances, and gesture
//! identifiers — defined as a superset that every backend (UIA, MSAA/IA2,
//! later JAB) maps into. The reducer, browse mode, extensions, and all tests
//! speak this model only. This crate has no I/O dependencies by design;
//! serde derives exist so the same types travel over the Core-outpost pipe,
//! the control plane, and recordings unchanged.
//!
//! Tier: vocabulary. It has no I/O and no thread; serde derives let the same types travel over the Core and reader pipes and the control plane unchanged. Start reading at `lib.rs`'s module list; `limits`, `responder` and `core_thread` hold the rules every process shares.
//!
//! - A number a window or a process is named by is parsed once into a type that refuses 0 (`Pid::known`), and `property::Number` refuses a value that is not finite, so no later code checks either.
//! - `TraceId` has one text form, which serde writes too, so one search finds a trace in every log, message and recording.
//! - A limit a slow application is waited for by lives in `limits`, each longer than everything inside it plus a margin, with a compile-time assertion for each nesting; the readers keep no deadline of their own.
//! - A request answered in process is a `Responder`, whose drop answers "gone", so no request is lost; across processes a killed child runs no drop, so Core's request table answers.
//! - What Core and speech tell each other of synthesizers is `synth`'s, since neither's crate can hold it for the other: Core keeps no Windows or audio dependency, and speech depends on Core.
//! - A length of time a person reads is shown through `Tenths`; data keeps its microseconds.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod act;
mod calls;
pub mod class;
mod core_thread;
mod event;
mod format;
mod gesture;
mod key_seq;
mod limits;
mod names;
pub mod objects;
pub mod pids;
pub mod property;
pub mod required;
pub mod responder;
mod settings;
mod shell;
mod speech;
pub mod steps;
pub mod stroke;
pub mod synth;
mod tenths;
mod terminal;
mod text;
mod trace;
mod tree;
pub mod window;

pub use calls::{CallCounts, CallKind};
pub use core_thread::{CORE_ACTIVITY_LIMIT, CoreReading, CoreResponsiveness, CoreThread};
pub use event::{
    ActionName, Earcon, FocusTextKind, HookForeground, LiveSetting, LockKey, NotificationKind,
    NotificationProcessing, Percent, Pid, Script, ThreadId, WindowHandle,
};
pub use format::{
    Alignment, BulletStyle, Colour, Comment, Emphasis, FontSize, Format, FormatAttribute,
    FormatSet, HeadingLevel, Indents, LineStyle, Revision, TextPosition,
};
pub use gesture::{GestureId, GestureParseError, KeyPart};
pub use key_seq::KeySeq;
pub use limits::{HANDLING_DEADLINE, READER_CALL_LIMIT};
pub use settings::{
    Bounded, DEFAULT_TERMINAL_LINES, KeyboardLayout, MAX_TERMINAL_LINES, ModifierKeys,
    OutputDevice, ReaderSettings, SayAllUnit, TerminalLines, TypingEcho,
};
pub use shell::{ShellCandidate, ShellCandidates, ShellItem, ShellItemKind};
pub use speech::{
    CallerUtteranceId, LAST_SYNTH_START_LIMIT, Landmark, Message, Phrase, SYNTH_START_LIMIT,
    SegmentContent, SelectionText, ShownValue, SpeechMark, SpeechPriority, TextFormat, Utterance,
    UtteranceEnding, UtteranceId, UtteranceSegment, UtteranceSource,
};
pub use tenths::Tenths;
pub use terminal::{TerminalColourRun, TerminalText};
pub use text::{
    CaretKey, CaretMotion, Compared, EditSelection, MAX_CHUNK_BYTES, MAX_RANGE_BYTES,
    MAX_READ_AHEAD_TEXT, MAX_SELECTION_TEXT_BYTES, NewSelection, Order, SelectedText,
    SelectionChange, SelectionDifference, TextMovement, TextUnit, had_effect,
};
pub use trace::{NoTrace, Origin, ReaderGeneration, TraceId, TraceIds};
pub use tree::{Backend, CellPosition, Rect, Role, State, StateSet, TableCounts};

/// Name of the window property `verbatim-gui` stamps on Core's hidden 1x1
/// main frame: set (`SetPropW`) at the frame's creation and cleared
/// (`RemovePropW`) at shutdown. Nothing reads it: the frame, which
/// transits real focus around the Verbatim menu and the settings dialog, is
/// silenced by Core's rule for its own program's invisible windows
/// (`books/dev/src/explanation/design/focus-in-core.md`, "Verbatim's own
/// program").
pub const HIDDEN_FRAME_WINDOW_PROP: &str = "VerbatimHiddenFrame";

/// The title of `verbatim-gui`'s hidden main frame, the window a new
/// instance finds to replace a running one. Not localized, so a Verbatim
/// in any language finds one in any other.
pub const HIDDEN_FRAME_TITLE: &str = "Verbatim";
