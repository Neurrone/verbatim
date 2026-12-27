//! What Core asks of speech by its settings: leading silence at the start, and a
//! setting changed while Core runs, asked, answered and saved.

use std::collections::BTreeMap;

use verbatim_model::synth::{RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId};
use verbatim_protocol::speech::SpeechAnswer;
use verbatim_settings::{ConfigValue, PitchChange, SpeechConfig, SpellingConfig};

use super::rig::{Did, Rig, Synthesizer, number};
use crate::commands::Pressed;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::probe::Job;
use crate::settings::RingSetting;
use crate::{Input, Leaving};

pub(super) type Pairs<'a> = [(&'a str, &'a str)];

/// A setting's value as `text` writes it: a switch, a number, or else a voice.
fn value(text: &str) -> SettingValue {
    match text {
        "on" => SettingValue::Toggle(true),
        "off" => SettingValue::Toggle(false),
        text => text.parse().map_or_else(
            |_not_a_number| SettingValue::Choice(text.to_owned()),
            SettingValue::Number,
        ),
    }
}

/// The voices, each id with its name: two, and as many as the ring's larger
/// step passes.
fn voices() -> Vec<(String, String)> {
    let more = (3..=30).map(|number| format!("voice{number}"));
    let all = ["anna", "ben"].map(str::to_owned).into_iter().chain(more);
    all.map(|id| (id.clone(), id.to_uppercase())).collect()
}

/// `synthesizer` as it runs, with `values`.
fn running(synthesizer: &str, values: &Pairs<'_>) -> RunningSynth {
    let voice = SettingDescriptor::Choice {
        id: SettingId::new("voice"),
        label_key: "setting-voice".to_owned(),
        options: voices(),
    };
    let boost = SettingDescriptor::Toggle {
        id: SettingId::new("rate-boost"),
        label_key: "setting-rate-boost".to_owned(),
    };
    let number = |id| SettingDescriptor::standard_numeric(id, "setting-number");
    let pair = |(id, text): &(&str, &str)| (SettingId::new(*id), value(text));
    RunningSynth {
        synthesizer: SynthId::new(synthesizer),
        settings: vec![voice, number("rate"), boost, number("pitch")],
        values: values.iter().map(pair).collect(),
    }
}

/// What eSpeak NG runs at its start in these tests.
pub(super) const AT_START: [(&str, &str); 4] = [
    ("voice", "anna"),
    ("rate", "50"),
    ("rate-boost", "off"),
    ("pitch", "50"),
];

/// [`AT_START`] but for `changed`.
pub(super) fn but<'a>(changed: &Pairs<'a>) -> Vec<(&'a str, &'a str)> {
    let now = |(id, at_start)| {
        let changed = changed.iter().find(|(of, _)| *of == id);
        (id, changed.map_or(at_start, |(_, value)| *value))
    };
    AT_START.map(now).to_vec()
}

pub(super) fn section(values: &Pairs<'_>) -> BTreeMap<String, ConfigValue> {
    let pair = |(id, text): &(&str, &str)| ((*id).to_owned(), value(text).into());
    values.iter().map(pair).collect()
}

/// Core whose file has `chosen` as the synthesizer, and `saved` as eSpeak NG's
/// settings, before speech answers.
pub(super) fn starting(chosen: Option<&str>, saved: &Pairs<'_>) -> Rig {
    let speech = SpeechConfig {
        synthesizer: chosen.map(str::to_owned),
        synth_settings: BTreeMap::from([("espeak".to_owned(), section(saved))]),
        ..SpeechConfig::default()
    };
    let mut rig = Rig::starting_pooled(speech);
    rig.synthesizer = Synthesizer::Awaited;
    let espeak = section(saved)
        .into_iter()
        .fold("espeak".to_owned(), |asks, (id, value)| {
            format!("{asks} {id} {:?}", value.taken().expect("one it takes"))
        });
    let asks = match chosen {
        Some("onecore") => format!("apply speech onecore, {espeak}"),
        _ => format!("apply speech {espeak}, onecore"),
    };
    rig.pool_up(&asks)
}

