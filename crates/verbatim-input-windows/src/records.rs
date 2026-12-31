//! The keyboard hook's records for a run's recording:
//! each key event as the hook
//! received it, the key number it minted, its decision and the shared
//! facts the decision read. The hook thread may neither log nor wait, so
//! with recording on it pushes each record into a ring of its own once it has
//! told speech of the key, so that the record says what became of that post,
//! and before it posts Core anything of it; Core's shell drains it as it takes each item
//! the hook posted, before that item's `take` line, and at Core's end,
//! writing each as a `key` line. Releases and swallowed repeats post Core
//! nothing, so at the push that fills half the ring the hook posts Core that
//! they are to be written ([`RecordsHalfFull`](crate::RecordsHalfFull)). A record that finds the ring full all the same,
//! Core not having run for half a ring of keys, is dropped, never a key, and
//! reaches the recorder as lost, counted in a `gap` line, where a
//! recording's log ends. A key the procedure answers with its state out of reach has
//! no record, and is only counted ([`Unrecorded`]).

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use rtrb::{Consumer, Producer, RingBuffer};
use verbatim_input::deciding::{DecidedAs, KeyRead, ToldSpeech};
use verbatim_log::{self as log, Category};
use verbatim_model::KeySeq;
use verbatim_recording::line::{Json, KeyRecord, KeysUnrecorded};
use verbatim_recording::recorder::{Carrier, Hands as _, KeyLines as _, Recorder, carrier};

/// How many records the ring holds: far more keys than a hand can press
/// while Core's thread is busy.
const RECORDS: usize = 1024;

/// A key event as the hook received it, from its `KBDLLHOOKSTRUCT`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Raw {
    /// The window message the hook was given: a system key's or another's,
    /// pressed or released.
    pub(crate) message: usize,
    /// The virtual key.
    pub(crate) vk: u32,
    /// The scan code.
    pub(crate) scan: u32,
    /// The flags.
    pub(crate) flags: u32,
    /// Windows' time for it.
    pub(crate) time: u32,
    /// Its extra information.
    pub(crate) extra: usize,
}

/// What the hook decided of a key, when, and what the decision read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Decided {
    /// A transition the hook passes on without deciding, as received at
    /// this time: a message or key code Windows does not document, or a
    /// debug build's fault key, at whose tag the hook panics.
    Undecided(u64),
    /// A key Verbatim passes on itself, as received at this time.
    PassedOn(u64),
    /// A key the machine decided.
    Machine {
        /// Its key number.
        seq: KeySeq,
        /// The time it was decided by.
        at: u64,
        /// What it did.
        named: DecidedAs,
        /// What it had the hook tell speech.
        speech: Option<ToldSpeech>,
        /// What the decision read.
        read: KeyRead,
    },
}

/// A key answered with no record.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unrecorded {
    /// As [`KeysUnrecorded::during_another`].
    DuringAnother,
    /// As [`KeysUnrecorded::with_no_state`].
    WithNoState,
    /// As [`KeysUnrecorded::panicked_passed`].
    PanickedPassed,
    /// As [`KeysUnrecorded::panicked_swallowed`].
    PanickedSwallowed,
}

/// How many keys the process's one hook answered in each of those ways since Core
/// last wrote it. Outside the hook's state, which those cases cannot reach, and
/// counts alone, so that the hook neither waits nor allocates for it.
static UNRECORDED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

impl Unrecorded {
    const fn count(self) -> &'static AtomicU64 {
        let [another, no_state, passed, swallowed] = &UNRECORDED;
        match self {
            Self::DuringAnother => another,
            Self::WithNoState => no_state,
            Self::PanickedPassed => passed,
            Self::PanickedSwallowed => swallowed,
        }
    }

    /// Counts one more, on the hook's thread.
    pub(crate) fn note(self) {
        self.count().fetch_add(1, Ordering::Relaxed);
    }

    /// How many there were, which are counted no more.
    fn taken(self) -> u64 {
        self.count().swap(0, Ordering::Relaxed)
    }
}

/// How many records the ring holds when the hook has Core write them.
const HALF: usize = RECORDS / 2;

/// The hook thread's end of the ring. It holds no recorder, so the hook
/// writes no line.
pub(crate) struct KeyRing {
    ring: Producer<(Raw, Decided, u64)>,
    dropped: u64,
}

/// Whether the record just pushed is the one that fills half the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "Core is told of a half-full ring"]
pub(crate) enum Filled {
    Half,
    NotHalf,
}

