//! The settings dialog's tries of the running synthesizer's settings beside the
//! ring's steps: what is asked of speech, shown and saved as each is kept,
//! cancelled, replaced and answered.

use verbatim_model::synth::SettingValue::{self, Number};
use verbatim_model::synth::SynthId;
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::{FromDialog, How};

use super::rig::{Did, Rig};
use super::settings_dialog::{changes, file, keeps, opens, says};
use super::speech_settings::{
    AT_START, Pairs, answered, asks, but, last, ring, rung, runs, section, starting,
};
use crate::{Input, Leaving};

/// The dialog tries `values` of eSpeak NG's settings, as its change `of`.
pub(super) fn tries(rig: &mut Rig, of: u64, values: &Pairs<'_>) -> Did {
    let values = section(values).into_iter();
    let named = values.map(|(id, value)| (format!("speech.synth_settings.espeak.{id}"), value));
    let named: Vec<_> = named.collect();
    let named = named.iter().map(|(name, value)| (&**name, value.clone()));
    changes(rig, of, How::Try, &named.collect::<Vec<_>>())
}

/// The same of the rate alone, where nothing else is named.
pub(super) fn tries_rate(rig: &mut Rig, of: u64, rate: &str) {
    let did = tries(rig, of, &[("rate", rate)]);
    assert_eq!(did, asked(&format!(" rate Number({rate})")));
}

/// The dialog keeps its tries, and nothing beside them.
fn keeps_all(rig: &mut Rig, of: u64) {
    assert_eq!(keeps(rig, of, &[]), [format!("save for {of}")]);
}

fn cancels(rig: &mut Rig) -> Did {
    says(rig, FromDialog::Cancel)
}

/// Speech answers the last request, that eSpeak NG runs with `changed`.
fn answers(rig: &mut Rig, changed: &Pairs<'_>) -> Did {
    let of = last(rig);
    answered(rig, of, &but(changed))
}

/// eSpeak NG's section of the settings file in memory.
fn in_file(rig: &mut Rig) -> std::collections::BTreeMap<String, ConfigValue> {
    let own = file(rig).speech.synth_settings.remove("espeak");
    own.unwrap_or_default()
}

/// The request with `named` of eSpeak NG's settings.
fn asked(named: &str) -> [String; 1] {
    [format!("apply speech espeak{named}, onecore")]
}

/// What the dialog was last told that eSpeak NG's setting `id` is at.
fn shown(rig: &Rig, id: &str) -> SettingValue {
    let shown = rig.dialog.as_ref().expect("told");
    let mut settings = shown
        .synthesizer
        .as_ref()
        .expect("one runs")
        .settings
        .iter();
    let of = settings.find(|setting| setting.id().0 == id);
    of.expect("it has one").value()
}

/// A try is asked of speech at once and read as the setting's value. Only the
/// newest one's answer comes, once speech answers it, and nothing is saved.
#[test]
fn a_try_is_asked_answered_once_it_runs_and_never_saved() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    assert_eq!(
        tries(&mut rig, 1, &[("rate", "60")]),
        asked(" rate Number(60)")
    );
    assert_eq!(ring(&mut rig), rung(&but(&[("rate", "60")])));
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
    assert_eq!(shown(&rig, "rate"), Number(60));

    // One after another, the first of them with no request out.
    assert_eq!(
        tries(&mut rig, 2, &[("rate", "62")]),
        asked(" rate Number(62)")
    );
    let second = last(&rig);
    assert_eq!(
        tries(&mut rig, 3, &[("rate", "64")]),
        asked(" rate Number(64)")
    );
    answered(&mut rig, second, &but(&[("rate", "62")])).nothing();
    assert_eq!(rig.decided(), [format!("late {second}")]);
    assert_eq!(answers(&mut rig, &[("rate", "64")]), ["dialog answer 3"]);
    assert_eq!(ring(&mut rig), rung(&but(&[("rate", "64")])));
    assert_eq!(in_file(&mut rig), section(&[("rate", "50")]));
    assert_eq!(rig.saved, []);

    // A request for another setting names the try still.
    let step = asks(&mut rig, "pitch", "55");
    let now = but(&[("rate", "64"), ("pitch", "55")]);
    assert_eq!(answered(&mut rig, step, &now), ["save"]);
    assert_eq!(
        in_file(&mut rig),
        section(&[("rate", "50"), ("pitch", "55")])
    );
    assert_eq!(
        cancels(&mut rig),
        asked(" pitch Number(55) rate Number(50)")
    );
}

