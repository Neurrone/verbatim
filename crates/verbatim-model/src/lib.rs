//! Normalized accessibility model.
//!
//! Verbatim's own vocabulary — roles, states, properties, node identity,
//! events, structured utterances, and gesture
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
pub use terminal::{TerminalColourRun, TerminalText, screen_rows};
pub use text::{
    CaretKey, CaretMotion, Compared, EditSelection, MAX_CHUNK_BYTES, MAX_RANGE_BYTES,
    MAX_READ_AHEAD_TEXT, MAX_SELECTION_TEXT_BYTES, NewSelection, Order, SelectedText,
    SelectionChange, SelectionDifference, TextMovement, TextUnit, had_effect,
};
pub use trace::{NoTrace, Origin, ReaderGeneration, TraceId, TraceIds};
pub use tree::{
    Backend, CellPosition, NodeDetails, NodeSnapshot, Rect, Role, State, StateSet, TableCounts,
};

use std::fmt;

use serde::{Deserialize, Serialize};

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

/// Names one outpost process generation.
///
/// Core assigns a fresh one at every spawn and never reuses one, so
/// a node id from a replaced outpost can never name a node in its successor.
/// Core attaches it to everything an outpost sends according to the pipe the
/// message arrived on, never from the message body; an outpost itself only
/// ever mints ids with [`OutpostId::UNASSIGNED`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct OutpostId(pub u64);

impl OutpostId {
    /// The placeholder an outpost mints its node ids with, before Core stamps
    /// the real generation on them. Never assigned to a running outpost.
    pub const UNASSIGNED: OutpostId = OutpostId(0);
}

impl fmt::Display for OutpostId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Who issued a node id: an outpost generation, or Core's plain reader,
/// which answers for a plain window (NVDA's `NVDAObjects.window.Window`) a
/// read NVDA makes itself found in front, with no call into any
/// application. A plain node id can never compare equal to an outpost's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Issuer {
    /// An outpost generation, [`OutpostId::UNASSIGNED`] in an id as its
    /// outpost mints it.
    Outpost(OutpostId),
    /// Core's plain reader, by the generation of the plain object it holds.
    Plain(u64),
}

/// Identity of one node: who issued it, an outpost generation or Core's
/// plain reader, plus a number unique within that issuer.
///
/// Backend runtime identifiers (UIA runtime IDs, MSAA object and child IDs)
/// are mapped to numbers by the owning outpost; the reducer and everything
/// above it never see backend identifiers. Node ids are comparable only within
/// one issuer: the same window seen by two outposts has two different ids.
///
/// In a message an outpost's id is `{"outpost": n, "number": m}` and a
/// plain one `{"plain": n, "number": m}`, written and read by hand, with no
/// buffering of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    issuer: Issuer,
    number: u64,
}

impl Serialize for NodeId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut node = serializer.serialize_struct("NodeId", 2)?;
        match self.issuer {
            Issuer::Outpost(outpost) => node.serialize_field("outpost", &outpost)?,
            Issuer::Plain(generation) => node.serialize_field("plain", &generation)?,
        }
        node.serialize_field("number", &self.number)?;
        node.end()
    }
}

impl<'de> Deserialize<'de> for NodeId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// The map of a node id, its issuer's key and `number`.
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = NodeId;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a node id: \"outpost\" or \"plain\", and \"number\"")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<NodeId, A::Error> {
                use serde::de::Error;
                let mut issuer = None;
                let mut number = None;
                while let Some(key) = map.next_key::<NodeIdKey>()? {
                    match key {
                        NodeIdKey::Outpost | NodeIdKey::Plain if issuer.is_some() => {
                            return Err(A::Error::custom("a node id names one issuer"));
                        }
                        NodeIdKey::Outpost => {
                            issuer = Some(Issuer::Outpost(map.next_value()?));
                        }
                        NodeIdKey::Plain => issuer = Some(Issuer::Plain(map.next_value()?)),
                        NodeIdKey::Number if number.is_some() => {
                            return Err(A::Error::duplicate_field("number"));
                        }
                        NodeIdKey::Number => number = Some(map.next_value()?),
                    }
                }
                Ok(NodeId {
                    issuer: issuer.ok_or_else(|| A::Error::missing_field("outpost"))?,
                    number: number.ok_or_else(|| A::Error::missing_field("number"))?,
                })
            }
        }

        deserializer.deserialize_struct("NodeId", &["outpost", "plain", "number"], Visitor)
    }
}

