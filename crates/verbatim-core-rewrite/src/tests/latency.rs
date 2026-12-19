//! The trace and path an utterance is said with: its cause, when its job
//! joined the queue and ran, and its asks' figures
//! (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions").

use std::time::Duration;

use verbatim_model::{SpeechMark, UtteranceId};
use verbatim_protocol::cause::{Began, Check};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{
    Backwards, FromListener, ProcessKey, ReaderChecked, Spent, Time, fixtures,
};
use verbatim_protocol::peer::{ListenerTell, ReaderUiaTell, UiaEvent};

use super::APP;
use super::inputs::{activated, ask};
use super::keys::held;
use super::rig::{Did, Rig};
use crate::commands::Resolved;
use crate::machinery::tickets::after;
use crate::probe::{self, Job};
use crate::{Asks, Cx, Defect, Ended, Input, Path, SpeechProgress, Verdict};

/// The path of the utterance said `nth`, completed as if said at the rig's
/// time.
fn path(rig: &Rig, nth: usize) -> Path {
    rig.unsaid[nth].said(rig.now)
}

/// The number of `path`'s trace.
fn number(path: &Path) -> u64 {
    let trace = path.cause().trace().to_string();
    let (_, number) = trace.rsplit_once(':').expect("a number");
    number.parse().expect("a number")
}

/// The figures of `path`'s job, which no stamp spoiled.
fn asks(path: &Path) -> Asks {
    path.asks().expect("no stamp out of order")
}

/// Lets `us` microseconds pass with nothing due.
fn wait(rig: &mut Rig, us: u64) {
    rig.now = after(rig.now, Duration::from_micros(us));
}

/// The application answers the request last sent to it with `spent`.
#[track_caller]
fn answered_with(rig: &mut Rig, spent: Spent) -> Did {
    let number = rig.last(APP);
    let from = rig.generation(APP);
    let mut answer = fixtures::ended(number, activated());
    answer.spent = spent;
    rig.send(from, fixtures::outpost(answer))
}

/// A key's job asks the application and says its answer: its path is the
/// key's, and its stages add up from the key to the speech.
#[test]
fn a_keys_utterance_carries_its_path() {
    let mut rig = Rig::with(&[APP]);
    wait(&mut rig, 1_000);
    let pressed_at = rig.now;
    wait(&mut rig, 100);
    let stepped = rig.now;
    let press = held(1, pressed_at);
    let job = Job::new("asks", |cx| ask(cx, APP, 1));
    let did = rig.step(Input::Pressed(press, Resolved::Runs(job.into())));
    assert_eq!(did, ["ask 40 Activate"]);
    let sent = rig.now;
    // The worker job begins 300 microseconds after the ask, runs for 8,000
    // with 36 calls, and its answer is stepped 200 after it ends.
    let began = sent.0 + 300;
    wait(&mut rig, 8_500);
    let worked = fixtures::worked(began, 8_000, 36);
    let did = answered_with(&mut rig, Spent::Worker(worked));
    assert_eq!(did, ["say Ok(None)", "keys held 1"]);
    let path = path(&rig, 0);
    assert_eq!(path.cause().began(), Began::Key(pressed_at));
    assert_eq!(path.cause().stepped(), stepped);
    assert_eq!((path.joined(), path.ran()), (stepped, stepped));
    let asks = asks(&path);
    assert_eq!((asks.answered(), asks.calls()), (1, 36));
    assert_eq!(
        (
            asks.to_readers_us(),
            asks.reads_us(),
            asks.from_readers_us()
        ),
        (300, 8_000, 200)
    );
    // From the key to the speech, every microsecond is in one stage.
    let hook = path.cause().stepped().0 - pressed_at.0;
    let reducer = path.said().0 - path.ran().0 - 8_500;
    assert_eq!(
        hook + 300 + 8_000 + 200 + reducer,
        path.said().0 - pressed_at.0
    );
    assert_eq!(rig.decided(), Vec::<String>::new());
}

/// An answer with no worker job counts its whole time to the readers.
#[test]
fn an_answer_no_worker_gave_counts_its_whole_time_to_the_readers() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    wait(&mut rig, 700);
    let did = answered_with(&mut rig, Spent::NoWorker);
    assert_eq!(did, ["say Ok(None)"]);
    let asks = asks(&path(&rig, 0));
    assert_eq!(
        (asks.answered(), asks.to_readers_us(), asks.reads_us()),
        (1, 700, 0)
    );
    assert_eq!(rig.decided(), Vec::<String>::new());
}

