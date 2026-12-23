//! The keyboard hook's records for a run's recording:
//! each key event as the hook
//! received it, the key number it minted, its decision and the shared
//! facts the decision read. The hook thread may neither log nor wait, so
//! with recording on it pushes each record into a ring of its own before it
//! posts anything of the key; Core's shell drains it each time it has taken
//! Core's hook ring, before that ring's `take` lines, and at Core's end,
//! writing each as a `key` line. Releases and swallowed repeats post Core
//! nothing, so the push that fills half the ring posts Core's port one
//! empty wake of the hook's ring ([`RingWaker`]), at which Core drains the
//! records as at a post. A record that finds the ring full all the same,
//! Core not having run for half a ring of keys, is dropped, never a key, and
//! reaches the recorder as lost, counted in a `gap` line, where a
//! recording's log ends.

use std::num::NonZeroU64;

use rtrb::{Consumer, Producer, RingBuffer};
use verbatim_input::deciding::{DecidedAs, KeyRead};
use verbatim_log::{self as log, Category};
use verbatim_model::KeySeq;
use verbatim_process::link::RingWaker;
use verbatim_recording::line::{Json, KeyRecord};
use verbatim_recording::recorder::{Carrier, KeyLines as _, Recorder, carrier};

/// How many records the ring holds: more keys than a stalled Core can be
/// sent in its own ring.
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
        /// What the decision read.
        read: KeyRead,
    },
}

/// How many records the ring holds when the hook wakes Core to drain it.
const HALF: usize = RECORDS / 2;

/// The hook thread's end of the ring, and the wake of Core's hook ring it
/// posts at half full. It holds no recorder, so the hook writes no line.
pub(crate) struct KeyRing {
    ring: Producer<(Raw, Decided, u64)>,
    dropped: u64,
    wake: RingWaker,
}

impl KeyRing {
    /// Pushes a key's record, unless the ring is full; the push that makes
    /// it half full wakes Core. A wake the port refuses, which only a system
    /// out of memory does, leaves the records for Core's next wake.
    pub(crate) fn push(&mut self, raw: Raw, decided: Decided) {
        match self.ring.push((raw, decided, self.dropped)) {
            Ok(()) => {
                self.dropped = 0;
                if RECORDS.saturating_sub(self.ring.slots()) == HALF {
                    let _ = self.wake.wake();
                }
            }
            Err(rtrb::PushError::Full(_)) => self.dropped = self.dropped.saturating_add(1),
        }
    }
}

/// Core's end of the ring, which writes each record.
pub struct KeyRecords {
    ring: Consumer<(Raw, Decided, u64)>,
    lines: Carrier<carrier::Keys>,
}

impl std::fmt::Debug for KeyRecords {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("KeyRecords")
    }
}

