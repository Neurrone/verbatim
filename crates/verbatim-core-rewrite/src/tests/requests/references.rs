//! The objects Core names to a reader: how long each is kept, and the questions
//! that name them.

use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::batch::{Candidates, Done, StepOutcome, Subject};
use verbatim_protocol::peer::fixtures::{self, focus_subject};
use verbatim_protocol::peer::walk_answers::ReaderNodeAnswer;
use verbatim_protocol::peer::{
    EventKind, Id, Keeper, NoPlace, NodeRef, Plan, PropertyReads, ToAssignedOutpost, step,
};

use super::{act, found, node, node_of, read};
use crate::commands::Pressed;
use crate::probe::{self, Job, Nothing};
use crate::tests::effects::{at, commit, plan};
use crate::tests::inputs::{activated, ask, ids};
use crate::tests::rig::Rig;
use crate::tests::{APP, OTHER};
use crate::{Cx, Defect, Drain, Effect, Input, Peer, PlanFault, ToChild};

/// A node is kept while the job that read it has it, then while a record
/// does, and not after.
#[test]
fn a_reader_keeps_what_core_names_and_nothing_else() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            for _ in 0..2 {
                let node = node(&mut cx).await;
                commit(&mut cx, node);
            }
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow", "ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(
        rig.answer(APP, found(2)),
        ["ask 40 Follow", "ask 40 Activate", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.keeps(APP), ids(&[2]), "the record names it alone");
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(
        rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1))),
        ["cancel 40 Withdrawn"]
    );
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// An event's element is kept while its job waits, and not once a newer one
/// replaces it.
#[test]
fn a_waiting_entrys_ids_are_kept_and_a_replaced_ones_are_not() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(rig.kept(Peer::Listener), ids(&[2]));
    assert_eq!(
        rig.decided(),
        ["replaced Listener(PeerGeneration(RequestNumber(2)))"]
    );
}

#[test]
fn a_dump_shows_where_the_front_waits_and_every_request_out() {
    let mut rig = Rig::with(&[APP]);
    let before = rig.reducer.dump().requests().to_vec();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let dump = rig.reducer.dump();
    let front = dump.front().expect("a job runs");
    assert_eq!(front.job(), "probe");
    assert_eq!(
        front.at().file(),
        crate::tests::inputs::RIG_FILE,
        "it waits in `ask`"
    );
    let mut requests = dump.requests().to_vec();
    requests.retain(|number| !before.contains(number));
    assert_eq!(requests, [rig.last(APP)]);
}

/// Its job goes on, and has a copy until the second read.
#[test]
fn dropping_the_last_copy_frees_an_object() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = node(&mut cx).await;
            let copy = first.clone();
            drop(first);
            node(&mut cx).await;
            drop(copy);
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(rig.answer(APP, found(2)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[]));
}

#[test]
fn dropping_a_whole_answer_frees_what_it_brought() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let mut plan = Plan::new();
            for _ in 0..2 {
                let read =
                    step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
                plan.add(read.with_node());
            }
            let answers = cx.ask(&at(APP, 1), plan).await;
            node(&mut cx).await;
            drop(answers);
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read Read"]
    );
    let steps = vec![read(1), read(2)];
    assert_eq!(
        rig.answer(APP, crate::tests::inputs::answered(steps)),
        ["ask 40 Read"]
    );
    assert_eq!(rig.keeps(APP), ids(&[1, 2]));
    assert_eq!(rig.answer(APP, found(3)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[]));
}

/// The record takes another while a job still acts on the first.
#[test]
fn an_object_stays_while_a_job_uses_it_though_its_record_replaced_it() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = node(&mut cx).await;
            commit(&mut cx, first);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow"]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = cx.read(|core| core.focus().node());
            let first = first.expect("the record keeps it");
            let second = node(&mut cx).await;
            commit(&mut cx, second);
            let mut question = first.plan();
            question
                .about_action(|subject| step::Activate { subject })
                .expect("the focus has an action");
            let _ = cx.ask_node(question).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(
        rig.answer(APP, found(2)),
        ["ask 40 Follow", "ask 40 Activate", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.keeps(APP), ids(&[1, 2]));
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.kept(APP), ids(&[2]));
}

/// Two elements of one watch are never taken for one.
#[test]
fn one_question_names_the_elements_of_two_events() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let mut plan = Plan::new();
            for element in &elements {
                plan.add(step::Activate {
                    subject: Subject::<
                        verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::UiaNode>,
                    >::token(
                        &element.0, verbatim_protocol::peer::SubjectSeal::fixture()
                    )
                    .into(),
                });
            }
            let _ = cx.ask(&elements[0].0, plan).await;
            Ok(())
        }),
        ["ask Listener Activate Activate"]
    );
    assert_eq!(rig.named, ids(&[1, 2]));
}

