//! The synthesizer settings ring: what each command asks of speech and says.

use verbatim_model::synth::SettingId;
use verbatim_model::{GestureId, KeySeq};

use super::rig::{Did, Rig};
use super::speech_settings::{
    AT_START, Pairs, answer, answered, but, last, runs, saved, section, starting,
};
use super::switching::{chooses, now_runs};
use crate::commands::{
    Gate, Help, Layer, Remap, RemapTo, Resolved, Session, Sleep, UserMap, resolve_in,
};
use crate::features::synth_settings_ring::Script::{
    self, Decrease, DecreaseLarge, FirstValue, Increase, IncreaseLarge, LastValue, Next, Previous,
};
use crate::features::{self, CommandName};
use crate::{Input, KeySpeech, Press};

fn run(rig: &mut Rig, script: Script) -> Did {
    run_mapped(rig, CommandName::SynthSettingsRing(script))
}

/// `command` is run by a press the user's map gives it, since some have no keys
/// of their own.
pub(super) fn run_mapped(rig: &mut Rig, command: CommandName) -> Did {
    let gesture = GestureId::parse("kb:f12").expect("a gesture");
    let to = RemapTo::Command(command);
    let map = UserMap::new(vec![Remap::new(gesture.clone(), Layer::Global, to)]);
    let open = Gate::new(Session::Unlocked, Sleep::Awake, Help::Off);
    let runs = resolve_in(
        &rig.reducer.core(),
        &gesture,
        features::COMMANDS,
        &map,
        open,
    );
    let Resolved::Runs(job) = &runs else {
        panic!("{runs:?} runs no job");
    };
    assert_eq!(job.command(), Some(command));
    let seq = KeySeq::new(rig.now.0);
    let press = Press::new(
        seq,
        crate::Goes::NOT_NOW,
        rig.now,
        KeySpeech::Cancels,
        false,
    );
    rig.step(Input::Pressed(press, runs))
}

/// What the ring says of `id` at `value`, as Core hands it to speech.
fn said(id: &str, value: &str) -> String {
    let id = SettingId::new(id);
    format!("say SynthSetting {{ id: {id:?}, value: {value} }}")
}

/// `script` asks for `id` at `asked` and says it as `value`.
fn steps(rig: &mut Rig, script: Script, (id, asked): (&str, &str), value: &str) {
    let did = run(rig, script);
    let asks = did.lines.first().cloned().unwrap_or_default();
    let has = format!(" {id} {asked}");
    assert!(asks.starts_with("apply speech espeak ") && asks.contains(&has));
    assert_eq!(did, [asks, said(id, value)], "{script:?}");
}

fn moves(rig: &mut Rig, script: Script, id: &str, value: &str) {
    assert_eq!(run(rig, script), [said(id, value)], "{script:?}");
}

/// A number moves by its step, by twice its large step, and to either end,
/// where it stops. The ring starts at the rate.
#[test]
fn a_number_steps_within_its_range() {
    let mut rig = runs(None, &[], &AT_START);
    for (script, to) in [
        (Increase, 55),
        (IncreaseLarge, 75),
        (Decrease, 70),
        (DecreaseLarge, 50),
        (LastValue, 100),
        (Increase, 100),
        (IncreaseLarge, 100),
        (Decrease, 95),
        (IncreaseLarge, 100),
        (FirstValue, 0),
        (Decrease, 0),
        (DecreaseLarge, 0),
        (IncreaseLarge, 20),
        (Decrease, 15),
        (DecreaseLarge, 0),
    ] {
        let value = format!("Number({to})");
        steps(&mut rig, script, ("rate", &value), &value);
    }
}

