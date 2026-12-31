//! Late results: each becomes a job in its turn, unless its ticket is dropped
//! before that job starts.

use crate::Drain;
use crate::commands::{Pressed, Refused, Resolved};
use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{KeySeq, SegmentContent, SpeechMark, State};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{Outcome, RequestNumber, step};

use super::effects::{at, commit, plan};
use super::front::focus;
use super::inputs::{activated, says, unheld};
use super::requests::found;
use super::rig::Did;
use super::rig::Rig;
use super::{APP, OTHER};
use crate::probe::{self, Job, Nothing, Woke};
use crate::sim::Key;
use crate::{Core, Cx, Effect, Input, Peer, Span, Speech, Tell, Ticket, Unkept};

/// What a result comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Call,
    Watch,
    Time,
    Speech,
}

const EACH: [Of; 4] = [Of::Call, Of::Watch, Of::Time, Of::Speech];

const DELAY: Duration = Duration::from_millis(10);

/// Both applications up, and a focus to watch.
fn rig() -> Rig {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    assert_eq!(focus(&mut rig, 1), ["ask 40 Follow"]);
    rig
}

/// Asks for a result of `of`, which becomes the job `then` gives.
fn unkept(cx: &mut Cx, of: Of, then: fn() -> Job) -> Unkept<'_> {
    match of {
        Of::Call => cx.call(&at(APP, 1), plan().0, move |_outcome| then()),
        Of::Watch => {
            let focus = cx.read(|core| core.focus().node());
            let node = focus.expect("a focus").test_node().clone();
            cx.watch(&node, FollowGroup::Base, move |_tell| then())
        }
        Of::Time => cx.queue_after(DELAY, then),
        Of::Speech => cx.say_marked(Speech::at_mark(then()).then("text")),
    }
}

/// Puts `ticket` in place `place` of the record.
fn keep(core: &mut Core, place: usize, ticket: Option<Ticket>) {
    let probe = &mut core.features.probe;
    match place {
        0 => probe.keep_call(ticket),
        _ => probe.keep_due(ticket),
    }
}

/// Has the record await a result of `of`. Its request, if it has one.
#[track_caller]
fn awaits(rig: &mut Rig, of: Of, place: usize, then: fn() -> Job) -> RequestNumber {
    let did = rig.does(move |cx| {
        unkept(cx, of, then).keep(move |core, ticket| keep(core, place, Some(ticket)));
    });
    assert_eq!(did, asked(of), "{of:?}");
    rig.last(APP)
}

/// Speech reaches mark `mark` of the utterance `utterance`.
#[track_caller]
fn marks(rig: &mut Rig, utterance: u64, mark: u32) -> Did {
    let did = rig.step(super::inputs::mark_reached(
        utterance,
        SpeechMark(mark),
        rig.now,
    ));
    rig.pumped(did)
}

/// The utterance `utterance` ends.
#[track_caller]
fn ends(rig: &mut Rig, utterance: u64) {
    rig.step(super::inputs::utterance_ended(utterance))
        .nothing();
}

/// The watch `watch` tells an event of `kind`.
#[track_caller]
fn tells(rig: &mut Rig, watch: RequestNumber, kind: EventKind) -> Did {
    rig.followed(APP, watch, super::inputs::follow_change(kind, 7))
}

/// The result of `of` comes: of the request `asked`, or of the utterance
/// `utterance`.
#[track_caller]
fn comes(rig: &mut Rig, of: Of, asked: RequestNumber, utterance: u64) -> Did {
    let did = match of {
        Of::Call => rig.answers(APP, asked, activated()),
        Of::Watch => tells(rig, asked, EventKind::NameChange),
        Of::Time => rig.pass(DELAY),
        Of::Speech => marks(rig, utterance, 0),
    };
    rig.pumped(did)
}

/// The same, after Core cancelled the request: a call's answer or a
/// watch's event crosses the cancel, late.
#[track_caller]
fn comes_cancelled(rig: &mut Rig, of: Of, asked: RequestNumber, utterance: u64) -> Did {
    if matches!(of, Of::Call | Of::Watch) {
        rig.late();
    }
    comes(rig, of, asked, utterance)
}

/// Keeps the front busy until [`frees`].
fn holds(rig: &mut Rig) {
    assert_eq!(
        rig.probe(|mut cx| async move {
            let _ = cx.ask(&at(OTHER, 1), plan().0).await;
            Ok(())
        }),
        ["ask 50 Activate"]
    );
}

