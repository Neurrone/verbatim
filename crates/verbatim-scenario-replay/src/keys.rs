//! The keyboard hook's stand-in (`docs/design/recording.md`, section 5.3):
//! each recorded key decided again by the product's `DecisionMachine` from
//! what its decision read, its decision held against the recorded one,
//! and what reaches Core kept for Core's `take` of it.

use std::collections::BTreeMap;

use verbatim_input::extra::{passed_on_sequence, source_of};
use verbatim_input::state::Act;
use verbatim_input::{
    DecisionConfig, DecisionMachine, HoldPermit, HookedKey, KeyEvent, KeyInput, KeyboardLayout,
    Tables, Verdict,
};
use verbatim_model::{GestureId, GestureParseError, HookForeground, KeySeq};
use verbatim_recording::line::KeyRecord;

/// The `LLKHF_EXTENDED` flag of a key's record.
const EXTENDED: u32 = 0x01;
/// The `LLKHF_INJECTED` flag.
const INJECTED: u32 = 0x10;
/// The `LLKHF_UP` flag.
const UP: u32 = 0x80;

/// What the hook's decision read, as its record writes it.
#[derive(Debug, serde::Deserialize)]
struct Read {
    num_lock: bool,
    view: Option<HookForeground>,
    window: Option<isize>,
}

/// The hook's stand-in.
#[derive(Debug)]
pub struct Keys {
    machine: DecisionMachine,
    last_key: KeySeq,
    /// What each key gives Core, by its number, until Core takes it.
    hooked: BTreeMap<u64, HookedKey>,
}

impl Keys {
    /// The hook with the desktop layout's tables.
    ///
    /// # Errors
    ///
    /// When the menu's gesture does not parse.
    pub fn new() -> Result<Self, GestureParseError> {
        let show_menu = GestureId::parse("kb:verbatim+v")?;
        let tables = Tables::for_layout(KeyboardLayout::Desktop, show_menu);
        Ok(Self {
            machine: DecisionMachine::new(DecisionConfig::default(), tables.gesture_map()),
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
        // view's switch count is taken with none (the crate guide's
        // "Limits").
        if let Some(view) = read.view {
            self.machine.desktop(view.desktop_switches, Vec::new);
        }
        let outstanding = self.machine.has_outstanding();
        let permit = read
            .view
            .filter(|view| view.holds_keys && (view.focus_text.has_text() || outstanding))
            .filter(|view| read.window == Some(isize::from(view.window)))
            // An input method's composition is not recorded (the crate
            // guide's "Limits").
            .map_or(HoldPermit::None, |view| {
                HoldPermit::in_front(view.focus_text, vk, || false)
            });
        let source = source_of(record.extra);
        let decision = self.machine.on_key(KeyInput {
            event,
            now: record.arrived,
            num_lock: read.num_lock,
            source,
            permit,
            may_mask: read.view.is_some_and(|view| view.holds_keys),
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

/// Whether the replayed decision is the recorded one.
fn same(recorded: &serde_json::Value, replayed: &serde_json::Value) -> Result<(), String> {
    if recorded == replayed {
        Ok(())
    } else {
        Err(format!("decided {replayed}, recorded {recorded}"))
    }
}
