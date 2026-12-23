//! The synthesizer the pipeline starts with, and its saved settings.

use std::sync::{Arc, Mutex};

use verbatim_speech::{
    SettingDescriptor, SettingId, SettingValue, SpeechManager, SpeechManagerConfig, SpeechSequence,
    SynthChoice, SynthDriver, SynthError, SynthFactory, SynthId, SynthRegistry, SynthSink,
};

use crate::rig::{Recorder, TestStore, mixer};

/// The voice and the rate a [`SettingsSynth`] has.
#[derive(Debug, PartialEq, Eq)]
struct Held {
    voice: String,
    rate: i32,
}

impl Held {
    fn new(voice: &str, rate: i32) -> Self {
        Self {
            voice: voice.to_owned(),
            rate,
        }
    }
}

/// What a synthesizer has before any setting is applied.
impl Default for Held {
    fn default() -> Self {
        Self::new("default", 50)
    }
}

/// A synthesizer's values, which the test reads too.
type Values = Arc<Mutex<Held>>;

/// A silent synth with a voice and a rate, under any id, that refuses the
/// voice "refused" the way eSpeak NG refuses a variant it cannot load.
struct SettingsSynth {
    id: &'static str,
    values: Values,
}

impl SettingsSynth {
    fn factory(id: &'static str, values: &Values) -> SynthFactory {
        let values = Arc::clone(values);
        Box::new(move |_| {
            Ok(Box::new(SettingsSynth {
                id,
                values: Arc::clone(&values),
            }) as Box<dyn SynthDriver>)
        })
    }
}

impl SynthDriver for SettingsSynth {
    fn id(&self) -> SynthId {
        SynthId::new(self.id)
    }

    fn supported_settings(&self) -> Vec<SettingDescriptor> {
        let options = ["default", "other", "refused"]
            .map(|voice| (voice.to_owned(), voice.to_owned()))
            .to_vec();
        vec![
            SettingDescriptor::Choice {
                id: SettingId::new("voice"),
                label_key: "setting-voice".to_owned(),
                options,
            },
            SettingDescriptor::standard_numeric("rate", "setting-rate"),
        ]
    }

    fn setting(&self, id: &SettingId) -> Option<SettingValue> {
        match id.0.as_str() {
            "voice" => Some(SettingValue::Choice(
                self.values.lock().unwrap().voice.clone(),
            )),
            "rate" => Some(SettingValue::Number(self.values.lock().unwrap().rate)),
            _ => None,
        }
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        let mut values = self.values.lock().unwrap();
        match (id.0.as_str(), value) {
            ("voice", SettingValue::Choice(voice)) if voice != "refused" => values.voice = voice,
            ("rate", SettingValue::Number(rate)) => values.rate = rate,
            (_, value) => return Err(SynthError::Setting(format!("{id} refuses {value:?}"))),
        }
        Ok(())
    }

    fn places_marks(&self) -> bool {
        true
    }

    fn speak(&mut self, _: &SpeechSequence, _: &mut dyn SynthSink) -> Result<(), SynthError> {
        Ok(())
    }
}

/// A factory for a synthesizer whose host cannot start.
fn broken_factory() -> SynthFactory {
    Box::new(|_| {
        Err(SynthError::Unavailable(
            "the host would not start".to_owned(),
        ))
    })
}

/// A manager over `registry` whose speech section is `store`.
fn settings_manager(
    registry: SynthRegistry,
    initial: &str,
    store: TestStore,
) -> Result<SpeechManager, SynthError> {
    SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new(initial),
        settings: Box::new(store),
        mixer: mixer(),
        events: Arc::new(Recorder::default()),
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .map(|(manager, _token)| manager)
}

fn voice_and_rate(voice: &str, rate: i32) -> Vec<(SettingId, SettingValue)> {
    vec![
        (
            SettingId::new("voice"),
            SettingValue::Choice(voice.to_owned()),
        ),
        (SettingId::new("rate"), SettingValue::Number(rate)),
    ]
}

#[test]
fn a_refused_saved_setting_keeps_the_synths_value_and_the_others_apply() {
    // The first voice is not among the options; the driver itself refuses
    // the second.
    for refused in ["not-installed", "refused"] {
        let store = TestStore(vec![(SynthId::new("one"), voice_and_rate(refused, 70))]);
        let values = Values::default();
        let mut registry = SynthRegistry::new();
        registry.register(
            SynthId::new("one"),
            "One",
            SettingsSynth::factory("one", &values),
        );
        let _manager = settings_manager(registry, "one", store).expect("startup survives");
        assert_eq!(*values.lock().unwrap(), Held::new("default", 70));
    }
}

#[test]
fn startup_falls_back_in_registration_order_when_the_configured_synth_cannot_start() {
    let store = TestStore(vec![(SynthId::new("working"), voice_and_rate("other", 30))]);
    let values = Values::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("broken"), "Broken", broken_factory());
    registry.register(
        SynthId::new("working"),
        "Working",
        SettingsSynth::factory("working", &values),
    );
    registry.register(
        SynthId::new("spare"),
        "Spare",
        SettingsSynth::factory("spare", &Values::default()),
    );
    registry.register(SynthId::new("configured"), "Configured", broken_factory());

    let manager = settings_manager(registry, "configured", store).expect("a fallback starts");
    // The configured synth failed, then the first registered one; the next
    // one starts, with its own saved settings.
    assert_eq!(manager.synthesizer().id, SynthId::new("working"));
    assert_eq!(*values.lock().unwrap(), Held::new("other", 30));

    // Only when nothing can start does startup fail.
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("broken"), "Broken", broken_factory());
    let started = settings_manager(registry, "missing", TestStore::default());
    let none = "no synthesizer could start (missing: synthesizer unavailable: no synthesizer \
                registered as missing; broken: synthesizer unavailable: the host would not start)";
    assert_eq!(
        started.err(),
        Some(SynthError::Unavailable(none.to_owned()))
    );
}

/// The synthesizer's name is the one the registry, built by verbatim.exe in
/// the user's language, gives it, not one its driver reports from the
/// synthesizer host.
#[test]
fn the_active_synthesizer_is_named_as_the_registry_names_it() {
    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("one"),
        "Registry One",
        SettingsSynth::factory("one", &Values::default()),
    );
    let manager = settings_manager(registry, "one", TestStore::default()).expect("pipeline starts");
    assert_eq!(
        *manager.synthesizer(),
        SynthChoice {
            id: SynthId::new("one"),
            display_name: "Registry One".to_owned(),
        }
    );
}