/// Ends what [`holds`] began, which is all that was done while it held.
/// What was done then.
#[track_caller]
fn frees(rig: &mut Rig) -> Did {
    let did = rig.answer(OTHER, activated());
    rig.pumped(did)
}

/// `did`, and then the cancel of a watch, which outlives the job a result
/// of `of` becomes, where the result is a watch's.
fn and_unwatched(of: Of, did: &[&str]) -> Vec<String> {
    let cancel = (of == Of::Watch).then_some("cancel 40 Withdrawn");
    let did = did.iter().copied().chain(cancel);
    did.map(str::to_owned).collect()
}

/// What asking for a result of `of` sends: an ask for a request, the
/// speech for speech, and nothing for a time.
fn asked(of: Of) -> &'static [&'static str] {
    match of {
        Of::Call => &["ask 40 Activate"],
        Of::Watch => &["ask 40 Follow"],
        Of::Time => &[],
        Of::Speech => &["say text"],
    }
}

/// Queues a job that drops the ticket in place `place`.
#[track_caller]
fn drops(rig: &mut Rig, place: usize) -> Did {
    rig.probe(move |mut cx| async move {
        cx.change(move |core| keep(core, place, None));
        Ok(())
    })
}

fn first() -> Job {
    says("first")
}

fn second() -> Job {
    says("second")
}

/// Lets go of its ticket, and says so.
fn lets_go() -> Job {
    Job::new("lets go", |mut cx: Cx| async move {
        cx.change(|core| keep(core, 0, None));
        cx.say("let go");
        Ok(())
    })
}

#[test]
fn a_ticket_dropped_before_its_job_starts_cancels_the_result() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["late request 3 of 40.1"] as &[&str],
        &["late request 3 of 40.1"] as &[&str],
        &[],
        &[],
    ]
    .into_iter();
    for of in EACH {
        let mut rig = rig();
        let asked = awaits(&mut rig, of, 0, first);
        let cancelled: &[&str] = match of {
            Of::Call | Of::Watch => &["cancel 40 Withdrawn"],
            Of::Time | Of::Speech => &[],
        };
        assert_eq!(drops(&mut rig, 0), cancelled, "{of:?}");
        assert_eq!(
            comes_cancelled(&mut rig, of, asked, 1),
            [""; 0],
            "{of:?}, dropped before it came"
        );

        let asked = awaits(&mut rig, of, 0, first);
        holds(&mut rig);
        drops(&mut rig, 0).nothing();
        comes(&mut rig, of, asked, 2).nothing();
        let did = and_unwatched(of, &[]);
        assert_eq!(frees(&mut rig), did, "{of:?}, with its job queued");

        let asked = awaits(&mut rig, of, 0, lets_go);
        let did = and_unwatched(of, &["say let go"]);
        assert_eq!(
            comes(&mut rig, of, asked, 3),
            did,
            "{of:?}, as its job runs"
        );
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_ticket_put_in_anothers_place_cancels_the_older_result() {
    for of in EACH {
        let mut rig = rig();
        let older = awaits(&mut rig, of, 0, first);
        holds(&mut rig);
        rig.probe(move |mut cx| async move {
            unkept(&mut cx, of, second).keep(|core, ticket| keep(core, 0, Some(ticket)));
            Ok(())
        })
        .nothing();
        comes(&mut rig, of, older, 1).nothing();
        // The newer is asked for once the front is free, and the older's
        // watch is cancelled.
        assert_eq!(frees(&mut rig), and_unwatched(of, asked(of)), "{of:?}");
        let newer = rig.last(APP);
        assert_eq!(comes(&mut rig, of, newer, 2), ["say second"], "{of:?}");
    }
}

/// An utterance whose marks' ticket is dropped leaves Core's records at
/// once, so no `Ended` of it is awaited.
#[test]
fn a_result_that_no_record_keeps_is_cancelled() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["late request 3 of 40.1"] as &[&str],
        &["late request 3 of 40.1"] as &[&str],
        &[],
        &[],
    ]
    .into_iter();
    for of in EACH {
        let mut rig = rig();
        let cancelled = matches!(of, Of::Call | Of::Watch).then_some("cancel 40 Withdrawn");
        let did: Vec<_> = asked(of).iter().copied().chain(cancelled).collect();
        let unkept = rig.does(move |cx| drop(unkept(cx, of, first)));
        assert_eq!(unkept, did, "{of:?}");
        assert_eq!(rig.reducer.dump().utterances(), 0, "{of:?}");
        let asked = rig.last(APP);
        assert_eq!(comes_cancelled(&mut rig, of, asked, 1), [""; 0], "{of:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn dropping_one_ticket_leaves_anothers_job_in_the_queue() {
    for (dropped, left) in [(0, "say second"), (1, "say first")] {
        for of in EACH {
            let mut rig = rig();
            let older = awaits(&mut rig, of, 0, first);
            let newer = awaits(&mut rig, of, 1, second);
            holds(&mut rig);
            drops(&mut rig, dropped).nothing();
            comes(&mut rig, of, older, 1).nothing();
            comes(&mut rig, of, newer, 2).nothing();
            let did = and_unwatched(of, &[left]);
            assert_eq!(frees(&mut rig), did, "{of:?}, {dropped} dropped");
        }
    }
}

/// A watch's newer event of one kind would replace its waiting one, as any
/// event's would.
#[test]
fn results_keep_their_order_and_survive_newer_jobs() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["gave up focus after waiting: GaveUp(Unanswered(NotThere))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Unanswered(NotThere))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Unanswered(NotThere))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Unanswered(NotThere))"] as &[&str],
    ]
    .into_iter();
    for of in EACH {
        let mut rig = rig();
        let older = awaits(&mut rig, of, 0, first);
        let newer = awaits(&mut rig, Of::Call, 1, second);
        holds(&mut rig);
        comes(&mut rig, of, older, 1).nothing();
        comes(&mut rig, Of::Call, newer, 2).nothing();
        unheld(&mut rig, says("command")).nothing();
        rig.tell(EventKind::UiaFocus, 1).nothing();
        if of == Of::Watch {
            tells(&mut rig, older, EventKind::ValueChange).nothing();
        }
        let mut said = vec!["say first", "say second", "say command"];
        let read = "ask Listener Read Ancestors";
        assert_eq!(frees(&mut rig), [&said[..], &[read]].concat(), "{of:?}");
        // The focus job reads the focus's element, which is gone.
        said.clear();
        if of == Of::Watch {
            said.push("say first");
        }
        let gone = rig.answer(Peer::Listener, Outcome::NotThere);
        assert_eq!(gone, said, "{of:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_pump_ends_though_a_dropped_ticket_took_out_what_it_waited_for() {
    let mut rig = rig();
    let asked = awaits(&mut rig, Of::Call, 0, first);
    holds(&mut rig);
    rig.probe(|mut cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.say("resumed");
        Ok(())
    })
    .nothing();
    drops(&mut rig, 0).nothing();
    comes(&mut rig, Of::Call, asked, 1).nothing();
    assert_eq!(frees(&mut rig), ["say resumed"]);
    assert!(rig.idle());
}

