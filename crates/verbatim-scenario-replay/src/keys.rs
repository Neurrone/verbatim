//! The keyboard hook's stand-in:
//! each recorded key decided again by the body the live hook runs
//! (`verbatim_input::deciding`) from what its decision read, its decision
//! and its reads held against the recorded ones, and what reaches Core kept
//! for Core's `take` of it.

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;

use verbatim_input::deciding::{
    AltsDown, Decided, DecidedAs, KeyDecider, KeyRead, KeyReads, Received,
};
use verbatim_input::{HookTable, HookedKey, KeySpeechEffect, KeyUse, TableGeneration};
use verbatim_model::{CoreReading, GestureId, HookForeground, WindowHandle};
use verbatim_recording::line::KeyRecord;

use crate::tables::Uses;

/// What a key's record says the hook told speech, as far as it is compared.
/// Its other fields, such as what became of the post, are for debugging and
/// not read, so none this build does not know fails a replay.
#[derive(serde::Deserialize)]
struct Told {
    effect: KeySpeechEffect,
}

/// What the hook's decision read, from its record.
struct RecordedReads<'a> {
    /// The tables the replayed Core gave the hook.
    tables: &'a BTreeMap<TableGeneration, (HookTable, Uses)>,
    arrived: u64,
    /// Its reads, or why they do not read back.
    read: Result<KeyRead, String>,
    frequency: NonZeroU64,
}

impl RecordedReads<'_> {
    /// The read `field` gives, or that the hook made no such read of
    /// `what`.
    fn made<T>(&self, what: &str, field: impl FnOnce(KeyRead) -> Option<T>) -> Result<T, String> {
        let read = self.read.clone()?;
        field(read).ok_or_else(|| format!("the hook read no {what} where the replay asks it"))
    }
}

impl KeyReads for RecordedReads<'_> {
    /// Why the record does not give it.
    type Missed = String;
    type Table<'a>
        = &'a HookTable
    where
        Self: 'a;

    /// The one the record names, whichever Core gave the hook since.
    fn table(&self) -> Result<&HookTable, String> {
        let named = self.read.clone()?.table;
        let table = self.tables.get(&named).map(|(table, _)| table);
        table.ok_or_else(|| format!("table {named}, which the replayed Core never gave the hook"))
    }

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
    /// Every table the replayed Core gave the hook, by generation, each with the
    /// recorded one's gestures, by which no key is decided.
    tables: BTreeMap<TableGeneration, (HookTable, Uses)>,
    /// The performance counter's frequency, from Core's log's header.
    frequency: NonZeroU64,
    /// Whether the recorded hook was a debug build's, from the same header.
    debug_build: bool,
    /// What the keys gave Core and Core has yet to take, in the hook's order,
    /// which is Core's. A release carries its press's number, so one number
    /// may be here twice.
    hooked: VecDeque<Given>,
}

/// A key the hook gave Core.
#[derive(Debug)]
struct Given {
    key: HookedKey,
    /// What it completes, and the table it was decided with.
    pressed: Pressed,
    /// When the hook received its next key, before which it had posted this one;
    /// none while there is none.
    next: Option<u64>,
}

/// The gesture a key completes, none for a key with no name, and the table it was
/// decided with.
type Pressed = (Option<GestureId>, TableGeneration);

impl Keys {
    /// The hook deciding with `decider`, installed with the table `first`,
    /// whose recorded gestures were `recorded`, its counter reads at
    /// `frequency` counts a second, in a debug build or a release one.
    #[must_use]
    pub fn over(
        decider: KeyDecider,
        (first, recorded): (HookTable, Uses),
        (frequency, debug_build): (NonZeroU64, bool),
    ) -> Self {
        Self {
            decider,
            tables: BTreeMap::from([(first.generation, (first, recorded))]),
            frequency,
            debug_build,
            hooked: VecDeque::new(),
        }
    }

    /// Keeps `table`, which the replayed Core gave the hook, for the keys that
    /// name it; its recorded gestures were `recorded`.
    pub fn publish(&mut self, table: HookTable, recorded: Uses) {
        self.tables.insert(table.generation, (table, recorded));
    }