/// A question about the new focus also names the old focus's ancestors.
#[test]
fn a_question_is_judged_by_the_window_of_what_it_is_about() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            let (mut plan, _) = plan();
            plan.add(act(&node));
            let _ = cx.ask(&at(APP, 2), plan).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate Activate"]);
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.judged, Some(fixtures::window(2).handle));
}

/// The id of what another reader keeps.
fn elsewhere() -> Id {
    Id::mint(Keeper::Elsewhere, 0)
}

/// Both readers gave their node the same id.
#[test]
fn a_question_can_mention_another_readers_object() {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = node(&mut cx).await;
            let second = node_of(&mut cx, OTHER).await;
            let which = step::IsOneOf {
                subject: focus_subject(),
                candidates: Candidates::Equal((&first).into(), vec![(&second).into()]),
            };
            let _ = cx.ask(&at(OTHER, 1), which).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 50 Read"]);
    assert_eq!(rig.answer(OTHER, found(1)), ["ask 50 IsOneOf"]);
    assert_eq!(rig.named, [vec![elsewhere()], ids(&[1])].concat());
}

/// An application's node is named first, in a window of its own.
#[test]
fn a_question_about_the_desktop_is_judged_by_what_its_own_reader_keeps() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let mut plan = Plan::new();
            plan.add(act(&node));
            plan.add(step::Activate {
                subject: Subject::<
                    verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::UiaNode>,
                >::token(
                    &elements[0].0,
                    verbatim_protocol::peer::SubjectSeal::fixture(),
                )
                .into(),
            });
            let _ = cx.ask(crate::machinery::thing::Thing::plain(), plan).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    let read = fixtures::node_read(1, 2, PropertyReads::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    assert_eq!(
        rig.answer(APP, crate::tests::inputs::answered(steps)),
        ["ask Listener Activate Activate"]
    );
    assert_eq!(rig.named, [vec![elsewhere()], ids(&[7])].concat());
    assert_eq!(rig.judged, Some(fixtures::window(1).handle));
}

/// Two reads find one object under one id.
#[test]
fn an_id_that_arrives_twice_is_held_until_both_its_references_go() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let earlier = node(&mut cx).await;
            let later = node(&mut cx).await;
            let _ = cx.ask(&later, act(&later)).await;
            drop(later);
            let _ = cx.ask(&earlier, act(&earlier)).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Read"]);
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["ask 40 Activate"]);
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.keeps(APP), ids(&[1]));
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// A job's question keeps its objects when the job has no other copy, and so
/// does a watch, until each ends.
#[test]
fn a_question_and_a_watch_keep_what_they_name() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let asked = act(&node(&mut cx).await);
            let _ = cx.ask(&at(APP, 1), asked).await;
            let watched = node(&mut cx).await;
            cx.watch(&watched, FollowGroup::Base, probe::watched)
                .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(rig.answer(APP, activated()), ["ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[]));
    assert_eq!(rig.answer(APP, found(2)), ["ask 40 Follow"]);
    assert_eq!(rig.kept(APP), ids(&[2]));
    assert_eq!(
        rig.change(|core| core.features.probe.keep_follow(None)),
        ["cancel 40 Withdrawn"]
    );
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// One full read replaces another unlogged, and so does a third beside them.
#[test]
fn core_logs_once_for_each_run_of_a_reader_that_it_holds_too_many_objects() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let mut held = Vec::new();
            for read in 0..7 {
                let named = step::UiaControllerFor::<Nothing> {
                    start: focus_subject(),
                    set: std::marker::PhantomData,
                };
                let found = cx.ask(&at(APP, 1), named).await;
                if read == 1 {
                    held.clear();
                }
                held.push(found);
            }
            Ok(())
        }),
        ["ask 40 UiaControllerFor"]
    );
    let nodes = 4_096;
    for read in 0..6 {
        let nodes = (0..nodes).map(|node| nodes * read + node);
        let nodes = nodes.map(|node| ReaderNodeAnswer {
            node: fixtures::sent(node, 1),
            values: fixtures::node_read(node, 1, PropertyReads::default()).values,
        });
        let steps = vec![StepOutcome::Done(Done::UiaControllerFor(nodes.collect()))];
        assert_eq!(
            rig.answer(APP, crate::tests::inputs::answered(steps)),
            ["ask 40 UiaControllerFor"]
        );
        // Logged once, as the count first passes the most.
        let logged: &[&str] = if read == 4 {
            &["many held 4 16384"]
        } else {
            &[]
        };
        assert_eq!(rig.decided(), logged, "{read}");
    }
    assert_eq!(
        rig.reducer.dump().held().last().map(|held| held.1),
        Some(5 * 4_096)
    );
}

