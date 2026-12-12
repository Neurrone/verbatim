//! Report focus as an event-queue entry: one read of the committed
//! focus's node at its turn, "No focus" with nothing committed, silence
//! for any outcome but a result, and the not-responding sound for a hung
//! window.
use crate::entries::tests::found_at;
use crate::readers::Found;

use verbatim_model::property::{
    PropertyAnswer, PropertyId, PropertyValue, PropertyValues, TextSummary,
};
use verbatim_model::request::{Press, PressAction};
use verbatim_model::{Effect as Said, KeySeq, ReviewCommand, Role, TraceId, WindowHandle};

use crate::entries::tests::{
    APP, Held, OUTPOST, SPOKEN_FOLLOWED, answer, feed_at, focus_read, node, ready,
};
use crate::entries::{Entry, feed};
use crate::event_queue::{Foreground, Input, Timed};
use crate::keys::entry::PressEntry;
use verbatim_model::Effect;

/// The application's window 4 in front.
const IN_FRONT: Foreground = Foreground {
    window: WindowHandle(4),
    root_owner: WindowHandle(4),
    process: Some(APP),
    thread: 41,
    by_class: None,
    ..Foreground::BLANK
};

/// The startup read answered: the button "OK" committed, its `Follow`
/// request 2, so the next request is 3.
fn committed() -> Held {
    let mut state = ready();
    assert_eq!(
        feed_at(&mut state, 500, Input::Foreground(IN_FRONT)),
        ["send Outpost(Pid(40)) CurrentFocus"]
    );
    assert_eq!(
        found_at(&mut state, 600, (OUTPOST, 1), Found::Read(focus_read(None))),
        SPOKEN_FOLLOWED
    );
    state
}

/// Report focus pressed as key `key`, `repeat` extra times.
fn press(key: u64, repeat: u8) -> Input<Entry> {
    Input::Entry(Entry::Press(Box::new(PressEntry::new(
        TraceId::from_raw(70 + key),
        Press {
            key_seq: KeySeq::new(key),
            pressed_at_us: 0,
            action: PressAction::Command {
                command: ReviewCommand::ReportFocus,
                repeat,
            },
        },
    ))))
}

/// An edit field "Body" whose text summary is `summary`.
fn field(summary: TextSummary) -> Input<Entry> {
    answer(
        OUTPOST,
        3,
        crate::entries::tests::properties(PropertyValues(vec![
            PropertyAnswer {
                id: PropertyId::Name,
                value: Some(PropertyValue::Text("Body".to_owned())),
            },
            PropertyAnswer {
                id: PropertyId::Role,
                value: Some(PropertyValue::Role(Role::EditableText)),
            },
            PropertyAnswer {
                id: PropertyId::Value,
                value: Some(PropertyValue::Text("one two".to_owned())),
            },
            PropertyAnswer {
                id: PropertyId::TextSummary,
                value: Some(PropertyValue::TextSummary(summary)),
            },
        ])),
    )
}

#[test]
fn with_nothing_committed_it_says_no_focus_and_asks_nothing() {
    let mut state = ready();
    assert_eq!(
        feed_at(&mut state, 1_000, press(1, 0)),
        ["Message(NoFocus)"]
    );
    assert_eq!(state.queue.front_for_tests(), None);
}

#[test]
fn it_reads_the_committed_node_live_and_speaks_it_with_its_line() {
    let mut state = committed();
    assert_eq!(
        feed_at(&mut state, 1_000, press(1, 0)),
        ["send Outpost(Pid(40)) other"]
    );
    assert_eq!(
        crate::entries::tests::last_op(&state).as_ref(),
        Some(&verbatim_model::batch::Op::Read {
            subject: verbatim_model::batch::Subject::Node(node(2)),
            set: super::report_set(&state),
        })
    );
    assert_eq!(
        feed_at(
            &mut state,
            2_000,
            field(TextSummary::Line("one two\n".to_owned()))
        ),
        ["Label(\"Body\") Role(EditableText)", "Text(\"one two\")"]
    );
    // The answer is only spoken: the committed focus stays the button.
    assert_eq!(state.versions.focus().unwrap().context.snapshot.id, node(2));
}