/// The same, once eSpeak NG runs with `values`.
pub(super) fn runs(chosen: Option<&str>, saved: &Pairs<'_>, values: &Pairs<'_>) -> Rig {
    let mut rig = starting(chosen, saved);
    answer(&mut rig, 1, values).nothing();
    rig
}

/// Speech's answer to the request `of`.
pub(super) fn answer(rig: &mut Rig, of: u64, values: &Pairs<'_>) -> Did {
    runs_as(rig, of, "espeak", values)
}

/// The same, where `synthesizer` runs.
pub(super) fn runs_as(rig: &mut Rig, of: u64, synthesizer: &str, values: &Pairs<'_>) -> Did {
    rig.step(Input::Speech(SpeechAnswer::SpeechApplied {
        request: verbatim_protocol::peer::fixtures::request(of),
        running: running(synthesizer, values),
    }))
}

/// The same to a later request, whose job runs in the queue's next round.
pub(super) fn answered(rig: &mut Rig, of: u64, values: &Pairs<'_>) -> Did {
    answer(rig, of, values).nothing();
    rig.pass(PUMP_MAX_DELAY)
}

/// A command asks for `id` at `value`, and says so.
pub(super) fn ask(rig: &mut Rig, id: &str, to: &str) -> Did {
    let (id, to, said) = (SettingId::new(id), value(to), format!("{id} {to}"));
    rig.does(move |cx| {
        cx.ask_speech_setting(&id, &to, &Pressed::fixture());
        cx.say(said.as_str());
    })
}

/// The same, whose words alone are asserted: the request's number.
pub(super) fn asks(rig: &mut Rig, id: &str, to: &str) -> u64 {
    assert_eq!(ask(rig, id, to).said(), [format!("say {id} {to}")]);
    last(rig)
}

/// The number of the last ask of speech, which its answer names.
pub(super) fn last(rig: &Rig) -> u64 {
    number(rig.speech_asked.expect("speech was asked"))
}

/// The settings as a command reads them, of the synthesizer that runs.
pub(super) fn ring(rig: &mut Rig) -> Vec<(String, SettingValue)> {
    let settings = rig.read(|core| core.ring_settings().expect("one runs"));
    let pair = |setting: &RingSetting| (setting.which().0.clone(), setting.value());
    settings.iter().map(pair).collect()
}

pub(super) fn rung(values: &Pairs<'_>) -> Vec<(String, SettingValue)> {
    let pair = |(id, text): &(&str, &str)| ((*id).to_owned(), value(text));
    values.iter().map(pair).collect()
}

/// eSpeak NG's section of the file as last saved, and the synthesizer it
/// names.
pub(super) fn saved(rig: &mut Rig) -> (BTreeMap<String, ConfigValue>, Option<String>) {
    let [file] = &std::mem::take(&mut rig.saved)[..] else {
        panic!("not saved once");
    };
    let own = file.speech.synth_settings.get("espeak").cloned();
    (own.unwrap_or_default(), file.speech.synthesizer.clone())
}

/// Nothing can be read or asked until a synthesizer runs; then each setting is
/// there in its order, and the first answer saves nothing, a saved value the
/// start dropped among what differs.
#[test]
fn the_first_answer_gives_the_settings_and_saves_nothing() {
    let mut rig = starting(None, &[("rate", "70")]);
    assert_eq!(rig.read(|core| core.ring_settings()), None);
    answer(&mut rig, 1, &AT_START).nothing();
    assert_eq!(ring(&mut rig), rung(&AT_START));
    assert_eq!(rig.saved, []);
}

/// The request goes before the words, so they are heard with the new value.
/// It is read as asked at once, and saved only once answered. Each names every
/// value the file has.
#[test]
fn a_value_asked_is_sent_before_its_words_and_saved_once_it_runs() {
    let mut rig = runs(None, &[], &AT_START);
    for (id, to, sent) in [
        ("rate", "55", "rate Number(55)"),
        (
            "rate-boost",
            "on",
            "rate Number(55) rate-boost Toggle(true)",
        ),
        (
            "voice",
            "ben",
            "rate Number(55) rate-boost Toggle(true) voice Choice(\"ben\")",
        ),
    ] {
        let did = ask(&mut rig, id, to);
        assert_eq!(
            did,
            [
                format!("apply speech espeak {sent}, onecore"),
                format!("say {id} {to}"),
            ]
        );
        assert!(ring(&mut rig).contains(&(id.to_owned(), value(to))));
        assert_eq!(rig.saved, []);
        let of = last(&rig);
        assert_eq!(answered(&mut rig, of, &but(&[(id, to)])), ["save"]);
        assert!(saved(&mut rig).0.contains_key(id));
    }
}