    /// `why` the key that completes `gesture` was decided otherwise, with that
    /// gesture and what `table` does with it, as replayed and as recorded.
    fn otherwise(&self, why: &str, (gesture, table): &Pressed) -> String {
        let Some((gesture, (now, then))) = gesture.as_ref().zip(self.tables.get(table)) else {
            return why.to_owned();
        };
        let now = now.rules.gestures.use_of(gesture);
        let now = now.map_or_else(|| "no use".to_owned(), |now: KeyUse| now.to_string());
        let then = then.get(gesture.as_str()).map_or("no use", String::as_str);
        format!("{gesture}: {why}; in table {table} it has {now}, recorded {then}")
    }

    /// Decides the key `record` holds, as the hook did; `Err` with what
    /// differs when the decision is not the recorded one.
    ///
    /// # Errors
    ///
    /// The decision, or its key's number, is not the recorded one.
    pub fn decide(&mut self, record: &KeyRecord) -> Result<(), String> {
        for given in self.hooked.iter_mut().rev() {
            if given.next.is_some() {
                break;
            }
            given.next = Some(record.arrived);
        }
        let recorded: DecidedAs =
            serde_json::from_str(record.decision.text()).map_err(|error| error.to_string())?;
        let received = Received::of(
            record.message,
            (record.vk, record.scan, record.flags),
            record.extra,
            self.debug_build,
        );
        let Received::Key(event) = received else {
            return same("decided", &recorded, &DecidedAs::Undecided);
        };
        if recorded == DecidedAs::Undecided {
            return Err(format!("decided as {event:?}, recorded {recorded:?}"));
        }
        let reads = RecordedReads {
            tables: &self.tables,
            arrived: record.arrived,
            read: serde_json::from_str(record.read.text())
                .map_err(|error| format!("its read: {error}")),
            frequency: self.frequency,
        };
        let gesture = |decider: &KeyDecider, table| {
            let (table, _) = self.tables.get(&table)?;
            decider.machine().gesture_of(event, &table.rules)
        };
        // A release's is asked before its key's record goes with it.
        let read = reads.read.as_ref().ok().filter(|_| !event.pressed);
        let released = read.and_then(|read| gesture(&self.decider, read.table));
        let decided = match self.decider.decide((event, record.extra), &reads)? {
            Decided::PassedOn => return same("decided", &recorded, &DecidedAs::PassedOn),
            Decided::Key(decided) => decided,
        };
        let key = decided.key.get();
        let table = decided.read.table;
        let gesture = if event.pressed {
            gesture(&self.decider, table)
        } else {
            released
        };
        let pressed = (gesture, table);
        let given = decided.for_core().map(|key| Given {
            key,
            pressed: pressed.clone(),
            next: None,
        });
        self.hooked.extend(given);
        same("numbered", &record.seq, &Some(key))?;
        let read = reads.read?;
        let told: Option<Told> = serde_json::from_str(record.speech.text())
            .map_err(|error| format!("what it told speech: {error}"))?;
        let told = told.map(|told| told.effect);
        same("decided", &recorded, &decided.named())
            .and_then(|()| same("read for the decision", &read, &decided.read))
            .and_then(|()| same("told speech", &told, &decided.decision.speech))
            .map_err(|why| self.otherwise(&why, &pressed))
    }

    /// What the hook gave Core and Core has not taken, each named, with when the
    /// hook received the key after it, if it did.
    pub(crate) fn left(&self) -> impl Iterator<Item = (String, Option<u64>)> {
        self.hooked.iter().map(|given| {
            let seq = given.key.key().get();
            let named = match &given.pressed.0 {
                Some(gesture) => format!("key {seq}, {gesture}"),
                None => format!("key {seq}"),
            };
            (named, given.next)
        })
    }

    /// What the hook gave Core next, taken once.
    pub fn take(&mut self) -> Option<HookedKey> {
        self.hooked.pop_front().map(|given| given.key)
    }

    /// What the hook gave Core next, held against `told`, what Core's `take`
    /// recorded.
    fn reached(&mut self, told: &HookedKey) -> Result<HookedKey, String> {
        let seq = told.key().get();
        let Some(Given { key, pressed, .. }) = self.hooked.pop_front() else {
            return Err(format!(
                "key {seq}, which the replay's hook gave Core no input of"
            ));
        };
        if key == *told {
            return Ok(key);
        }
        let why = format!("key {seq} reached Core otherwise: replayed {key:?}, recorded {told:?}");
        // Another key's gesture is not this one's.
        Err(if key.key() == told.key() {
            self.otherwise(&why, &pressed)
        } else {
            why
        })
    }
}