/// A step naming another plan's step cannot be written: its job gives up
/// before it asks, and Core logs the defect.
#[test]
fn a_step_naming_another_plans_is_never_sent() {
    let mut rig = Rig::with(&[APP]);
    rig.defects = vec![Defect::Plan(PlanFault::no_place(NoPlace::OtherPlan))];
    rig.probe(|mut cx: Cx| async move {
        let mut other = Plan::new();
        let read = other.add(step::Read::<crate::probe::Nothing>::of(
            verbatim_protocol::peer::fixtures::focus_subject::<NodeRef>(),
        ));
        let (mut plan, _) = plan();
        plan.add(step::Read::<crate::probe::Nothing>::of(
            verbatim_protocol::peer::Subject::earlier(plan.earlier(&read)?),
        ));
        let got = cx.ask(&at(APP, 1), plan).await;
        cx.say(format!("{:?}", got.map(|_answers| ())));
        Ok(())
    })
    .nothing();
    assert_eq!(rig.defects, []);
    assert_eq!(rig.decided(), ["gave up probe: GaveUp(NoPlace(OtherPlan))"]);
}

#[test]
fn answers_read_through_another_plans_handle_are_a_defect() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let (_, other) = plan();
            let got = cx.ask(&at(APP, 1), plan().0).await;
            let got = got.expect("answered").get(other);
            cx.say(format!("{got:?}"));
            Ok(())
        }),
        ["ask 40 Activate"]
    );
    rig.defects = vec![Defect::Misread(rig.last(APP))];
    assert_eq!(rig.answer(APP, activated()), ["say Err(Failed(Defect))"]);
    assert_eq!(rig.defects, []);
}

/// A commit asks its follow, and then takes the node into its record.
#[test]
fn a_call_may_name_an_id_the_next_change_moves_into_a_record() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            commit(&mut cx, node);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow"]);
    assert_eq!(rig.named, ids(&[1]));
}

/// The record's question alone named the node.
#[test]
fn what_a_job_lets_go_of_ends_before_what_it_asks_next() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let (mut plan, acts) = (Plan::new(), act(&node(&mut cx).await));
            plan.add(acts);
            cx.call(&at(APP, 1), plan, probe::answered)
                .keep(|core, call| core.features.probe.keep_call(Some(call)));
            cx.change(|core| core.features.probe.keep_call(None));
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read"]
    );
    let answer = fixtures::outpost(fixtures::ended(rig.last(APP), found(1)));
    let answer = Input::Outpost(rig.generation(APP), answer);
    let effects = rig.reducer.step(answer, rig.now).into_effects().into_iter();
    let held = effects.filter_map(|effect| match effect {
        Effect::Send(sending) => match sending.message() {
            ToChild::Assigned(ToAssignedOutpost::Ask(ask)) => Some(ask.held.ids.len()),
            ToChild::Assigned(_)
            | ToChild::Listener(_)
            | ToChild::Unassigned(_)
            | ToChild::Recording(_) => None,
        },
        Effect::Watch(_)
        | Effect::ClosePipe(_)
        | Effect::Launch(..)
        | Effect::Open(..)
        | Effect::EndChild(..)
        | Effect::Say(..)
        | Effect::Profiles(_)
        | Effect::ApplySpeech { .. }
        | Effect::StopAllSpeech
        | Effect::DropStaleSpeech(_)
        | Effect::SendKeys(_)
        | Effect::ReleaseAtExit(_)
        | Effect::Press(_)
        | Effect::Check(_)
        | Effect::Work(..)
        | Effect::AbandonWork(_)
        | Effect::Ready
        | Effect::OutpostEnded(..)
        | Effect::Started(_)
        | Effect::Answer(_)
        | Effect::ShowMenu
        | Effect::KeyTable(_)
        | Effect::Save(_)
        | Effect::Reminded
        | Effect::Play(..)
        | Effect::Gesture(..)
        | Effect::Log(..) => None,
    });
    assert_eq!(held.collect::<Vec<_>>(), [1, 0]);
}

/// A job that pumps still has what it read before.
#[test]
fn a_paused_jobs_ids_are_kept() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            cx.queue(Job::new("pumped", |cx| ask(cx, APP, 1)));
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            drop(node);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
}

/// Has a job read node 1, and then queue a job that waits for another
/// application and one that acts on the node.
fn queues_a_job_about_a_node(rig: &mut Rig) {
    rig.up(APP);
    rig.up(OTHER);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            cx.queue(Job::new("between", |cx| ask(cx, OTHER, 1)));
            cx.queue(Job::new("acts", move |mut cx: Cx| async move {
                let got = cx.ask(&node, act(&node)).await;
                cx.say(format!("{got:?}"));
                Ok(())
            }));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    let did = rig.answer(APP, found(1));
    assert_eq!(rig.pumped(did), ["ask 50 Activate"]);
}

#[test]
fn a_queued_job_keeps_the_ids_it_names_until_it_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(
        rig.answer(OTHER, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// It runs all the same, and gives up.
#[test]
fn a_queued_jobs_question_is_not_sent_when_the_reader_it_names_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.answer(OTHER, activated()),
        ["say Ok(None)", "say Err(Unanswered(NotThere))"]
    );
    assert_eq!(
        rig.decided(),
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