/// A request that waits for its reader to start counts the wait apart,
/// and its time to the readers from when it is sent.
#[test]
fn an_ask_made_while_its_reader_starts_counts_the_wait() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    wait(&mut rig, 5_000);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
    wait(&mut rig, 700);
    let did = answered_with(&mut rig, Spent::NoWorker);
    assert_eq!(did, ["say Ok(None)"]);
    let asks = asks(&path(&rig, 0));
    assert_eq!(
        (asks.answered(), asks.starting_us(), asks.to_readers_us()),
        (1, 5_000, 700)
    );
}

/// A request that ends with no answer counts as unanswered.
#[test]
fn a_request_with_no_answer_counts_as_unanswered() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let did = rig.pass(verbatim_model::HANDLING_DEADLINE);
    let said = [
        "say NotResponding",
        "cancel 40 Withdrawn",
        "launch Listener",
    ];
    assert_eq!(did, said);
    let asks = asks(&path(&rig, 0));
    let deadline = u64::try_from(verbatim_model::HANDLING_DEADLINE.as_micros()).expect("short");
    assert_eq!((asks.unanswered(), asks.unanswered_us()), (1, deadline));
    assert_eq!(asks.answered(), 0);
    rig.decided();
}

/// A stamp earlier than the one it is measured from is a defect, and
/// spoils the job's figures.
#[test]
fn a_stamp_out_of_order_spoils_the_figures() {
    let mut rig = Rig::with(&[APP]);
    wait(&mut rig, 1_000);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let sent = rig.now;
    wait(&mut rig, 500);
    // The reader says its job began before Core sent the request.
    let worked = fixtures::worked(sent.0 - 10, 100, 1);
    let backwards = Backwards {
        earlier: sent,
        later: Time(sent.0 - 10),
    };
    rig.defects.push(Defect::Backwards(backwards));
    let did = answered_with(&mut rig, Spent::Worker(worked));
    assert_eq!(did, ["say Ok(None)"]);
    assert_eq!(path(&rig, 0).asks(), Err(backwards));
    assert_eq!(rig.decided(), Vec::<String>::new());
}

/// A job queued by another job of its trace carries that trace, joined at
/// the step that queued it.
#[test]
fn a_job_queued_by_a_job_carries_its_trace() {
    let mut rig = Rig::new();
    wait(&mut rig, 1_000);
    let did = rig.probe(|mut cx: Cx| async move {
        cx.say("first");
        cx.queue(super::inputs::says("second"));
        Ok(())
    });
    let joined = rig.now;
    let did = rig.pumped(did);
    assert_eq!(did, ["say first", "say second"]);
    let (first, second) = (path(&rig, 0), path(&rig, 1));
    assert_eq!(first.cause(), second.cause());
    assert_eq!(second.joined(), joined);
}

/// The reducer's own inputs begin their own traces, numbered in order, so
/// two probes are traces apart.
#[test]
fn each_input_that_queues_begins_its_own_trace() {
    let mut rig = Rig::new();
    let one = rig.probe(|mut cx: Cx| async move {
        cx.say("one");
        Ok(())
    });
    assert_eq!(one, ["say one"]);
    let two = rig.probe(|mut cx: Cx| async move {
        cx.say("two");
        Ok(())
    });
    assert_eq!(two, ["say two"]);
    let (one, two) = (path(&rig, 0), path(&rig, 1));
    assert_eq!(number(&one) + 1, number(&two));
    assert_eq!(one.cause().began(), Began::Core(rig.now));
}

/// An item the listener tells while a job awaits an answer begins its own
/// trace, not the awaiting job's: the next trace begun is two past the
/// job's.
#[test]
fn an_item_stepped_while_a_job_awaits_begins_its_own_trace() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let item = FromListener::Process(ProcessKey::Run(super::rig::run(60)));
    rig.tells(item).nothing();
    let did = answered_with(&mut rig, Spent::NoWorker);
    assert_eq!(did, ["say Ok(None)", "watch 60 created 1"]);
    let asked = number(&path(&rig, 0));
    let did = rig.probe(|mut cx: Cx| async move {
        cx.say("after");
        Ok(())
    });
    assert_eq!(did, ["say after"]);
    assert_eq!(number(&path(&rig, 1)), asked + 2);
}

