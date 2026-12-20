//! The keyboard hook's stand-in:
//! each recorded key decided again by the product's `DecisionMachine` from
//! what its decision read, its decision held against the recorded one,
//! and what reaches Core kept for Core's `take` of it. Core's
//! responsiveness is judged again from the busy stamp and counter the hook
//! recorded, by the one Core activity limit, never read live.

use std::collections::BTreeMap;

use std::num::NonZeroU64;
use verbatim_config::Settings;
use verbatim_core_shell_logic::start::KeysStart;
use verbatim_input::extra::{passed_on_sequence, source_of};
use verbatim_input::state::Act;
use verbatim_input::{DecisionMachine, HoldPermit, HookedKey, KeyEvent, KeyInput, Verdict};

use verbatim_model::{CoreReading, GestureParseError, HookForeground, KeySeq, WindowHandle};
use verbatim_recording::line::KeyRecord;

/// The `LLKHF_EXTENDED` flag of a key's record.
const EXTENDED: u32 = 0x01;
/// The `LLKHF_INJECTED` flag.
const INJECTED: u32 = 0x10;
/// The `LLKHF_UP` flag.
const UP: u32 = 0x80;

/// What the hook's decision read, as its record writes it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    num_lock: bool,
    view: Option<HookForeground>,
    window: Option<isize>,
    core: CoreReading,
}

/// The hook's stand-in.
#[derive(Debug)]
pub struct Keys {
    machine: DecisionMachine,
    /// The performance counter's frequency, from Core's log's header.
    frequency: NonZeroU64,
    last_key: KeySeq,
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
        Ok(Self {
            machine: DecisionMachine::new(config, tables.gesture_map()),
            frequency,
            last_key: KeySeq::NONE_YET,
            hooked: BTreeMap::new(),
        })
    }

    /// Decides the key `record` holds, as the hook did; `Err` with what
    /// differs when the decision is not the recorded one.
    ///
    /// # Errors
    ///
    /// The decision, or its key's number, is not the recorded one.
    pub fn decide(&mut self, record: &KeyRecord) -> Result<(), String> {
        let recorded: serde_json::Value =
            serde_json::from_str(record.decision.text()).map_err(|error| error.to_string())?;
        if let Some(place) = passed_on_sequence(record.extra) {
            self.machine.passed_on(place);
            return same(&recorded, &serde_json::json!({"decision": "passed on"}));
        }
        if recorded == serde_json::json!({"decision": "undecided"}) {
            return Ok(());
        }
        let read: Read = serde_json::from_str(record.read.text())
            .map_err(|error| format!("its read: {error}"))?;
        let vk = u16::try_from(record.vk)
            .map_err(|error| format!("virtual key {}: {error}", record.vk))?;
        let event = KeyEvent {
            vk,
            scan_code: record.scan,
            extended: record.flags & EXTENDED != 0,
            injected: record.flags & INJECTED != 0,
            pressed: record.flags & UP == 0,
        };
        // Which Alt keys were down at a desktop switch is not recorded: the
        // view's switch count is taken with none.
        if let Some(view) = read.view {
            self.machine.desktop(view.desktop_switches, Vec::new);
        }
        // The window in front was read where the gate lets the hook read
        // it; a read the gate does not match is a departure.
        let gated = HoldPermit::gate(read.view, self.machine.has_outstanding());
        let permit = match (gated, read.window) {
            (None, None) => HoldPermit::None,
            (Some(view), Some(window)) => {
                WindowHandle::new(window).map_or(HoldPermit::None, |front| {
                    // An input method's composition is not recorded.
                    HoldPermit::for_window(view, front, vk, || false)
                })
            }
            (Some(_), None) => {
                return Err("the hook read no window in front where the gate reads it".to_owned());
            }
            (None, Some(_)) => {
                return Err("the hook read the window in front where the gate does not".to_owned());
            }
        };
        let source = source_of(record.extra);
        let decision = self.machine.on_key(KeyInput {
            event,
            now: record.arrived,
            num_lock: read.num_lock,
            source,
            permit,
            may_mask: read.view.is_some_and(|view| view.holds_keys),
            core: read.core.responsiveness(self.frequency),
        });
        if event.pressed {
            self.last_key = KeySeq::after(self.last_key);
        }
        if record.seq != Some(self.last_key.get()) {
            return Err(format!(
                "key {:?} was numbered {}",
                record.seq,
                self.last_key.get()
            ));
        }
        let act = match &decision.act {
            Act::Swallowed => "swallowed",
            Act::Gesture { .. } => "gesture",
            Act::Held { .. } => "held",
            Act::Reaches { .. } => "reaches",
            Act::Shared { .. } => "shared",
        };
        let passed = decision.verdict() == Verdict::Pass;
        let decided = serde_json::json!({
            "decision": if passed { "pass" } else { "swallow" },
            "act": act,
        });
        if let Some(hooked) =
            HookedKey::for_core(self.last_key, record.arrived, event, source, decision)
        {
            self.hooked.insert(self.last_key.get(), hooked);
        }
        same(&recorded, &decided)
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

/// Whether the replayed decision is the recorded one.
fn same(recorded: &serde_json::Value, replayed: &serde_json::Value) -> Result<(), String> {
    if recorded == replayed {
        Ok(())
    } else {
        Err(format!("decided {replayed}, recorded {recorded}"))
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
