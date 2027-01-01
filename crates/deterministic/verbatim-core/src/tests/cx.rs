//! What a job's context does, and when.

use crate::Drain;
use crate::commands::Pressed;
use std::sync::mpsc::{Sender, channel};

use verbatim_protocol::peer::Time;

use super::APP;
use super::effects::{at, plan};
use super::inputs::{activated, ask, says};
use super::rig::Rig;
use crate::{Core, Cx, Defect, Tell};

/// Uses its context as it is dropped, and tells that it did.
struct Last(Cx, Sender<Time>);

impl Drop for Last {
    fn drop(&mut self) {
        self.0.change(|_core| ());
        self.0.say("dropped");
        let _ = self.1.send(self.0.read(Core::now));
    }
}

/// How a job that holds a context in a [`Last`] goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    Ends,
    Strays,
    Asks,
    Pauses,
}

/// The reducer is dropped while the last two wait.
#[test]
fn a_context_is_usable_before_the_first_wait_and_as_its_job_is_let_go() {
    for goes in [Goes::Ends, Goes::Strays, Goes::Asks, Goes::Pauses] {
        let mut rig = Rig::with(&[APP]);
        let (dropped, told) = channel();
        if goes == Goes::Strays {
            rig.defects.push(Defect::StrayWait);
        }
        let probed = rig.probe(move |mut cx| {
            cx.say("first");
            cx.queue(says("next"));
            let mut last = Last(cx, dropped);
            async move {
                match goes {
                    Goes::Ends => {}
                    Goes::Strays => std::future::pending().await,
                    Goes::Asks => drop(last.0.ask(&at(APP, 1), plan().0).await),
                    Goes::Pauses => {
                        last.0
                            .queue(crate::probe::Job::new("asks", |cx| ask(cx, APP, 1)));
                        last.0
                            .drain(Drain::Flush(Pressed::fixture().may_flush()))
                            .await;
                    }
                }
                Ok(())
            }
        });
        // The job it queued waits for the pump its queueing asked for,
        // unless the job's own drain runs it.
        let probed = match goes {
            Goes::Ends | Goes::Strays => rig.pumped(probed),
            Goes::Asks | Goes::Pauses => probed,
        };
        let did: &[&str] = match goes {
            Goes::Ends | Goes::Strays => &["say first", "say dropped", "say next"],
            Goes::Asks => &["say first", "ask 40 Activate"],
            Goes::Pauses => &["say first", "say next", "ask 40 Activate"],
        };
        assert_eq!(probed, did, "{goes:?}");
        assert_eq!(rig.defects, []);
        drop(rig);
        assert_eq!(told.try_iter().count(), 1, "{goes:?}");
    }
}

/// Its entry ends after it, so what it says then is still its press's.
#[test]
fn what_a_job_says_as_it_is_let_go_of_is_fenced_as_its_own() {
    let mut rig = Rig::new();
    let (dropped, _told) = channel();
    let job = crate::probe::Job::new("last", |cx| async move {
        let _last = Last(cx, dropped);
        // The reducer lets go of it, where one that ends has done so itself.
        std::future::pending().await
    });
    rig.defects = vec![Defect::StrayWait];
    assert_eq!(super::inputs::unheld(&mut rig, job), ["say dropped"]);
    assert_eq!(rig.latest_key, verbatim_model::KeySeq::new(9));
}

#[test]
fn a_ticket_dropped_in_a_change_ends_its_request_once() {
    let mut rig = Rig::with(&[APP]);
    let did = ["ask 40 Activate", "say after", "cancel 40 Withdrawn"];
    assert_eq!(
        rig.does(|cx| {
            cx.call(&at(APP, 1), plan().0, crate::probe::answered)
                .keep(|_core, ticket| drop(ticket));
            cx.say("after");
        }),
        did
    );
    rig.late().answer(APP, activated()).nothing();
    assert_eq!(
        rig.pass(verbatim_model::HANDLING_DEADLINE),
        ["launch Listener"]
    );
    assert_eq!(rig.woke(), []);
    assert_eq!(
        rig.decided(),
        ["late request 1 of 40.1", "ended Listener.1"]
    );
}

/// The world-change and decide checks.
#[cfg(feature = "sim")]
mod sim {
    use std::pin::Pin;
    use std::time::Duration;