#[test]
fn a_results_speech_has_the_newest_key_pressed_before_it_came() {
    for (pressed_first, latest_key) in [(true, KeySeq::new(9)), (false, KeySeq::NONE_YET)] {
        for of in EACH {
            let mut rig = rig();
            let asked = awaits(&mut rig, of, 0, first);
            holds(&mut rig);
            let press = |rig: &mut Rig| {
                let press = Key::at(rig.now).number(9).press();
                rig.step(Input::Pressed(press, Resolved::Refused(Refused::Unbound)))
                    .nothing();
            };
            if pressed_first {
                press(&mut rig);
            }
            comes(&mut rig, of, asked, 1).nothing();
            if !pressed_first {
                press(&mut rig);
            }
            assert_eq!(frees(&mut rig), ["say first"]);
            assert_eq!(rig.latest_key, latest_key, "{of:?}");
        }
    }
}

/// Says three marks, numbered from `first`, and text after each.
fn says_marks(rig: &mut Rig, first: u64) {
    assert_eq!(
        rig.does(move |cx| {
            let speech = Speech::at_mark(probe::spoken(first)).then("one");
            let speech = speech.then_mark(probe::spoken(first + 1)).then("two");
            let speech = speech.then_mark(probe::spoken(first + 2));
            cx.say_marked(speech)
                .keep(move |core, speech| core.features.probe.keep_speech(first + 2, speech));
        }),
        ["say onetwo"]
    );
}

#[test]
fn marks_run_their_jobs_in_order_with_those_the_voice_skipped() {
    let mut rig = rig();
    says_marks(&mut rig, 10);
    for mark in 0..3 {
        marks(&mut rig, 1, mark).nothing();
        assert_eq!(rig.woke(), [Woke::Spoken(10 + u64::from(mark))]);
    }
    says_marks(&mut rig, 20);
    for woke in [&[20, 21, 22].map(Woke::Spoken)[..], &[]] {
        marks(&mut rig, 2, 2).nothing();
        assert_eq!(rig.woke(), woke);
    }
}

