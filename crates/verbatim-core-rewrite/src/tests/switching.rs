//! Another synthesizer chosen in Select Synthesizer while one runs: what is asked of
//! speech, what is written, and what the windows are told, as the one chosen runs or
//! another in its place.

use std::collections::BTreeMap;

use verbatim_settings::ConfigValue::{self, Integer};
use verbatim_settings::dialog::{FromDialog, SaveOutcome};
use verbatim_settings::{PitchChange, SpeechConfig, SpellingConfig};

use super::rig::{Did, Rig, Synthesizer};
use super::settings_dialog::{file, keeps, opens, saver_says, says, shown};
use super::speech_settings::{
    AT_START, Pairs, answer, ask, asks, but, last, ring, rung, runs, runs_as, section, starting,
};
use super::speech_tries::{tries, tries_rate};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::{Input, Leaving};

const CHOICE: &str = "speech.synthesizer";

/// Select Synthesizer's OK, its change `of`, with `synthesizer` chosen.
pub(super) fn chooses(rig: &mut Rig, of: u64, synthesizer: &str) -> Did {
    let chosen = ConfigValue::Text(synthesizer.to_owned());
    keeps(rig, of, &[(CHOICE, chosen)])
}

/// Speech answers the last request, that `synthesizer` runs with `values`.
pub(super) fn now_runs(rig: &mut Rig, synthesizer: &str, values: &Pairs<'_>) -> Did {
    let of = last(rig);
    runs_as(rig, of, synthesizer, values).nothing();
    rig.pass(PUMP_MAX_DELAY)
}

/// The synthesizer the file in memory names.
fn chosen(rig: &mut Rig) -> Option<String> {
    file(rig).speech.synthesizer
}

/// What the windows were last told runs, and is in use or on its way.
fn told(rig: &Rig) -> (Option<String>, ConfigValue) {
    let runs = rig.dialog.as_ref().expect("told").synthesizer.as_ref();
    let runs = runs.map(|runs| runs.synthesizer.0.clone());
    (runs, shown(rig, CHOICE).expect("it is shown"))
}

fn text(text: &str) -> ConfigValue {
    ConfigValue::Text(text.to_owned())
}

/// eSpeak NG runs with rate 50 in the file, and `OneCore` is chosen in change 1.
fn switching() -> Rig {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    assert_eq!(chooses(&mut rig, 1, "onecore"), SWITCH);
    rig
}

const SWITCH: [&str; 1] = ["apply speech onecore, espeak rate Number(50)"];
const FAILED: &str = "could not use speech.synthesizer Text(\"onecore\")";

/// The one chosen is first with its saved settings, and the one that runs is next.
/// The choice is in no file until speech answers that it runs, and answered once
/// that is saved.
#[test]
fn switching_synth_starts_it_with_its_saved_settings() {
    let speech = SpeechConfig {
        synth_settings: BTreeMap::from([("onecore".to_owned(), section(&[("rate", "70")]))]),
        ..SpeechConfig::default()
    };
    let mut rig = Rig::starting_pooled(speech);
    rig.synthesizer = Synthesizer::Awaited;
    let mut rig = rig.pool_up("apply speech espeak, onecore rate Number(70)");
    answer(&mut rig, 1, &AT_START).nothing();
    let did = chooses(&mut rig, 1, "onecore");
    assert_eq!(did, ["apply speech onecore rate Number(70), espeak"]);
    assert_eq!((chosen(&mut rig), rig.saved.len()), (None, 0));

    let values = but(&[("rate", "70")]);
    assert_eq!(now_runs(&mut rig, "onecore", &values), ["save for 1"]);
    assert_eq!(chosen(&mut rig).as_deref(), Some("onecore"));
    assert_eq!(rig.saved.len(), 1);
    assert_eq!(
        saver_says(&mut rig, &[1], SaveOutcome::Written),
        ["dialog answer 1"]
    );
    assert_eq!(told(&rig), (Some("onecore".to_owned()), text("onecore")));
    assert_eq!(ring(&mut rig), rung(&values));
}

/// The choice that was goes on, in use and in the file, and the answer names the one
/// that could not be used.
#[test]
fn a_synth_that_cannot_start_fails_the_switch_and_the_previous_one_stays() {
    let mut rig = switching();
    let did = now_runs(&mut rig, "espeak", &AT_START);
    assert_eq!(did, [format!("dialog answer 1, {FAILED}")]);
    assert_eq!(rig.decided(), [format!("refused change 1: {FAILED}")]);
    assert_eq!(told(&rig), (Some("espeak".to_owned()), text("espeak")));
    assert_eq!((chosen(&mut rig), rig.saved.len()), (None, 0));

    // A step later saves its value alone, and asks for the one that runs first.
    let did = ask(&mut rig, "rate", "55");
    let asked = "apply speech espeak rate Number(55), onecore";
    assert_eq!(did, [asked, "say rate 55"]);
    let did = now_runs(&mut rig, "espeak", &but(&[("rate", "55")]));
    assert_eq!(did, ["save"]);
    assert_eq!(chosen(&mut rig), None);
}

