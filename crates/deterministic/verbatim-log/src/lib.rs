//! Verbatim's one way to log, in every process: the levels a user
//! chooses among ([`Level`]), the categories every call names
//! ([`Category`]), the calls, one per [`LineKind`], and the form of a line
//! ([`Line`]), which `verbatim-process-record` writes and the end-to-end harness
//! reads.
//!
//! A crate writes `use verbatim_log::{self as log, Category};` and calls,
//! for example:
//!
//! ```
//! use verbatim_log::{self as log, Category};
//!
//! let (id, why) = ("Description", "Busy");
//! log::handled!(Category::Uia, id, ?why, "a property's read failed; it is sent as failed");
//! ```
//!
//! A category is an enum's variant, so a misspelled one does not compile.
//!
//! Tier: vocabulary, held to the determinism rule; it depends on `tracing`, `serde`'s crates and `verbatim-model`. It is linked into every process, and `verbatim-process-record`'s `log` writes the lines on whichever thread logs. What each level is for is in ADR 0011 ("logging and latency"). Start reading at `Category` and `LineKind`; the calls and the categories are each declared once, in this file.
//!
//! - A line names its trace only through `under(kind, trace, work)`; no call takes a trace as a field.
//! - `defect!` and `error!` play the error sound when logged in Core's process. An application's failure is never above `handled!`.
//! - At `info`, no line holds text a user typed, read or heard, and none is written per key, event or utterance. A JSON error's message can quote what it read, so a line holds `json_error(&error)`.
//! - [`report_error!`](crate::report_error) writes on standard error alone: what a process says before it has a log, or of the log itself.
//! - Clippy's `disallowed_macros` refuses `tracing`'s own level macros in every crate; `tracing::event!` is not refused. Only this crate and `verbatim-process-record` depend on `tracing` outside tests, which take their lines with `verbatim-test-log`.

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

mod json;
mod level;
mod line;
mod messages;
mod selection;
mod trace;

pub use json::json_error;
pub use level::{Level, LevelSetting};
pub use line::{Head, Line, states_a_defect, states_a_panic};
pub use messages::{ASSIGNED, ENDED, LOG_ENDS, READ, VERBATIM_LOG};
pub use selection::{NoSelection, Selection};
pub use trace::{SPANS, SpanKind, trace_of, under};
#[doc(hidden)]
pub use tracing as __tracing;
use tracing::Metadata;

/// Writes a line to standard error, as `eprintln!` does, but in one write,
/// since the guardian's, Core's and the recording process's lines share one
/// file, and ignoring a failed write instead of panicking: a full disk or a
/// closed pipe under redirected output must not take the process down.
#[macro_export]
macro_rules! report_error {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let line = ::std::format!("{}\n", ::std::format_args!($($arg)*));
        let _ = ::std::io::stderr().write_all(line.as_bytes());
    }};
}

/// Declares [`Category`] and its targets, each category once.
macro_rules! categories {
    ($($(#[$doc:meta])* $variant:ident $word:literal,)+) => {
        /// What part of Verbatim a line is about. At a [`Level`] it narrows
        /// routine detail alone ([`debug!`]).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Category {
            $($(#[$doc])* $variant,)+
        }

        impl Category {
            /// Every category.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// Its word in a line.
            #[must_use]
            pub const fn word(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)+
                }
            }

            /// The category `word` names.
            #[must_use]
            pub fn named(word: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|one| one.word() == word)
            }

            /// The `tracing` target of a line of `kind` in this category.
            #[must_use]
            pub const fn target(self, kind: LineKind) -> &'static str {
                match (self, kind) {
                    $(
                        (Self::$variant, LineKind::Defect) => {
                            concat!("verbatim::defect::", $word)
                        }
                        (Self::$variant, LineKind::UiaClassicFallback) => {
                            concat!("verbatim::uia_classic_fallback::", $word)
                        }
                        (Self::$variant, LineKind::InputOutput) => {
                            concat!("verbatim::io::", $word)
                        }
                        (
                            Self::$variant,
                            LineKind::Error
                            | LineKind::Warning
                            | LineKind::Info
                            | LineKind::DebugWarning
                            | LineKind::Debug,
                        ) => concat!("verbatim::", $word),
                    )+
                }
            }
        }
    };
}