    use verbatim_model::objects::FollowGroup;
    use verbatim_protocol::peer::batch::{Done, StepOutcome};
    use verbatim_protocol::peer::step::{Activate, Found};
    use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
    use verbatim_protocol::peer::{EventKind, PropertySet};
    use verbatim_protocol::peer::{PropertyReads, fixtures};
    use verbatim_settings::gui::{MenuAt, ToGui};

    use super::*;
    use crate::commands::Chord;
    use crate::features::CandidateRead;
    use crate::machinery::commands_and_events::event_data;
    use crate::machinery::focus::last_queued_focus::ReadObject;
    use crate::tests::inputs::answers;
    use crate::{Decision, Effect, FocusHandle, FocusNode, Input, NodePlan, On, Speech, probe};

    fn told(core: &Core) -> usize {
        core.features.probe.told().len()
    }

    /// Finds the same as [`told`], and is another fact.
    fn elements(core: &Core) -> usize {
        core.features.probe.elements().len()
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "as `read_for` gives it")]
    fn told_and(core: &Core, more: &usize) -> usize {
        told(core) + more
    }

    /// A call that waits.
    type Waits = for<'a> fn(&'a mut Cx, &'a FocusHandle) -> Pin<Box<dyn Future<Output = ()> + 'a>>;

    /// A call of a job that has kept the focus.
    #[derive(Clone, Copy)]
    enum Act {
        Now(fn(&mut Cx, &FocusHandle)),
        Waits(Waits),
    }

    const SAYS: Act = Act::Now(|cx, _kept| cx.say("it"));

    /// Runs what is pending, and does no more.
    const PENDING: Act =
        Act::Waits(|cx, _kept| Box::pin(cx.drain(Drain::Flush(Pressed::fixture().may_flush()))));

    /// The calls that act and that a job can make first after a wait.
    /// `Unkept::keep` and `UnkeptFocus::keep_for` follow another that acts, and
    /// only the machinery makes `log`, `emulate`, `queue_after_focus` and
    /// `queued_event`.
    const ACTS: [(&str, Act); 22] = [
        ("change", Act::Now(|cx, _kept| cx.change(|_core| ()))),
        ("say", SAYS),
        (
            "say_marked",
            Act::Now(|cx, _kept| drop(cx.say_marked(Speech::at_mark(says("it"))))),
        ),
        ("queue", Act::Now(|cx, _kept| cx.queue(says("it")))),
        ("send_key", Act::Now(|cx, _kept| _ = cx.send_key())),
        ("serve", Act::Now(|cx, _kept| cx.serve(APP.peer()))),
        (
            "call",
            Act::Now(|cx, _kept| drop(cx.call(&at(APP, 1), plan().0, probe::answered))),
        ),
        (
            "queue_after",
            Act::Now(|cx, _kept| drop(cx.queue_after(Duration::ZERO, || says("it")))),
        ),
        (
            "ask",
            Act::Waits(|cx, _kept| Box::pin(async { drop(cx.ask(&at(APP, 1), plan().0).await) })),
        ),
        (
            "blocking",
            Act::Waits(|cx, _kept| {
                Box::pin(async { _ = cx.blocking(crate::tests::work::SOME).await })
            }),
        ),
        ("saw_later_keys", Act::Now(|cx, _kept| cx.saw_later_keys())),
        (
            "tell_gui",
            Act::Now(|cx, _kept| cx.tell_gui(ToGui::Menu(MenuAt::CentreOfDesktop))),
        ),
        ("say_about", Act::Now(|cx, kept| cx.say_about(kept, "it"))),
        (
            "say_about_ancestor",
            Act::Now(|cx, kept| cx.say_about_ancestor(&kept.at(), "it")),
        ),
        (
            "stop_all_speech",
            Act::Now(|cx, _kept| cx.stop_all_speech()),
        ),
        (
            "press",
            Act::Now(|cx, _kept| {
                let _ = cx.press(Chord::new(Vec::new(), 0x46, 0x21, false));
            }),
        ),
        (
            "send_caret_key",
            Act::Now(|cx, _kept| _ = cx.send_caret_key()),
        ),
        (
            "caret_pass",
            Act::Waits(|cx, kept| {
                Box::pin(async { drop(cx.caret_pass(focus(kept).plan()).await) })
            }),
        ),
        (
            "call_focus",
            Act::Now(|cx, kept| {
                let ask = |asked: &mut NodePlan| asked.about_action(|subject| Activate { subject });
                drop(cx.call_focus(&focus(kept), ask, |_act, got| probe::answered(got)));
            }),
        ),
        (
            "watch",
            Act::Now(|cx, kept| {
                drop(cx.watch(focus(kept).test_node(), FollowGroup::Base, probe::watched));
            }),
        ),
        (
            "run_ahead_after",
            Act::Now(|cx, _kept| cx.run_ahead_after(Duration::ZERO, || says("it"))),
        ),
        (
            "queue_focus",
            Act::Now(|cx, kept| {
                let found = Found {
                    node: focus(kept).test_node().clone(),
                    window: at(APP, 1),
                    identity: None,
                    read: CandidateRead::parse(answers::<CandidateRead>([])).expect("a candidate"),
                };
                let rules = cx.read(|core| std::sync::Arc::clone(core.rules.newest()));
                cx.queue_focus(ReadObject::of(&found, &rules));
            }),
        ),
    ];

    /// The node of the focus `kept`, whose reader is up.
    fn focus(kept: &FocusHandle) -> FocusNode {
        kept.node().expect("its reader is up")
    }

    /// How many old values a job is found to carry that reads with `before`,
    /// runs what is pending, reads with `after` and then acts. What is pending
    /// tells an event if it `changes` anything.
    fn carried(before: fn(&Cx), changes: bool, after: fn(&Cx), act: Act) -> usize {
        let found = defects(before, changes, after, act).into_iter();
        found
            .filter(|defect| matches!(defect, Defect::Carried(_, Some(_))))
            .count()
    }

    /// The defects found of a job that reads with `before`, runs what is
    /// pending, reads with `after` and then acts, as [`carried`] runs it.
    fn defects(before: fn(&Cx), changes: bool, after: fn(&Cx), act: Act) -> Vec<Defect> {
        let mut rig = Rig::listening_with(&[APP]);
        crate::tests::inputs::first(&mut rig);
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
        rig.probe(move |mut cx| async move {
            let kept = cx.read(|core| core.focus().focus_handle());
            let kept = kept.expect("a focus is committed");
            before(&cx);
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            after(&cx);
            match act {
                Act::Now(act) => act(&mut cx, &kept),
                Act::Waits(act) => act(&mut cx, &kept).await,
            }
            Ok(())
        })
        .nothing();
        if changes {
            rig.tell(EventKind::UiaElementSelected, 1).nothing();
        }
        let answer = fixtures::outpost(fixtures::ended(rig.last(APP), activated()));
        let answer = Input::Outpost(rig.generation(APP), answer);
        logged(rig.reducer.step(answer, rig.now).into_effects())
    }

    /// The defects `effects` log.
    fn logged(effects: Vec<Effect>) -> Vec<Defect> {
        let found = effects.into_iter().filter_map(|effect| {
            if let Effect::Tell(Tell::Decided(_, Decision::Defect(defect))) = effect {
                Some(defect)
            } else {
                None
            }
        });
        found.collect()
    }

    /// A decision is the job's own input: one made at its first turn is
    /// never carried, though its fact changes across a wait, and one made
    /// after a wait is a defect.
    #[test]
    fn a_decision_is_made_at_the_first_turn_and_never_carried() {
        let nothing: fn(&Cx) = |_cx| ();
        let decide: fn(&Cx) = |cx| {
            let _ = cx.decide(told_and, &0);
        };
        assert_eq!(defects(decide, true, nothing, SAYS), []);
        let late = defects(nothing, true, decide, SAYS);
        assert!(
            matches!(late.as_slice(), [Defect::DecidedLate(_, Some(_))]),
            "{late:?}"
        );
    }

    /// The defects found of a job that keeps the focus, reads with `judge`,
    /// waits while another control is committed, and then acts.
    fn across_a_commit(judge: fn(&Cx, &FocusHandle)) -> Vec<Defect> {
        let mut rig = Rig::listening_with(&[APP]);
        crate::tests::inputs::first(&mut rig);
        let probed = rig.probe(move |mut cx| async move {
            let kept = cx.read(|core| core.focus().focus_handle());
            let kept = kept.expect("a focus is committed");
            judge(&cx, &kept);
            drop(cx.ask(&at(APP, 1), plan().0).await);
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            cx.say("after");
            Ok(())
        });
        assert_eq!(probed, ["ask 40 Activate"]);
        crate::tests::inputs::focuses(&mut rig, 4, 1).nothing();
        assert_eq!(
            rig.answer(APP, activated()),
            ["ask Listener Read Ancestors"]
        );
        let walked =
            crate::tests::inputs::hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(1));
        assert_eq!(walked, ["ask 40 Read"]);
        let mut read = crate::tests::inputs::identified(4, 1, PropertyReads::default());
        read.node = fixtures::node(104, 1);
        let steps = vec![StepOutcome::Done(Done::Read(read))];
        let answer = crate::tests::inputs::answered(steps);
        let answer = fixtures::outpost(fixtures::ended(rig.last(APP), answer));
        let answer = Input::Outpost(rig.generation(APP), answer);
        logged(rig.reducer.step(answer, rig.now).into_effects())
    }

    /// A kept focus's `Debug` names no commit, so keeping it across one is
    /// no old value; what its owner answered of it before the commit is:
    /// whether it is the focus, and what its ancestry entry kept.
    #[test]
    fn a_kept_focus_is_carried_only_as_what_its_owner_judged() {
        let keeps: fn(&Cx, &FocusHandle) = |_cx, _kept| ();
        assert_eq!(across_a_commit(keeps), []);
        let is: fn(&Cx, &FocusHandle) = |cx, kept| {
            let _ = cx.is(kept);
        };
        let presented: fn(&Cx, &FocusHandle) = |cx, kept| {
            let _ = cx.read_for(crate::machinery::object::presented_at, kept.at());
        };
        let behaviours: fn(&Cx, &FocusHandle) = |cx, kept| {
            let _ = event_data::kept_behaviours(cx, Some(kept.at()));
        };
        let reported: fn(&Cx, &FocusHandle) = |cx, kept| {
            let _ = event_data::reported(cx, &On::Focus(kept.clone()));
        };
        for (name, judge) in [
            ("is", is),
            ("presented", presented),
            ("behaviours", behaviours),
            ("reported", reported),
        ] {
            let judged = across_a_commit(judge);
            assert!(
                matches!(judged.as_slice(), [Defect::Carried(_, Some(_))]),
                "{name}: {judged:?}"
            );
        }
    }

    #[test]
    fn each_call_that_acts_finds_an_old_value() {
        let read: fn(&Cx) = |cx| {
            let _ = cx.read(told);
        };
        let other: fn(&Cx) = |cx| {
            let _ = cx.read(elements);
        };
        let found = ACTS.map(|(call, act)| (call, carried(read, true, other, act)));
        assert_eq!(found, ACTS.map(|(call, _)| (call, 1)));
    }

    #[test]
    fn running_what_is_pending_acts_on_no_value() {
        let read: fn(&Cx) = |cx| {
            let _ = cx.read(told);
        };
        assert_eq!(carried(read, true, |_cx| (), PENDING), 0);
    }

    #[test]
    fn a_value_is_old_until_its_own_fact_is_read_again() {
        let nothing: fn(&Cx) = |_cx| ();
        let read: fn(&Cx) = |cx| {
            let _ = cx.read(told);
        };
        let one: fn(&Cx) = |cx| {
            let _ = cx.read_for(told_and, 1);
        };
        let two: fn(&Cx) = |cx| {
            let _ = cx.read_for(told_and, 2);
        };
        for (case, (before, changes, after, found)) in [
            (read, false, nothing, 0),
            (read, true, nothing, 1),
            (read, true, read, 0),
            (one, false, nothing, 0),
            (one, true, nothing, 1),
            (one, true, one, 0),
            (one, true, two, 1),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(carried(before, changes, after, SAYS), found, "case {case}");
        }
    }

    /// More calls than a step may make, and not endless, so that a test whose
    /// check is gone ends.
    const ENOUGH_CALLS: u32 = 20_000;

    #[test]
    #[should_panic(expected = "a step never ends")]
    fn a_job_that_only_reads_fails_its_test() {
        Rig::new()
            .probe(|cx| async move {
                for _ in 0..ENOUGH_CALLS {
                    let _ = cx.read(Core::now);
                }
                Ok(())
            })
            .nothing();
    }

    #[test]
    #[should_panic(expected = "a step never ends")]
    fn a_job_that_only_changes_records_fails_its_test() {
        Rig::new()
            .probe(|mut cx| async move {
                for _ in 0..ENOUGH_CALLS {
                    cx.change(|_core| ());
                }
                Ok(())
            })
            .nothing();
    }
}
