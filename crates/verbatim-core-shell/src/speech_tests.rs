//! The bridge between Core and today's speech pipeline: what it tells Core
//! of what speech reached, and the settings it gives a synthesizer.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use verbatim_config::{ConfigValue, SpeechConfig};
use verbatim_model::{CallerUtteranceId, TraceId, UtteranceEnding, UtteranceId};
use verbatim_process::link::{RootPort, Woke};
use verbatim_speech::{
    IndexMark, SettingId, SettingValue, SpeechEvents, SpeechSettingsStore, SynthId,
};

use super::{ReadOnly, ToCoreEvents};
use crate::shell::ToCore;

/// A port for Core's thread, and the events that tell it.
fn told() -> (RootPort<ToCore>, ToCoreEvents) {
    let port = RootPort::new().expect("a port");
    let events = ToCoreEvents(port.inbox());
    (port, events)
}

/// Everything Core's port holds, each as its `Debug` text; none when its
/// inbox is empty.
fn taken(port: &mut RootPort<ToCore>) -> Vec<String> {
    match port.wait(Some(Duration::ZERO)).expect("the wait") {
        Woke::Inbox(items) => items.iter().map(|item| format!("{item:?}")).collect(),
        Woke::Due => Vec::new(),
        Woke::Io(completion) => panic!("no file is associated: {completion:?}"),
    }
}

/// Core's first utterance.
const CORES: UtteranceId = CallerUtteranceId::FIRST.id();

#[test]
fn a_mark_and_the_end_of_cores_utterance_are_told_to_core_in_order() {
    let (mut port, events) = told();
    let now = Instant::now();
    events.mark_reached(CORES, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(CORES, TraceId::mint(), &UtteranceEnding::Completed, now);
    assert_eq!(
        taken(&mut port),
        [
            "Item(Spoke(Mark { utterance: UtteranceId(1), mark: 3 }))",
            "Item(Spoke(Ended { utterance: UtteranceId(1) }))",
        ]
    );
}

/// The pipeline's own utterances, its sounds and its own speech, are no
/// utterances of Core's.
#[test]
fn what_speech_reached_of_the_pipelines_own_utterance_is_not_told() {
    let (mut port, events) = told();
    let now = Instant::now();
    let own = UtteranceId::PIPELINE_FIRST;
    events.mark_reached(own, TraceId::mint(), IndexMark(3), now);
    events.utterance_ended(own, TraceId::mint(), &UtteranceEnding::Completed, now);
    assert_eq!(taken(&mut port), [""; 0]);
}

/// Core numbers its marks in 32 bits; a larger mark is a defect, logged, and
/// not told.
#[test]
fn a_mark_core_never_numbers_is_not_told() {
    let (mut port, events) = told();
    let beyond = IndexMark(u64::from(u32::MAX) + 1);
    let defects = crate::tests::defects_logged(|| {
        events.mark_reached(CORES, TraceId::mint(), beyond, Instant::now());
    });
    assert_eq!(defects, 1);
    assert_eq!(taken(&mut port), [""; 0]);
}

/// The speech section, holding one synthesizer's `settings`.
fn section(settings: &[(&str, ConfigValue)]) -> ReadOnly {
    let held = settings
        .iter()
        .map(|(id, value)| ((*id).to_owned(), value.clone()));
    let synth_settings = BTreeMap::from([("espeak".to_owned(), held.collect())]);
    ReadOnly(SpeechConfig {
        synth_settings,
        ..SpeechConfig::default()
    })
}

#[test]
fn a_synthesizers_saved_settings_are_given_as_their_kinds() {
    let read = section(&[
        ("rate", ConfigValue::Integer(40)),
        ("variant", ConfigValue::Text("max".to_owned())),
        ("rate_boost", ConfigValue::Flag(true)),
    ]);
    // In the order of their ids.
    assert_eq!(
        read.saved(&SynthId::new("espeak")),
        [
            (SettingId::new("rate"), SettingValue::Number(40)),
            (SettingId::new("rate_boost"), SettingValue::Toggle(true)),
            (
                SettingId::new("variant"),
                SettingValue::Choice("max".to_owned())
            ),
        ]
    );
    assert_eq!(read.saved(&SynthId::new("onecore")), []);
}

/// A number the settings file holds beyond what a synthesizer's setting
/// takes is left out, and the synthesizer keeps its own value; the others
/// are given.
#[test]
fn a_saved_number_out_of_range_is_left_out() {
    let read = section(&[
        ("pitch", ConfigValue::Integer(i64::from(i32::MAX) + 1)),
        ("rate", ConfigValue::Integer(i64::from(i32::MIN))),
    ]);
    assert_eq!(
        read.saved(&SynthId::new("espeak")),
        [(SettingId::new("rate"), SettingValue::Number(i32::MIN))]
    );
}