/// Runs `$run`, a macro, with every category's documentation, variant and word: a
/// test that logs in each one names none.
#[doc(hidden)]
#[macro_export]
macro_rules! with_categories {
    ($run:ident) => {
        $run! {
            /// UI Automation: its reads, programs and registrations.
            Uia "uia",
            /// MSAA and `IAccessible2`: their reads.
            Msaa "msaa",
            /// The events the readers hear, and what Core decides of them.
            Events "events",
            /// What is spoken: utterances, their order and their latency.
            Speech "speech",
            /// The synthesizers and the processes that host them.
            Synthesizers "synthesizers",
            /// The audio device, the mixer and the sound files.
            Audio "audio",
            /// The menu, the dialogs and the tray.
            Gui "gui",
            /// The keyboard hook and the gestures.
            Keyboard "keyboard",
            /// The processes: their starts, pipes and ends.
            Processes "processes",
            /// The control plane.
            Control "control",
            /// The recording.
            Recording "recording",
            /// What fits none of the others. Its routine detail is written at
            /// `debug` with no category switched on.
            General "general",
        }
    };
}

with_categories!(categories);

/// What a line says happened: one per call, each with a word of its own in
/// the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// A defect of Verbatim's own ([`defect!`]).
    Defect,
    /// A failure Verbatim cannot recover from ([`error!`]).
    Error,
    /// Verbatim's own environment failing in a way that is not routine
    /// ([`warning!`]).
    Warning,
    /// A start, a stop or a launch ([`info!`]).
    Info,
    /// Something went wrong and Verbatim coped ([`handled!`]).
    DebugWarning,
    /// UI Automation read by classic calls where a remote operation was
    /// meant ([`uia_classic_fallback!`]).
    UiaClassicFallback,
    /// What the user did and was given ([`io!`], [`latency!`]).
    InputOutput,
    /// Routine detail ([`debug!`]).
    Debug,
}

impl LineKind {
    /// Every kind.
    pub const ALL: [Self; 8] = [
        Self::Defect,
        Self::Error,
        Self::Warning,
        Self::Info,
        Self::DebugWarning,
        Self::UiaClassicFallback,
        Self::InputOutput,
        Self::Debug,
    ];

    /// Its word in a line.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Defect => "defect",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::DebugWarning => "debug-warning",
            Self::UiaClassicFallback => "uia-classic-fallback",
            Self::InputOutput => "input-output",
            Self::Debug => "debug",
        }
    }

    /// Its `tracing` level.
    #[must_use]
    pub const fn tracing_level(self) -> tracing::Level {
        match self {
            Self::Defect | Self::Error => tracing::Level::ERROR,
            Self::Warning => tracing::Level::WARN,
            Self::Info => tracing::Level::INFO,
            Self::DebugWarning | Self::UiaClassicFallback | Self::InputOutput => {
                tracing::Level::DEBUG
            }
            Self::Debug => tracing::Level::TRACE,
        }
    }

    /// Whether the end-to-end harness fails a run on one, so that no
    /// level it launches with hides it ([`Selection::filter_with_judged`]).
    #[must_use]
    pub const fn judged(self) -> bool {
        match self {
            Self::Defect | Self::UiaClassicFallback => true,
            Self::Error
            | Self::Warning
            | Self::Info
            | Self::DebugWarning
            | Self::InputOutput
            | Self::Debug => false,
        }
    }

    /// Whether it is written at the default level, `info`, where no line
    /// holds text a user typed, read or heard.
    #[must_use]
    pub const fn written_at_info(self) -> bool {
        match self {
            Self::Defect | Self::Error | Self::Warning | Self::Info => true,
            Self::DebugWarning | Self::UiaClassicFallback | Self::InputOutput | Self::Debug => {
                false
            }
        }
    }

    /// The kind of the event `metadata` describes, and what it is about: a
    /// category's word, or a third-party crate's target.
    #[must_use]
    pub fn of<'a>(metadata: &Metadata<'a>) -> (Self, &'a str) {
        let target = metadata.target();
        let special = [Self::Defect, Self::UiaClassicFallback, Self::InputOutput];
        for category in Category::ALL {
            for kind in special {
                if category.target(kind) == target {
                    return (kind, category.word());
                }
            }
        }
        let level = *metadata.level();
        let kind = if level == tracing::Level::ERROR {
            Self::Error
        } else if level == tracing::Level::WARN {
            Self::Warning
        } else if level == tracing::Level::INFO {
            Self::Info
        } else if level == tracing::Level::DEBUG {
            Self::DebugWarning
        } else {
            Self::Debug
        };
        let about = Category::ALL
            .iter()
            .find(|category| category.target(kind) == target)
            .map_or(target, |category| category.word());
        (kind, about)
    }
}