/// A switch that leads to a third is a failure too: what runs is shown and never
/// written as the choice.
#[test]
fn a_fallback_from_a_switch_is_shown_and_not_saved() {
    let speech = SpeechConfig {
        synthesizer: Some("gone".to_owned()),
        ..SpeechConfig::default()
    };
    let mut rig = Rig::starting_pooled(speech);
    rig.synthesizer = Synthesizer::Awaited;
    let mut rig = rig.pool_up("apply speech gone, espeak, onecore");
    answer(&mut rig, 1, &AT_START).nothing();
    let did = chooses(&mut rig, 1, "gone");
    assert_eq!(did, ["apply speech gone, espeak, onecore"]);
    let did = now_runs(&mut rig, "onecore", &AT_START);
    let failed = "could not use speech.synthesizer Text(\"gone\")";
    assert_eq!(did, [format!("dialog answer 1, {failed}")]);
    rig.decided();
    assert_eq!(told(&rig), (Some("onecore".to_owned()), text("onecore")));
    assert_eq!(chosen(&mut rig).as_deref(), Some("gone"));
    assert_eq!(rig.saved, []);
}

/// The one that runs is started again by nothing: the choice is saved, which a
/// fallback's was not, and the settings dialog's try goes on.
#[test]
fn choosing_the_synthesizer_that_runs_saves_the_choice_and_starts_nothing() {
    let mut rig = runs(Some("onecore"), &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    let did = now_runs(&mut rig, "espeak", &but(&[("rate", "60")]));
    assert_eq!(did, ["dialog answer 1"]);
    assert_eq!(chooses(&mut rig, 2, "espeak"), ["save for 2"]);
    assert_eq!(chosen(&mut rig).as_deref(), Some("espeak"));
    assert_eq!(file(&mut rig).speech.synth_settings["espeak"], section(&[]));
    assert_eq!(ring(&mut rig), rung(&but(&[("rate", "60")])));
    let did = says(&mut rig, FromDialog::Cancel);
    assert_eq!(did, ["apply speech espeak, onecore"]);
}

/// Sequence 4: a step and an applied try that no answer came to end with the
/// synthesizer, unsaved, and are not asked of it as the switch's fallback. The late
/// answer to them changes nothing. The switch's own answer settles the try's.
#[test]
fn a_switch_writes_no_step_and_no_try() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    asks(&mut rig, "pitch", "55");
    let did = tries(&mut rig, 1, &[("rate", "75")]);
    let asked = "apply speech espeak pitch Number(55) rate Number(75), onecore";
    assert_eq!(did, [asked]);
    let unanswered = last(&rig);
    assert_eq!(keeps(&mut rig, 2, &[]), ["save for 2"]);
    rig.saved.clear();
    assert_eq!(chooses(&mut rig, 3, "onecore"), SWITCH);
    let values = but(&[("rate", "75"), ("pitch", "55")]);
    answer(&mut rig, unanswered, &values).nothing();
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(rig.decided(), [format!("late {unanswered}")]);

    assert_eq!(now_runs(&mut rig, "onecore", &AT_START), ["save for 3"]);
    let own = file(&mut rig).speech.synth_settings;
    let as_before = BTreeMap::from([("espeak".to_owned(), section(&[("rate", "50")]))]);
    assert_eq!(own, as_before);
    assert_eq!(
        saver_says(&mut rig, &[3], SaveOutcome::Written),
        ["dialog answer 3"]
    );
}

/// While it lasts nothing is tried, no second switch begins and the ring has no
/// settings, but any other setting is kept at once. The choice saved is the one the
/// switch started.
#[test]
fn a_change_and_a_commit_during_a_switch_save_the_synth_the_switch_started() {
    let mut rig = switching();
    for of in ["espeak", "onecore"] {
        let rate = format!("speech.synth_settings.{of}.rate");
        let change = [(rate.as_str(), Integer(60))];
        let how = verbatim_settings::dialog::How::Try;
        let did = super::settings_dialog::changes(&mut rig, 2, how, &change);
        assert_eq!(did, [format!("dialog answer 2, not running {rate}")]);
        assert_eq!(told(&rig), (None, text("onecore")));
    }
    let did = chooses(&mut rig, 3, "espeak");
    assert_eq!(did, ["dialog answer 3, not running speech.synthesizer"]);
    assert_eq!(rig.read(|core| core.ring_settings()), None);
    rig.decided();
    let volume = ("audio.sound_volume", Integer(40));
    assert_eq!(keeps(&mut rig, 4, &[volume]), ["save for 4"]);
    assert_eq!(chosen(&mut rig), None);
    assert_eq!(now_runs(&mut rig, "onecore", &AT_START), ["save for 1"]);
    assert_eq!(chosen(&mut rig).as_deref(), Some("onecore"));
    assert_eq!(file(&mut rig).audio.sound_volume.get(), 40);
}