/// Where the keys Core takes come from in the replay
/// (`books/dev/src/explanation/design/dumps.md`, "The hook has no part").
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
    /// The stand-in gave Core no input of that key, or another one: what differs,
    /// with the key's gesture and its use in both tables.
    pub fn reached(&mut self, told: &HookedKey) -> Result<HookedKey, String> {
        match self {
            Self::Taken => Ok(told.clone()),
            Self::Decided(keys) => keys.reached(told),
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
pub(crate) mod tests {
    use verbatim_config::{KeysChoice, Settings};
    use verbatim_core_shell_logic::start::KeysStart;
    use verbatim_input::{FromHook, GestureMap, HookRules};
    use verbatim_model::ModifierKeys;
    use verbatim_recording::line::Json;
    use verbatim_recording::recorder::{Carrier, Recorder, carrier};

    use super::*;

    const FREQUENCY: NonZeroU64 = NonZeroU64::new(10_000_000).unwrap();

    /// The hook as `settings` start it, recorded with the same table.
    pub(crate) fn keys_as(settings: &Settings) -> Keys {
        keys_counted(settings, FREQUENCY)
    }

    /// The same, of a process whose counter counts `frequency` a second.
    pub(crate) fn keys_counted(settings: &Settings, frequency: NonZeroU64) -> Keys {
        let off = Carrier::<carrier::Start>::of(&Recorder::Off);
        let first = KeysStart::new(settings).tell(&off);
        let named = |(gesture, key_use): (&GestureId, KeyUse)| {
            (gesture.as_str().to_owned(), key_use.to_string())
        };
        let recorded = first.rules.gestures.iter().map(named).collect();
        Keys::over(KeyDecider::fresh(), (first, recorded), (frequency, true))
    }

    /// Insert's press, numbered `seq`, as the hook recorded it: its
    /// decision `decided`, and what it read of Core's thread, `core`.
    pub(crate) fn insert(seq: u64, core: CoreReading, decided: &serde_json::Value) -> KeyRecord {
        KeyRecord {
            seq: Some(seq),
            arrived: 1,
            message: 0x100,
            vk: 0x2D,
            scan: 0x52,
            flags: 1,
            time: 0,
            extra: 0,
            decision: Json::of(decided).unwrap(),
            speech: Json::of(&serde_json::json!({"effect": "cancel", "post": "made"})).unwrap(),
            read: Json::of(&serde_json::json!({
                "num_lock": false, "table": 1, "view": null, "window": null, "core": core,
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
        let mut keys = keys_as(&Settings::default());
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let passed = serde_json::json!({"decision": "pass", "act": "reaches"});
        assert_eq!(
            keys.decide(&insert(1, CoreReading::Waiting, &swallowed)),
            Ok(())
        );
        let past = CoreReading::Busy {
            since: NonZeroU64::new(100).unwrap(),
            counter: 100 + 2 * FREQUENCY.get(),
        };
        assert_eq!(keys.decide(&insert(2, past, &passed)), Ok(()));
        assert!(
            keys.decide(&insert(3, CoreReading::Waiting, &passed))
                .is_err()
        );
    }

    /// A key recorded as not decided is held to what its line says Windows gave the
    /// hook: one pressed with Alt, whose message the hook knows, is a miss, and one
    /// of an undocumented message or key code is not decided here either. A debug
    /// build's fault key is not decided, and a release build's is.
    #[test]
    fn a_key_recorded_as_not_decided_is_judged_by_its_message() {
        let undecided = serde_json::json!({"decision": "undecided"});
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let given = |message: usize, extra: usize, decided: &serde_json::Value, debug| {
            let mut record = insert(1, CoreReading::Waiting, decided);
            (record.message, record.extra) = (message, extra);
            let mut keys = keys_as(&Settings::default());
            keys.debug_build = debug;
            keys.decide(&record)
        };
        let tag = verbatim_input::extra::FAULT_TAG;
        for message in [0x100, 0x101, 0x104, 0x105] {
            let why = given(message, 0, &undecided, true).unwrap_err();
            assert!(why.contains("recorded Undecided"), "{why}");
        }
        assert_eq!(given(0x102, 0, &undecided, true), Ok(()));
        assert!(given(0x102, 0, &swallowed, true).is_err());
        assert_eq!(given(0x100, tag, &undecided, true), Ok(()));
        assert!(given(0x100, tag, &undecided, false).is_err());
        assert_eq!(given(0x104, tag, &swallowed, false), Ok(()));
    }

    /// Whether a key was pressed is its message's to say, as it is live, and not
    /// its flags'.
    #[test]
    fn a_press_is_told_by_its_message() {
        let mut record: KeyRecord = serde_json::from_str(HELD_KEYS[0]).unwrap();
        record.message = 0x101;
        assert!(keys_as(&Settings::default()).decide(&record).is_err());
    }

    /// The hook decides by the settings Core read: with Caps Lock the
    /// only Verbatim key, the recorded swallowing of Insert is not what it decides.
    #[test]
    fn a_key_is_decided_by_the_recorded_settings() {
        let mut settings = Settings::default();
        let caps_lock = ModifierKeys::new(true, false, false).unwrap();
        settings.verbatim_keys.keys = KeysChoice::Chosen(caps_lock);
        let mut keys = keys_as(&settings);
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let decided = keys.decide(&insert(1, CoreReading::Waiting, &swallowed));
        assert!(
            decided.as_ref().is_err_and(|why| why.contains("decided")),
            "{decided:?}"
        );
    }

    /// A key whose record holds a read of the window in front, which its view
    /// gave the hook no reason to make, is a departure.
    #[test]
    fn a_read_the_decision_does_not_make_is_listed() {
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let mut record = insert(1, CoreReading::Waiting, &swallowed);
        let mut read: serde_json::Value = serde_json::from_str(record.read.text()).unwrap();
        read["window"] = serde_json::json!(4242);
        record.read = Json::of(&read).unwrap();
        let mut keys = keys_as(&Settings::default());
        let decided = keys.decide(&record);
        assert!(
            decided
                .as_ref()
                .is_err_and(|why| why.contains("read for the decision")),
            "{decided:?}"
        );
    }

    /// What a key had the hook tell speech is decided again, so another is a
    /// departure; what became of the post is for debugging, and none is.
    #[test]
    fn what_speech_was_told_is_held_and_what_became_of_it_is_not() {
        let decide = |speech: serde_json::Value| {
            let mut record: KeyRecord = serde_json::from_str(HELD_KEYS[0]).unwrap();
            record.speech = Json::of(&speech).unwrap();
            keys_as(&Settings::default()).decide(&record)
        };
        let posts = [
            serde_json::json!("made"),
            serde_json::json!({"refused": {"os_error": 8}}),
            serde_json::json!("kept_back"),
            serde_json::json!("gone"),
            serde_json::json!({"one_this_build_does_not_know": 1}),
        ];
        for post in posts {
            let told = serde_json::json!({"effect": "cancel", "post": post});
            assert_eq!(decide(told), Ok(()));
        }
        let more = serde_json::json!({"effect": "cancel", "another": 1});
        assert_eq!(decide(more), Ok(()));
        let paused = serde_json::json!({"effect": "toggle_pause", "post": "made"});
        for other in [paused, serde_json::Value::Null] {
            let why = decide(other).unwrap_err();
            assert!(why.contains("told speech"), "{why}");
        }
    }

    /// From Core's start, the key Core's `take` recorded must be the one
    /// the stand-in gives, whole: one differing in its time alone, its number, its
    /// key or its decision is a miss.
    #[test]
    fn a_key_reaching_core_otherwise_than_its_take_is_a_miss() {
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let decide = || {
            let mut keys = keys_as(&Settings::default());
            keys.decide(&insert(1, CoreReading::Waiting, &swallowed))
                .unwrap();
            let decided = keys.hooked.front().unwrap().key.clone();
            (Hook::Decided(Box::new(keys)), decided)
        };
        let (mut hook, decided) = decide();
        assert_eq!(hook.reached(&decided), Ok(decided.clone()));
        for (at, other) in [
            ("/at_us", serde_json::json!(2)),
            ("/key", serde_json::json!(2)),
            ("/event/vk", serde_json::json!(0x41)),
            ("/decision/speech", serde_json::json!("toggle_pause")),
            ("/decision/modifier", serde_json::json!(false)),
        ] {
            let mut told = serde_json::to_value(&decided).unwrap();
            let field = told.pointer_mut(at).unwrap();
            assert_ne!(*field, other, "{at}");
            *field = other;
            let told: HookedKey = serde_json::from_value(told).unwrap();
            let (mut hook, _) = decide();
            assert!(hook.reached(&told).is_err(), "{at}");
            assert_eq!(Hook::Taken.reached(&told), Ok(told));
        }
    }

    /// A key that a command only observes is decided alike with the command or
    /// without, so it differs only as Core takes it: that miss names the key and
    /// its use in both tables.
    #[test]
    fn an_observed_key_reaching_core_otherwise_names_both_uses() {
        let first = HookTable::first(HookRules::of_test(GestureMap::of(&[(
            "kb:a",
            KeyUse::Observed,
        )])));
        let table = (first, Uses::new());
        let mut keys = Keys::over(KeyDecider::fresh(), table, (FREQUENCY, true));
        let passed = serde_json::json!({"decision": "pass", "act": "reaches"});
        let mut record = insert(1, CoreReading::Waiting, &passed);
        (record.vk, record.scan, record.flags) = (0x41, 0x1E, 0);
        assert_eq!(keys.decide(&record), Ok(()));
        let given = &keys.hooked.front().unwrap().key;
        let mut told = serde_json::to_value(given).unwrap();
        let observed = told.pointer_mut("/decision/act/reaches/observed").unwrap();
        assert!(!observed.is_null());
        observed.take();
        let told: HookedKey = serde_json::from_value(told).unwrap();
        let why = Hook::Decided(Box::new(keys)).reached(&told).unwrap_err();
        assert!(
            why.starts_with("kb:a: key 1 reached Core otherwise"),
            "{why}"
        );
        assert!(
            why.ends_with("in table 1 it has observed, recorded no use"),
            "{why}"
        );
    }

    /// A release decided otherwise is named by the part its key had as it went down,
    /// though the table it is decided with gives it another.
    #[test]
    fn a_release_decided_otherwise_is_named_by_its_press() {
        let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        let mut keys = keys_as(&Settings::default());
        let press = insert(1, CoreReading::Waiting, &swallowed);
        assert_eq!(keys.decide(&press), Ok(()));
        let mut rules = HookRules::of_test(GestureMap::of(&[]));
        rules.config.keys = ModifierKeys::new(true, false, false).unwrap();
        let generation = TableGeneration::FIRST.next();
        keys.publish(HookTable { generation, rules }, Uses::new());
        let passed = serde_json::json!({"decision": "pass", "act": "reaches"});
        let mut release = insert(1, CoreReading::Waiting, &passed);
        release.message = 0x101;
        let mut read: serde_json::Value = serde_json::from_str(release.read.text()).unwrap();
        read["table"] = 2.into();
        release.read = Json::of(&read).unwrap();
        release.speech = Json::of(&serde_json::Value::Null).unwrap();
        let why = keys.decide(&release).unwrap_err();
        assert!(why.starts_with("kb:verbatim: decided"), "{why}");
    }

    /// The `key` lines of a recorded right arrow, which Core sent on, and
    /// Control and right arrow, that arrow's release and Control's decided
    /// before Core took its press.
    const HELD_KEYS: [&str; 8] = [
        r#"{"seq":1,"arrived":1797906552171656,"message":256,"vk":39,"scan":0,"flags":17,"time":518133671,"extra":6216374860654837761,"decision":{"decision":"swallow","act":"held"},"speech":{"effect":"cancel","post":"made"},"read":{"alts_down":null,"composes":null,"core":"waiting","num_lock":false,"table":1,"view":{"window":38405294,"holds_keys":true,"focus_text":"Field","keyboard_thread":null,"desktop_switches":0},"window":38405294}}"#,
        r#"{"seq":1,"arrived":1797906552171753,"message":257,"vk":39,"scan":0,"flags":145,"time":518133671,"extra":6216515598143193089,"decision":{"decision":"swallow","act":"swallowed"},"speech":null,"read":{"alts_down":null,"composes":null,"core":"waiting","num_lock":false,"table":1,"view":{"window":38405294,"holds_keys":true,"focus_text":"Field","keyboard_thread":null,"desktop_switches":0},"window":38405294}}"#,
        r#"{"seq":null,"arrived":1797906552176256,"message":256,"vk":39,"scan":0,"flags":17,"time":518133671,"extra":6215613242694172672,"decision":{"decision":"passed on"},"speech":null,"read":{}}"#,
        r#"{"seq":null,"arrived":1797906552176440,"message":257,"vk":39,"scan":0,"flags":145,"time":518133671,"extra":6215613242694172673,"decision":{"decision":"passed on"},"speech":null,"read":{}}"#,
        r#"{"seq":2,"arrived":1797906552275936,"message":256,"vk":162,"scan":0,"flags":16,"time":518133781,"extra":6216374860654837762,"decision":{"decision":"pass","act":"reaches"},"speech":{"effect":"cancel","post":"made"},"read":{"alts_down":null,"composes":null,"core":"waiting","num_lock":false,"table":1,"view":{"window":38405294,"holds_keys":true,"focus_text":"Field","keyboard_thread":null,"desktop_switches":0},"window":38405294}}"#,
        r#"{"seq":3,"arrived":1797906552276116,"message":256,"vk":39,"scan":0,"flags":17,"time":518133781,"extra":6216374860654837762,"decision":{"decision":"swallow","act":"held"},"speech":{"effect":"cancel","post":"made"},"read":{"alts_down":null,"composes":null,"core":{"busy":{"since":5181338062101,"counter":5181338063736}},"num_lock":false,"table":1,"view":{"window":38405294,"holds_keys":true,"focus_text":"Field","keyboard_thread":null,"desktop_switches":0},"window":38405294}}"#,
        r#"{"seq":3,"arrived":1797906552276431,"message":257,"vk":39,"scan":0,"flags":145,"time":518133781,"extra":6216374860654837762,"decision":{"decision":"swallow","act":"swallowed"},"speech":null,"read":{"alts_down":null,"composes":null,"core":{"busy":{"since":5181338066085,"counter":5181338066491}},"num_lock":false,"table":1,"view":{"window":38405294,"holds_keys":true,"focus_text":"Field","keyboard_thread":null,"desktop_switches":0},"window":38405294}}"#,
        r#"{"seq":3,"arrived":1797906552276481,"message":257,"vk":162,"scan":0,"flags":144,"time":518133781,"extra":6216515598143193090,"decision":{"decision":"swallow","act":"reaches"},"speech":null,"read":{"alts_down":null,"composes":null,"core":{"busy":{"since":5181338066085,"counter":5181338066925}},"num_lock":false,"table":1,"view":{"window":38405294,"holds_keys":true,"focus_text":"Field","keyboard_thread":null,"desktop_switches":0},"window":38405294}}"#,
    ];

    /// What Core's `take` lines of those keys hold, in their order.
    const HELD_TAKES: [&str; 4] = [
        r#"{"key":{"key":1,"at_us":1797906552171656,"event":{"vk":39,"scan_code":0,"extended":true,"injected":true,"pressed":true},"decision":{"speech":"cancel","act":{"held":{"gesture":{"gesture":"kb:rightarrow"},"place":1}},"modifier":false}}}"#,
        r#"{"key":{"key":2,"at_us":1797906552275936,"event":{"vk":162,"scan_code":0,"extended":false,"injected":true,"pressed":true},"decision":{"speech":"cancel","act":{"reaches":{"place":null,"observed":null,"typing":"translated","toggle":null}},"modifier":true}}}"#,
        r#"{"key":{"key":3,"at_us":1797906552276116,"event":{"vk":39,"scan_code":0,"extended":true,"injected":true,"pressed":true},"decision":{"speech":"cancel","act":{"held":{"gesture":{"gesture":"kb:control+rightarrow"},"place":2}},"modifier":false}}}"#,
        r#"{"key":{"key":3,"at_us":1797906552276481,"event":{"vk":162,"scan_code":0,"extended":false,"injected":true,"pressed":false},"decision":{"speech":null,"act":{"reaches":{"place":3,"observed":null,"typing":"nothing","toggle":null}},"modifier":false}}}"#,
    ];

    /// A release carries its press's number and may be decided before Core
    /// takes the press: Core gets each in the order the hook gave them, and
    /// another order is an error.
    #[test]
    fn a_release_decided_before_its_press_is_taken_waits_behind_it() {
        let hook = || {
            let mut keys = keys_as(&Settings::default());
            for line in HELD_KEYS {
                assert_eq!(keys.decide(&serde_json::from_str(line).unwrap()), Ok(()));
            }
            Hook::Decided(Box::new(keys))
        };
        let [right, control, press, release] = HELD_TAKES.map(|take| {
            let FromHook::Key(key) = serde_json::from_str(take).unwrap() else {
                panic!("a key: {take}");
            };
            key
        });
        let mut in_order = hook();
        for told in [&right, &control, &press, &release] {
            assert_eq!(in_order.reached(told), Ok(told.clone()));
        }
        let mut swapped = hook();
        for told in [&right, &control] {
            assert_eq!(swapped.reached(told), Ok(told.clone()));
        }
        assert!(swapped.reached(&release).is_err());
        assert!(swapped.reached(&press).is_err());
    }
}
