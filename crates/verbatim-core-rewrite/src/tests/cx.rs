//! What a job's context does, and when.

use crate::Drain;
use crate::commands::Pressed;
use std::sync::mpsc::{Sender, channel};

use verbatim_protocol::peer::Time;

use super::APP;
use super::effects::{at, plan};
use super::inputs::{activated, ask, says};
use super::rig::Rig;
use crate::{Core, Cx, Defect};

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
    assert_eq!(rig.decided(), ["late 6", "ended Listener 2"]);
}

/// The world-change and decide checks.
#[cfg(feature = "sim")]
mod sim {
    use std::time::Duration;

    use verbatim_protocol::peer::EventKind;
    use verbatim_protocol::peer::batch::{Done, StepOutcome};
    use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
    use verbatim_protocol::peer::{PropertyReads, fixtures};

    use super::*;
    use crate::machinery::what;
    use crate::{Clipboard, Decision, Effect, FocusHandle, Input, On, Speech, probe};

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

    /// How many calls [`act`] has.
    const ACTS: usize = 10;

    /// Makes one of the calls that act, or after them runs what is pending.
    async fn act(cx: &mut Cx, which: usize) {
        match which {
            0 => cx.change(|_core| ()),
            1 => cx.say("it"),
            2 => drop(cx.say_marked(Speech::at_mark(says("it")))),
            3 => cx.queue(says("it")),
            4 => drop(cx.send_key()),
            5 => cx.serve(APP.peer()),
            6 => drop(cx.call(&at(APP, 1), plan().0, probe::answered)),
            7 => drop(cx.queue_after(Duration::ZERO, || says("it"))),
            8 => drop(cx.ask(&at(APP, 1), plan().0).await),
            9 => drop(cx.blocking(Clipboard::read()).await),
            _ => cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await,
        }
    }

    /// How many old values a job is found to carry that reads with `before`,
    /// runs what is pending, reads with `after` and then acts. What is pending
    /// tells an event if it `changes` anything.
    fn carried(before: fn(&Cx), changes: bool, after: fn(&Cx), which: usize) -> usize {
        let found = defects(before, changes, after, which).into_iter();
        found
            .filter(|defect| matches!(defect, Defect::Carried(_, Some(_))))
            .count()
    }

    /// The defects found of a job that reads with `before`, runs what is
    /// pending, reads with `after` and then acts, as [`carried`] runs it.
    fn defects(before: fn(&Cx), changes: bool, after: fn(&Cx), which: usize) -> Vec<Defect> {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
        rig.probe(move |mut cx| async move {
            before(&cx);
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            after(&cx);
            act(&mut cx, which).await;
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
        let found = effects.into_iter().filter_map(|effect| match effect {
            Effect::Log(_, Decision::Defect(defect)) => Some(defect),
            Effect::Send(..)
            | Effect::Watch(_)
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
        assert_eq!(defects(decide, true, nothing, 1), []);
        let late = defects(nothing, true, decide, 1);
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
            let _ = what::kept_behaviours(cx, Some(kept.at()));
        };
        let reported: fn(&Cx, &FocusHandle) = |cx, kept| {
            let _ = what::reported(cx, &On::Focus(kept.clone()));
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
        for which in 0..ACTS {
            let read: fn(&Cx) = |cx| {
                let _ = cx.read(told);
            };
            let other: fn(&Cx) = |cx| {
                let _ = cx.read(elements);
            };
            assert_eq!(carried(read, true, other, which), 1, "{which}");
        }
    }

    #[test]
    fn running_what_is_pending_acts_on_no_value() {
        let read: fn(&Cx) = |cx| {
            let _ = cx.read(told);
        };
        assert_eq!(carried(read, true, |_cx| (), ACTS), 0);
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
            assert_eq!(carried(before, changes, after, 1), found, "case {case}");
        }
    }

    #[test]
    #[should_panic(expected = "a step never ends")]
    fn a_job_that_only_reads_fails_its_test() {
        Rig::new()
            .probe(|cx| async move {
                loop {
                    let _ = cx.read(Core::now);
                }
            })
            .nothing();
    }

    #[test]
    #[should_panic(expected = "a step never ends")]
    fn a_job_that_only_changes_records_fails_its_test() {
        Rig::new()
            .probe(|mut cx| async move {
                loop {
                    cx.change(|_core| ());
                }
            })
            .nothing();
    }
}
