//! Every kind of line, in one list: its content's type, its name and its key in a
//! line, from which all that goes by a line's kind here comes.

use serde::de::{self, MapAccess};

use super::{
    Answer, Call, Checkpoint, Clock, Copied, Cut, Delivered, Due, End, Ended, ExitLine, Gap,
    GenerationLine, Halt, KeyRecord, Over, Panic, Pass, ProcessStart, Receive, Recorded, Refused,
    Release, Returned, Sent, Stopped, Take, ThreadStart, Typed, Unwritten, VERSION,
};

/// Who writes a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrittenBy {
    /// A process, of itself. A kind that only Core or only a reader writes is not
    /// told apart, since the loader does not check it.
    AnyProcess,
    /// The guardian alone.
    Guardian,
    /// The finalizing of a log, once its process has ended.
    Finalizing,
}

/// That every line of a kind opens a turn.
const fn always<T>(_: &T) -> bool {
    true
}

/// That no line of a kind opens a turn.
const fn never<T>(_: &T) -> bool {
    false
}

/// Declares [`Kind`] from its list. A row ends with who writes its lines, a
/// [`WrittenBy`], and which of them open a turn, a function of the content. A large content of a rare kind is boxed, since a
/// loaded recording holds every line at the size of the largest. Two entries of one name, or of one key, are an
/// arm that is never reached, which the compiler names.
macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident($content:ty) = $name:literal, $key:literal, $by:ident, $opens:path;)+) => {
        /// What a line records.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Kind {
            $($(#[$doc])* $kind($content),)+
        }

        impl Kind {
            /// The kind's full name.
            #[must_use]
            pub const fn name(&self) -> &'static str {
                match self {
                    $(Self::$kind(_) => $name,)+
                }
            }

            /// The kind's key in its line: short, since every line names one; the kind
            /// keeps its full name, [`Kind::name`], in the code and in a sealed
            /// recording.
            #[must_use]
            pub const fn key(&self) -> &'static str {
                match self {
                    $(Self::$kind(_) => $key,)+
                }
            }

            /// Who writes a line of the kind.
            #[must_use]
            pub const fn written_by(&self) -> WrittenBy {
                match self {
                    $(Self::$kind(_) => WrittenBy::$by,)+
                }
            }

            /// Whether the line begins a turn of its thread's: a hand-off it takes, a
            /// pipe message it reads, what ends its root with neither, a callback that
            /// runs on it inside no call, or a write in flight that failed as it
            /// completed, which woke its thread.
            #[must_use]
            pub const fn opens_a_turn(&self) -> bool {
                match self {
                    $(Self::$kind(content) => $opens(content),)+
                }
            }

            /// The kind's content as JSON.
            ///
            /// # Errors
            ///
            /// `serde_json` refused a value in it. No kind holds such a value: a float is
            /// written as its bits, a string from outside as its code units and a
            /// hand-off's item as the text it was given as, so this names a defect in a
            /// kind's `Serialize`.
            pub fn content(&self) -> Result<String, serde_json::Error> {
                match self {
                    $(Self::$kind(content) => serde_json::to_string(content),)+
                }
            }

            /// The kind whose full name is `name`, its `content` read from its JSON; none
            /// for a name no kind has.
            ///
            /// # Errors
            ///
            /// `content` is not that kind's.
            pub fn named(name: &str, content: &str) -> Result<Option<Self>, serde_json::Error> {
                match name {
                    $($name => serde_json::from_str(content).map(Self::$kind).map(Some),)+
                    _ => Ok(None),
                }
            }

            /// The kind whose key is `key`, read from the map's next value.
            pub(super) fn keyed<'de, A: MapAccess<'de>>(
                key: &str,
                map: &mut A,
            ) -> Result<Self, A::Error> {
                match key {
                    $($key => map.next_value().map(Self::$kind),)+
                    unknown => Err(de::Error::custom(format!(
                        "{unknown:?} is no line kind of format version {VERSION}"
                    ))),
                }
            }
        }
    };
}