/// A list moves by one place, by 20, and to either end, and is said by name.
#[test]
fn a_list_steps_by_places_and_is_said_by_name() {
    let mut rig = runs(None, &[], &AT_START);
    moves(&mut rig, Previous, "voice", "Named(\"ANNA\")");
    for (script, id) in [
        (Decrease, "anna"),
        (Increase, "ben"),
        (IncreaseLarge, "voice22"),
        (IncreaseLarge, "voice30"),
        (Increase, "voice30"),
        (DecreaseLarge, "voice10"),
        (Decrease, "voice9"),
        (DecreaseLarge, "anna"),
        (LastValue, "voice30"),
        (FirstValue, "anna"),
    ] {
        let asked = format!("Choice({id:?})");
        let name = format!("Named({:?})", id.to_uppercase());
        steps(&mut rig, script, ("voice", &asked), &name);
    }
}

/// A switch goes on by any step up and off by any step down.
#[test]
fn a_switch_goes_on_and_off() {
    let mut rig = runs(None, &[], &AT_START);
    moves(&mut rig, Next, "rate-boost", "Switch(false)");
    for (script, on) in [
        (Decrease, false),
        (Increase, true),
        (Increase, true),
        (DecreaseLarge, false),
        (IncreaseLarge, true),
        (FirstValue, false),
        (LastValue, true),
        (Decrease, false),
    ] {
        let (asked, value) = (format!("Toggle({on})"), format!("Switch({on})"));
        steps(&mut rig, script, ("rate-boost", &asked), &value);
    }
}

/// Next and previous go round, ask nothing, and say each setting at the value
/// last asked of it.
#[test]
fn next_and_previous_go_round_the_settings() {
    let mut rig = runs(None, &[], &AT_START);
    steps(&mut rig, Decrease, ("rate", "Number(45)"), "Number(45)");
    let round = [
        ("rate-boost", "Switch(false)"),
        ("pitch", "Number(50)"),
        ("voice", "Named(\"ANNA\")"),
        ("rate", "Number(45)"),
    ];
    for (id, value) in round {
        moves(&mut rig, Next, id, value);
    }
    for (id, value) in [round[2], round[1], round[0], round[3]] {
        moves(&mut rig, Previous, id, value);
    }
}

/// A change made at one setting is saved once it runs, and the ring stays
/// where it was.
#[test]
fn a_step_is_saved_once_it_runs() {
    let mut rig = runs(None, &[], &AT_START);
    moves(&mut rig, Next, "rate-boost", "Switch(false)");
    moves(&mut rig, Next, "pitch", "Number(50)");
    steps(&mut rig, Increase, ("pitch", "Number(55)"), "Number(55)");
    let of = last(&rig);
    let now = but(&[("pitch", "55")]);
    assert_eq!(answered(&mut rig, of, &now), ["save"]);
    assert_eq!(saved(&mut rig).0, section(&[("pitch", "55")]));
    steps(&mut rig, Increase, ("pitch", "Number(60)"), "Number(60)");
}

/// A restart dropped the rate from the end of its range, of which Core was not
/// told. An increase asks for the end again, so what is said is what is heard.
#[test]
fn a_step_past_the_end_asks_for_the_end_again() {
    let top = [("rate", "100")];
    let mut rig = runs(None, &top, &but(&top));
    steps(&mut rig, Increase, ("rate", "Number(100)"), "Number(100)");
    // It runs again, and the file has it.
    let of = last(&rig);
    answered(&mut rig, of, &but(&top)).nothing();
}

/// Until a synthesizer runs, every command says and does nothing. "No settings"
/// is said of one that runs and has none.
#[test]
fn every_command_is_silent_until_a_synthesizer_runs() {
    let mut rig = starting(None, &[]);
    for script in [
        FirstValue,
        LastValue,
        Increase,
        IncreaseLarge,
        Decrease,
        DecreaseLarge,
        Next,
        Previous,
    ] {
        assert_eq!(run(&mut rig, script), [""; 0], "{script:?}");
    }
    answer(&mut rig, 1, &AT_START).nothing();
    // The position has not moved.
    steps(&mut rig, Increase, ("rate", "Number(55)"), "Number(55)");
    let mut none = runs(None, &[], &[]);
    assert_eq!(none.decided().len(), AT_START.len(), "each is left out");
    assert_eq!(run(&mut none, Increase), ["say NoSettings"]);
    assert_eq!(run(&mut none, Next), ["say NoSettings"]);
}