#[test]
fn a_selection_is_spoken_as_selected_text() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 0));
    assert_eq!(
        feed_at(
            &mut state,
            2_000,
            field(TextSummary::Selected("two".to_owned()))
        ),
        [
            "Label(\"Body\") Role(EditableText)",
            "Phrase(Preselected(Text(\"two\")))"
        ]
    );
}

#[test]
fn a_repeat_spells_the_name() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 1));
    assert_eq!(
        feed_at(&mut state, 2_000, field(TextSummary::Line(String::new()))),
        ["SpelledCapital(\"B\") Text(\"o\") Text(\"d\") Text(\"y\")"]
    );
}

#[test]
fn each_press_waits_its_turn_and_is_spoken() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 0));
    assert_eq!(
        feed_at(&mut state, 1_100, press(2, 0)),
        Vec::<String>::new()
    );
    assert_eq!(
        feed_at(&mut state, 2_000, field(TextSummary::Line("a".to_owned()))),
        [
            "Label(\"Body\") Role(EditableText)",
            "Text(\"a\")",
            "send Outpost(Pid(40)) other"
        ]
    );
}

#[test]
fn a_hung_window_plays_the_sound_and_says_nothing() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 0));
    let effects = feed(
        &mut state.state,
        &mut state.runtime,
        Timed {
            now: crate::now::Now::from_raw(2_000),
            input: Input::RefusedHung(verbatim_model::request::RequestNumber(3)),
        },
    )
    .unwrap();
    assert_eq!(
        effects,
        [Effect::PlayEarcon(verbatim_model::Earcon::AppNotResponding)]
    );
}

#[test]
fn a_node_not_there_says_nothing() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 0));
    assert_eq!(
        feed_at(
            &mut state,
            2_000,
            crate::entries::tests::answer_outcome(
                OUTPOST,
                3,
                verbatim_model::request::Outcome::NotThere
            )
        ),
        Vec::<String>::new()
    );
}

/// The speech of an entry carries the newest key number at its arrival:
/// a key that joins later does not move it.
#[test]
fn its_speech_carries_its_own_key_number_not_a_later_keys() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(5, 0));
    let _ = feed_at(&mut state, 1_100, press(6, 0));
    let effects = feed(
        &mut state.state,
        &mut state.runtime,
        Timed {
            now: crate::now::Now::from_raw(2_000),
            input: field(TextSummary::Line("a".to_owned())),
        },
    )
    .unwrap();
    let keys: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            Said::Speak(_, key) => Some(*key),
            Said::StopSpeech
            | Said::Queue(_)
            | Said::DropExpiredSpeech(_)
            | Said::PlayEarcon(_)
            | Said::CopyToClipboard(_)
            | Said::KeepDisplayOn(_)
            | Said::SettingsChanged(_)
            | Said::ForKey(..)
            | Said::ReadClock { .. }
            | Said::Show(_)
            | Said::Observed(_) => None,
        })
        .collect();
    assert_eq!(keys, [Some(KeySeq::new(5)), Some(KeySeq::new(5))]);
    assert_eq!(state.arrivals.fence().key(), Some(KeySeq::new(6)));
}

/// A press reaches the queue through the reducer, and the reducer leaves
/// the fence its speech carries.
#[test]
fn the_reducer_routes_a_press_into_the_queue_and_keeps_its_fence() {
    use verbatim_model::request::{QueueEffect, QueueInput};
    let mut held = Held::default();
    let effects = crate::reduce(
        &mut held.state,
        &mut held.runtime,
        &verbatim_model::Arrival {
            at_us: 1_000,
            input: verbatim_model::Input::Queue {
                trace_id: TraceId::from_raw(9),
                input: QueueInput::Press(Box::new(Press {
                    key_seq: KeySeq::new(9),
                    pressed_at_us: 900,
                    action: PressAction::Command {
                        command: ReviewCommand::ReportFocus,
                        repeat: 0,
                    },
                })),
            },
        },
    );
    let [
        Said::Speak(utterance, key),
        Said::Queue(QueueEffect::WakeAt(None)),
    ] = effects.as_slice()
    else {
        panic!("the message and the wake: {effects:?}");
    };
    assert_eq!(*key, Some(KeySeq::new(9)));
    assert_eq!(
        utterance.segments,
        crate::review_text::message(verbatim_model::Message::NoFocus)
    );
}