impl KeyRecords {
    /// Writes every record in the ring as a `key` line.
    pub fn drain(&mut self) {
        while let Ok((raw, decided, dropped)) = self.ring.pop() {
            if let Some(dropped) = NonZeroU64::new(dropped) {
                self.lost(dropped);
            }
            self.lines.key(|| record(raw, decided));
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

/// The ring's two ends, for `recorder`, the hook's posting `wake` at half
/// full, or none when it does not record.
pub(crate) fn ends(recorder: &'static Recorder, wake: RingWaker) -> Option<(KeyRing, KeyRecords)> {
    if matches!(recorder, Recorder::Off) {
        return None;
    }
    let (ring, taken) = RingBuffer::new(RECORDS);
    Some((
        KeyRing {
            ring,
            dropped: 0,
            wake,
        },
        KeyRecords {
            ring: taken,
            lines: Carrier::of(recorder),
        },
    ))
}

/// A wake of a port no test reads, for a test that does not count wakes.
#[cfg(test)]
pub(crate) fn unread_wake() -> RingWaker {
    let mut port = verbatim_process::link::RootPort::<()>::new().expect("a port");
    let (poster, _taker) = port.ring::<()>(1).expect("a ring");
    poster.waker()
}

/// The `key` line of a record.
fn record(raw: Raw, decided: Decided) -> Result<KeyRecord, serde_json::Error> {
    // A transition decided by no machine has no number of its own.
    let nothing = || Json::of(&serde_json::Map::new());
    let (seq, arrived, named, read) = match decided {
        Decided::Undecided(at) => (None, at, DecidedAs::Undecided, nothing()?),
        Decided::PassedOn(at) => (None, at, DecidedAs::PassedOn, nothing()?),
        Decided::Machine {
            seq,
            at,
            named,
            read,
        } => (Some(seq.get()), at, named, Json::of(&read)?),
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
        read,
    })
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_input::ActName;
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
        let (mut ring, mut records) = ends(memory.recorder, unread_wake()).unwrap();
        ring.push(raw(0x26), Decided::PassedOn(9));
        ring.push(
            raw(0x28),
            Decided::Machine {
                seq: KeySeq::new(1),
                at: 9,
                named: DecidedAs::Swallow {
                    act: ActName::Gesture,
                },
                read: KeyRead {
                    alts_down: None,
                    composes: None,
                    core: CoreReading::Busy {
                        since: NonZeroU64::new(40).unwrap(),
                        counter: 52,
                    },
                    num_lock: true,
                    view: None,
                    window: Some(7),
                },
            },
        );
        ring.dropped = 2;
        ring.push(raw(0x41), Decided::Undecided(9));
        records.drain();
        ring.dropped = 3;
        records.end(&ring);
        Carrier::of(memory.recorder).key(|| record(raw(0x42), Decided::PassedOn(9)));
        assert_eq!(
            memory.written().unwrap(),
            [
                (
                    "key",
                    r#"{"seq":null,"arrived":9,"message":256,"vk":38,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"passed on"},"read":{}}"#.to_owned()
                ),
                (
                    "key",
                    r#"{"seq":1,"arrived":9,"message":256,"vk":40,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"swallow","act":"gesture"},"read":{"alts_down":null,"composes":null,"core":{"busy":{"since":40,"counter":52}},"num_lock":true,"view":null,"window":7}}"#.to_owned()
                ),
                ("gap", r#"{"lost":2}"#.to_owned()),
                (
                    "key",
                    r#"{"seq":null,"arrived":9,"message":256,"vk":65,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"undecided"},"read":{}}"#.to_owned()
                ),
                ("gap", r#"{"lost":3}"#.to_owned()),
                (
                    "key",
                    r#"{"seq":null,"arrived":9,"message":256,"vk":66,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"passed on"},"read":{}}"#.to_owned()
                ),
            ]
        );
    }

    /// The push that fills half the ring posts one empty wake of Core's
    /// hook ring, which Core's taker takes as the ring's wake and finds
    /// nothing new in; pushes before and past it post none.
    #[test]
    fn half_a_ring_of_records_wakes_core_once() {
        use std::time::Duration;
        use verbatim_process::link::{RootPort, Woke};
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap();
        let mut port = RootPort::<()>::new().unwrap();
        let (poster, mut taker) = port.ring::<u8>(1).unwrap();
        let (mut ring, _records) = ends(memory.recorder, poster.waker()).unwrap();
        let unwoken = |port: &mut RootPort<()>| {
            assert!(matches!(
                port.wait(Some(Duration::ZERO)).unwrap(),
                Woke::Due
            ));
        };
        for _ in 1..HALF {
            ring.push(raw(0x26), Decided::PassedOn(9));
        }
        unwoken(&mut port);
        ring.push(raw(0x26), Decided::PassedOn(9));
        match port.wait(Some(Duration::ZERO)).unwrap() {
            Woke::Io(completion) => {
                assert!(taker.woke(&completion));
                assert_eq!(taker.take().len(), 0);
            }
            other @ (Woke::Inbox(_) | Woke::Due) => panic!("no wake: {other:?}"),
        }
        for _ in 0..HALF {
            ring.push(raw(0x26), Decided::PassedOn(9));
        }
        unwoken(&mut port);
    }

    /// A record that finds the ring full is counted in a `gap` before the next
    /// record that fits; and one dropped after the last that fitted is told at
    /// the hook's end, and counted before the log's next line. A warning says so.
    #[test]
    fn a_full_ring_leaves_a_gap() {
        let full = |end: bool| {
            let memory = Memory::start(LogId::Core {
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::MIN,
            })
            .unwrap();
            let (mut ring, mut records) = ends(memory.recorder, unread_wake()).unwrap();
            for _ in 0..=RECORDS {
                ring.push(raw(0x26), Decided::PassedOn(9));
            }
            records.drain();
            if end {
                let ((), lines) = logged(|| records.end(&ring));
                assert_eq!(kinds(&lines), [LineKind::Warning]);
                Carrier::of(memory.recorder).key(|| record(raw(0x42), Decided::PassedOn(9)));
            } else {
                ring.push(raw(0x26), Decided::PassedOn(9));
                let ((), lines) = logged(|| records.drain());
                assert_eq!(kinds(&lines), [LineKind::Warning]);
            }
            let written = memory.written().unwrap();
            assert_eq!(written.len(), RECORDS + 2);
            assert_eq!(written[RECORDS], ("gap", r#"{"lost":1}"#.to_owned()));
        };
        full(false);
        full(true);
    }
}