/// [`AT_START`] but for the settings `ids`.
fn without(ids: &[&str]) -> Vec<(&'static str, &'static str)> {
    let kept = AT_START.into_iter().filter(|(id, _)| !ids.contains(id));
    kept.collect()
}

/// eSpeak NG runs, with the ring at its rate boost, and `OneCore` is chosen in
/// change 1.
fn switching_at_the_rate_boost() -> Rig {
    let mut rig = runs(None, &[], &AT_START);
    moves(&mut rig, Next, "rate-boost", "Switch(false)");
    let did = chooses(&mut rig, 1, "onecore");
    assert_eq!(did, ["apply speech onecore, espeak"]);
    rig
}

/// A switch to a synthesizer without the ring's setting puts the ring at the start,
/// saying nothing, and there it stays once one with that setting runs again.
#[test]
fn a_switch_to_a_synthesizer_without_the_setting_moves_the_ring_to_the_start() {
    let mut rig = switching_at_the_rate_boost();
    let did = now_runs(&mut rig, "onecore", &without(&["rate-boost"]));
    assert_eq!(did, ["save for 1"]);
    assert_eq!(rig.decided(), ["unusable rate-boost None"]);
    let did = chooses(&mut rig, 2, "espeak");
    assert_eq!(did, ["apply speech espeak, onecore"]);
    assert_eq!(now_runs(&mut rig, "espeak", &AT_START), ["save for 2"]);
    steps(&mut rig, Increase, ("rate", "Number(55)"), "Number(55)");
}

/// A switch to one that has the ring's setting, and one that fails, leave the ring
/// where it is.
#[test]
fn a_switch_that_leaves_the_setting_leaves_the_ring() {
    let mut rig = switching_at_the_rate_boost();
    assert_eq!(now_runs(&mut rig, "onecore", &AT_START), ["save for 1"]);
    moves(&mut rig, Next, "pitch", "Number(50)");

    let mut rig = switching_at_the_rate_boost();
    let failed = "dialog answer 1, could not use speech.synthesizer Text(\"onecore\")";
    assert_eq!(now_runs(&mut rig, "espeak", &AT_START), [failed]);
    rig.decided();
    let asked = ("rate-boost", "Toggle(true)");
    steps(&mut rig, Increase, asked, "Switch(true)");
}

/// Where the synthesizer has no such setting, the ring goes to its rate, or else
/// to its first.
#[test]
fn a_setting_the_synthesizer_lacks_puts_the_ring_at_the_start() {
    let begins = |values: &Pairs<'_>| {
        let mut rig = runs(None, &[], values);
        rig.decided();
        rig
    };
    let mut rig = begins(&without(&["rate"]));
    let asked = ("voice", "Choice(\"ben\")");
    steps(&mut rig, Increase, asked, "Named(\"BEN\")");
    // The next answer has no rate boost, at which the ring is.
    let mut rig = begins(&AT_START);
    moves(&mut rig, Next, "rate-boost", "Switch(false)");
    let asked = ("rate-boost", "Toggle(true)");
    steps(&mut rig, Increase, asked, "Switch(true)");
    let of = last(&rig);
    answered(&mut rig, of, &without(&["rate-boost"])).nothing();
    rig.decided();
    steps(&mut rig, Increase, ("rate", "Number(55)"), "Number(55)");
    // One that has it again leaves the ring where it went.
    let of = last(&rig);
    let did = answered(&mut rig, of, &but(&[("rate", "55")]));
    assert_eq!(did, ["save"]);
    steps(&mut rig, Increase, ("rate", "Number(60)"), "Number(60)");
}
