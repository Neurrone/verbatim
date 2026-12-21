//! The keyboard hook's stand-in:
//! each recorded key decided again by the body the live hook runs
//! (`verbatim_input::deciding`) from what its decision read, its decision
//! and its reads held against the recorded ones, and what reaches Core kept
//! for Core's `take` of it.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use verbatim_config::Settings;
use verbatim_core_shell_logic::start::KeysStart;
use verbatim_input::deciding::{
    AltsDown, Decided, DecidedAs, FLAG_UP, KeyDecider, KeyRead, KeyReads,
};
use verbatim_input::{HookedKey, KeyEvent};
use verbatim_model::{CoreReading, GestureParseError, HookForeground, WindowHandle};
use verbatim_recording::line::KeyRecord;

/// What the hook's decision read, from its record.
struct RecordedReads {
    arrived: u64,
    /// Its reads, or why they do not read back.
    read: Result<KeyRead, String>,
    frequency: NonZeroU64,
}

impl RecordedReads {
    /// The read `field` gives, or that the hook made no such read of
    /// `what`.
    fn made<T>(&self, what: &str, field: impl FnOnce(KeyRead) -> Option<T>) -> Result<T, String> {
        let read = self.read.clone()?;
        field(read).ok_or_else(|| format!("the hook read no {what} where the replay asks it"))
    }
}

impl KeyReads for RecordedReads {
    /// Why the record does not give it.
    type Missed = String;

    fn now(&self) -> Result<u64, String> {
        Ok(self.arrived)
    }

    fn view(&self) -> Result<Option<HookForeground>, String> {
        self.read.clone().map(|read| read.view)
    }

    fn alts_down(&self) -> Result<AltsDown, String> {
        self.made("Alt keys physically down", |read| read.alts_down)
    }

    fn front(&self) -> Result<isize, String> {
        self.made("window in front", |read| read.window)
    }

    fn composes(&self, _: WindowHandle, _: HookForeground) -> Result<bool, String> {
        self.made("input method's composition", |read| read.composes)
    }

    fn num_lock(&self) -> Result<bool, String> {
        self.read.clone().map(|read| read.num_lock)
    }

    fn core(&self) -> Result<CoreReading, String> {
        self.read.clone().map(|read| read.core)
    }

    fn frequency(&self) -> NonZeroU64 {
        self.frequency
    }
}

/// The hook's stand-in.
#[derive(Debug)]
pub struct Keys {
    decider: KeyDecider,
    /// The performance counter's frequency, from Core's log's header.
    frequency: NonZeroU64,
    /// What each key gives Core, by its number, until Core takes it.
    hooked: BTreeMap<u64, HookedKey>,
}

impl Keys {
    /// The hook as `settings` start it, by Core's own start of it, its
    /// counter reads at `frequency` counts a second.
    ///
    /// # Errors
    ///
    /// When the menu's gesture does not parse.
    pub fn new(settings: &Settings, frequency: NonZeroU64) -> Result<Self, GestureParseError> {
        let (config, tables) = KeysStart::new(settings)?.into_parts();
        let decider = KeyDecider::new(config, tables.gesture_map());
        Ok(Self::over(decider, frequency))
    }

    /// The hook deciding with `decider`, its counter reads at `frequency`
    /// counts a second.
    #[must_use]
    pub const fn over(decider: KeyDecider, frequency: NonZeroU64) -> Self {
        Self {
            decider,
            frequency,
            hooked: BTreeMap::new(),
        }
    }

    /// Decides the key `record` holds, as the hook did; `Err` with what
    /// differs when the decision is not the recorded one.
    ///
    /// # Errors
    ///
    /// The decision, or its key's number, is not the recorded one.
    pub fn decide(&mut self, record: &KeyRecord) -> Result<(), String> {
        let recorded: DecidedAs =
            serde_json::from_str(record.decision.text()).map_err(|error| error.to_string())?;
        // Only the message Windows gave it says so, which no line holds.
        if recorded == DecidedAs::Undecided {
            return Ok(());
        }
        let pressed = record.flags & FLAG_UP == 0;
        let event = KeyEvent::hooked(record.vk, record.scan, record.flags, pressed)
            .ok_or_else(|| format!("virtual key {}, which no hook decides", record.vk))?;
        let reads = RecordedReads {
            arrived: record.arrived,
            read: serde_json::from_str(record.read.text())
                .map_err(|error| format!("its read: {error}")),
            frequency: self.frequency,
        };
        let decided = match self.decider.decide((event, record.extra), &reads)? {
            Decided::PassedOn => return same("decided", &recorded, &DecidedAs::PassedOn),
            Decided::Key(decided) => decided,
        };
        let key = decided.key.get();
        if let Some(hooked) = decided.for_core() {
            self.hooked.insert(key, hooked);
        }
        same("numbered", &record.seq, &Some(key))?;
        same("decided", &recorded, &decided.named())?;
        same("read for the decision", &reads.read?, &decided.read)
    }

