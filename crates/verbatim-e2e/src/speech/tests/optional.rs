//! Optional utterances: absent, heard in full, or cut off.

use std::panic::{AssertUnwindSafe, catch_unwind};

use verbatim_model::UtteranceEnding;

use super::{HANG, collector, ended, fails, queued, scripted};
use crate::speech::SpeechCollector;
use crate::speech::expected::{Expected, heard, optional, optional_up_to};
use crate::timeline::Timeline;

#[test]
fn an_optional_utterance_not_said_passes_and_is_reported_absent() {
    let mut speech = collector(vec![
        queued(1, "list"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&[optional("Working on it..."), heard("list")]);
    speech.expect_nothing_more(None);
    let outcomes: Vec<String> = speech
        .optional_outcomes()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(outcomes, ["\"Working on it...\": absent"]);
}

#[test]
fn an_optional_utterance_heard_in_full_passes_and_is_reported_in_full() {
    let mut speech = collector(vec![
        queued(1, "Working on it..."),
        ended(1, UtteranceEnding::Completed),
        queued(2, "list"),
        ended(2, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&[optional("Working on it..."), heard("list")]);
    speech.expect_nothing_more(None);
    assert_eq!(
        speech.optional_outcomes()[0].to_string(),
        "\"Working on it...\": in full"
    );
}

#[test]
fn an_optional_repeat_cut_off_by_the_utterance_it_repeats_passes_and_is_reported_cut_off() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "title terminal"),
        queued(4, "blank"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Cancelled),
        ended(3, UtteranceEnding::Completed),
        ended(4, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&[
        heard("title window"),
        optional("title terminal"),
        heard("title terminal"),
        heard("blank"),
    ]);
    speech.expect_nothing_more(None);
    assert_eq!(
        speech.optional_outcomes()[0].to_string(),
        "\"title terminal\": cut off"
    );
}

/// A step whose speech may begin with a second suggestions-closed
/// sound, which may arrive before its keys are sent.
fn tab_after_escape() -> [Expected; 2] {
    [
        optional("sound: suggestions-closed"),
        heard("account button"),
    ]
}

#[test]
fn a_leading_optional_utterance_arrived_before_the_keys_is_matched_by_the_step() {
    let (mut speech, mut script) = scripted(Timeline::new(), HANG);
    script.feed(vec![
        queued(1, "sound: suggestions-closed"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
    script.feed(vec![
        queued(2, "account button"),
        ended(2, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&tab_after_escape());
    speech.expect_nothing_more(None);
    assert_eq!(
        speech.optional_outcomes()[0].to_string(),
        "\"sound: suggestions-closed\": in full"
    );
}

#[test]
fn other_speech_arrived_before_the_keys_fails_the_check_despite_a_leading_optional() {
    let mut speech = collector(vec![
        queued(1, "sound: suggestions-closed"),
        queued(2, "Search box"),
    ]);
    let message = fails(move || {
        speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
    });
    assert_eq!(
        message,
        "harness error: utterances no assertion matched were waiting before the keys [\"tab\"]: [\"sound: suggestions-closed\", \"Search box\"]"
    );
}

#[test]
fn a_leading_optional_utterance_arrived_after_the_keys_is_matched_in_sequence() {
    let (mut speech, mut script) = scripted(Timeline::new(), HANG);
    speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
    script.feed(vec![
        queued(1, "sound: suggestions-closed"),
        queued(2, "account button"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&tab_after_escape());
    speech.expect_nothing_more(None);
    assert_eq!(
        speech.optional_outcomes()[0].to_string(),
        "\"sound: suggestions-closed\": in full"
    );
}

#[test]
fn a_leading_optional_utterance_never_said_passes_the_check_and_the_step() {
    let (mut speech, mut script) = scripted(Timeline::new(), HANG);
    speech.require_asserted_before("before the keys [\"tab\"]", &tab_after_escape());
    script.feed(vec![
        queued(1, "account button"),
        ended(1, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&tab_after_escape());
    speech.expect_nothing_more(None);
    assert_eq!(
        speech.optional_outcomes()[0].to_string(),
        "\"sound: suggestions-closed\": absent"
    );
}

#[test]
fn more_repeats_than_an_optional_utterance_declares_fail() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "title terminal"),
        queued(4, "title terminal"),
        queued(5, "blank"),
    ]);
    let message = fails(move || {
        speech.expect_sequence(&[
            heard("title window"),
            optional("title terminal"),
            heard("title terminal"),
            heard("blank"),
        ]);
    });
    assert!(
        message.contains("first difference: utterance 3, character 0"),
        "{message}"
    );
}

#[test]
fn two_repeats_of_an_optional_utterance_declared_twice_pass_and_are_reported() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "title terminal"),
        queued(4, "title terminal"),
        queued(5, "blank"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Cancelled),
        ended(3, UtteranceEnding::Cancelled),
        ended(4, UtteranceEnding::Completed),
        ended(5, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&[
        heard("title window"),
        optional_up_to("title terminal", 2),
        heard("title terminal"),
        heard("blank"),
    ]);
    speech.expect_nothing_more(None);
    assert_eq!(
        speech.optional_outcomes()[0].to_string(),
        "\"title terminal\": 2 times: cut off, cut off"
    );
}

#[test]
fn an_optional_utterance_followed_only_by_its_own_text_is_a_harness_error() {
    let mut speech = collector(Vec::new());
    let payload = catch_unwind(AssertUnwindSafe(move || {
        speech.expect_sequence(&[optional("title terminal"), heard("title terminal")]);
    }))
    .expect_err("the assertion fails");
    assert_eq!(
        payload.downcast_ref::<String>().map(String::as_str),
        Some(
            "harness error: the optional utterance \"title terminal\" is not followed by an utterance of other text that is always said"
        )
    );
}

#[test]
fn an_absent_optional_repeat_leaves_its_one_required_copy_to_be_heard_in_full() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "blank"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Cancelled),
        ended(3, UtteranceEnding::Completed),
    ]);
    let message = fails(move || {
        speech.expect_sequence(&[
            heard("title window"),
            optional("title terminal"),
            heard("title terminal"),
            heard("blank"),
        ]);
    });
    assert_eq!(
        message,
        "the utterance \"title terminal\" was expected to end Completed, but ended Cancelled"
    );
}

/// A Windows Terminal window's launch: its terminal repeated, and the
/// repeat's line, are optional before the terminal heard in full.
fn launch() -> [Expected; 5] {
    [
        heard("title window"),
        optional_up_to("title terminal", 1),
        optional("blank"),
        heard("title terminal"),
        heard("blank"),
    ]
}

/// The outcomes of the launch's two optional utterances.
fn launch_outcomes(speech: &SpeechCollector) -> Vec<String> {
    speech
        .optional_outcomes()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_launch_said_once_leaves_both_optional_utterances_absent() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "blank"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Completed),
        ended(3, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&launch());
    speech.expect_nothing_more(None);
    assert_eq!(
        launch_outcomes(&speech),
        ["\"title terminal\": absent", "\"blank\": absent"]
    );
}