impl KeyRing {
    /// Pushes a key's record, unless the ring is full, and says whether it
    /// made the ring half full.
    pub(crate) fn push(&mut self, raw: Raw, decided: Decided) -> Filled {
        match self.ring.push((raw, decided, self.dropped)) {
            Ok(()) => {
                self.dropped = 0;
                if RECORDS.saturating_sub(self.ring.slots()) == HALF {
                    return Filled::Half;
                }
            }
            Err(rtrb::PushError::Full(_)) => self.dropped = self.dropped.saturating_add(1),
        }
        Filled::NotHalf
    }
}

/// Core's end of the ring, which writes each record.
pub struct KeyRecords {
    ring: Consumer<(Raw, Decided, u64)>,
    lines: Carrier<carrier::Keys>,
    by: Carrier<carrier::Inbox>,
    /// What writes the hook's start and stop.
    pub(crate) recorder: &'static Recorder,
}

impl std::fmt::Debug for KeyRecords {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("KeyRecords")
    }
}

impl KeyRecords {
    /// Writes every record in the ring as a `key` line, then how many keys were
    /// answered with none, if any.
    pub fn drain(&mut self) {
        while let Ok((raw, decided, dropped)) = self.ring.pop() {
            if let Some(dropped) = NonZeroU64::new(dropped) {
                self.lost(dropped);
            }
            self.lines.key(|| record(raw, decided));
        }
        let unrecorded = KeysUnrecorded {
            during_another: Unrecorded::DuringAnother.taken(),
            with_no_state: Unrecorded::WithNoState.taken(),
            panicked_passed: Unrecorded::PanickedPassed.taken(),
            panicked_swallowed: Unrecorded::PanickedSwallowed.taken(),
        };
        if unrecorded != KeysUnrecorded::default() {
            let _ = self.by.send(unrecorded);
        }
    }

    /// Counts `dropped` records lost, which ends what a recording gives of the log.
    fn lost(&self, dropped: NonZeroU64) {
        log::warning!(
            Category::Recording,
            dropped,
            "keys were lost from this process's log, since their ring was full: a recording's log ends here"
        );
        self.lines.lost(dropped);
    }

    /// Writes the records left once the hook has ended, and counts as lost
    /// those its end of the ring, `ended`, dropped after the last that fitted.
    pub(crate) fn end(&mut self, ended: &KeyRing) {
        self.drain();
        if let Some(dropped) = NonZeroU64::new(ended.dropped) {
            self.lost(dropped);
        }
    }
}

/// The ring's two ends, for `recorder`, or none when it does not record.
pub(crate) fn ends(recorder: &'static Recorder) -> Option<(KeyRing, KeyRecords)> {
    if matches!(recorder, Recorder::Off { .. }) {
        return None;
    }
    let (ring, taken) = RingBuffer::new(RECORDS);
    Some((
        KeyRing { ring, dropped: 0 },
        KeyRecords {
            ring: taken,
            lines: Carrier::of(recorder),
            by: Carrier::of(recorder),
            recorder,
        },
    ))
}