    /// What key `seq` gave Core, taken once.
    pub fn take(&mut self, seq: u64) -> Option<HookedKey> {
        self.hooked.remove(&seq)
    }
}

/// Where the keys Core takes come from in the replay
/// (`docs/design/trace.md`, "The hook has no part").
#[derive(Debug)]
pub enum Hook {
    /// From Core's start: the stand-in decides each key again from its
    /// `key` line, and what it gives Core must be what Core's `take`
    /// recorded, whole.
    Decided(Box<Keys>),
    /// From a later root part, whose hook state no part holds: each key
    /// is taken as Core's `take` recorded it.
    Taken,
}

impl Hook {
    /// What reaches Core of the key Core's `take` recorded as `told`.
    ///
    /// # Errors
    ///
    /// The stand-in gave Core no input of that key, or another one.
    pub fn reached(&mut self, told: HookedKey) -> Result<HookedKey, String> {
        let keys = match self {
            Self::Taken => return Ok(told),
            Self::Decided(keys) => keys,
        };
        let seq = told.key().get();
        match keys.take(seq) {
            Some(decided) if decided == told => Ok(decided),
            Some(decided) => Err(format!(
                "key {seq} reached Core otherwise: replayed {decided:?}, recorded {told:?}"
            )),
            None => Err(format!(
                "key {seq}, which the replay's hook gave Core no input of"
            )),
        }
    }
}

/// Whether what the replay made, `what` of a key, is the recorded one.
fn same<T: PartialEq + std::fmt::Debug>(
    what: &str,
    recorded: &T,
    replayed: &T,
) -> Result<(), String> {
    if recorded == replayed {
        Ok(())
    } else {
        Err(format!("{what} {replayed:?}, recorded {recorded:?}"))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_recording::line::Json;

    use super::*;

    const FREQUENCY: NonZeroU64 = NonZeroU64::new(10_000_000).unwrap();

    /// Caps Lock's press, numbered `seq`, as the hook recorded it: its
    /// decision `decided`, and what it read of Core's thread, `core`.
    fn caps(seq: u64, core: CoreReading, decided: &serde_json::Value) -> KeyRecord {
        KeyRecord {
            seq: Some(seq),
            arrived: 1,
            vk: 0x14,
            scan: 0x3A,
            flags: 0,
            time: 0,
            extra: 0,
            decision: Json::of(decided).unwrap(),
            read: Json::of(&serde_json::json!({
                "num_lock": false, "view": null, "window": null, "core": core,
            }))
            .unwrap(),
        }
    }

    /// The replay judges Core's responsiveness from the stamp and counter
    /// the hook recorded, by the header's frequency: the Verbatim modifier
    /// is swallowed while Core waits and passes around it past the Core
    /// activity limit; a record judged otherwise is a departure.
    #[test]
    fn core_s_responsiveness_is_judged_from_the_recorded_reads() {
        let mut keys = Keys::new(&Settings::default(), FREQUENCY).unwrap();
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let passed = serde_json::json!({"decision": "pass", "act": "reaches"});
        assert_eq!(
            keys.decide(&caps(1, CoreReading::Waiting, &swallowed)),
            Ok(())
        );
        let past = CoreReading::Busy {
            since: NonZeroU64::new(100).unwrap(),
            counter: 100 + 2 * FREQUENCY.get(),
        };
        assert_eq!(keys.decide(&caps(2, past, &passed)), Ok(()));
        assert!(
            keys.decide(&caps(3, CoreReading::Waiting, &passed))
                .is_err()
        );
    }

    /// From Core's start, the key Core's `take` recorded must be the one
    /// the stand-in gives, whole: one differing only in its time is a miss.
    #[test]
    fn a_key_reaching_core_otherwise_than_its_take_is_a_miss() {
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let decide = || {
            let mut keys = Keys::new(&Settings::default(), FREQUENCY).unwrap();
            keys.decide(&caps(1, CoreReading::Waiting, &swallowed))
                .unwrap();
            let decided = keys.hooked.get(&1).cloned().unwrap();
            (Hook::Decided(Box::new(keys)), decided)
        };
        let (mut hook, decided) = decide();
        assert_eq!(hook.reached(decided.clone()), Ok(decided.clone()));
        let mut told = serde_json::to_value(&decided).unwrap();
        told["at_us"] = serde_json::json!(2);
        let told: HookedKey = serde_json::from_value(told).unwrap();
        let (mut hook, _) = decide();
        assert!(hook.reached(told.clone()).is_err());
        assert_eq!(Hook::Taken.reached(told.clone()), Ok(told));
    }
}
