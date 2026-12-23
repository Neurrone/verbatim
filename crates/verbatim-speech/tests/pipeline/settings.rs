//! The synthesizer and its settings: switched, saved, refused and reverted.

use std::sync::{Arc, Mutex};

use verbatim_model::UtteranceEnding;
use verbatim_speech::{
    SettingDescriptor, SettingId, SettingValue, SettingsAnswer, SpeechEvents, SpeechManager,
    SpeechManagerConfig, SpeechSequence, SpeechSettingsHost, SynthChoice, SynthDriver, SynthError,
    SynthFactory, SynthId, SynthRegistry, SynthSink,
};
use verbatim_synth_capture::{CaptureLog, CaptureSynth};

use crate::rig::{Recorder, TestStore, answer, answers, mixer, queued, theme_without_sounds};

#[test]
fn settings_host_get_set_commit_revert() {
    let store = TestStore::default();
    let log: CaptureLog = CaptureSynth::new().log();
    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("capture"),
        "Capture synth",
        Box::new(move |_| {
            Ok(Box::new(CaptureSynth::with_log(Arc::clone(&log))) as Box<dyn SynthDriver>)
        }),
    );
    let manager = settings_manager(registry, "capture", &store).expect("pipeline starts");
    let host = manager.settings_host();
    let answers = answers(&host);

    let rate = SettingId::new("rate");
    let voice = SettingId::new("voice");

    // Defaults from the capture synth.
    assert_eq!(host.active_synthesizer().id, SynthId::new("capture"));
    assert_eq!(
        host.synthesizers(),
        vec![SynthChoice {
            id: SynthId::new("capture"),
            display_name: "Capture synth".to_owned(),
        }]
    );
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(50)));

    // A change in range is applied and answered with the driver's values,
    // which the mirror then has.
    host.set_setting(&rate, SettingValue::Number(75), 1)
        .unwrap();
    assert_eq!(answer(&answers).change, 1);
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(75)));

    // Out of range is rejected and does not change the mirror.
    let err = host
        .set_setting(&rate, SettingValue::Number(500), 2)
        .unwrap_err();
    let rejected = "setting rate value 500 outside 0..=100".to_owned();
    assert_eq!(err, SynthError::Setting(rejected));
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(75)));

    // A choice change and a commit save the driver's values.
    host.set_setting(&voice, SettingValue::Choice("capture-b".to_owned()), 3)
        .unwrap();
    assert_eq!(answer(&answers).change, 3);
    host.commit().unwrap();
    assert_eq!(
        store.persisted(1),
        vec![(
            SynthId::new("capture"),
            true,
            vec![
                (voice.clone(), SettingValue::Choice("capture-b".to_owned())),
                (rate.clone(), SettingValue::Number(75)),
            ]
        )]
    );

    // An uncommitted change reverts to the committed value.
    host.set_setting(&rate, SettingValue::Number(10), 4)
        .unwrap();
    assert_eq!(answer(&answers).change, 4);
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(10)));
    host.revert();
    assert_eq!(answer(&answers).change, 4);
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(75)));
}

/// A silent synth with a voice and a rate, under any id, that refuses the
/// voice "refused" the way eSpeak NG refuses a variant it cannot load, and
/// the rate 60, and whose host is lost at the rate 61. Speaking "restart" sets its rate to 20 by itself, as a
/// hosted synth's new host does when it refuses the rate it is given.
struct SettingsSynth {
    id: &'static str,
    voice: String,
    rate: i32,
}