/// Sequence 1, the Apply before speech's answer: the file has the value only once
/// it runs, and the Cancel undoes nothing.
#[test]
fn a_try_kept_before_its_answer_is_saved_once_it_runs() {
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    assert_eq!(keeps(&mut rig, 2, &[]), ["save for 2"]);
    assert_eq!(in_file(&mut rig), section(&[]));
    cancels(&mut rig).nothing();
    let did = answers(&mut rig, &[("rate", "60")]);
    assert_eq!(did, ["save", "dialog answer 1"]);
    assert_eq!(in_file(&mut rig), section(&[("rate", "60")]));
}

/// Sequence 1, the Apply after speech's answer: the file takes the value in the
/// keep's own save, and a later try is undone back to it.
#[test]
fn a_try_that_runs_is_in_the_file_as_it_is_kept() {
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
    let beside = ("audio.sound_volume", ConfigValue::Integer(40));
    assert_eq!(keeps(&mut rig, 2, &[beside]), ["save for 2"]);
    assert_eq!(in_file(&mut rig), section(&[("rate", "60")]));
    assert_eq!(file(&mut rig).audio.sound_volume.get(), 40);
    cancels(&mut rig).nothing();

    assert_eq!(
        tries(&mut rig, 3, &[("rate", "70")]),
        asked(" rate Number(70)")
    );
    assert_eq!(answers(&mut rig, &[("rate", "70")]), ["dialog answer 3"]);
    assert_eq!(cancels(&mut rig), asked(" rate Number(60)"));
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 3"]);
    assert_eq!(ring(&mut rig), rung(&but(&[("rate", "60")])));
    assert_eq!(in_file(&mut rig), section(&[("rate", "60")]));
}

/// Speech is asked for what the try was laid over, by naming the file's value or
/// none. The ring's step beside it stays, and the answer still comes to the try.
#[test]
fn a_cancel_ends_a_try_and_no_step() {
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    asks(&mut rig, "pitch", "55");
    assert_eq!(cancels(&mut rig), asked(" pitch Number(55)"));
    let did = answers(&mut rig, &[("pitch", "55")]);
    assert_eq!(did, ["save", "dialog answer 1"]);
    assert_eq!(shown(&rig, "rate"), Number(50));
    assert_eq!(in_file(&mut rig), section(&[("pitch", "55")]));
    cancels(&mut rig).nothing();
}

/// Sequence 2: the step ends the try, whether or not speech had answered it, so OK
/// has nothing of it to keep and Cancel nothing to undo.
#[test]
fn a_step_after_a_try_ends_it_and_is_saved() {
    for has_answered in [false, true] {
        for keeps in [false, true] {
            let mut rig = runs(None, &[], &AT_START);
            tries_rate(&mut rig, 1, "60");
            if has_answered {
                assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
            }
            asks(&mut rig, "rate", "65");
            let before = last(&rig);
            if keeps {
                keeps_all(&mut rig, 2);
            } else {
                cancels(&mut rig).nothing();
            }
            assert_eq!(last(&rig), before, "speech is asked for nothing");
            assert_eq!(in_file(&mut rig), section(&[]));
            let did = answers(&mut rig, &[("rate", "65")]);
            let answer = (!has_answered).then_some("dialog answer 1");
            assert_eq!(did, ["save"].into_iter().chain(answer).collect::<Vec<_>>());
            assert_eq!(in_file(&mut rig), section(&[("rate", "65")]));
            assert_eq!(ring(&mut rig), rung(&but(&[("rate", "65")])));
        }
    }
}

/// The step stands alone: where it is refused and the try runs, nobody stepped to
/// what runs, and the file keeps its own.
#[test]
fn a_try_a_step_replaced_is_not_saved_where_it_runs() {
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    asks(&mut rig, "rate", "65");
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
    let not = "not taken espeak rate Number(65), runs Some(Number(60))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(shown(&rig, "rate"), Number(60));
    assert_eq!(rig.saved, []);
    cancels(&mut rig).nothing();
}