/// The `key` line of a record.
fn record(raw: Raw, decided: Decided) -> Result<KeyRecord, serde_json::Error> {
    // A transition decided by no machine has no number of its own.
    let nothing = || Json::of(&serde_json::Map::new());
    let (seq, arrived, named, speech, read) = match decided {
        Decided::Undecided(at) => (None, at, DecidedAs::Undecided, None, nothing()?),
        Decided::PassedOn(at) => (None, at, DecidedAs::PassedOn, None, nothing()?),
        Decided::Machine {
            seq,
            at,
            named,
            speech,
            read,
        } => (Some(seq.get()), at, named, speech, Json::of(&read)?),
    };
    Ok(KeyRecord {
        seq,
        arrived,
        message: raw.message,
        vk: raw.vk,
        scan: raw.scan,
        flags: raw.flags,
        time: raw.time,
        extra: raw.extra,
        decision: Json::of(&named)?,
        speech: Json::of(&speech)?,
        read,
    })
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_input::{ActName, KeySpeechEffect, SpeechPost};
    use verbatim_log::LineKind;
    use verbatim_model::CoreReading;
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;
    use verbatim_test_log::{kinds, logged};

    use super::*;

    fn raw(vk: u32) -> Raw {
        Raw {
            message: 0x100,
            vk,
            scan: 0x48,
            flags: 1,
            time: 500,
            extra: 0,
        }
    }

    /// Each key the hook pushed is written as a `key` line when Core's
    /// shell drains the ring, with its decision and what it read; a record
    /// that found the ring full is counted in a `gap` before the next that
    /// fitted, and those dropped after the last that fitted when the hook
    /// ends, before the log's next line.
    #[test]
    fn each_key_pushed_is_written_when_drained() {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap();
        let (mut ring, mut records) = ends(memory.recorder).unwrap();
        let _ = ring.push(raw(0x26), Decided::PassedOn(9));
        let _ = ring.push(
            raw(0x28),
            Decided::Machine {
                seq: KeySeq::new(1),
                at: 9,
                named: DecidedAs::Swallow {
                    act: ActName::Gesture,
                },
                speech: Some(ToldSpeech {
                    effect: KeySpeechEffect::Cancel,
                    post: SpeechPost::Refused { os_error: Some(8) },
                }),
                read: KeyRead {
                    alts_down: None,
                    composes: None,
                    core: CoreReading::Busy {
                        since: NonZeroU64::new(40).unwrap(),
                        counter: 52,
                    },
                    num_lock: true,
                    table: verbatim_input::TableGeneration::FIRST,
                    view: None,
                    window: Some(7),
                },
            },
        );
        ring.dropped = 2;
        let _ = ring.push(raw(0x41), Decided::Undecided(9));
        records.drain();
        ring.dropped = 3;
        records.end(&ring);
        Carrier::of(memory.recorder).key(|| record(raw(0x42), Decided::PassedOn(9)));
        assert_eq!(
            memory.written().unwrap(),
            [
                (
                    "key",
                    r#"{"seq":null,"arrived":9,"message":256,"vk":38,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"passed on"},"speech":null,"read":{}}"#.to_owned()
                ),
                (
                    "key",
                    r#"{"seq":1,"arrived":9,"message":256,"vk":40,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"swallow","act":"gesture"},"speech":{"effect":"cancel","post":{"refused":{"os_error":8}}},"read":{"alts_down":null,"composes":null,"core":{"busy":{"since":40,"counter":52}},"num_lock":true,"table":1,"view":null,"window":7}}"#.to_owned()
                ),
                ("gap", r#"{"lost":2}"#.to_owned()),
                (
                    "key",
                    r#"{"seq":null,"arrived":9,"message":256,"vk":65,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"undecided"},"speech":null,"read":{}}"#.to_owned()
                ),
                ("gap", r#"{"lost":3}"#.to_owned()),
                (
                    "key",
                    r#"{"seq":null,"arrived":9,"message":256,"vk":66,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"passed on"},"speech":null,"read":{}}"#.to_owned()
                ),
            ]
        );
    }

    /// The push that fills half the ring says so; pushes before and past it do
    /// not.
    #[test]
    fn half_a_ring_of_records_is_told_once() {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap();
        let (mut ring, _records) = ends(memory.recorder).unwrap();
        let told: Vec<_> = (1..=RECORDS)
            .filter(|_| ring.push(raw(0x26), Decided::PassedOn(9)) == Filled::Half)
            .collect();
        assert_eq!(told, [HALF]);
    }

    /// A record that finds the ring full is counted in a `gap` before the next
    /// record that fits; and one dropped after the last that fitted is told at
    /// the hook's end, and counted before the log's next line. A warning says so.
    /// Each is counted once.
    #[test]
    fn a_full_ring_leaves_a_gap() {
        let full = |end: bool| {
            let memory = Memory::start(LogId::Core {
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::MIN,
            })
            .unwrap();
            let (mut ring, mut records) = ends(memory.recorder).unwrap();
            for _ in 0..RECORDS + 2 {
                let _ = ring.push(raw(0x26), Decided::PassedOn(9));
            }
            records.drain();
            if end {
                let ((), lines) = logged(|| records.end(&ring));
                assert_eq!(kinds(&lines), [LineKind::Warning]);
                Carrier::of(memory.recorder).key(|| record(raw(0x42), Decided::PassedOn(9)));
            } else {
                let _ = ring.push(raw(0x26), Decided::PassedOn(9));
                let ((), lines) = logged(|| records.drain());
                assert_eq!(kinds(&lines), [LineKind::Warning]);
                assert_eq!(memory.written().unwrap().len(), RECORDS + 2);
                let _ = ring.push(raw(0x26), Decided::PassedOn(9));
                records.end(&ring);
            }
            let written = memory.written().unwrap();
            assert_eq!(written[RECORDS], ("gap", r#"{"lost":2}"#.to_owned()));
            let after = written[RECORDS + 1..].iter().map(|(kind, _)| *kind);
            let keys = if end { 1 } else { 2 };
            assert_eq!(after.collect::<Vec<_>>(), vec!["key"; keys]);
        };
        full(false);
        full(true);
    }
}