impl SettingsSynth {
    fn factory(id: &'static str) -> SynthFactory {
        Box::new(move |_| {
            Ok(Box::new(SettingsSynth {
                id,
                voice: "default".to_owned(),
                rate: 50,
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
            "voice" => Some(SettingValue::Choice(self.voice.clone())),
            "rate" => Some(SettingValue::Number(self.rate)),
            _ => None,
        }
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        match (id.0.as_str(), value) {
            ("voice", SettingValue::Choice(voice)) if voice != "refused" => self.voice = voice,
            ("rate", SettingValue::Number(rate)) if !matches!(rate, 60 | 61) => self.rate = rate,
            ("rate", SettingValue::Number(61)) => {
                return Err(SynthError::Synthesis("its host hung".to_owned()));
            }
            (_, value) => return Err(SynthError::Setting(format!("{id} refuses {value:?}"))),
        }
        Ok(())
    }

    fn places_marks(&self) -> bool {
        true
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        _: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        if sequence.text() == "restart" {
            self.rate = 20;
        }
        Ok(())
    }
}

/// A driver whose values change by themselves while it speaks, as a hosted
/// synth's do when a new host refuses a value, has them read into the
/// mirror the settings dialog shows, as soon as it has spoken; a commit
/// then saves them.
#[test]
fn values_a_driver_changes_by_itself_reach_the_mirror_and_are_saved() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    let recorder = Arc::new(Recorder::default());
    let (manager, token, _sounds) = SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new("one"),
        settings: Box::new(store.clone()),
        mixer: mixer(),
        events: Arc::clone(&recorder) as Arc<dyn SpeechEvents>,
        theme: theme_without_sounds(),
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .expect("pipeline starts");
    let host = manager.settings_host();
    let rate = SettingId::new("rate");
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(50)));

    let restart = manager.speak(&token, queued("restart"));
    // The synth thread speaks the marker only once it has finished with
    // "restart", the mirror's write included.
    let marker = manager.speak(&token, queued("marker"));
    assert_eq!(
        recorder.endings_before(marker),
        [(restart, UtteranceEnding::Completed)]
    );
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(20)));
    host.commit().expect("commits");
    assert_eq!(
        store.persisted(1),
        vec![(SynthId::new("one"), true, voice_and_rate("default", 20))]
    );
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
    store: &TestStore,
) -> Result<SpeechManager, SynthError> {
    SpeechManager::new(SpeechManagerConfig {
        registry,
        initial_synth: SynthId::new(initial),
        settings: Box::new(store.clone()),
        mixer: mixer(),
        events: Arc::new(Recorder::default()),
        theme: theme_without_sounds(),
        inbox: verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded()),
    })
    .map(|(manager, _token, _sounds)| manager)
}

/// A store whose synthesizers start with `saved`.
fn saving(saved: Vec<(SynthId, Vec<(SettingId, SettingValue)>)>) -> TestStore {
    TestStore {
        saved: Arc::new(Mutex::new(saved)),
        ..TestStore::default()
    }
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
    let voice = SettingId::new("voice");
    let rate = SettingId::new("rate");
    // The first voice is not among the options; the driver itself refuses
    // the second.
    for refused in ["not-installed", "refused"] {
        let store = saving(vec![(SynthId::new("one"), voice_and_rate(refused, 70))]);
        let mut registry = SynthRegistry::new();
        registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
        let manager = settings_manager(registry, "one", &store).expect("startup survives");
        let host = manager.settings_host();
        assert_eq!(
            host.setting(&voice),
            Some(SettingValue::Choice("default".to_owned()))
        );
        assert_eq!(host.setting(&rate), Some(SettingValue::Number(70)));
    }
}

#[test]
fn startup_falls_back_in_registration_order_when_the_configured_synth_cannot_start() {
    let store = saving(vec![(SynthId::new("working"), voice_and_rate("other", 30))]);
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("broken"), "Broken", broken_factory());
    registry.register(
        SynthId::new("working"),
        "Working",
        SettingsSynth::factory("working"),
    );
    registry.register(
        SynthId::new("spare"),
        "Spare",
        SettingsSynth::factory("spare"),
    );
    registry.register(SynthId::new("configured"), "Configured", broken_factory());

    let manager = settings_manager(registry, "configured", &store).expect("a fallback starts");
    let host = manager.settings_host();
    // The configured synth failed, then the first registered one; the next
    // one starts, with its own saved settings.
    assert_eq!(host.active_synthesizer().id, SynthId::new("working"));
    assert_eq!(
        host.setting(&SettingId::new("voice")),
        Some(SettingValue::Choice("other".to_owned()))
    );
    assert_eq!(
        host.setting(&SettingId::new("rate")),
        Some(SettingValue::Number(30))
    );

    // Only when nothing can start does startup fail.
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("broken"), "Broken", broken_factory());
    let started = settings_manager(registry, "missing", &store);
    let none = "no synthesizer could start (missing: synthesizer unavailable: no synthesizer \
                registered as missing; broken: synthesizer unavailable: the host would not start)";
    assert_eq!(
        started.err(),
        Some(SynthError::Unavailable(none.to_owned()))
    );
}

/// Switches `host` to synthesizer `id` and waits for the outcome, which the
/// switch hands over once the synthesizer has started or failed to.
fn switch(host: &verbatim_speech::SettingsHost, id: &str) -> Result<(), SynthError> {
    let (done_tx, done) = crossbeam_channel::bounded(1);
    host.switch_synthesizer(
        &SynthId::new(id),
        verbatim_speech::switch_done(move |outcome| {
            let _ = done_tx.send(outcome);
        }),
    );
    done.recv().expect("the switch reports its outcome")
}

