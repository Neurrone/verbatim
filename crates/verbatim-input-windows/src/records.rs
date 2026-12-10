//! The keyboard hook's records for a run's recording
//! (`docs/design/recording.md`, section 3.4): each key event as the hook
//! received it, the key number it minted, its decision and the shared
//! facts the decision read. The hook thread may neither log nor block, so
//! with recording on it pushes each record into a ring of its own, with no
//! wake; Core's shell drains it each time it takes Core's hook ring and at
//! Core's end, writing each as a `key` line. A record that finds the ring
//! full is dropped, never a key, and counted in the next that fits.

use rtrb::{Consumer, Producer, RingBuffer};
use serde_json::json;
use verbatim_model::{HookForeground, KeySeq};
use verbatim_recording::line::{Json, KeyRecord};
use verbatim_recording::recorder::{Observed, Recorder};

/// How many records the ring holds: more keys than a stalled Core can be
/// sent in its own ring.
const RECORDS: usize = 1024;

/// A key event as the hook received it, from its `KBDLLHOOKSTRUCT`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Raw {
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
    /// When it arrived, on the run's clock.
    pub(crate) arrived: u64,
}

/// What the hook decided of a key and what the decision read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Decided {
    /// A transition the hook passes on without deciding: a message or key
    /// code Windows does not document, or a key while another is being
    /// decided.
    Undecided,
    /// A key Verbatim passes on itself, read nothing.
    PassedOn,
    /// A key the machine decided.
    Machine {
        /// Its key number.
        seq: KeySeq,
        /// Whether it passed.
        passed: bool,
        /// What it did.
        act: &'static str,
        /// Core's view of the window in front, as read.
        view: Option<HookForeground>,
        /// The window in front, when the permit read it.
        window: Option<isize>,
        /// Num Lock's state, as read.
        num_lock: bool,
    },
}

/// The hook thread's end of the ring.
pub(crate) struct KeyRing {
    ring: Producer<(Raw, Decided, u64)>,
    dropped: u64,
}

impl KeyRing {
    /// Pushes a key's record, unless the ring is full.
    pub(crate) fn push(&mut self, raw: Raw, decided: Decided) {
        match self.ring.push((raw, decided, self.dropped)) {
            Ok(()) => self.dropped = 0,
            Err(rtrb::PushError::Full(_)) => self.dropped = self.dropped.saturating_add(1),
        }
    }
}

/// Core's end of the ring, which writes each record.
pub struct KeyRecords {
    ring: Consumer<(Raw, Decided, u64)>,
    recorder: &'static Recorder,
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
            self.recorder
                .observe_json(|| Ok(Observed::Key(record(raw, decided, dropped)?)));
        }
    }
}

/// The ring's two ends, for `recorder`, or none when it does not record.
pub(crate) fn ends(recorder: &'static Recorder) -> Option<(KeyRing, KeyRecords)> {
    if matches!(recorder, Recorder::Off) {
        return None;
    }
    let (ring, taken) = RingBuffer::new(RECORDS);
    Some((
        KeyRing { ring, dropped: 0 },
        KeyRecords {
            ring: taken,
            recorder,
        },
    ))
}

/// The `key` line of a record.
fn record(raw: Raw, decided: Decided, dropped: u64) -> Result<KeyRecord, serde_json::Error> {
    // A transition decided by no machine has no number of its own.
    let none = KeySeq::NONE_YET.get();
    let (seq, decision, read) = match decided {
        Decided::Undecided => (none, json!({"decision": "undecided"}), json!({})),
        Decided::PassedOn => (none, json!({"decision": "passed on"}), json!({})),
        Decided::Machine {
            seq,
            passed,
            act,
            view,
            window,
            num_lock,
        } => (
            seq.get(),
            json!({"decision": if passed { "pass" } else { "swallow" }, "act": act}),
            json!({"view": view, "window": window, "num_lock": num_lock}),
        ),
    };
    Ok(KeyRecord {
        seq,
        arrived: raw.arrived,
        vk: raw.vk,
        scan: raw.scan,
        flags: raw.flags,
        time: raw.time,
        extra: u64::try_from(raw.extra).unwrap_or(u64::MAX),
        decision: Json::of(&decision)?,
        read: Json::of(&json!({"facts": read, "dropped_before": dropped}))?,
    })
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;

    use super::*;

    fn raw(vk: u32) -> Raw {
        Raw {
            vk,
            scan: 0x48,
            flags: 1,
            time: 500,
            extra: 0,
            arrived: 9,
        }
    }

    /// Each key the hook pushed is written as a `key` line when Core's
    /// shell drains the ring, with its decision and what it read; a record
    /// that found the ring full is counted in the next that fitted.
    #[test]
    fn each_key_pushed_is_written_when_drained() {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap();
        let (mut ring, mut records) = ends(memory.recorder).unwrap();
        ring.push(raw(0x26), Decided::PassedOn);
        ring.push(
            raw(0x28),
            Decided::Machine {
                seq: KeySeq::new(1),
                passed: false,
                act: "gesture",
                view: None,
                window: Some(7),
                num_lock: true,
            },
        );
        ring.dropped = 2;
        ring.push(raw(0x41), Decided::Undecided);
        records.drain();
        assert_eq!(
            memory.written().unwrap(),
            [
                (
                    "key",
                    r#"{"seq":0,"arrived":9,"vk":38,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"passed on"},"read":{"dropped_before":0,"facts":{}}}"#.to_owned()
                ),
                (
                    "key",
                    r#"{"seq":1,"arrived":9,"vk":40,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"act":"gesture","decision":"swallow"},"read":{"dropped_before":0,"facts":{"num_lock":true,"view":null,"window":7}}}"#.to_owned()
                ),
                (
                    "key",
                    r#"{"seq":0,"arrived":9,"vk":65,"scan":72,"flags":1,"time":500,"extra":0,"decision":{"decision":"undecided"},"read":{"dropped_before":2,"facts":{}}}"#.to_owned()
                ),
            ]
        );
    }
}
