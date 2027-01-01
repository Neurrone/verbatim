//! The settings dialog's tries of the running synthesizer's settings beside the
//! ring's steps: what is asked of speech, shown and saved as each is kept,
//! cancelled, replaced and answered.

use verbatim_model::synth::SettingValue::{self, Number};
use verbatim_model::synth::{SettingId, SynthId};
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::FromDialog;

use super::rig::{Did, Rig};
use super::settings_dialog::{file, keeps, number, says};
use super::speech_settings::{
    AT_START, Pairs, answered, asks, but, last, ring, rung, runs, section, value,
};

/// The dialog tries `value` of the setting `id` of `synthesizer`, as its change `of`.
pub(super) fn tries_of(
    rig: &mut Rig,
    of: u64,
    synthesizer: &str,
    id: &str,
    value: ConfigValue,
) -> Did {
    let tries = FromDialog::Try {
        number: number(of),
        synthesizer: SynthId::new(synthesizer),
        setting: SettingId::new(id),
        value,
    };
    says(rig, tries)
}

/// The same of eSpeak NG's setting `id`, at the value that `to` writes.
pub(super) fn tries(rig: &mut Rig, of: u64, id: &str, to: &str) -> Did {
    tries_of(rig, of, "espeak", id, value(to).into())
}

/// The same of the rate alone, where nothing else is named.
pub(super) fn tries_rate(rig: &mut Rig, of: u64, rate: &str) {
    let did = tries(rig, of, "rate", rate);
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
    let own = file(rig).per_profile.speech.synth_settings.remove("espeak");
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
    let of = settings.find(|setting| setting.which().0 == id);
    of.expect("it has one").value()
}

/// A try is asked of speech at once and read as the setting's value. Only the
/// newest one's answer comes, once speech answers it, and nothing is saved.
#[test]
fn a_try_is_asked_answered_once_it_runs_and_never_saved() {
    let mut rig = runs(None, &[("rate", "50")], &AT_START);
    assert_eq!(tries(&mut rig, 1, "rate", "60"), asked(" rate Number(60)"));
    assert_eq!(ring(&mut rig), rung(&but(&[("rate", "60")])));
    assert_eq!(answers(&mut rig, &[("rate", "60")]), ["dialog answer 1"]);
    assert_eq!(shown(&rig, "rate"), Number(60));

    // One after another, the first of them with no request out.
    assert_eq!(tries(&mut rig, 2, "rate", "62"), asked(" rate Number(62)"));
    let second = last(&rig);
    assert_eq!(tries(&mut rig, 3, "rate", "64"), asked(" rate Number(64)"));
    answered(&mut rig, second, &but(&[("rate", "62")])).nothing();
    assert_eq!(rig.decided(), ["late speech 3"]);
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
    assert_eq!(file(&mut rig).per_profile.audio.sound_volume.get(), 40);
    cancels(&mut rig).nothing();

    assert_eq!(tries(&mut rig, 3, "rate", "70"), asked(" rate Number(70)"));
    assert_eq!(answers(&mut rig, &[("rate", "70")]), ["dialog answer 3"]);
    assert_eq!(cancels(&mut rig), asked(" rate Number(60)"));
    answers(&mut rig, &[("rate", "60")]).nothing();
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
    let did = tries(&mut rig, 2, "pitch", "55");
    assert_eq!(did, asked(" pitch Number(55) rate Number(60)"));
    assert_eq!(answers(&mut rig, &[("pitch", "55")]), ["dialog answer 2"]);
    let not = "not taken espeak rate Number(60), runs Some(Number(50))";
    assert_eq!(rig.decided(), [not]);
    assert_eq!(shown(&rig, "rate"), Number(50));
    keeps_all(&mut rig, 3);
    let kept = section(&[("rate", "50"), ("pitch", "55")]);
    assert_eq!(in_file(&mut rig), kept);
}

/// A try with a problem has nothing tried and is answered at once, and so has a
/// keep with one nothing kept: the tries before it stay tries.
#[test]
fn a_change_with_a_problem_changes_no_try() {
    let mut rig = runs(None, &[], &AT_START);
    tries_rate(&mut rig, 1, "60");
    let before = last(&rig);
    for (synthesizer, id, value, problem) in [
        ("onecore", "rate", ConfigValue::Integer(60), "not running"),
        ("espeak", "rate", ConfigValue::Integer(101), "not allowed"),
        (
            "espeak",
            "rate",
            ConfigValue::Integer(1 << 40),
            "not allowed",
        ),
        ("espeak", "rate", ConfigValue::Flag(true), "not allowed"),
        (
            "espeak",
            "speed",
            ConfigValue::Integer(60),
            "no such setting",
        ),
    ] {
        let did = tries_of(&mut rig, 7, synthesizer, id, value);
        let name = format!("speech.synth_settings.{synthesizer}.{id}");
        assert_eq!(did, [format!("dialog answer 7, {problem} {name}")]);
        let refused = format!("refused change 7: {problem} {name}");
        assert_eq!(rig.decided(), [refused]);
        assert_eq!(last(&rig), before);
    }
    let bad = ("audio.sound_volume", ConfigValue::Integer(101));
    let refused = keeps(&mut rig, 8, &[bad]);
    assert_eq!(refused, ["dialog answer 8, not allowed audio.sound_volume"]);
    rig.decided();
    assert_eq!(cancels(&mut rig), asked(""));
    assert_eq!(rig.saved, []);
}