#[test]
fn a_synth_that_cannot_start_fails_the_switch_and_the_previous_one_stays() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    registry.register(SynthId::new("broken"), "Broken", broken_factory());
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();

    let switched = switch(&host, "broken");
    assert_eq!(
        switched,
        Err(SynthError::Unavailable(
            "the host would not start".to_owned()
        ))
    );
    assert_eq!(host.active_synthesizer().id, SynthId::new("one"));
}

/// A synthesizer whose host is lost at a saved setting fails the switch, as
/// one that cannot start does: the previous one stays, with its values.
#[test]
fn a_synth_lost_at_a_saved_setting_fails_the_switch_and_the_previous_one_stays() {
    let store = saving(vec![
        (SynthId::new("one"), voice_and_rate("other", 70)),
        (SynthId::new("lost"), voice_and_rate("other", 61)),
    ]);
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    registry.register(SynthId::new("lost"), "Lost", SettingsSynth::factory("lost"));
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();

    assert_eq!(
        switch(&host, "lost"),
        Err(SynthError::Synthesis("its host hung".to_owned()))
    );
    assert_eq!(host.active_synthesizer().id, SynthId::new("one"));
    assert_eq!(
        host.setting(&SettingId::new("rate")),
        Some(SettingValue::Number(70))
    );
}

#[test]
fn switching_synth_starts_it_with_its_saved_settings() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    registry.register(SynthId::new("two"), "Two", SettingsSynth::factory("two"));
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();

    // Saved after startup, as a commit would, with a voice that is gone.
    store
        .saved
        .lock()
        .unwrap()
        .push((SynthId::new("two"), voice_and_rate("not-installed", 20)));
    switch(&host, "two").expect("switches");

    assert_eq!(host.active_synthesizer().id, SynthId::new("two"));
    assert_eq!(
        host.setting(&SettingId::new("rate")),
        Some(SettingValue::Number(20))
    );
    assert_eq!(
        host.setting(&SettingId::new("voice")),
        Some(SettingValue::Choice("default".to_owned()))
    );
}

/// `inner`, which starts only once `gate` lets it, as a synthesizer host
/// that takes its time to start does.
fn gated(inner: SynthFactory, gate: crossbeam_channel::Receiver<()>) -> SynthFactory {
    Box::new(move |give_up_at| {
        gate.recv().expect("the test opens the gate");
        inner(give_up_at)
    })
}

/// NVDA's switch blocks its GUI, so its settings dialog cannot be closed
/// during one; Verbatim's does not. A change and a commit made while the
/// switch is under way are carried out behind it on the synth thread, so
/// what is saved is the synthesizer the switch started, with the change.
#[test]
fn a_change_and_a_commit_during_a_switch_save_the_synth_the_switch_started() {
    let store = TestStore::default();
    let (open, gate) = crossbeam_channel::bounded(0);
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    registry.register(
        SynthId::new("two"),
        "Two",
        gated(SettingsSynth::factory("two"), gate),
    );
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();

    let (done_tx, done) = crossbeam_channel::bounded(1);
    host.switch_synthesizer(
        &SynthId::new("two"),
        verbatim_speech::switch_done(move |outcome| {
            let _ = done_tx.send(outcome);
        }),
    );
    host.set_setting(&SettingId::new("rate"), SettingValue::Number(75), 1)
        .expect("a rate in range");
    host.commit().expect("commits");
    open.send(()).expect("the switch waits at the gate");
    done.recv()
        .expect("the switch reports its outcome")
        .expect("switches");
    assert_eq!(
        store.persisted(1),
        vec![(SynthId::new("two"), true, voice_and_rate("default", 75))]
    );
}