/// A value Core believes the setting has is asked all the same: only speech
/// knows what runs. It is answered at once where it runs.
#[test]
fn a_value_the_setting_has_is_asked_again() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    for _ in 0..2 {
        assert_eq!(
            ask(&mut rig, "rate", "50"),
            [
                "apply speech espeak rate Number(50), onecore",
                "say rate 50"
            ]
        );
    }
    let of = last(&rig);
    answered(&mut rig, of, &AT_START).nothing();
    assert_eq!(ring(&mut rig), rung(&AT_START));
}

/// Speech dropped the rate with nothing left to say, so nothing answered. A
/// step of the pitch names the rate again, which speech skips, and its answer,
/// the first to tell of it, is what the rate is judged by. The next names the
/// file's.
#[test]
fn a_value_dropped_with_no_answer_is_named_until_one_comes() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    asks(&mut rig, "rate", "55");
    assert_eq!(
        ask(&mut rig, "pitch", "45"),
        [
            "apply speech espeak pitch Number(45) rate Number(55), onecore",
            "say pitch 45"
        ]
    );
    let of = last(&rig);
    let now = but(&[("pitch", "45")]);
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    let kept = [("rate", "50"), ("pitch", "45")];
    assert_eq!(saved(&mut rig).0, section(&kept));
    let not = "not taken espeak rate Number(55), runs Some(Number(50))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(ring(&mut rig), rung(&now));
    assert_eq!(
        ask(&mut rig, "pitch", "50"),
        [
            "apply speech espeak pitch Number(50) rate Number(50), onecore",
            "say pitch 50"
        ]
    );
}

/// Several quick steps: each request names every value not yet answered. An
/// answer that crossed a newer request changes and saves nothing, and the newest answer
/// saves all, once.
#[test]
fn quick_steps_are_saved_once_by_the_newest_answer() {
    let mut rig = runs(None, &[], &AT_START);
    let first = asks(&mut rig, "rate", "55");
    asks(&mut rig, "rate", "60");
    assert_eq!(
        ask(&mut rig, "pitch", "45"),
        [
            "apply speech espeak pitch Number(45) rate Number(60), onecore",
            "say pitch 45"
        ]
    );
    answered(&mut rig, first, &but(&[("rate", "55")])).nothing();
    assert_eq!(rig.decided(), [format!("late {first}")]);
    let wanted = [("rate", "60"), ("pitch", "45")];
    assert_eq!(ring(&mut rig), rung(&but(&wanted)));
    let newest = last(&rig);
    assert_eq!(answered(&mut rig, newest, &but(&wanted)), ["save"]);
    assert_eq!(saved(&mut rig), (section(&wanted), None));
    // Answered and saved, the pitch is named from the file.
    assert_eq!(
        ask(&mut rig, "rate", "65"),
        [
            "apply speech espeak pitch Number(45) rate Number(65), onecore",
            "say rate 65"
        ]
    );
    answered(&mut rig, newest, &but(&wanted)).nothing();
    assert_eq!(rig.decided(), [format!("late {newest}")]);
}

/// Up and back down: the second starts from the value asked, so it is sent,
/// and what the file has already saves nothing.
#[test]
fn a_step_back_before_the_answer_is_sent() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    asks(&mut rig, "rate", "55");
    assert_eq!(
        ask(&mut rig, "rate", "50"),
        [
            "apply speech espeak rate Number(50), onecore",
            "say rate 50"
        ]
    );
    let of = last(&rig);
    answered(&mut rig, of, &AT_START).nothing();
    assert_eq!(ring(&mut rig), rung(&AT_START));
}