kinds! {
    /// The process's start: its log's first line after the header.
    Process(Box<ProcessStart>) = "process", "pr", AnyProcess, never;
    /// A thread's first line.
    Thread(ThreadStart) = "thread", "th", AnyProcess, never;
    /// A call across Verbatim's boundary, written before it is made.
    Call(Call) = "call", "call", AnyProcess, never;
    /// A call's raw answer, written after it returned.
    Answer(Answer) = "answer", "answer", AnyProcess, never;
    /// A reference to an object released.
    Release(Release) = "release", "rl", AnyProcess, never;
    /// A hand-off given, or a pipe message about to be written.
    Send(Sent) = "send", "sd", AnyProcess, never;
    /// A hand-off taken by its receiver's reducer.
    Take(Take) = "take", "tk", AnyProcess, always;
    /// A pipe message read.
    Receive(Receive) = "receive", "rc", AnyProcess, always;
    /// A clock read a reducer is given.
    Clock(Clock) = "clock", "ck", AnyProcess, never;
    /// A panic.
    Panic(Box<Panic>) = "panic", "pn", AnyProcess, never;
    /// Lines lost.
    Gap(Gap) = "gap", "gp", AnyProcess, never;
    /// Recording stopped.
    Stopped(Stopped) = "stopped", "st", AnyProcess, never;
    /// Where the log ended mid-line, written by finalizing.
    Cut(Cut) = "cut", "ct", Finalizing, never;
    /// The process's exit code, written by finalizing.
    End(End) = "end", "en", Finalizing, never;
    /// A key the keyboard hook received, with its decision and what the
    /// decision read.
    Key(Box<KeyRecord>) = "key", "ky", AnyProcess, never;
    /// An utterance's start, mark, end or cut, as the speech side reports
    /// it.
    Speech(Recorded) = "speech", "sp", AnyProcess, never;
    /// The audio device: a stream opened, closed or not opened, or a
    /// notice of Windows' that may open another.
    Device(Recorded) = "device", "dv", AnyProcess, never;
    /// An audio pass that wrote frames or found an underrun.
    Pass(Pass) = "pass", "ps", AnyProcess, never;
    /// The guardian's: a Core generation's start or end.
    Generation(GenerationLine) = "generation", "gn", Guardian, never;
    /// The guardian's: a turn of Core's that goes on too long, what Windows
    /// told it, what became of another launch, or why it leaves. For
    /// debugging: its judging is not run in a replay.
    Guardian(Recorded) = "guardian", "gd", Guardian, never;
    /// The guardian's: the exit code of a process it learnt of.
    Exit(ExitLine) = "exit", "ex", Guardian, never;
    /// A call of a typed API, written before it is made.
    Typed(Typed) = "typed", "c", AnyProcess, never;
    /// A typed call's answer, written after it returned.
    Returned(Returned) = "returned", "a", AnyProcess, never;
    /// A new reference to an object, cloned from another reference.
    Copy(Copied) = "copy", "cp", AnyProcess, never;
    /// A typed callback, as its registration's sink received it.
    Delivered(Delivered) = "delivered", "cb", AnyProcess, Delivered::opens_a_turn;
    /// A counted call the worker's gate refused, written in place of the
    /// call, or an event dropped with nothing read, written after its
    /// `delivered` line.
    Refused(Refused) = "refused", "rf", AnyProcess, never;
    /// A reader's write to Core that failed, written by its main thread
    /// where it learnt of the failure.
    Unwritten(Unwritten) = "unwritten", "uw", AnyProcess, Unwritten::opens_a_turn;
    /// A checkpoint's part, written by the thread whose state it holds at a
    /// quiet turn (`books/dev/src/explanation/design/dumps.md`, "Checkpoints").
    Checkpoint(Checkpoint) = "checkpoint", "kp", AnyProcess, never;
    /// What ended a thread's root with no message and no item.
    Halt(Halt) = "halt", "ha", AnyProcess, always;
    /// A thread's own timer, stepped before the input just opened.
    Due(Due) = "due", "du", AnyProcess, never;
    /// A callback on a thread Windows owns returned.
    Ended(Ended) = "ended", "ed", AnyProcess, never;
    /// A thread's loop is over.
    Over(Over) = "over", "ov", AnyProcess, never;
}