/// One line of a kind: what every call below writes through.
#[doc(hidden)]
#[macro_export]
macro_rules! __line {
    ($kind:ident, $category:expr, $($line:tt)+) => {
        $crate::__tracing::event!(
            target: $category.target($crate::LineKind::$kind),
            $crate::LineKind::$kind.tracing_level(),
            $($line)+
        )
    };
}

/// Logs a defect of Verbatim's own: an end-to-end scenario whose logs hold
/// one fails. An application that misbehaves, or a call the system refused,
/// is none.
#[macro_export]
macro_rules! defect {
    ($category:expr, $($line:tt)+) => { $crate::__line!(Defect, $category, $($line)+) };
}

/// Logs a failure Verbatim cannot recover from. One logged in Core's
/// process plays the error sound, as a defect does.
#[macro_export]
macro_rules! error {
    ($category:expr, $($line:tt)+) => { $crate::__line!(Error, $category, $($line)+) };
}

/// Logs Verbatim's own environment failing in a way that is not routine.
/// An application's failure is [`handled!`].
#[macro_export]
macro_rules! warning {
    ($category:expr, $($line:tt)+) => { $crate::__line!(Warning, $category, $($line)+) };
}

/// Logs a start, a stop or a launch: never a line per key, event or
/// utterance, and never text a user typed, read or heard.
#[macro_export]
macro_rules! info {
    ($category:expr, $($line:tt)+) => { $crate::__line!(Info, $category, $($line)+) };
}

/// Logs a line the end-to-end harness's checks read a fact from, at
/// [`READ`]'s category and kind, so that the filter a run is given writes it
/// at every level.
#[macro_export]
macro_rules! read_by_harness {
    ($($line:tt)+) => {
        $crate::__tracing::event!(
            target: $crate::READ.0.target($crate::READ.1),
            $crate::READ.1.tracing_level(),
            $($line)+
        )
    };
}

/// Logs something that went wrong and Verbatim coped with, at
/// `debug_warning`: an application's failed call, an unusual decision of
/// Core's.
#[macro_export]
macro_rules! handled {
    ($category:expr, $($line:tt)+) => { $crate::__line!(DebugWarning, $category, $($line)+) };
}

/// Logs a UI Automation remote operation that fell back to classic calls,
/// or a window marked for classic reading, at `debug_warning`: an
/// end-to-end scenario whose logs hold one fails.
/// It is about UI Automation, so it names no category.
#[macro_export]
macro_rules! uia_classic_fallback {
    ($($line:tt)+) => { $crate::__line!(UiaClassicFallback, $crate::Category::Uia, $($line)+) };
}

/// Logs what the user did or was given, at `input_output`: a gesture, the
/// text spoken, a menu or a box shown.
#[macro_export]
macro_rules! io {
    ($category:expr, $($line:tt)+) => { $crate::__line!(InputOutput, $category, $($line)+) };
}

/// Logs an announcement's latency, at `input_output`. It is about speech,
/// so it names no category.
#[macro_export]
macro_rules! latency {
    ($($line:tt)+) => { $crate::io!($crate::Category::Speech, $($line)+) };
}

/// Logs routine detail, nothing wrong, at `debug`, for a category that is
/// switched on.
#[macro_export]
macro_rules! debug {
    ($category:expr, $($line:tt)+) => { $crate::__line!(Debug, $category, $($line)+) };
}
