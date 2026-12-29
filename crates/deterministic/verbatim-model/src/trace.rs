//! The id of a trace: one event, key or input of Verbatim's own, with
//! everything it causes, in every process (ADR 0011, "Logging and latency"). It only labels: no rule decides what is spoken by it.

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One trace: who began it, and its number there. Its one text form is
/// `listener-1.2:481`, which a log line, a message and a recording all hold,
/// so that a search for it finds everything of the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TraceId {
    origin: Origin,
    number: NonZeroU64,
}

impl TraceId {
    /// The trace `origin` numbers `number`.
    #[must_use]
    pub const fn new(origin: Origin, number: NonZeroU64) -> Self {
        Self { origin, number }
    }

    /// Who began it.
    #[must_use]
    pub const fn origin(self) -> Origin {
        self.origin
    }

    /// Its number there.
    #[must_use]
    pub const fn number(self) -> NonZeroU64 {
        self.number
    }
}

/// Who began a trace: a process of this launch, or NVDA.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    /// Core, by its generation, written `core-1`.
    Core(NonZeroU32),
    /// The listener, written `listener-1.2`.
    Listener(ReaderGeneration),
    /// An outpost, written `outpost-1.7`.
    Outpost(ReaderGeneration),
    /// NVDA, whose speech the end-to-end harness reads, written `nvda`.
    Nvda,
}

/// A reader's generation, written `1.2`: that of the Core which launched it,
/// then its own among that Core's children, so no two readers of a launch
/// share one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ReaderGeneration {
    /// Its Core's, which the guardian counts from 1.
    pub core: NonZeroU32,
    /// Its own, which its Core mints.
    pub peer: NonZeroU64,
}

/// The numbers of one origin's traces, from 1, taken on one thread.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct TraceIds {
    origin: Origin,
    last: u64,
}

impl TraceIds {
    /// The traces of `origin`, none begun yet.
    #[must_use]
    pub const fn new(origin: Origin) -> Self {
        Self { origin, last: 0 }
    }

    /// The next trace. A count of events stays far below the largest
    /// number, where it would stop.
    pub const fn next(&mut self) -> TraceId {
        let number = NonZeroU64::MIN.saturating_add(self.last);
        self.last = number.get();
        TraceId::new(self.origin, number)
    }
}

/// A text that is no trace id, or no reader's generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoTrace(String);

impl fmt::Display for NoTrace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:?} is no trace id or reader's generation",
            self.0
        )
    }
}

impl std::error::Error for NoTrace {}

/// The number `text` is, if it is written as a number is printed: digits
/// alone, with no leading zero.
fn number<T: FromStr>(text: &str) -> Option<T> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    (digits && !text.starts_with('0'))
        .then(|| text.parse().ok())
        .flatten()
}

impl fmt::Display for ReaderGeneration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.core, self.peer)
    }
}

impl FromStr for ReaderGeneration {
    type Err = NoTrace;

    fn from_str(text: &str) -> Result<Self, NoTrace> {
        let parts = text.split_once('.');
        parts
            .and_then(|(core, peer)| {
                Some(Self {
                    core: number(core)?,
                    peer: number(peer)?,
                })
            })
            .ok_or_else(|| NoTrace(text.to_owned()))
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(generation) => write!(formatter, "core-{generation}"),
            Self::Listener(generation) => write!(formatter, "listener-{generation}"),
            Self::Outpost(generation) => write!(formatter, "outpost-{generation}"),
            Self::Nvda => formatter.write_str("nvda"),
        }
    }
}

impl FromStr for Origin {
    type Err = NoTrace;

    fn from_str(text: &str) -> Result<Self, NoTrace> {
        let named = match text.split_once('-') {
            Some(("core", generation)) => number(generation).map(Self::Core),
            Some(("listener", generation)) => generation.parse().ok().map(Self::Listener),
            Some(("outpost", generation)) => generation.parse().ok().map(Self::Outpost),
            Some(_) => None,
            None => (text == "nvda").then_some(Self::Nvda),
        };
        named.ok_or_else(|| NoTrace(text.to_owned()))
    }
}

impl fmt::Display for TraceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.origin, self.number)
    }
}

impl FromStr for TraceId {
    type Err = NoTrace;

    fn from_str(text: &str) -> Result<Self, NoTrace> {
        let parts = text.split_once(':');
        parts
            .and_then(|(origin, at)| Some(Self::new(origin.parse().ok()?, number(at)?)))
            .ok_or_else(|| NoTrace(text.to_owned()))
    }
}

impl Serialize for TraceId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TraceId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// A trace id's text.
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = TraceId;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a trace id, such as \"listener-1.2:481\"")
            }

            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<TraceId, E> {
                text.parse().map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::{Origin, ReaderGeneration, TraceId, TraceIds};

    /// Each origin's text form is read back as it was written, as text and
    /// in a message.
    #[test]
    fn each_text_form_round_trips() {
        for text in ["core-1:17", "listener-1.2:481", "outpost-12.7:1", "nvda:12"] {
            let trace: TraceId = text.parse().unwrap();
            assert_eq!(trace.to_string(), text);
            let message = serde_json::to_string(&trace).unwrap();
            assert_eq!(message, format!("{text:?}"));
            assert_eq!(serde_json::from_str::<TraceId>(&message).unwrap(), trace);
        }
    }

    /// A text no trace id would be written as is refused, so that one
    /// search finds a trace.
    #[test]
    fn any_other_text_is_refused() {
        for text in [
            "",
            "17",
            "core-01:1",
            "core-+1:1",
            "core-0:1",
            "core-1:0",
            "core-1:01",
            "core-1:",
            "core-1",
            "core-1.2:1",
            "core:1",
            "listener-2:481",
            "listener-1.2.3:481",
            "listener-1.02:481",
            "outpost-1.0:7",
            "synth-1:7",
            "nvda-1:12",
            " core-1:1",
            "core-1:1 ",
            "core-1:18446744073709551616",
        ] {
            assert!(text.parse::<TraceId>().is_err(), "{text:?}");
            let message = serde_json::to_string(text).unwrap();
            assert!(serde_json::from_str::<TraceId>(&message).is_err());
        }
        assert!(serde_json::from_str::<TraceId>("17").is_err());
        assert!("1.2.3".parse::<ReaderGeneration>().is_err());
    }

    /// An origin's traces are numbered from 1, in order.
    #[test]
    fn an_origins_traces_are_numbered_from_one() {
        let mut ids = TraceIds::new(Origin::Nvda);
        let numbered = [ids.next(), ids.next()].map(|trace| trace.to_string());
        assert_eq!(numbered, ["nvda:1", "nvda:2"]);
    }
}