/// The step goes unsaved, whichever of the two runs, and Cancel goes back to the
/// file's value.
#[test]
fn a_try_after_an_unanswered_step_replaces_it() {
    let not = "not taken espeak rate Number(60), runs Some(Number(55))";
    for (now, decided) in [("60", &[][..]), ("55", &[not])] {
        let mut rig = runs(None, &[("rate", "50")], &AT_START);
        asks(&mut rig, "rate", "55");
        assert_eq!(
            tries(&mut rig, 1, &[("rate", "60")]),
            asked(" rate Number(60)")
        );
        assert_eq!(answers(&mut rig, &[("rate", now)]), ["dialog answer 1"]);
        assert_eq!(rig.decided(), decided);
        assert_eq!(rig.saved, []);
        assert_eq!(cancels(&mut rig), asked(" rate Number(50)"));
    }
}

/// Sequence 3, the Apply first: the file keeps what it had, and the try's own
/// answer shows what runs.
#[test]
fn a_kept_try_that_is_refused_leaves_the_file() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    tries_rate(&mut rig, 1, "75");
    keeps_all(&mut rig, 2);
    assert_eq!(answers(&mut rig, &[("rate", "72")]), ["dialog answer 1"]);
    let not = "not taken espeak rate Number(75), runs Some(Number(72))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(shown(&rig, "rate"), Number(72));
    assert_eq!(in_file(&mut rig), section(&[("rate", "50")]));
}

/// Sequence 3, the answer first: the try is what runs, and the file takes that, as
/// NVDA saves what the driver has.
#[test]
fn a_refused_try_is_kept_as_what_runs() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    tries_rate(&mut rig, 1, "75");
    assert_eq!(answers(&mut rig, &[("rate", "72")]), ["dialog answer 1"]);
    let not = "not taken espeak rate Number(75), runs Some(Number(72))";
    assert_eq!(rig.decided(), [not]);
    keeps_all(&mut rig, 2);
    assert_eq!(in_file(&mut rig), section(&[("rate", "72")]));
}

/// Sequence 4: a value that may have ended its host never reaches the file, though
/// it was applied, where Verbatim quits before the answer.
#[test]
fn a_kept_try_that_no_answer_came_to_is_never_written() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    tries_rate(&mut rig, 1, "75");
    keeps_all(&mut rig, 2);
    let exits = [
        "close gone",
        "close unassigned",
        "close unassigned",
        "stop all speech",
        "exit with the exit sound",
    ];
    assert_eq!(rig.step(Input::Quit(Leaving::Quit)), exits);
    let own = |file: &verbatim_settings::Settings| file.speech.synth_settings["espeak"].clone();
    let written: Vec<_> = rig.saved.iter().map(own).collect();
    assert_eq!(written, [section(&[("rate", "50")])]);
    // Its children, which are other tests'.
    rig.decided();
    rig.ended();
}

/// Sequence 5: Core is not told that a restart dropped a try, so an OK writes the
/// value tried, and the next answer corrects a try that is not kept.
#[test]
fn a_try_a_restart_dropped_is_corrected_by_the_next_answer() {
    let tried = || {
        let mut rig = runs(None, &[], &AT_START);
        tries_rate(&mut rig, 1, "60");
        assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
        rig
    };
    let mut rig = tried();
    keeps_all(&mut rig, 2);
    assert_eq!(in_file(&mut rig), section(&[("rate", "60")]));

    let mut rig = tried();
    let did = tries(&mut rig, 2, &[("pitch", "55")]);
    assert_eq!(did, asked(" pitch Number(55) rate Number(60)"));
    assert_eq!(answers(&mut rig, &[("pitch", "55")]), ["dialog answer 2"]);
    let not = "not taken espeak rate Number(60), runs Some(Number(50))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(shown(&rig, "rate"), Number(50));
    keeps_all(&mut rig, 3);
    let kept = section(&[("rate", "50"), ("pitch", "55")]);
    assert_eq!(in_file(&mut rig), kept);
}