#[test]
fn a_launch_repeat_without_its_line_is_matched_as_the_optional_terminal() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "title terminal"),
        queued(4, "blank"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Cancelled),
        ended(3, UtteranceEnding::Completed),
        ended(4, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&launch());
    speech.expect_nothing_more(None);
    assert_eq!(
        launch_outcomes(&speech),
        ["\"title terminal\": cut off", "\"blank\": absent"]
    );
}

#[test]
fn a_launch_repeat_with_its_line_cut_off_waits_for_the_terminal_heard_in_full() {
    let mut speech = collector(vec![
        queued(1, "title window"),
        queued(2, "title terminal"),
        queued(3, "blank"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Completed),
        queued(4, "title terminal"),
        ended(3, UtteranceEnding::Cancelled),
        queued(5, "blank"),
        ended(4, UtteranceEnding::Completed),
        ended(5, UtteranceEnding::Completed),
    ]);
    speech.expect_sequence(&launch());
    speech.expect_nothing_more(None);
    assert_eq!(
        launch_outcomes(&speech),
        ["\"title terminal\": in full", "\"blank\": cut off"]
    );
}

#[test]
fn other_text_in_an_optional_utterance_s_place_fails() {
    let mut speech = collector(vec![
        queued(1, "Working on it"),
        queued(2, "list"),
        ended(1, UtteranceEnding::Completed),
        ended(2, UtteranceEnding::Completed),
    ]);
    let message =
        fails(move || speech.expect_sequence(&[optional("Working on it..."), heard("list")]));
    assert!(
        message.contains("first difference: utterance 0, character 0"),
        "{message}"
    );
}
