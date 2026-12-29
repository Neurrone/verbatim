//! What a step does: its actions and the faults it raises.

use std::fmt;

use verbatim_rule_types::ModuleName;

use super::{Fixture, Keys, head};
use crate::text;

/// The name of the fixture named `name`, one the scenario opens.
fn opened(name: &str, fixtures: &[Fixture]) -> Result<&'static str, String> {
    fixtures
        .iter()
        .map(Fixture::name)
        .find(|fixture| *fixture == name)
        .ok_or_else(|| format!("no fixture opens {name:?}"))
}

/// A `reload` step's module and its new rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reload {
    /// The file beside the scenario that holds them.
    pub file: String,
    /// The module they are written as, of Verbatim's own.
    pub module: ModuleName,
}

impl Reload {
    fn parse(written: &str) -> Result<Self, String> {
        written
            .split_once(" as ")
            .filter(|(file, _)| !file.is_empty())
            .and_then(|(file, module)| {
                Some(Self {
                    file: file.to_owned(),
                    module: ModuleName::new(module)?,
                })
            })
            .ok_or_else(|| format!("{written:?} is not <file> as <module>"))
    }
}

/// One thing a step does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `press`: the combinations, back to back.
    Press(Vec<Keys>),
    /// `hold`: a key held until its auto-repeat has pressed it this many
    /// times.
    Hold(Keys, u32),
    /// `type`.
    Type(String),
    /// `front`: brings the named fixture's window forward, as its taskbar
    /// button does.
    Front(&'static str),
    /// `close`: closes the application in front.
    Close,
    /// `hang`: brings the named fixture's window forward and holds every thread
    /// of its program still, after it gave its control the focus and before
    /// Verbatim hears of that, so that it answers nothing, as one that hangs
    /// does, until `recover`. The step's evidence is read before the program
    /// hangs, and its `then` keys are sent at once after.
    Hang(&'static str),
    /// `recover`: lets a program a `hang` holds still go on.
    Recover(&'static str),
    /// `start-reader`: starts the reader, as a run's start does, in a
    /// `start body` scenario.
    StartReader,
    /// `quit-reader`: quits the reader through its control plane.
    QuitReader,
    /// `fault`: raises a fault in one of Verbatim's processes, which ends
    /// it, and waits for what replaces it.
    Fault(Fault),
    /// `reload`: writes a file beside the scenario as the rules of one of
    /// Verbatim's own modules, and asks Verbatim to read that module again. The
    /// step's `then` actions come while it does, without a wait before the
    /// first, and the reload is answered before the step's evidence is waited
    /// for.
    Reload(Reload),
    /// `unheard`: does this action while Verbatim's focus listener is
    /// suspended, waits for the step's evidence, then crashes the listener,
    /// so that no listener ever tells Core of it.
    Unheard(Box<Self>),
}

/// Declares [`Fault`] and the faults of each kind, each with its word in a
/// scenario file: a fault declared is one a step can name.
macro_rules! faults {
    ($(
        $(#[$doc:meta])* $kind:ident:
        $(#[$of_doc:meta])* $of:ident {
            $($(#[$one_doc:meta])* $one:ident $word:literal,)+
        }
    )+) => {
        /// A fault a `fault` step raises, written as the step names it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Fault {
            $($(#[$doc])* $kind($of),)+
        }

        impl Fault {
            /// Every fault.
            pub const ALL: &'static [Self] = &[$($(Self::$kind($of::$one),)+)+];

            /// Its word in a scenario file.
            #[must_use]
            pub const fn word(self) -> &'static str {
                match self {
                    $(Self::$kind(fault) => fault.word(),)+
                }
            }

            fn parse(written: &str) -> Result<Self, String> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|fault| fault.word() == written)
                    .ok_or_else(|| format!("{written:?} is no fault"))
            }
        }

        $(
            $(#[$of_doc])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq)]
            pub enum $of {
                $($(#[$one_doc])* $one,)+
            }

            impl $of {
                /// Its word in a scenario file.
                #[must_use]
                pub const fn word(self) -> &'static str {
                    match self {
                        $(Self::$one => $word,)+
                    }
                }
            }
        )+
    };
}

faults! {
    /// A fault in Verbatim's Core, raised through its control plane.
    Core:
    /// A fault a `fault` step raises in Verbatim's Core through its control
    /// plane. Each ends Core; the step's speech is what the Core its guardian
    /// starts in its place says.
    CoreFault {
        /// A panic on Core's thread.
        PanicCore "panic-core",
        /// A panic on another thread of Core's.
        PanicThread "panic-thread",
        /// A panic in Core's keyboard hook.
        PanicHook "panic-hook",
        /// An access violation on Core's thread.
        Crash "crash",
        /// A fast fail on Core's thread, which runs no handler.
        FastFail "fast-fail",
        /// Core's thread stuck, until its guardian ends it.
        Hang "hang",
    }
    /// A crash of Verbatim's readers of one kind, raised from outside.
    Reader:
    /// A crash of Verbatim's readers of one kind: an access violation raised
    /// on a new thread of each, so its own unhandled-exception filter ends it
    /// with the exception's code, as any native crash would. Core replaces
    /// each; the step's speech is what the replacement makes Verbatim say,
    /// which for a reader is the error sound of its end's defect line and
    /// nothing more until the next event (ADR 0001, the silent re-take;
    /// `books/dev/src/explanation/design/containment.md`, "What a child's end
    /// causes").
    ReaderCrash {
        /// The focus listener.
        Listener "crash-listener",
        /// Every outpost, the one of the program in front among them.
        Outposts "crash-outposts",
    }
}

impl Action {
    pub(super) fn parse(line: &str, fixtures: &[Fixture]) -> Result<Self, String> {
        let (verb, rest) = head(line);
        match verb {
            "press" => {
                let keys = rest.split(' ').map(Keys::parse);
                keys.collect::<Result<_, _>>().map(Self::Press)
            }
            "hold" => {
                let (key, times) = head(rest);
                let keys = Keys::parse(key)?;
                match times.parse() {
                    Ok(times) if times > 1 && keys.count() == 1 => Ok(Self::Hold(keys, times)),
                    _ => Err(format!("{rest:?} is not one key and how often it repeats")),
                }
            }
            "type" => text::read(rest).map(Self::Type),
            "front" => opened(rest, fixtures).map(Self::Front),
            "hang" => opened(rest, fixtures).map(Self::Hang),
            "recover" => opened(rest, fixtures).map(Self::Recover),
            "close" if rest.is_empty() => Ok(Self::Close),
            "start-reader" if rest.is_empty() => Ok(Self::StartReader),
            "quit-reader" if rest.is_empty() => Ok(Self::QuitReader),
            "unheard" => match Self::parse(rest, fixtures)? {
                act @ (Self::Front(_) | Self::Press(_)) => Ok(Self::Unheard(Box::new(act))),
                Self::Hold(..)
                | Self::Type(_)
                | Self::Close
                | Self::Hang(_)
                | Self::Recover(_)
                | Self::StartReader
                | Self::QuitReader
                | Self::Fault(_)
                | Self::Reload(_)
                | Self::Unheard(_) => Err(format!("{rest:?} is not a front or a press")),
            },
            "fault" => Fault::parse(rest).map(Self::Fault),
            "reload" => Reload::parse(rest).map(Self::Reload),
            _ => Err(format!("{line:?} is no step")),
        }
    }

    /// What it does to the applications: an `unheard` step's own action.
    pub(super) fn heard_or_not(&self) -> &Self {
        if let Self::Unheard(act) = self {
            act
        } else {
            self
        }
    }

    /// Whether it is Shift alone, pressed or held, whose repeats do nothing.
    pub(super) fn is_pause(&self) -> bool {
        match self {
            Self::Press(keys) => matches!(keys.as_slice(), [key] if key.is_pause()),
            Self::Hold(key, _) => key.is_pause(),
            Self::Type(_)
            | Self::Front(_)
            | Self::Close
            | Self::Hang(_)
            | Self::Recover(_)
            | Self::StartReader
            | Self::QuitReader
            | Self::Fault(_)
            | Self::Reload(_)
            | Self::Unheard(_) => false,
        }
    }

    /// How many keys the one who runs it presses, each auto-repeat among them: a
    /// typed character is a key. None of an `unheard` step's are counted, since
    /// only Verbatim runs one.
    #[must_use]
    pub fn keys(&self) -> usize {
        match self {
            Self::Press(keys) => keys.iter().map(Keys::count).sum(),
            Self::Hold(_, times) => usize::try_from(*times).unwrap_or(usize::MAX),
            Self::Type(text) => text.chars().count(),
            Self::Front(_)
            | Self::Close
            | Self::Hang(_)
            | Self::Recover(_)
            | Self::StartReader
            | Self::QuitReader
            | Self::Fault(_)
            | Self::Reload(_)
            | Self::Unheard(_) => 0,
        }
    }

    /// The text it types, if it types any.
    #[must_use]
    pub fn typed(&self) -> Option<&str> {
        match self {
            Self::Type(text) => Some(text),
            Self::Press(_)
            | Self::Hold(..)
            | Self::Front(_)
            | Self::Close
            | Self::Hang(_)
            | Self::Recover(_)
            | Self::StartReader
            | Self::QuitReader
            | Self::Fault(_)
            | Self::Reload(_)
            | Self::Unheard(_) => None,
        }
    }

    /// Its verb.
    #[must_use]
    pub fn verb(&self) -> &'static str {
        match self {
            Self::Press(_) => "press",
            Self::Hold(..) => "hold",
            Self::Type(_) => "type",
            Self::Front(_) => "front",
            Self::Close => "close",
            Self::Hang(_) => "hang",
            Self::Recover(_) => "recover",
            Self::StartReader => "start-reader",
            Self::QuitReader => "quit-reader",
            Self::Fault(_) => "fault",
            Self::Reload(_) => "reload",
            Self::Unheard(_) => "unheard",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.verb())?;
        match self {
            Self::Press(keys) => keys
                .iter()
                .try_for_each(|keys| write!(formatter, " {}", keys.0)),
            Self::Hold(keys, times) => write!(formatter, " {} {times}", keys.0),
            Self::Type(typed) => write!(formatter, " {}", text::write(typed)),
            Self::Front(fixture) | Self::Hang(fixture) | Self::Recover(fixture) => {
                write!(formatter, " {fixture}")
            }
            Self::Fault(fault) => write!(formatter, " {}", fault.word()),
            Self::Reload(Reload { file, module }) => {
                write!(formatter, " {file} as {}", module.as_str())
            }
            Self::Unheard(act) => write!(formatter, " {act}"),
            Self::Close | Self::StartReader | Self::QuitReader => Ok(()),
        }
    }
}