/// The settings dialog's Cancel in a switch asks nothing: the tries ended as it
/// began, and the fallback is asked for with the file's values.
#[test]
fn a_revert_during_a_switch_that_fails_restores_the_committed_values() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    tries_rate(&mut rig, 1, "60");
    let did = now_runs(&mut rig, "espeak", &but(&[("rate", "60")]));
    assert_eq!(did, ["dialog answer 1"]);
    assert_eq!(chooses(&mut rig, 2, "onecore"), SWITCH);
    says(&mut rig, FromDialog::Cancel).nothing();
    let did = now_runs(&mut rig, "espeak", &AT_START);
    assert_eq!(did, [format!("dialog answer 2, {FAILED}")]);
    rig.decided();
    assert_eq!(ring(&mut rig), rung(&AT_START));
    assert_eq!(rig.saved, []);
}

/// Sequence 7: the settings dialog asked for in a switch waits for a synthesizer,
/// and comes after what became of the switch. Select Synthesizer shows at once, with
/// the one on its way, and leaves the page that waits.
#[test]
fn a_page_asked_for_in_a_switch_shows_once_a_synthesizer_runs() {
    let ends = [
        ("espeak", format!("dialog answer 1, {FAILED}")),
        ("onecore", "save for 1".to_owned()),
    ];
    for (used, first) in ends {
        let mut rig = switching();
        opens(&mut rig, "general").nothing();
        opens(&mut rig, "audio").nothing();
        assert_eq!(opens(&mut rig, "synthesizer"), ["dialog show synthesizer"]);
        assert_eq!(told(&rig), (None, text("onecore")));
        let did = now_runs(&mut rig, used, &AT_START);
        assert_eq!(did, [first.as_str(), "dialog show audio"]);
        assert_eq!(told(&rig), (Some(used.to_owned()), text(used)));
        rig.decided();
    }
}

/// The synthesizer goes in a keep of its own, and is one of the list; one is chosen
/// only while one runs.
#[test]
fn a_choice_that_cannot_be_taken_switches_nothing() {
    let mut rig = runs(None, &[], &AT_START);
    let before = last(&rig);
    let refused = "dialog answer 1, not allowed speech.synthesizer";
    for value in [text("sapi5"), Integer(1)] {
        assert_eq!(keeps(&mut rig, 1, &[(CHOICE, value)]), [refused]);
    }
    rig.decided();
    let beside = ("audio.sound_volume", Integer(40));
    let did = keeps(&mut rig, 1, &[beside, (CHOICE, text("onecore"))]);
    assert_eq!(did, [refused]);
    let logged = [
        "misrouted speech.synthesizer Keep",
        "refused change 1: not allowed speech.synthesizer",
    ];
    assert_eq!(rig.decided(), logged);
    assert_eq!(last(&rig), before);

    let mut rig = starting(None, &[]);
    let did = chooses(&mut rig, 1, "onecore");
    assert_eq!(did, ["dialog answer 1, not running speech.synthesizer"]);
    rig.decided();
}

/// Words said in a switch have the characters' settings of the one on its way, and
/// after one that failed, of the one that runs.
#[test]
fn what_is_said_in_a_switch_has_the_settings_of_the_one_on_its_way() {
    let own = SpellingConfig {
        capital_pitch_change: PitchChange::new(10),
        ..SpellingConfig::default()
    };
    let speech = SpeechConfig {
        spelling: BTreeMap::from([("onecore".to_owned(), own)]),
        ..SpeechConfig::default()
    };
    let mut rig = Rig::starting_pooled(speech);
    rig.synthesizer = Synthesizer::Awaited;
    let mut rig = rig.pool_up("apply speech espeak, onecore");
    answer(&mut rig, 1, &AT_START).nothing();
    let did = chooses(&mut rig, 1, "onecore");
    assert_eq!(did, ["apply speech onecore, espeak"]);
    let spelling = |rig: &mut Rig| {
        assert_eq!(rig.does(|cx| cx.say("said")).said(), ["say said"]);
        rig.renderings.pop().expect("something was said").spelling
    };
    assert_eq!(spelling(&mut rig), own);
    let did = now_runs(&mut rig, "espeak", &AT_START);
    assert_eq!(did, [format!("dialog answer 1, {FAILED}")]);
    rig.decided();
    assert_eq!(spelling(&mut rig), SpellingConfig::default());
}

/// A quit before the answer leaves the choice as it was.
#[test]
fn a_quit_in_a_switch_saves_nothing() {
    let mut rig = switching();
    let exits = [
        "close gone",
        "close unassigned",
        "close unassigned",
        "stop all speech",
        "exit with the exit sound",
    ];
    assert_eq!(rig.step(Input::Quit(Leaving::Quit)), exits);
    assert_eq!(rig.saved, []);
    // Its children, which are other tests'.
    rig.decided();
    rig.ended();
}