#[test]
fn speech_in_parts_comes_after_its_mark() {
    let mut rig = rig();
    let says = Job::new("says", |mut cx: Cx| async move {
        let speech = Speech::at_mark(probe::spoken(5));
        let speech = speech.then([Span::label("Inner"), Span::position(1, Some(4))]);
        cx.say_marked(speech)
            .keep(|core, speech| core.features.probe.keep_speech(5, speech));
        Ok(())
    });
    // The speech is the step's one effect after the job's start.
    let effects = rig.reducer.step(Input::Probe(says), rig.now).into_effects();
    let [Effect::Tell(Tell::Started(_)), Effect::Say(saying)] =
        <[Effect; 2]>::try_from(effects).expect("two effects")
    else {
        panic!("it starts, then speaks");
    };
    let parts = saying
        .speech()
        .segments()
        .iter()
        .map(|part| part.content.clone());
    let expected = [
        SpeechMark(0).into(),
        SegmentContent::Label("Inner".to_owned()).into(),
        SegmentContent::Position {
            position: 1,
            set_size: Some(4),
        }
        .into(),
    ];
    assert_eq!(parts.collect::<Vec<_>>(), expected);
    marks(&mut rig, 1, 0).nothing();
    assert_eq!(rig.woke(), [Woke::Spoken(5)]);
}

#[test]
fn speech_with_nothing_in_it_is_not_sent() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| {
            cx.say("");
            cx.say(String::new());
            cx.say([]);
            cx.say(Vec::new());
            cx.say([Span::label(""), Span::value("")]);
            cx.say([Span::label(""), Span::state(State::Selected)]);
        }),
        ["say Selected"],
        "the state alone"
    );
}

#[test]
fn speech_cut_off_drops_the_marks_it_did_not_reach() {
    let mut rig = rig();
    says_marks(&mut rig, 10);
    marks(&mut rig, 1, 0).nothing();
    ends(&mut rig, 1);
    marks(&mut rig, 1, 2).nothing();
    assert_eq!(rig.woke(), [Woke::Spoken(10)]);
    assert_eq!(rig.reducer.dump().utterances(), 0);
}

#[test]
fn a_marks_job_in_the_queue_runs_though_its_speech_ends() {
    let mut rig = rig();
    says_marks(&mut rig, 10);
    holds(&mut rig);
    marks(&mut rig, 1, 2).nothing();
    ends(&mut rig, 1);
    assert_eq!(frees(&mut rig), [""; 0]);
    assert_eq!(rig.woke(), [10, 11, 12].map(Woke::Spoken));
}

#[test]
fn a_ticket_dropped_between_two_marks_forgets_the_second() {
    let mut rig = rig();
    assert_eq!(
        rig.does(|cx| {
            let speech = Speech::at_mark(lets_go()).then("one").then_mark(first());
            cx.say_marked(speech)
                .keep(|core, speech| keep(core, 0, Some(speech)));
        }),
        ["say one"]
    );
    assert_eq!(marks(&mut rig, 1, 0), ["say let go"]);
    marks(&mut rig, 1, 1).nothing();
}

/// Both jobs wait as the first starts.
#[test]
fn a_ticket_dropped_by_one_of_its_jobs_removes_the_others() {
    let mut rig = rig();
    let watch = awaits(&mut rig, Of::Watch, 0, lets_go);
    holds(&mut rig);
    for kind in [
        EventKind::NameChange,
        EventKind::ValueChange,
        EventKind::StateChange,
    ] {
        tells(&mut rig, watch, kind).nothing();
    }
    assert_eq!(frees(&mut rig), ["say let go", "cancel 40 Withdrawn"]);
}

#[test]
fn two_utterances_each_get_their_own_marks() {
    let mut rig = rig();
    says_marks(&mut rig, 10);
    says_marks(&mut rig, 20);
    marks(&mut rig, 1, 1).nothing();
    marks(&mut rig, 2, 0).nothing();
    marks(&mut rig, 1, 2).nothing();
    marks(&mut rig, 2, 2).nothing();
    assert_eq!(rig.woke(), [10, 11, 20, 12, 21, 22].map(Woke::Spoken));
}

#[test]
fn another_node_in_the_records_place_ends_the_watch_of_the_last() {
    let mut rig = rig();
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>())
                    .with_node();
            let found = cx.ask(&at(APP, 1), read).await?;
            commit(&mut cx, found.node);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(
        rig.answer(APP, found(2)),
        ["ask 40 Follow", "cancel 40 Withdrawn"]
    );
}
