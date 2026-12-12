//! The old reducer's inputs and effects: what reaches the old Core
//! ([`Arrival`], [`Input`]), what it asks of its shell ([`Effect`]), and
//! the events it reports to the control plane ([`Observed`]).

use serde::{Deserialize, Serialize};

use crate::request::{QueueEffect, QueueInput};
use crate::{
    Backend, Earcon, GuiRequest, KeySeq, LockKey, NormalizedEvent, Pid, ReaderSettings, SpeechMark,
    TraceId, Utterance, WindowFacts,
};

/// One input to the reducer with when it arrived: the one time Core takes
/// for everything it does while handling the input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrival {
    /// When the input was made, in microseconds on the run's shared clock:
    /// stamped where the input is made, by the thread that observed it or
    /// by the shell for its own inputs.
    pub at_us: u64,
    /// The input.
    pub input: Input,
}

/// One input to the reducer. Strictly accessibility-shaped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    /// A lock key reached the operating system, at its [`Arrival`]'s time,
    /// stamped when the hook saw it: its new state is announced 30 ms
    /// later, once Windows has changed it: the shell reads the key's state
    /// at the due time Core's state gives, then enters
    /// [`Input::LockKeyToggled`].
    ToggleKeyPressed {
        /// Trace ID minted when the key was observed.
        trace_id: TraceId,
        /// Which key.
        toggle: LockKey,
    },
    /// An input to the event queue (ADR 0003), with the trace it runs
    /// under; its time is its [`Arrival`]'s.
    Queue {
        /// The trace minted where it was observed, or by the shell for
        /// its own inputs.
        trace_id: TraceId,
        /// The input.
        input: QueueInput,
    },
    /// Periodic timer tick, for time-based policies. Unused by M1 logic but
    /// part of the frozen vocabulary so adding policies is not a breaking
    /// change.
    Tick,
    /// The reader settings, at startup and whenever the user changes them.
    Settings(ReaderSettings),
    /// The details the active theme reports ([`crate::ReportedDetails`]),
    /// at startup and whenever the theme in use changes: Core chooses each
    /// read's details from them.
    Reported(crate::ReportedDetails),
    /// An utterance the reducer placed index marks in was cut off before
    /// playback reached all of them (a key, an interrupting utterance, the
    /// focus moving on, a synthesizer switch). Reported by the speech
    /// pipeline for every such utterance, however it was cut, so nothing
    /// the reducer waits on is lost by a cut: what waited on it stops.
    UtteranceCancelled {
        /// The marks the utterance carried, in order; those playback had
        /// already reached were reported as
        /// [`QueueInput::MarkReached`](QueueInput::MarkReached) first.
        marks: Vec<SpeechMark>,
    },
    /// An utterance the reducer placed index marks in failed in synthesis
    /// or audio output before playback reached all of them. It counts as
    /// heard: what waited on its marks carries on past it, as NVDA's speech
    /// manager does when a later index arrives (Dickson, 2026-10-24).
    UtteranceFailed {
        /// The marks the utterance carried, in order; those playback had
        /// already reached were reported as
        /// [`QueueInput::MarkReached`](QueueInput::MarkReached) first.
        marks: Vec<SpeechMark>,
    },
    /// Verbatim has started: its speech pipeline is up and the keyboard
    /// hook installed.
    Started,
    /// Verbatim is exiting, its GUI loop ended; `replaced` when a new
    /// instance is replacing it.
    Exiting {
        /// Whether a new instance is replacing this one.
        replaced: bool,
    },
    /// An error was logged, on any thread.
    ErrorLogged,
    /// A lock key's state changed: read once the key had reached Windows
    /// and Windows had changed it.
    LockKeyToggled {
        /// Trace ID minted when the state was read.
        trace_id: TraceId,
        /// Which key.
        key: LockKey,
        /// Whether it is now on.
        on: bool,
    },
    /// The report-time gesture was pressed: the current time and date, as
    /// the operating system formats them for the user's locale, read as
    /// the gesture arrived; `None` for one that could not be formatted.
    ClockRead {
        /// Trace ID minted when the key was observed.
        trace_id: TraceId,
        /// How many times the gesture was pressed in quick succession, zero
        /// for the first press.
        repeat: u8,
        /// The gesture's key number, which the time's speech carries.
        key: KeySeq,
        /// The time, without seconds.
        time: Option<String>,
        /// The long date.
        date: Option<String>,
    },
    /// A copy to the clipboard the reducer asked for
    /// ([`Effect::CopyToClipboard`]) was made, or failed.
    ClipboardCopied {
        /// Trace ID of the input that asked for the copy.
        trace_id: TraceId,
        /// The text copied.
        text: String,
        /// Whether the clipboard holds the text, as read back.
        copied: bool,
    },
    /// The shell item list dialog's chosen item was gone when it would have
    /// been clicked.
    ShellItemGone {
        /// Trace ID minted when the dialog found it gone.
        trace_id: TraceId,
        /// The item's name, as the list showed it.
        name: String,
    },
    /// The shell item list dialog's chosen item was there when it would
    /// have been clicked, but with no rectangle or an empty one, so it was
    /// not clicked.
    ShellItemUnclickable {
        /// Trace ID minted when the dialog found it unclickable.
        trace_id: TraceId,
        /// The item's name, as the list showed it.
        name: String,
    },
    /// The shell item list dialog's chosen item was not clicked because the
    /// request for where it is failed: the outpost timed out, ended or
    /// dropped it.
    ShellItemClickFailed {
        /// Trace ID minted when the dialog had the failure.
        trace_id: TraceId,
        /// The item's name, as the list showed it.
        name: String,
    },
    /// The settings dialog or Exit was asked for from the GUI while a
    /// modal message box is up, and refused.
    BlockedByMessageBox {
        /// Trace ID minted when the GUI refused it.
        trace_id: TraceId,
    },
    /// The settings dialog's theme page previews an indication spoken: a
    /// sample, in the theme's words.
    PreviewSpeech {
        /// Trace ID minted when the preview was asked for.
        trace_id: TraceId,
        /// The sample.
        segments: Vec<crate::UtteranceSegment>,
    },
    /// The settings dialog's theme page previews an event, as the theme
    /// reports it.
    PreviewEarcon(Earcon),
    /// The quiet-period timer of the focused terminal's reading rules came
    /// due, at the due time Core's state gives, which the shell reads after
    /// each step: the rules are given the keys that reached the program by
    /// `at_ms`, then the timer.
    TerminalTimer {
        /// Trace ID minted when the shell found it due.
        trace_id: TraceId,
        /// When it came due, in milliseconds on the clock every process of
        /// a run shares.
        at_ms: u64,
    },
}

