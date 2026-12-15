//! Compare mode's steps.

use std::time::Duration;

use verbatim_model::UtteranceEnding;

use super::{HANG, SHORT, ended, fails, queued, scripted};
use crate::speech::expected::Ending;
use crate::timeline::Timeline;

#[test]
fn compare_mode_records_each_step_s_expectations_beside_what_was_said() {
    use crate::compare::Verdict;
    use crate::timeline::Said;

    let timeline = Timeline::new();
    let (mut speech, mut script) = scripted(timeline.clone(), HANG);
    speech.compare_mode();
    // Before any input: the desktop, not compared.
    script.feed(vec![
        queued(1, "Desktop list"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect(&["Desktop list"]);
    speech.require_all_asserted("before the keys");
    // A step declared different, whose assertion on a pause returns at
    // once.
    timeline.push_keys(&["numpad2"]);
    timeline.push_deviation("docs/parity/review.md", "Review cursor columns");
    script.feed(vec![queued(2, "A"), ended(2, UtteranceEnding::Completed)]);
    speech.expect(&["3"]);
    speech.expect_paused();
    speech.require_all_asserted("before the gesture");
    // A gesture with the Verbatim modifier, pressed for NVDA and
    // compared, then the end, where NVDA said nothing.
    timeline.push_gesture("kb:verbatim+v");
    speech.expect(&["Verbatim", "Context menu"]);
    speech.expect_nothing_more(None);
    let steps = speech.take_steps();

    let verdicts: Vec<(&str, Verdict)> = steps
        .iter()
        .map(|step| (step.input.as_str(), step.verdict()))
        .collect();
    assert_eq!(
        verdicts,
        [
            ("start", Verdict::NotCompared),
            (
                "keys [numpad2]",
                Verdict::Declared("Review cursor columns".to_owned())
            ),
            ("gesture kb:verbatim+v", Verdict::Differs),
        ]
    );
    assert_eq!(steps[1].expected, ["3"]);
    assert_eq!(steps[1].heard, [Said::Speech("A".to_owned())]);
    assert_eq!(steps[2].expected, ["Verbatim", "Context menu"]);
    assert_eq!(steps[2].heard, []);
}

#[test]
fn a_double_press_in_compare_mode_is_one_unit_its_first_press_not_waited_for() {
    use crate::compare::{QuietPeriod, ReportHeader, Verdict, render_report};

    let timeline = Timeline::new();
    let (mut speech, mut script) = scripted(timeline.clone(), HANG);
    speech.compare_mode();
    // The first press's speech is asserted to start, for the second
    // press to cut off: neither it nor the check before the second
    // press waits for NVDA to be quiet, since NVDA counts the second
    // press as a repeat only within its multi-press timeout. The
    // assertion waits only for NVDA's first speech of the step, here
    // already queued.
    timeline.push_keys(&["insert+f10"]);
    script.feed(vec![queued(1, "Name selected")]);
    let selected = speech.expect_started("Name selected");
    speech.require_all_asserted("before the second press");
    assert_eq!(script.requests_sent(), 0, "nothing waited for NVDA");
    timeline.push_keys(&["insert+f10"]);
    script.feed(vec![queued(2, "Copied to clipboard: Name")]);
    speech.expect_ended(&selected, Ending::Cancelled);
    speech.expect(&["Copied to clipboard: Name"]);
    assert_eq!(script.requests_sent(), 1, "the second press's speech waits");
    speech.expect_nothing_more(None);
    let steps = speech.take_steps();

    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0].input, "keys [insert+f10]; keys [insert+f10]");
    assert_eq!(steps[0].verdict(), Verdict::Same);
    let header = ReportHeader {
        scenario: "text_box_review_cursor".to_owned(),
        date: "2026-10-15".to_owned(),
        nvda_version: "alpha-58022,732d1ce2".to_owned(),
        pin: "732d1ce2f".to_owned(),
        pin_matches: Some(true),
        quiet: QuietPeriod::from_asked(Duration::from_secs(1)),
    };
    assert_eq!(
        render_report(&header, &steps),
        "Comparing text_box_review_cursor with NVDA\n\
             Date: 2026-10-15\n\
             NVDA: alpha-58022,732d1ce2\n\
             Submodule pin: 732d1ce2f\n\
             The pin is the installed build.\n\
             Quiet period: 1000 ms\n\
             \n\
             Step 1: keys [insert+f10]; keys [insert+f10]\n\
             Verbatim:\n\
             \x20 Name selected\n\
             \x20 Copied to clipboard: Name\n\
             NVDA:\n\
             \x20 Name selected\n\
             \x20 Copied to clipboard: Name\n\
             Note: the next input or action follows at once and cuts this speech off, so the two are compared as one\n\
             Verdict: same\n\
             \n\
             Summary of 1 steps:\n\
             \x20 same: 1\n\
             \x20 differs: 0\n\
             \x20 declared deviation: 0\n\
             \x20 declared, but NVDA agrees: 0\n\
             \x20 not compared: 0\n"
    );
}

#[test]
fn speech_to_interrupt_in_compare_mode_waits_for_nvda_s_first_speech_or_notes_none() {
    let timeline = Timeline::new();
    let (mut speech, mut script) = scripted(timeline.clone(), SHORT);
    speech.compare_mode();
    timeline.push_keys(&["insert+f10"]);
    // Nothing queued: the assertion gives up after the step timeout,
    // with a note, and asks NVDA nothing.
    let _ = speech.expect_started("Name selected");
    assert_eq!(script.requests_sent(), 0);
    speech.require_all_asserted("before the second press");
    timeline.push_keys(&["insert+f10"]);
    script.feed(vec![queued(1, "Copied to clipboard: Name")]);
    speech.expect(&["Copied to clipboard: Name"]);
    let steps = speech.take_steps();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(
        steps[0].notes,
        [
            "NVDA queued no speech within 50ms for the next input to interrupt",
            "the next input or action follows at once and cuts this speech off, so the two are compared as one",
        ]
    );
}

#[test]
fn an_action_in_compare_mode_starts_a_step_and_the_check_before_it_waits() {
    let timeline = Timeline::new();
    let (mut speech, mut script) = scripted(timeline.clone(), HANG);
    speech.compare_mode();
    speech.expect(&[]);
    assert_eq!(script.requests_sent(), 1);
    speech.require_all_asserted("before the action");
    assert_eq!(script.requests_sent(), 1, "NVDA was already quiet");
    timeline.push_action("bring a window forward", "titled \"second\"");
    script.feed(vec![queued(1, "second window")]);
    speech.require_all_asserted("before the keys");
    assert_eq!(
        script.requests_sent(),
        2,
        "the action came since, so the check waits"
    );
    let steps = speech.take_steps();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0].input, "bring a window forward");
    assert_eq!(steps[0].details, ["titled \"second\""]);
    assert_eq!(
        steps[0].heard,
        [crate::timeline::Said::Speech("second window".to_owned())]
    );
}

#[test]
fn a_compare_mode_expectation_waits_for_nvda_and_the_input_after_it_does_not_wait_again() {
    let timeline = Timeline::new();
    let (mut speech, mut script) = scripted(timeline.clone(), HANG);
    speech.compare_mode();
    script.feed(vec![
        queued(1, "Desktop list"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect(&["Desktop list"]);
    assert_eq!(script.requests_sent(), 1, "the expectation waits for NVDA");
    speech.require_all_asserted("before the keys");
    assert_eq!(script.requests_sent(), 1, "NVDA was already quiet");
    timeline.push_keys(&["tab"]);
    speech.require_all_asserted("before the keys");
    assert_eq!(script.requests_sent(), 2, "the keys came since");
}

#[test]
fn compare_mode_refuses_what_needs_verbatim_s_own_speech() {
    let (mut speech, _script) = scripted(Timeline::new(), HANG);
    speech.compare_mode();
    let message = fails(move || {
        speech.take_until("flood line 100", SHORT);
    });
    assert_eq!(
        message,
        "harness error: SpeechCollector::take_until needs Verbatim's speech and has no NVDA equivalent, so this scenario cannot be compared"
    );
}