/// Blocking work's time counts as work.
#[test]
fn blocking_work_counts_its_time() {
    let mut rig = Rig::with(&[APP]);
    rig.goes_to(&[1]);
    assert_eq!(super::front::focus(&mut rig, 1), ["ask 40 Follow"]);
    assert_eq!(
        rig.probe(super::front::copy),
        [r#"work WriteClipboard("text")"#]
    );
    wait(&mut rig, 900);
    let work = rig.work.expect("work began");
    let did = rig.step(Input::worked(work, Some(crate::WorkDone::Written(()))));
    assert_eq!(did, ["say ()"]);
    assert_eq!(asks(&path(&rig, 0)).work_us(), 900);
    rig.decided();
}

/// A sleep counts its time as sleeping, from the step it began to the
/// step its timer ended it.
#[test]
fn a_sleep_counts_its_time() {
    let mut rig = Rig::new();
    let did = rig.probe(|mut cx: Cx| async move {
        cx.sleep(Duration::from_millis(10)).await;
        cx.say("woke");
        Ok(())
    });
    did.nothing();
    assert_eq!(rig.pass(Duration::from_millis(10)), ["say woke"]);
    assert_eq!(asks(&path(&rig, 0)).sleeping_us(), 10_000);
}

/// A drain that runs the queue counts its time as running other jobs, and
/// the job it ran keeps its own figures.
#[test]
fn a_drain_counts_the_time_it_ran_other_jobs() {
    let mut rig = Rig::with(&[APP]);
    let did = rig.probe(|mut cx: Cx| async move {
        cx.queue(Job::new("asks", |cx| ask(cx, APP, 1)));
        cx.drain(crate::Drain::Flush(
            crate::commands::Pressed::fixture().may_flush(),
        ))
        .await;
        cx.say("after");
        Ok(())
    });
    assert_eq!(did, ["ask 40 Activate"]);
    wait(&mut rig, 400);
    let did = answered_with(&mut rig, Spent::NoWorker);
    assert_eq!(did, ["say Ok(None)", "say after"]);
    let (ran, drained) = (path(&rig, 0), path(&rig, 1));
    assert_eq!(asks(&ran).to_readers_us(), 400);
    assert_eq!(asks(&drained).running_others_us(), 400);
    assert_eq!(asks(&drained).answered(), 0);
    rig.decided();
}

/// A mark's result begins a trace of its own, from when speech reached it.
#[test]
fn a_marks_result_begins_a_trace_from_the_mark() {
    let mut rig = Rig::new();
    let did = rig.does(|cx| {
        let marked = crate::Speech::at_mark(super::inputs::says("at mark")).then("text");
        cx.say_marked(marked)
            .keep(|core, ticket| core.features.probe.keep_call(Some(ticket)));
    });
    assert_eq!(did, ["say text"]);
    wait(&mut rig, 300);
    let reached = Time(rig.now.0 - 100);
    let did = rig.step(Input::SpeechProgress(SpeechProgress::Mark {
        utterance: UtteranceId(1),
        mark: SpeechMark::FIRST,
        reached,
    }));
    let did = rig.pumped(did);
    assert_eq!(did, ["say at mark"]);
    let marked = path(&rig, 1);
    assert_eq!(marked.cause().began(), Began::Mark(reached));
    assert_ne!(marked.cause().trace(), path(&rig, 0).cause().trace());
}

/// A tell's job carries the tell's time and the listener's check of it.
#[test]
fn a_tells_utterance_carries_its_time_and_check() {
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says(cx: &mut Cx, _: &crate::On, _: &dyn std::any::Any) -> Result<Verdict, Ended> {
        cx.say("shown");
        Ok(Verdict::Pass)
    }
    let mut rig = Rig::listening_with(&[]);
    probe::script([(|cx, on, data| Box::pin(says(cx, on, data))) as probe::EntryScript]);
    wait(&mut rig, 5_000);
    let tell = ReaderUiaTell {
        at: Time(rig.now.0 - 250),
        ..fixtures::uia(UiaEvent::ElementSelected, 1)
    };
    let worked = fixtures::worked(rig.now.0 - 200, 120, 4);
    let checked = ReaderChecked {
        worked,
        probe: None,
        keyboard_focus: None,
        kept: std::iter::empty().collect(),
    };
    let told = tell.at;
    let tell = ListenerTell::Uia { tell, checked };
    assert_eq!(rig.heard_pumped(tell), ["say shown"]);
    let path = path(&rig, 0);
    let check = Check::Checked(worked);
    assert_eq!(path.cause().began(), Began::Event { at: told, check });
    rig.ran.clear();
}

/// An entry another replaces has its replacement logged on its own trace:
/// the first tell's, which the listener began.
#[test]
fn a_replaced_entry_is_logged_on_its_own_trace() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    rig.logged.clear();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    let [(Some(replaced), _)] = rig.logged[..] else {
        panic!("the replacement is logged on a trace: {:?}", rig.logged);
    };
    let did = answered_with(&mut rig, Spent::NoWorker);
    assert_eq!(did, ["say Ok(None)"]);
    assert_eq!(replaced, rig.told[0]);
    rig.decided();
}

/// The rig refuses a step earlier than the last, which no clock gives.
#[test]
#[should_panic = "a step earlier than the last"]
fn the_rig_refuses_a_step_back_in_time() {
    let mut rig = Rig::new();
    wait(&mut rig, 10);
    rig.step(Input::Time).nothing();
    rig.now = Time(rig.now.0 - 5);
    let _ = rig.step(Input::Time);
}