impl Input {
    /// The trace the input carries, for the inputs that carry one: the
    /// trace the shell executes the input's effects under.
    #[must_use]
    pub fn trace_id(&self) -> Option<TraceId> {
        match self {
            Self::ToggleKeyPressed { trace_id, .. }
            | Self::LockKeyToggled { trace_id, .. }
            | Self::ClockRead { trace_id, .. }
            | Self::ClipboardCopied { trace_id, .. }
            | Self::ShellItemGone { trace_id, .. }
            | Self::ShellItemUnclickable { trace_id, .. }
            | Self::ShellItemClickFailed { trace_id, .. }
            | Self::BlockedByMessageBox { trace_id }
            | Self::PreviewSpeech { trace_id, .. }
            | Self::Queue { trace_id, .. } => Some(*trace_id),
            Self::Tick
            | Self::Settings(_)
            | Self::Reported(_)
            | Self::UtteranceCancelled { .. }
            | Self::UtteranceFailed { .. }
            | Self::Started
            | Self::Exiting { .. }
            | Self::ErrorLogged
            | Self::PreviewEarcon(_)
            | Self::TerminalTimer { .. } => None,
        }
    }
}

/// One effect emitted by the reducer and executed by the imperative shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    /// Queue an utterance in the speech pipeline, with the number of the
    /// key that caused it, if one did: the event queue stamps its entries'
    /// speech with their fences, and the clock's and a terminal's pumped
    /// output carry the number their key gave them.
    Speak(Utterance, Option<KeySeq>),
    /// Cancel current and queued speech.
    StopSpeech,
    /// What Core's event queue asks of the shell.
    Queue(QueueEffect),
    /// The focus has changed: stop focus speech being spoken that is no
    /// longer valid ([`crate::FocusValidity`]), and judge waiting focus
    /// speech against this focus when its turn comes.
    DropExpiredSpeech(crate::FocusNow),
    /// Indicate an event at once, as the active theme reports it: a sound
    /// on its own mixer source, words, both, or nothing.
    PlayEarcon(Earcon),
    /// Copy text to the system clipboard through the shell's shared
    /// clipboard helper, whose result comes back as
    /// [`Input::ClipboardCopied`], which the reducer confirms in speech.
    /// The reducer stays pure — it never touches the clipboard itself — so
    /// the report-object triple-press emits this rather than doing the copy.
    CopyToClipboard(String),
    /// Keep the display on (true) while say-all reads, or let it turn off
    /// again (false), NVDA's "Prevent display from turning off during say
    /// all". Every true is followed by a false when say-all ends.
    KeepDisplayOn(bool),
    /// The reducer changed a reader setting itself, by a toggle key; the
    /// shell saves the new settings.
    SettingsChanged(ReaderSettings),
    /// The effect on behalf of the key with this trace ID, whatever input
    /// caused it: a key that waited behind a held key is handled while the
    /// reducer handles the held key's read (the read before a held key, or
    /// a later key's own effects), and its requests and speech must carry
    /// its own key's trace, so that its answers and speech are that key's.
    ForKey(TraceId, Box<Effect>),
    /// Read the time and date, for the report-time gesture: the shell
    /// enters [`Input::ClockRead`] with the trace it executed this under.
    ReadClock {
        /// The gesture's repeat count, handed back on the input.
        repeat: u8,
        /// The gesture's key number, handed back on the input.
        key: KeySeq,
    },
    /// Show a window of the GUI.
    Show(GuiRequest),
    /// An event Core took, for the control plane's event stream, which
    /// carries it as version 4 of the control protocol did: the shell
    /// fans it out to the connections subscribed to events, and does
    /// nothing else with it.
    Observed(Box<Observed>),
}

/// An event Core took ([`Effect::Observed`]), as the control plane's event
/// stream carries it: the event, under the trace of the input that caused
/// it, the process it is of, the backend that read it, and its window's
/// facts when Core has them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observed {
    /// The trace of the input that caused it.
    pub trace_id: TraceId,
    /// The process it is of.
    pub source: Pid,
    /// The backend that read it.
    pub backend: Backend,
    /// Its window's facts, when Core has them.
    pub window: Option<WindowFacts>,
    /// The event.
    pub event: NormalizedEvent,
}

impl Observed {
    /// [`Effect::Observed`] of `event`, of `source`, read by `backend`,
    /// under `trace_id`, with `window`'s facts.
    #[must_use]
    pub fn effect(
        trace_id: TraceId,
        (source, backend): (Pid, Backend),
        window: Option<WindowFacts>,
        event: NormalizedEvent,
    ) -> Effect {
        Effect::Observed(Box::new(Self {
            trace_id,
            source,
            backend,
            window,
            event,
        }))
    }
}