/// A revert asked for while a switch is under way is carried out behind
/// it, so the previous synthesizer's values never reach the new one; when
/// the switch fails, the previous synthesizer's committed values are
/// restored.
#[test]
fn a_revert_during_a_switch_that_fails_restores_the_committed_values() {
    let store = TestStore::default();
    let (open, gate) = crossbeam_channel::bounded(0);
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    registry.register(
        SynthId::new("broken"),
        "Broken",
        gated(broken_factory(), gate),
    );
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();
    let answers = answers(&host);
    let rate = SettingId::new("rate");
    host.set_setting(&rate, SettingValue::Number(75), 1)
        .expect("a rate in range");
    assert_eq!(answer(&answers).change, 1);

    let (done_tx, done) = crossbeam_channel::bounded(1);
    host.switch_synthesizer(
        &SynthId::new("broken"),
        verbatim_speech::switch_done(move |outcome| {
            let _ = done_tx.send(outcome);
        }),
    );
    host.revert();
    assert_eq!(
        host.setting(&rate),
        Some(SettingValue::Number(75)),
        "nothing is restored while the switch is under way"
    );
    open.send(()).expect("the switch waits at the gate");
    let switched = done.recv().expect("the switch reports its outcome");
    assert_eq!(
        switched,
        Err(SynthError::Unavailable(
            "the host would not start".to_owned()
        ))
    );
    assert_eq!(
        answer(&answers),
        SettingsAnswer {
            change: 1,
            values: voice_and_rate("default", 50),
        }
    );
    assert_eq!(host.active_synthesizer().id, SynthId::new("one"));
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(50)));
}

/// A commit saves what the driver has, read from it on the synth thread
/// after every change before it, as NVDA saves: a value the driver refused
/// is never saved, and the mirror has the driver's value.
#[test]
fn a_commit_after_a_refused_change_saves_the_drivers_value() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();
    let rate = SettingId::new("rate");

    host.set_setting(&rate, SettingValue::Number(60), 1)
        .expect("a rate in range");
    host.commit().expect("commits");
    assert_eq!(
        store.persisted(1),
        vec![(SynthId::new("one"), true, voice_and_rate("default", 50))]
    );
    assert_eq!(host.setting(&rate), Some(SettingValue::Number(50)));
}

/// The synth thread answers a change the driver refused with the driver's
/// own value, to the settings GUI as well as into the mirror.
#[test]
fn a_refused_change_is_answered_with_the_drivers_value() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("one"), "One", SettingsSynth::factory("one"));
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();
    let answers = answers(&host);

    host.set_setting(&SettingId::new("rate"), SettingValue::Number(60), 7)
        .expect("a rate in range");
    assert_eq!(
        answer(&answers),
        SettingsAnswer {
            change: 7,
            values: voice_and_rate("default", 50),
        }
    );
    assert_eq!(
        host.setting(&SettingId::new("rate")),
        Some(SettingValue::Number(50))
    );
}

/// The active synthesizer's name is the one the registry, built by
/// verbatim.exe in the user's language, gives it, not the one its driver
/// reports from the synthesizer host, at startup and after a switch.
#[test]
fn the_active_synthesizer_is_named_as_the_registry_names_it() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(
        SynthId::new("one"),
        "Registry One",
        SettingsSynth::factory("one"),
    );
    registry.register(
        SynthId::new("two"),
        "Registry Two",
        SettingsSynth::factory("two"),
    );
    let manager = settings_manager(registry, "one", &store).expect("pipeline starts");
    let host = manager.settings_host();
    assert_eq!(
        host.active_synthesizer(),
        SynthChoice {
            id: SynthId::new("one"),
            display_name: "Registry One".to_owned(),
        }
    );
    switch(&host, "two").expect("switches");
    assert_eq!(
        host.active_synthesizer(),
        SynthChoice {
            id: SynthId::new("two"),
            display_name: "Registry Two".to_owned(),
        }
    );
}

/// A synthesizer started in place of the configured one is not saved as
/// the user's choice, so the configured one is tried again at the next
/// start, as NVDA does; one chosen in the dialog is.
#[test]
fn a_fallback_synth_is_not_saved_as_the_users_choice() {
    let store = TestStore::default();
    let mut registry = SynthRegistry::new();
    registry.register(SynthId::new("configured"), "Configured", broken_factory());
    registry.register(
        SynthId::new("working"),
        "Working",
        SettingsSynth::factory("working"),
    );
    registry.register(
        SynthId::new("spare"),
        "Spare",
        SettingsSynth::factory("spare"),
    );
    let manager = settings_manager(registry, "configured", &store).expect("a fallback starts");
    let host = manager.settings_host();

    host.commit().expect("commits");
    switch(&host, "spare").expect("switches");
    host.commit().expect("commits");
    assert_eq!(
        store.persisted(2),
        vec![
            (
                SynthId::new("working"),
                false,
                voice_and_rate("default", 50)
            ),
            (SynthId::new("spare"), true, voice_and_rate("default", 50))
        ]
    );
}