/// A key of a node id's map.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum NodeIdKey {
    Outpost,
    Plain,
    Number,
}

impl NodeId {
    /// A node id as an outpost mints it: `number` with the outpost left
    /// [`OutpostId::UNASSIGNED`] for Core to stamp.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self {
            issuer: Issuer::Outpost(OutpostId::UNASSIGNED),
            number,
        }
    }

    /// A node id issued by `outpost`.
    #[must_use]
    pub const fn in_outpost(outpost: OutpostId, number: u64) -> Self {
        Self {
            issuer: Issuer::Outpost(outpost),
            number,
        }
    }

    /// A node id Core's plain reader issued for its plain object of
    /// `generation`.
    #[must_use]
    pub const fn plain(generation: u64, number: u64) -> Self {
        Self {
            issuer: Issuer::Plain(generation),
            number,
        }
    }

    /// Who issued this id.
    #[must_use]
    pub const fn issuer(self) -> Issuer {
        self.issuer
    }

    /// The outpost generation that issued this id, `None` for a plain
    /// node.
    #[must_use]
    pub const fn outpost(self) -> Option<OutpostId> {
        match self.issuer {
            Issuer::Outpost(outpost) => Some(outpost),
            Issuer::Plain(_) => None,
        }
    }

    /// The number the issuer gave the node.
    #[must_use]
    pub const fn number(self) -> u64 {
        self.number
    }

    /// This id stamped with `outpost`, the stamp Core applies to everything
    /// arriving on that outpost's pipe: an outpost's id takes the
    /// generation, and a plain id is kept as it is, so no stamp can make a
    /// plain node an outpost's, whatever an outpost echoed back.
    #[must_use]
    pub const fn with_outpost(self, outpost: OutpostId) -> Self {
        match self.issuer {
            Issuer::Outpost(_) => Self {
                issuer: Issuer::Outpost(outpost),
                number: self.number,
            },
            Issuer::Plain(_) => self,
        }
    }

    /// This id as its issuing outpost knows it, with the outpost part
    /// cleared, for looking the node up inside that outpost.
    #[must_use]
    pub const fn unstamped(self) -> Self {
        Self::new(self.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_ids_compare_by_value() {
        assert_eq!(NodeId::new(7), NodeId::new(7));
        assert_ne!(NodeId::new(7), NodeId::new(8));
    }

    #[test]
    fn the_same_number_from_two_outposts_names_two_nodes() {
        let old = NodeId::in_outpost(OutpostId(1), 7);
        let new = NodeId::in_outpost(OutpostId(2), 7);
        assert_ne!(old, new);
        assert_eq!(old.unstamped(), new.unstamped());
        assert_eq!(NodeId::new(7).with_outpost(OutpostId(2)), new);
    }

    /// A plain node never compares equal to an outpost's node of the same
    /// numbers, and each issuer's id keeps its message form.
    #[test]
    fn a_plain_node_is_never_an_outposts_node() {
        let plain = NodeId::plain(2, 7);
        let outpost = NodeId::in_outpost(OutpostId(2), 7);
        assert_ne!(plain, outpost);
        assert_eq!(plain.outpost(), None);
        assert_eq!(outpost.outpost(), Some(OutpostId(2)));
        assert_eq!(
            serde_json::to_string(&outpost).unwrap(),
            r#"{"outpost":2,"number":7}"#
        );
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"plain":2,"number":7}"#
        );
        assert_eq!(
            serde_json::from_str::<NodeId>(r#"{"plain":2,"number":7}"#).unwrap(),
            plain
        );
        assert_eq!(
            serde_json::from_str::<NodeId>(r#"{"outpost":2,"number":7}"#).unwrap(),
            outpost
        );
        assert_eq!(
            serde_json::from_str::<NodeId>(r#"{"number":7,"plain":2}"#).unwrap(),
            plain
        );
        assert!(serde_json::from_str::<NodeId>(r#"{"number":7}"#).is_err());
        assert!(serde_json::from_str::<NodeId>(r#"{"outpost":2,"plain":2,"number":7}"#).is_err());
    }

    /// The stamp on an outpost's pipe never makes a plain id an outpost's.
    #[test]
    fn the_outposts_stamp_keeps_a_plain_id_plain() {
        let plain = NodeId::plain(2, 7);
        assert_eq!(plain.with_outpost(OutpostId(9)), plain);
        assert_eq!(
            NodeId::new(7).with_outpost(OutpostId(9)),
            NodeId::in_outpost(OutpostId(9), 7)
        );
    }
}