/// An answer waits its turn in the queue, so a step made ahead of it makes it
/// late.
#[test]
fn an_answer_that_waits_behind_a_newer_step_is_late() {
    let mut rig = runs(None, &[], &AT_START);
    let first = asks(&mut rig, "rate", "55");
    rig.step(Input::Probe(Job::new("steps", |mut cx| async move {
        cx.sleep(PUMP_MAX_DELAY).await;
        let (id, to) = (SettingId::new("rate"), SettingValue::Number(60));
        cx.ask_speech_setting(&id, &to, &Pressed::fixture());
        Ok(())
    })))
    .nothing();
    let did = answered(&mut rig, first, &but(&[("rate", "55")]));
    assert_eq!(did, ["apply speech espeak rate Number(60), onecore"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(rig.decided(), [format!("late {first}")]);
}

/// A value the answer gives otherwise was refused, clamped or dropped at a
/// crash: it is logged and the file keeps the user's, while another asked
/// beside it is saved. The next request names the file's value, not it.
#[test]
fn a_value_that_does_not_run_as_asked_is_logged_and_the_file_keeps_its_own() {
    let mut rig = runs(None, &[("rate", "40")], &but(&[("rate", "40")]));
    asks(&mut rig, "rate", "55");
    let of = asks(&mut rig, "pitch", "60");
    let now = but(&[("rate", "50"), ("pitch", "60")]);
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    let kept = [("rate", "40"), ("pitch", "60")];
    assert_eq!(saved(&mut rig), (section(&kept), None));
    let not = "not taken espeak rate Number(55), runs Some(Number(50))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(ring(&mut rig), rung(&now));
    assert_eq!(
        ask(&mut rig, "pitch", "65"),
        [
            "apply speech espeak pitch Number(65) rate Number(40), onecore",
            "say pitch 65"
        ]
    );
    // Asked again, it is sent again.
    assert_eq!(
        ask(&mut rig, "rate", "55"),
        [
            "apply speech espeak pitch Number(65) rate Number(55), onecore",
            "say rate 55"
        ]
    );
}

/// From 70 to 72 and quickly to 75, which is refused: speech goes back to 72,
/// which a host ran. The user chose it and hears it, so it is saved, and the
/// next step of another setting names it.
#[test]
fn a_step_a_newer_one_replaced_is_saved_where_it_runs() {
    let mut rig = runs(None, &[("rate", "70")], &but(&[("rate", "70")]));
    let first = asks(&mut rig, "rate", "72");
    let newest = asks(&mut rig, "rate", "75");
    // The answer to the first crossed the second step: late, it ends nothing.
    answered(&mut rig, first, &but(&[("rate", "72")])).nothing();
    assert_eq!(rig.decided(), [format!("late {first}")]);
    let now = but(&[("rate", "72")]);
    assert_eq!(answered(&mut rig, newest, &now), ["save"]);
    assert_eq!(saved(&mut rig).0, section(&[("rate", "72")]));
    let not = "not taken espeak rate Number(75), runs Some(Number(72))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(ring(&mut rig), rung(&now));
    assert_eq!(
        ask(&mut rig, "pitch", "55"),
        [
            "apply speech espeak pitch Number(55) rate Number(72), onecore",
            "say pitch 55"
        ]
    );
}

/// Three steps, of which the middle one runs. Those of before an answer Core
/// took are asked for no more: a later answer that gives one saves nothing.
#[test]
fn the_middle_of_three_steps_is_saved_and_an_answer_ends_them_all() {
    let mut rig = runs(None, &[("rate", "70")], &but(&[("rate", "70")]));
    asks(&mut rig, "rate", "72");
    asks(&mut rig, "rate", "74");
    let of = asks(&mut rig, "rate", "76");
    let now = but(&[("rate", "74")]);
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    assert_eq!(saved(&mut rig).0, section(&[("rate", "74")]));
    let not = "not taken espeak rate Number(76), runs Some(Number(74))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(ring(&mut rig), rung(&now));
    assert_eq!(
        ask(&mut rig, "rate", "78"),
        [
            "apply speech espeak rate Number(78), onecore",
            "say rate 78"
        ]
    );
    let of = last(&rig);
    let now = but(&[("rate", "72")]);
    answered(&mut rig, of, &now).nothing();
    let not = "not taken espeak rate Number(78), runs Some(Number(72))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(ring(&mut rig), rung(&now));
    assert_eq!(
        ask(&mut rig, "pitch", "55"),
        [
            "apply speech espeak pitch Number(55) rate Number(74), onecore",
            "say pitch 55"
        ]
    );
}

/// Both steps failed, and the synthesizer's own value runs, which the user
/// never asked for: it is shown, and the file keeps the user's.
#[test]
fn steps_answered_with_a_value_never_asked_for_save_nothing() {
    let mut rig = runs(None, &[("rate", "70")], &but(&[("rate", "70")]));
    asks(&mut rig, "rate", "72");
    let of = asks(&mut rig, "rate", "75");
    answered(&mut rig, of, &AT_START).nothing();
    let not = "not taken espeak rate Number(75), runs Some(Number(50))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(rig.saved, []);
    assert_eq!(ring(&mut rig), rung(&AT_START));
    assert_eq!(
        ask(&mut rig, "pitch", "55"),
        [
            "apply speech espeak pitch Number(55) rate Number(70), onecore",
            "say pitch 55"
        ]
    );
}

/// Two settings stepped at once, each judged by its own steps: the rate goes
/// back to its first step, and the pitch to a value only the rate was asked.
#[test]
fn two_settings_stepped_at_once_are_each_judged_by_their_own_steps() {
    let file = [("rate", "70"), ("pitch", "60")];
    let mut rig = runs(None, &file, &but(&file));
    asks(&mut rig, "rate", "72");
    asks(&mut rig, "pitch", "62");
    asks(&mut rig, "rate", "75");
    let of = asks(&mut rig, "pitch", "64");
    let now = but(&[("rate", "72"), ("pitch", "72")]);
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    let kept = [("rate", "72"), ("pitch", "60")];
    assert_eq!(saved(&mut rig).0, section(&kept));
    let not = [
        "not taken espeak pitch Number(64), runs Some(Number(72))",
        "not taken espeak rate Number(75), runs Some(Number(72))",
    ];
    assert_eq!(rig.decided(), not);
    assert_eq!(ring(&mut rig), rung(&now));
    assert_eq!(
        ask(&mut rig, "rate-boost", "on"),
        [
            "apply speech espeak pitch Number(60) rate Number(72) rate-boost Toggle(true), onecore",
            "say rate-boost on"
        ]
    );
}

/// A saved value a start or a restart dropped, which no one asked to change:
/// the answer to another setting's change shows it, and the file keeps it.
#[test]
fn a_saved_value_a_start_or_a_restart_dropped_is_never_saved_over() {
    let file = [("voice", "ben"), ("pitch", "60")];
    // The start dropped the pitch.
    let mut rig = runs(None, &file, &but(&[("voice", "ben")]));
    let of = asks(&mut rig, "rate", "55");
    // A restart dropped the voice.
    let now = but(&[("rate", "55")]);
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    let kept = [("voice", "ben"), ("pitch", "60"), ("rate", "55")];
    assert_eq!(saved(&mut rig), (section(&kept), None));
    assert_eq!(ring(&mut rig), rung(&now));
}

/// eSpeak NG speaks in `OneCore`'s place: its own values change, and the
/// user's choice stays. It is first in the list, so that a change does not
/// start the other again.
#[test]
fn a_fallback_synth_is_not_saved_as_the_users_choice() {
    let mut rig = runs(Some("onecore"), &[], &AT_START);
    assert_eq!(
        ask(&mut rig, "rate", "55"),
        [
            "apply speech espeak rate Number(55), onecore",
            "say rate 55"
        ]
    );
    let of = last(&rig);
    assert_eq!(answered(&mut rig, of, &but(&[("rate", "55")])), ["save"]);
    let own = section(&[("rate", "55")]);
    assert_eq!(saved(&mut rig), (own, Some("onecore".to_owned())));
}

/// Core exits. A change not answered is lost, as is one whose answer waits
/// behind a job that waits itself. One whose answer's job can run is saved
/// ahead of the exit.
#[test]
fn a_quit_saves_a_change_whose_answers_job_has_run() {
    let values = but(&[("rate", "55")]);
    let quits = |rig: &mut Rig, save: &[&str]| {
        let closes = ["close gone", "close unassigned", "close unassigned"];
        let ends = ["stop all speech", "exit with the exit sound"];
        let exits = [&closes[..], save, &ends[..]].concat();
        assert_eq!(rig.step(Input::Quit(Leaving::Quit)), exits);
        // Its children, which are other tests'.
        rig.decided();
        rig.ended();
    };
    let changed = || {
        let mut rig = runs(None, &[], &AT_START);
        let of = asks(&mut rig, "rate", "55");
        (rig, of)
    };
    let (mut rig, _) = changed();
    quits(&mut rig, &[]);

    let (mut rig, of) = changed();
    rig.step(Input::Probe(Job::new("holds", |mut cx| async move {
        cx.sleep(PUMP_MAX_DELAY).await;
        Ok(())
    })))
    .nothing();
    answer(&mut rig, of, &values).nothing();
    quits(&mut rig, &[]);

    let (mut rig, of) = changed();
    answer(&mut rig, of, &values).nothing();
    quits(&mut rig, &["save"]);
    assert_eq!(saved(&mut rig).0, section(&[("rate", "55")]));
}

/// A setting told no value it can have is left out, and one asked that is not
/// listed, or cannot have the value, is not asked: each a defect.
#[test]
fn a_setting_without_a_value_it_can_have_is_left_out() {
    let told = [("voice", "carl"), ("rate", "101"), ("pitch", "50")];
    let mut rig = runs(None, &[], &told);
    assert_eq!(
        rig.decided(),
        [
            "unusable voice Some(Choice(\"carl\"))",
            "unusable rate Some(Number(101))",
            "unusable rate-boost None",
        ]
    );
    assert_eq!(ring(&mut rig), rung(&[("pitch", "50")]));
    for (id, to) in [("rate", "50"), ("pitch", "101"), ("pitch", "on")] {
        let did = ask(&mut rig, id, to);
        assert_eq!(did, [format!("say {id} {to}")]);
        let not = format!("unusable {id} {:?}", Some(value(to)));
        assert_eq!(rig.decided(), [not]);
    }
    let mut rig = starting(None, &[]);
    assert_eq!(ask(&mut rig, "rate", "55"), ["say rate 55"]);
    assert_eq!(rig.decided(), ["unusable rate Some(Number(55))"]);
}

/// The first request says whether the silence speech starts with is left out,
/// as the settings file does.
#[test]
fn core_asks_for_speech_that_keeps_its_leading_silence_where_the_file_says() {
    let speech = SpeechConfig {
        trim_leading_silence: false,
        ..SpeechConfig::default()
    };
    Rig::starting_pooled(speech).pool_up("apply speech espeak, onecore, not trimmed");
}

/// Each thing said has the characters' settings of the synthesizer that runs:
/// before one does, those of the first asked for, and after another is fallen
/// back to, that one's. One with none in the file has NVDA's defaults.
#[test]
fn what_is_said_has_the_running_synthesizer_s_settings_for_characters() {
    let at = |pitch| SpellingConfig {
        capital_pitch_change: PitchChange::new(pitch),
        ..SpellingConfig::default()
    };
    let of = |synth: &str, pitch| (synth.to_owned(), at(pitch));
    let says = |rig: &mut Rig| {
        assert_eq!(rig.does(|cx| cx.say("said")).said(), ["say said"]);
        let said = rig.renderings.pop().expect("something was said");
        said.spelling
    };
    for (espeaks, runs, expected) in [
        (Some(20), "espeak", at(20)),
        (Some(20), "onecore", at(10)),
        (None, "espeak", SpellingConfig::default()),
    ] {
        let speech = SpeechConfig {
            synthesizer: Some("onecore".to_owned()),
            spelling: [of("onecore", 10)]
                .into_iter()
                .chain(espeaks.map(|pitch| of("espeak", pitch)))
                .collect(),
            ..SpeechConfig::default()
        };
        let mut rig = Rig::starting_pooled(speech);
        rig.synthesizer = Synthesizer::Awaited;
        let mut rig = rig.pool_up("apply speech onecore, espeak");
        assert_eq!(says(&mut rig), at(10));
        rig.step(Input::Speech(SpeechAnswer::SpeechApplied {
            request: verbatim_protocol::peer::fixtures::request(1),
            running: running(runs, &AT_START),
        }))
        .nothing();
        assert_eq!(says(&mut rig), expected, "{runs}");
    }
}