/// An index mark joins the queue in arrival order: it waits behind the
/// press whose request is out, and is taken after it.
#[test]
fn an_index_mark_waits_its_turn_behind_a_press() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 0));
    assert_eq!(
        feed_at(
            &mut state,
            1_100,
            Input::Entry(Entry::Mark(
                verbatim_model::SpeechMark(7),
                crate::keys::entry::Fence::default()
            ))
        ),
        Vec::<String>::new()
    );
    assert_eq!(state.queue.waiting_for_tests(), 1);
    let _ = feed_at(&mut state, 2_000, field(TextSummary::Line("a".to_owned())));
    assert_eq!(state.queue.waiting_for_tests(), 0);
    assert_eq!(state.queue.front_for_tests(), None);
}

/// The focus's properties as read live: `name` of `role`.
fn named(name: Option<&str>, role: Role) -> Input<Entry> {
    let mut values = vec![PropertyAnswer {
        id: PropertyId::Role,
        value: Some(PropertyValue::Role(role)),
    }];
    if let Some(name) = name {
        values.push(PropertyAnswer {
            id: PropertyId::Name,
            value: Some(PropertyValue::Text(name.to_owned())),
        });
    }
    answer(
        OUTPOST,
        3,
        crate::entries::tests::properties(PropertyValues(values)),
    )
}

/// A third press within the interval spells the name with each
/// character's description.
#[test]
fn a_third_press_describes_each_character_of_the_name() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 2));
    assert_eq!(
        feed_at(&mut state, 2_000, named(Some("Ab"), Role::EditableText)),
        ["CharacterDescription(\"A\") CharacterDescription(\"b\")"]
    );
}

#[test]
fn a_repeat_on_a_focus_with_no_name_says_blank() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 1));
    assert_eq!(
        feed_at(&mut state, 2_000, named(None, Role::EditableText)),
        ["Message(Blank)"]
    );
}

/// Report focus speaks the focus and leaves the navigator where it is.
#[test]
fn it_leaves_the_navigator_where_it_is() {
    let mut state = committed();
    let parent = Input::Entry(Entry::Press(Box::new(PressEntry::new(
        TraceId::from_raw(80),
        Press {
            key_seq: KeySeq::new(1),
            pressed_at_us: 0,
            action: PressAction::Command {
                command: ReviewCommand::Parent,
                repeat: 0,
            },
        },
    ))));
    let _ = feed_at(&mut state, 1_000, parent);
    let group = verbatim_model::request::NodeRead {
        node: Some(node(7)),
        window: crate::entries::tests::win(6),
        values: crate::entries::tests::values("Buttons", Role::Group),
    };
    let _ = feed_at(
        &mut state,
        1_100,
        answer(OUTPOST, 3, crate::entries::tests::related(Some(group))),
    );
    let _ = feed_at(&mut state, 2_000, press(2, 0));
    assert_eq!(
        feed_at(
            &mut state,
            2_100,
            answer(
                OUTPOST,
                4,
                crate::entries::tests::properties(crate::entries::tests::values(
                    "OK",
                    Role::Button
                ))
            )
        ),
        ["Label(\"OK\") Role(Button)"]
    );
    assert_eq!(state.navigator_object().unwrap().id, node(7));
}

/// A dump taken while report focus waits for its read: the function
/// rebuilt from the dump's checkpoint takes the time the read was sent,
/// which the answer then stamps as the focus's value time, as the
/// straight run does.
#[test]
fn a_dump_with_report_focus_waiting_rebuilds_with_the_time_its_read_was_sent() {
    let mut state = committed();
    let _ = feed_at(&mut state, 1_000, press(1, 0));
    let json = serde_json::to_string(&state.state).unwrap();
    let mut restored = Held {
        state: serde_json::from_str(&json).unwrap(),
        runtime: crate::Runtime::default(),
    };
    let answer = field(TextSummary::Line("one two\n".to_owned()));
    let straight = feed_at(&mut state, 2_000, answer.clone());
    assert_eq!(feed_at(&mut restored, 2_000, answer), straight);
    let read_us = |held: &Held| {
        held.state
            .versions
            .focus()
            .and_then(|focus| focus.context.value_read_us)
    };
    assert_eq!(read_us(&restored), Some(1_000));
    assert_eq!(read_us(&state), Some(1_000));
}