/// A setting the synthesizer has no more has no value to try or to save.
#[test]
fn a_try_and_a_step_end_where_the_synthesizer_has_the_setting_no_more() {
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    asks(&mut rig, "pitch", "55");
    let of = last(&rig);
    let without = &AT_START[..1];
    assert_eq!(answered(&mut rig, of, without), ["dialog answer 1"]);
    // The settings left out are another test's.
    rig.decided();
    cancels(&mut rig).nothing();
    keeps_all(&mut rig, 2);
    assert_eq!(in_file(&mut rig), section(&[]));
}

/// A dialog opened again after Escape, before speech has gone back, shows the value
/// that still runs, so it is told once the file's does, though the try undone had
/// its answer.
#[test]
fn a_dialog_opened_before_a_cancel_is_answered_is_told_what_runs() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    tries_rate(&mut rig, 1, "60");
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
    assert_eq!(cancels(&mut rig), asked(" rate Number(50)"));
    assert_eq!(opens(&mut rig, "general"), ["dialog show general"]);
    assert_eq!(shown(&rig, "rate"), Number(60));
    assert_eq!(answers(&mut rig, &[]), ["dialog answer 1"]);
    assert_eq!(shown(&rig, "rate"), Number(50));
    assert_eq!(rig.saved, []);
}

/// The same where a step of another setting was out as the cancel came.
#[test]
fn a_cancel_beside_a_step_tells_the_dialog_what_runs() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    tries_rate(&mut rig, 1, "60");
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
    asks(&mut rig, "pitch", "55");
    let both = asked(" pitch Number(55) rate Number(50)");
    assert_eq!(cancels(&mut rig), both);
    let did = answers(&mut rig, &[("pitch", "55")]);
    assert_eq!(did, ["save", "dialog answer 1"]);
    assert_eq!(shown(&rig, "rate"), Number(50));
}

/// A try with a problem has nothing tried and is answered at once, and so has a
/// keep with one nothing kept: the tries before it stay tries.
#[test]
fn a_change_with_a_problem_changes_no_try() {
    let rate = |of: &str| format!("speech.synth_settings.{of}.rate");
    let try_one = |rig: &mut Rig, name: &str, value: ConfigValue| {
        let good = "speech.synth_settings.espeak.pitch";
        let named = [(good, ConfigValue::Integer(40)), (name, value)];
        changes(rig, 7, How::Try, &named)
    };
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    let before = last(&rig);
    for (name, value, problem) in [
        (rate("onecore"), ConfigValue::Integer(60), "not running"),
        (rate("espeak"), ConfigValue::Integer(101), "not allowed"),
        (rate("espeak"), ConfigValue::Integer(1 << 40), "not allowed"),
        (rate("espeak"), ConfigValue::Flag(true), "not allowed"),
        (
            "speech.synth_settings.espeak.speed".to_owned(),
            ConfigValue::Integer(60),
            "no such setting",
        ),
    ] {
        let did = try_one(&mut rig, &name, value);
        assert_eq!(did, [format!("dialog answer 7, {problem} {name}")]);
        assert_eq!(last(&rig), before);
    }
    let bad = ("audio.sound_volume", ConfigValue::Integer(101));
    let refused = keeps(&mut rig, 8, &[bad]);
    assert_eq!(refused, ["dialog answer 8, not allowed audio.sound_volume"]);
    rig.decided();
    assert_eq!(cancels(&mut rig), asked(""));
    assert_eq!(rig.saved, []);
}

/// Before a synthesizer runs there is nothing to try, and nothing to undo.
#[test]
fn nothing_is_tried_before_a_synthesizer_runs() {
    let mut rig = starting(None, &[]);
    let did = tries(&mut rig, 1, &[("rate", "60")]);
    let problem = "not running speech.synth_settings.espeak.rate";
    assert_eq!(did, [format!("dialog answer 1, {problem}")]);
    assert_eq!(rig.decided(), [format!("refused change 1: {problem}")]);
    cancels(&mut rig).nothing();
    let first = rig.read(|core| core.settings.first_synthesizer());
    assert_eq!(first, SynthId::new("espeak"));
}
