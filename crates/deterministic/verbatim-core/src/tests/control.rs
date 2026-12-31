//! What the control plane asks of the reducer: whether Core is idle, its
//! quit, and its focus and queue reports.

use std::num::NonZeroU32;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use verbatim_control_protocol::{
    AncestryEntry, AskedOf, AskedRequest, ChangedBy, CommittedFocus, ControlIdentity, EntryWindow,
    HeldIds, LevelRead, Outstanding, PropertyChange, TextMade, WindowClass,
};
use verbatim_model::class::Class;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::RawWindow;
use verbatim_model::{HANDLING_DEADLINE, Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{
    AppFailure, AppName, EventKind, NodeApi, Outcome, ProcessKey, Program, ProgramOf,
    RequestNumber, ServedBy, fixtures,
};
use verbatim_rule_types::{Change, ModuleName, Presentation, RuleId, Transform};

use super::effects::Reply as Said;
use super::inputs::{answers, ask, has, identified, says, windowed};
use super::rig::{ASKS_SPEECH, Rig, module_of};
use super::{APP, OTHER, WATCHES_OWN, child_of};
use crate::features::FocusedRead;
use crate::machinery::reducer::SILENT_FOR;
use crate::probe;
use crate::{
    Answered, AppOutpost, ControlInput, HarnessNumber, Idleness, Input, Leaving, Peer, Reply,
    Speech,
};

/// A wait for idleness, and where its answer arrives.
pub(super) fn await_idle(
    after: Option<u64>,
    within: Duration,
) -> (Input, Receiver<Answered<Idleness>>) {
    let (answers, answered) = channel();
    let reply = Reply::new(move |answer| {
        let _ = answers.send(answer);
    });
    let input = Input::Control(ControlInput::AwaitIdle {
        after: after.map(HarnessNumber::new),
        within,
        reply,
    });
    (input, answered)
}

/// The one answer given so far, which must be the only one.
pub(super) fn answered<T: std::fmt::Debug>(answers: &Receiver<Answered<T>>) -> Option<Answered<T>> {
    let first = answers.try_recv().ok();
    assert!(answers.try_recv().is_err(), "answered once");
    first
}

/// What was outstanding, in the one answer given so far.
#[track_caller]
fn not_idle(answers: &Receiver<Answered<Idleness>>) -> Outstanding {
    let Some(Answered::Given(Idleness::NotIdle(outstanding))) = answered(answers) else {
        panic!("answered not idle");
    };
    outstanding
}

/// The requests, timers, readers starting or ending, utterances and queue's entries of
/// what was outstanding.
fn counts(of: &Outstanding) -> [usize; 5] {
    [of.requests, of.dues, of.unsettled, of.utterances, of.queue]
}

const LONG: Duration = Duration::from_secs(60);

/// A round asks the listener and each assigned outpost up, and no outpost
/// with no program; once each has answered, the waiter is answered idle.
#[test]
fn a_round_asks_each_reader_up_and_answers_idle_once_each_answers() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(answered(&answers), None);
    assert_eq!(rig.answer(APP, Said::Idle), ["answer Idle"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// Only Core's pool and own outpost up, no reader is asked: an outpost with
/// no program decodes no barrier.
#[test]
fn an_outpost_with_no_program_is_not_asked() {
    let mut rig = Rig::pooled();
    rig.listening();
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 7 Barrier"]);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(Peer::Outpost(super::OWN), Said::Idle),
        ["answer Idle"]
    );
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// A waiter for the harness's key 3 is not answered while Core has taken
/// key 2 and all else is idle; once key 3 is taken, one round answers it.
#[test]
fn a_waiter_waits_for_its_numbered_key() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.step(Input::HarnessKey(HarnessNumber::new(2))).nothing();
    let (input, answers) = await_idle(Some(3), LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.step(Input::HarnessKey(HarnessNumber::new(3))),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(rig.answer(APP, Said::Idle), ["answer Idle"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// Work sent to a reader after the round asked it, here a request a job
/// asks once one reader has answered, makes the round's answers no
/// evidence: no waiter is answered, and a later round, begun once Core's
/// work is done, answers it.
#[test]
fn work_sent_during_a_round_makes_a_later_round_answer() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    // The request is answered, so Core's own work is done again.
    assert_eq!(rig.answer(APP, Outcome::NotThere), ["say NotThere"]);
    // The other reader's answer ends the round, which saw a request since
    // it asked: it answers nothing, and a new round asks again.
    assert_eq!(
        rig.answer(OTHER, Said::Idle),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    assert_eq!(answered(&answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    assert_eq!(rig.answer(OTHER, Said::Idle), ["answer Idle"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// A waiter arriving during a round is answered only by a later one: the
/// round asked before it arrived.
#[test]
fn a_waiter_arriving_mid_round_is_answered_by_a_later_round() {
    let mut rig = Rig::listening_with(&[APP]);
    let (first, first_answers) = await_idle(None, LONG);
    assert_eq!(rig.step(first), ["ask Listener Barrier", "ask 40 Barrier"]);
    let (second, second_answers) = await_idle(None, LONG);
    rig.step(second).nothing();
    // The second's arrival minted a number since the round asked, so the
    // round answers neither, and a new one starts.
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(APP, Said::Idle),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(answered(&first_answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(rig.answer(APP, Said::Idle), ["answer Idle", "answer Idle"]);
    assert_eq!(
        answered(&first_answers),
        Some(Answered::Given(Idleness::Idle))
    );
    assert_eq!(
        answered(&second_answers),
        Some(Answered::Given(Idleness::Idle))
    );
}

/// A barrier unanswered by its deadline fails the round's waiter, naming
/// its reader, and is withdrawn.
#[test]
fn a_barrier_given_up_answers_not_idle_naming_its_reader() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    // Its reader answers its pings, but not the barrier, which is
    // withdrawn at its deadline.
    let did = rig.pass(HANDLING_DEADLINE);
    let outstanding = not_idle(&answers);
    let answer = format!("answer NotIdle({outstanding:?})");
    assert_eq!(did, [answer.as_str(), "cancel 50 Withdrawn"]);
    assert_eq!(outstanding.unanswered, [child_of(OTHER)]);
    let inputs = (outstanding.awaited_input, outstanding.handled_input);
    assert_eq!((inputs, &outstanding.front), ((None, None), &None));
    assert_eq!(counts(&outstanding), [0; 5]);
}

/// A waiter that arrived during a round is not failed with it by a barrier
/// unanswered: the round was asked before it, and a new one answers it.
#[test]
fn a_barrier_given_up_fails_no_waiter_that_arrived_mid_round() {
    let mut rig = Rig::listening_with(&[APP]);
    let round = ["ask Listener Barrier", "ask 40 Barrier"];
    let (first, first_answers) = await_idle(None, LONG);
    assert_eq!(rig.step(first), round);
    let (second, second_answers) = await_idle(None, LONG);
    rig.step(second).nothing();
    rig.answer(Peer::Listener, Said::Idle).nothing();
    let did = rig.pass(HANDLING_DEADLINE);
    let answer = format!("answer NotIdle({:?})", not_idle(&first_answers));
    assert_eq!(did, [&answer, round[0], round[1], "cancel 40 Withdrawn"]);
    assert_eq!(answered(&second_answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(rig.answer(APP, Said::Idle), ["answer Idle"]);
    let idle = Some(Answered::Given(Idleness::Idle));
    assert_eq!(answered(&second_answers), idle);
}

/// A reader that ends mid-round answers its barrier by its end, but its
/// child's ending is work: the waiter is not answered, and the reader's
/// end is decided and told once.
#[test]
fn a_reader_ended_mid_round_answers_its_barrier() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    let outpost = rig.generation(OTHER);
    rig.lingering.insert(outpost);
    // Its end answers its barrier, but its child ending is work: the
    // round is answered no evidence, and the next, once it has exited,
    // asks the reader left.
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    assert_eq!(answered(&answers), None);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    // Its run again waits out its failure, which is work: the waiter
    // waits on, and is not failed.
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(answered(&answers), None);
    assert_eq!(
        rig.decided(),
        ["ended 50.1", "exited 50.1 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["50 Deliberate(PipeClosed)"]);
}

/// A waiter's due answers it not idle, each field read from Core's
/// records: here the key it waits for and the last taken, the job in the
/// queue and its request out.
#[test]
fn a_waiters_due_answers_not_idle_with_what_was_outstanding() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.step(Input::HarnessKey(HarnessNumber::new(1))).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let (input, answers) = await_idle(Some(2), Duration::from_millis(100));
    rig.step(input).nothing();
    let did = rig.pass(Duration::from_millis(100));
    let outstanding = not_idle(&answers);
    assert_eq!(did, [format!("answer NotIdle({outstanding:?})")]);
    let inputs = (outstanding.awaited_input, outstanding.handled_input);
    assert_eq!(inputs, (Some(2), Some(1)));
    assert_eq!(outstanding.unanswered, []);
    assert_eq!(outstanding.front.as_deref(), Some("probe"));
    assert_eq!(counts(&outstanding), [1, 0, 0, 0, 1]);
}

/// A waiter whose due comes while its round's barriers are out is told each
/// reader that has not answered its own, and not the one that has.
#[test]
fn a_waiters_due_mid_round_names_the_readers_yet_to_answer() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let within = Duration::from_millis(100);
    let (input, answers) = await_idle(None, within);
    assert_eq!(
        rig.step(input),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    rig.answer(APP, Said::Idle).nothing();
    let did = rig.pass(within);
    let outstanding = not_idle(&answers);
    assert_eq!(did, [format!("answer NotIdle({outstanding:?})")]);
    let unanswered = [child_of(Peer::Listener), child_of(OTHER)];
    assert_eq!(outstanding.unanswered, unanswered);
}

/// Each count of what was outstanding is of its own records: here each is a
/// number no other has.
#[test]
fn each_count_of_what_was_outstanding_is_its_own() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.step(Input::HarnessKey(HarnessNumber::new(6))).nothing();
    for number in 1..=4 {
        let said = rig.does(move |cx| {
            cx.say_marked(Speech::at_mark(probe::spoken(number)).then("text"))
                .keep(move |core, speech| core.features.probe.keep_speech(number, speech));
        });
        assert_eq!(said, ["say text"]);
    }
    for pid in [50, 60, 70] {
        let served = rig.serve(AppOutpost::of(super::run(pid)));
        assert_eq!(served, [format!("open {pid}"), "launch Outpost".to_owned()]);
    }
    // One timer is this feature's, the other the held key's.
    rig.does(|cx| {
        cx.queue_after(LONG, probe::fired)
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
    })
    .nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    // The key queues its cut of speech ahead of its job: two entries.
    super::keys::press(&mut rig, 1, says("key")).nothing();
    for _ in 0..2 {
        rig.probe(|cx| ask(cx, APP, 1)).nothing();
    }
    let (input, answers) = await_idle(Some(7), Duration::from_millis(1));
    rig.step(input).nothing();
    let did = rig.pass(Duration::from_millis(1));
    let outstanding = not_idle(&answers);
    assert_eq!(did, [format!("answer NotIdle({outstanding:?})")]);
    let inputs = (outstanding.awaited_input, outstanding.handled_input);
    assert_eq!(inputs, (Some(7), Some(6)));
    // A job's request out is no reader's barrier.
    assert_eq!(outstanding.unanswered, []);
    assert_eq!(outstanding.front.as_deref(), Some("probe"));
    assert_eq!(counts(&outstanding), [1, 2, 3, 4, 5]);
}

/// A child starting keeps idle back.
#[test]
fn a_child_starting_keeps_idle_back() {
    let mut rig = Rig::new();
    // The listener was launched at the start and is not up.
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(answered(&answers), None);
    // The listener up, with its watch asked, the round starts at once.
    rig.listening_asking(["ask Listener Barrier"]);
    assert_eq!(rig.answer(Peer::Listener, Said::Idle), ["answer Idle"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// A dropped reducer answers every waiter abandoned.
#[test]
fn a_dropped_reducer_answers_every_waiter_abandoned() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = await_idle(Some(9), LONG);
    rig.step(input).nothing();
    drop(rig);
    assert_eq!(answered(&answers), Some(Answered::Abandoned));
}

/// At a quit every child is closed, speech is cut, and Core exits with the
/// exit sound, the last effect, in the same step, as NVDA cancels speech and
/// then plays `exit.wav` (`core.py` 1138 to 1145), without waiting for its
/// children's exits, which its guardian waits out; and a second quit, which
/// no shell steps after the exit, says nothing again.
#[test]
fn a_quit_cuts_speech_then_exits_with_the_exit_sound() {
    let mut rig = Rig::listening_with(&[APP]);
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    let did = rig.step(Input::Quit(Leaving::Quit));
    assert_eq!(
        did,
        [
            "close gone",
            "close gone",
            "stop all speech",
            "exit with the exit sound"
        ]
    );
    rig.step(Input::Quit(Leaving::Quit)).nothing();
    rig.step(Input::Quit(Leaving::Replaced)).nothing();
    assert_eq!(rig.decided(), ["ended Listener.1", "ended 40.1"]);
}

/// With the start and exit sounds off, Core plays neither, and a quit still
/// cuts speech.
#[test]
fn a_start_and_a_quit_play_no_sound_where_the_user_has_them_off() {
    let mut file = verbatim_settings::Settings::default();
    file.general.play_start_and_exit_sounds = false;
    let mut rig = Rig::starting_from(file);
    let started = [
        ASKS_SPEECH,
        "launch Listener",
        "open 7",
        WATCHES_OWN,
        "launch Outpost",
        "assign 7",
        "launch Outpost",
        "launch Outpost",
    ];
    assert_eq!(rig.step(Input::Time), started);
    let ended = [
        "close gone",
        "close unassigned",
        "close unassigned",
        "stop all speech",
        "quit with no sound",
    ];
    assert_eq!(rig.step(Input::Quit(Leaving::Quit)), ended);
    // Its three children, ended by the closed pipes.
    assert_eq!(rig.decided().len(), 6);
    assert_eq!(rig.ended().len(), 1);
}

/// A replaced Core cuts nothing and exits silently: the new Verbatim's
/// start sound is the next heard (`docs/parity/system.md`, "Replacing a running instance").
#[test]
fn a_replacement_exits_with_no_sound() {
    let mut rig = Rig::listening_with(&[APP]);
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    let did = rig.step(Input::Quit(Leaving::Replaced));
    assert_eq!(did, ["close gone", "close gone", "exit silently"]);
    rig.step(Input::Quit(Leaving::Quit)).nothing();
    assert_eq!(rig.decided(), ["ended Listener.1", "ended 40.1"]);
}

/// With no focus committed, the report has none, and the queue nothing
/// pending and nothing asked; with one, its ancestry, read through UI
/// Automation by the fixture's commit.
#[test]
fn the_focus_report_reads_the_committed_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    assert!(matches!(rig.reducer.focus_report(), CommittedFocus::None));
    let queue = rig.reducer.queue_report();
    assert_eq!(queue.pending, []);
    assert_eq!(queue.asked, None);
    let commit = |core: &mut crate::Core| {
        core.commit_focus_fixture(None, verbatim_protocol::peer::fixtures::window(1));
    };
    rig.change(commit).nothing();
    // The first commit is numbered 1, as the control protocol counts.
    let CommittedFocus::Live {
        commit: 1,
        ancestry,
    } = rig.reducer.focus_report()
    else {
        panic!("a live focus, the first commit");
    };
    assert_eq!(
        ancestry.focus.window,
        verbatim_protocol::peer::fixtures::window(1).handle
    );
    assert_eq!(ancestry.ancestors, []);
}

/// The report gives the value of the focus and of an ancestor, and the API each was read
/// through: here the listener's, UI Automation's.
#[test]
fn the_focus_report_gives_each_entrys_value() {
    let name = |number: u64| has(PropertyId::Name, PropertyValue::Text(format!("c{number}")));
    let value = |text: &str| has(PropertyId::Value, PropertyValue::Text(text.to_owned()));
    let focus = identified(1, 1, answers::<FocusedRead>([name(1), value("on")]));
    let ancestor = identified(2, 1, answers::<FocusedRead>([name(2), value("off")]));
    let (rig, _) = super::behaviours::commits_ancestry(focus, vec![ancestor], "c1 on");
    let CommittedFocus::Live { ancestry, .. } = rig.reducer.focus_report() else {
        panic!("a live focus");
    };
    let told = |entry: &AncestryEntry| (entry.name.clone(), entry.value.clone(), entry.api());
    let entry = |name: &str, value: &str| {
        let [name, value] = [name, value].map(|text| Ok(Some(text.to_owned())));
        (name, value, NodeApi::Uia)
    };
    assert_eq!(told(&ancestry.focus), entry("c1", "on"));
    let ancestors: Vec<_> = ancestry.ancestors.iter().map(told).collect();
    assert_eq!(ancestors, [entry("c2", "off")]);
}

/// The report gives of the focus and of each ancestor what Core read of it and
/// the window it is in, with what a rule can name of an element: its window's
/// class as the rules have it and as it is. A read that failed is told as one.
#[test]
fn the_focus_report_gives_each_field_of_each_entry() {
    let key = ProcessKey::Run(fixtures::RUN);
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let read = |(number, window), role, state, failed: &[PropertyId]| {
        let raw = RawWindow {
            class: Class::of("TEdit"),
            control_id: 7,
        };
        let mut read = answers::<FocusedRead>([
            has(PropertyId::RawWindow, PropertyValue::RawWindow(raw)),
            has(PropertyId::AutomationId, text("15")),
            has(PropertyId::ClassName, text("TextBox")),
            has(PropertyId::ControlType, PropertyValue::Integer(50_004)),
            has(PropertyId::Name, PropertyValue::Text(format!("c{number}"))),
            has(PropertyId::Description, text("more")),
            has(PropertyId::Role, PropertyValue::Role(role)),
            has(
                PropertyId::States,
                PropertyValue::States(StateSet::new().with(state)),
            ),
        ]);
        for answer in &mut read.0 {
            if failed.contains(&answer.id) {
                answer.value = Err(AppFailure::TimedOut);
            }
        }
        windowed(identified(number, window, read), |window| {
            window.top_level = WindowHandle::of::<20>();
            window.root_owner = WindowHandle::of::<21>();
            window.program = ProgramOf::Owner(Program {
                key,
                name: AppName::of(&format!("app {number}")),
            });
        })
    };
    let framework = &[PropertyId::FrameworkId];
    let focus = read((1, 1), Role::Button, State::Focused, framework);
    let names = &[PropertyId::AutomationId, PropertyId::ClassName];
    let ancestor = read((2, 5), Role::Pane, State::Focusable, names);
    let mut rig = Rig::listening_with(&[APP]);
    let rules = r#"
        applications = "any"
        [[window-rules]]
        id = "edit"
        match.raw-window-class = "TEdit"
        action.read-class-as = "Edit"
    "#;
    let rules = module_of("test", rules);
    rig.read(|core| core.rules.begin(rules).expect("a generation").number());
    let (rig, _) = super::behaviours::commits_in(rig, focus, vec![ancestor], "c1 Button more");
    let CommittedFocus::Live { ancestry, .. } = rig.reducer.focus_report() else {
        panic!("a live focus");
    };
    let failed = || Err(AppFailure::TimedOut);
    let element = |automation_id, class_name, framework| ControlIdentity::Uia {
        automation_id,
        class_name,
        framework,
        control_type: Ok(Some(50_004)),
    };
    let entry = |number: u64, window, role, state, identity| AncestryEntry {
        role: Ok(Some(role)),
        name: Ok(Some(format!("c{number}"))),
        value: Ok(None),
        states: Ok(Some(StateSet::new().with(state))),
        description: Ok(Some("more".to_owned())),
        level: LevelRead::Read(Ok(None)),
        position_in_set: Ok(None),
        set_size: Ok(None),
        changed_by: Vec::new(),
        window,
        served_by: ServedBy::Process(key),
        app: AppName::of(&format!("app {number}")),
        window_read: Ok(Some(EntryWindow {
            class: Some(WindowClass {
                seen: "Edit".to_owned(),
                real: "TEdit".to_owned(),
            }),
            control_id: 7,
        })),
        identity,
    };
    let window = WindowHandle::of::<1>();
    let [id, class] = ["15", "TextBox"].map(|text| Ok(Some(text.to_owned())));
    let known = element(id, class, failed());
    assert_eq!(
        *ancestry.focus,
        entry(1, window, Role::Button, State::Focused, known)
    );
    let window = WindowHandle::of::<5>();
    let unknown = element(failed(), failed(), Ok(None));
    let ancestor = AncestryEntry {
        level: LevelRead::NotAsked,
        ..entry(2, window, Role::Pane, State::Focusable, unknown)
    };
    assert_eq!(ancestry.ancestors, [ancestor]);
}

/// The report gives what each rule changed of the focus and of an ancestor, in the
/// order applied, and each property stays as the application said it; a level not asked
/// is told apart from one that is none or failed.
#[test]
fn the_focus_report_gives_what_the_rules_changed() {
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let mut read = answers::<FocusedRead>([
        has(PropertyId::ClassName, text("Key")),
        has(PropertyId::Name, text("c1")),
        has(PropertyId::Value, text("on")),
        has(PropertyId::PositionInSet, PropertyValue::Count(2)),
        has(PropertyId::SetSize, PropertyValue::Count(5)),
    ]);
    let mut levels = read.0.iter_mut();
    let level = levels.find(|answer| answer.id == PropertyId::Level);
    level.expect("a focus's level is asked").value = Err(AppFailure::TimedOut);
    let above = answers::<FocusedRead>([
        has(PropertyId::ClassName, text("Row")),
        has(PropertyId::Value, text("off")),
        has(PropertyId::PositionInSet, PropertyValue::Count(3)),
        has(PropertyId::SetSize, PropertyValue::Count(4)),
    ]);
    let rules = r#"
        applications = "any"
        [[control-rules]]
        id = "all"
        backend = "uia"
        match.uia-class-name = "Key"
        [control-rules.action]
        set.name = "&One"
        set.level = 3
        set.role = "button"
        set.presentation = "content"
        set.announced-as-container = true
        add-states = "checked"
        clear = ["value", "description", "position"]
        [[control-rules]]
        id = "tidied"
        backend = "uia"
        match.uia-class-name = "Key"
        match.name = "c1"
        action.transform.name = "strip-ampersand"
        [[control-rules]]
        id = "row"
        backend = "uia"
        match.uia-class-name = "Row"
        [control-rules.action]
        set.level = 4
        set.value = "new"
    "#;
    let mut rig = Rig::listening_with(&[APP]);
    let rules = module_of("test", rules);
    rig.read(|core| core.rules.begin(rules).expect("a generation").number());
    let entered = identified(2, 1, above);
    let focus = identified(1, 1, read);
    let (rig, _) =
        super::behaviours::commits_in(rig, focus, vec![entered], "One Button Checked Level(3)");
    let CommittedFocus::Live { ancestry, .. } = rig.reducer.focus_report() else {
        panic!("a live focus");
    };
    let changed = |rule: &str, change| ChangedBy {
        module: ModuleName::new("test").expect("a module's name"),
        rule: RuleId::new(rule.to_owned()).expect("a rule's name"),
        change,
    };
    let is = |text: &str| TextMade::Is(text.to_owned().try_into().expect("a text"));
    let said = |text: &str| Ok(Some(text.to_owned()));
    let focus = &ancestry.focus;
    let numbers = |entry: &AncestryEntry| (entry.level, entry.position_in_set, entry.set_size);
    assert_eq!(focus.name, said("c1"));
    assert_eq!(focus.value, said("on"));
    assert_eq!(focus.states, Ok(None));
    let failed = LevelRead::Read(Err(AppFailure::TimedOut));
    assert_eq!(numbers(focus), (failed, Ok(Some(2)), Ok(Some(5))));
    let all = [
        PropertyChange::Name(is("&One")),
        PropertyChange::Value(TextMade::Cleared),
        PropertyChange::Description(TextMade::Cleared),
        PropertyChange::Role(Role::Button),
        PropertyChange::State(State::Checked, Change::Add),
        PropertyChange::Presentation(Presentation::Content),
        PropertyChange::Level(NonZeroU32::new(3).expect("a level")),
        PropertyChange::AnnouncedAsContainer(true),
        PropertyChange::PositionCleared,
    ];
    let tidied = PropertyChange::Name(TextMade::Tidied(Transform::StripAmpersand));
    let mut told: Vec<_> = all.map(|change| changed("all", change)).into();
    told.push(changed("tidied", tidied));
    assert_eq!(focus.changed_by, told);
    let [entered] = &ancestry.ancestors[..] else {
        panic!("one ancestor");
    };
    assert_eq!(entered.value, said("off"));
    let not_asked = LevelRead::NotAsked;
    assert_eq!(numbers(entered), (not_asked, Ok(Some(3)), Ok(Some(4))));
    let row = [
        PropertyChange::Value(is("new")),
        PropertyChange::Level(NonZeroU32::new(4).expect("a level")),
    ];
    assert_eq!(entered.changed_by, row.map(|change| changed("row", change)));
}

/// The queue report gives the line where a job started waits, none for one
/// that has not started, and the ids Core holds by their reader.
#[test]
fn the_queue_report_gives_where_a_job_waits_and_the_ids_held() {
    let named = has(PropertyId::Name, PropertyValue::Text("c1".to_owned()));
    let focus = identified(1, 1, answers::<FocusedRead>([named]));
    let (mut rig, _) = super::behaviours::commits_ancestry(focus, Vec::new(), "c1");
    let mut of = |peer: Peer| HeldIds {
        reader: rig.generation(peer),
        ids: rig.kept(peer),
    };
    let kept = [of(Peer::Listener), of(APP.peer())];
    assert!(kept.iter().all(|held| !held.ids.is_empty()), "{kept:?}");
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    let at = rig.reducer.dump().front().expect("the front waits").at();
    assert_ne!(at.line(), at.column(), "a swap would show");
    let report = rig.reducer.queue_report();
    let [front, next] = &report.pending[..] else {
        panic!("one waits, one has not started: {report:?}");
    };
    assert_eq!((&*front.job, &*next.job), ("probe", "probe"));
    let waits = front.waits.as_ref().expect("it waits");
    assert_eq!(
        (&*waits.file, waits.line, waits.column),
        (at.file(), at.line(), at.column())
    );
    assert_eq!(next.waits, None);
    assert_eq!(report.held, kept);
}

/// While a job waits on an outpost's answer, the queue report names that
/// request, the outpost's program it is asked of and when Core stops
/// waiting for it, and the job pending at the front; once answered,
/// nothing is asked.
#[test]
fn the_queue_report_names_the_outpost_the_front_awaits() {
    let mut rig = Rig::with(&[APP]);
    let asked_at = rig.now;
    assert_eq!(rig.probe(|cx| ask(cx, APP, 2)), ["ask 40 Activate"]);
    let report = rig.reducer.queue_report();
    assert_eq!(
        report.asked,
        Some(AskedRequest::Out {
            number: rig.last(APP),
            of: AskedOf::Outpost(fixtures::RUN),
            due: Some(crate::machinery::tickets::after(
                asked_at,
                HANDLING_DEADLINE
            )),
        })
    );
    assert_eq!(
        report
            .pending
            .iter()
            .map(|entry| &*entry.job)
            .collect::<Vec<_>>(),
        ["probe"]
    );
    assert_eq!(
        rig.answer(APP, super::inputs::activated()),
        ["say Ok(None)"]
    );
    assert_eq!(rig.reducer.queue_report().asked, None);
}

/// While a focus job waits on the listener's read of its element, the
/// queue report names the listener.
#[test]
fn the_queue_report_names_the_listener_the_front_awaits() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        super::inputs::focuses(&mut rig, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    let Some(AskedRequest::Out { number, of, due }) = rig.reducer.queue_report().asked else {
        panic!("the front awaits its read");
    };
    assert_eq!(
        (number, of, due.is_some()),
        (rig.last(Peer::Listener), AskedOf::Listener, true)
    );
}

/// At a quit every child is closed, speech is cut, and Core exits with the
/// exit sound, the last effect, in the same step, as NVDA cancels speech and
/// then plays `exit.wav` (`core.py` 1138 to 1145), without waiting for its
/// children's exits, which its guardian waits out. The keys the unsent keys end
/// with released are named for release before that, where Windows still has them
/// down: here a key held behind a job that waits on the shell's work. A second
/// quit, which no shell steps after the exit, says nothing again.
#[test]
fn a_quit_releases_the_keys_held_before_it_exits() {
    let (mut rig, _work) = working();
    let listener = rig.generation(Peer::Listener);
    let outpost = rig.generation(APP);
    rig.lingering.insert(listener);
    rig.lingering.insert(outpost);
    super::keys::press(&mut rig, 1, says("key")).nothing();
    rig.step(super::keys::deferred(1, false)).nothing();
    let did = rig.step(Input::Quit(Leaving::Quit));
    assert_eq!(
        did,
        [
            "close gone",
            "close gone",
            "release at exit 1",
            "stop all speech",
            "exit with the exit sound"
        ]
    );
    rig.step(Input::Quit(Leaving::Quit)).nothing();
    rig.step(Input::Quit(Leaving::Replaced)).nothing();
    assert_eq!(rig.decided(), ["ended Listener.1", "ended 40.1"]);
}

/// A child whose launch is still asked at the quit does not hold Core's
/// exit: its pipe to Core closes with Core's process.
#[test]
fn a_child_launching_at_the_quit_does_not_hold_the_exit() {
    // The listener's launch is asked, and the shell has not said it runs.
    let mut rig = Rig::new();
    let listener = rig.generation(Peer::Listener);
    rig.lingering.insert(listener);
    assert_eq!(
        rig.step(Input::Quit(Leaving::Quit)),
        ["stop all speech", "exit with the exit sound"]
    );
}

/// An outpost brought up during a round mints its numbers since the round
/// asked, so the round's answers are no evidence: a new round asks every
/// reader up, the new outpost among them.
#[test]
fn an_outpost_up_mid_round_makes_a_later_round_answer() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
    rig.up(OTHER);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    assert_eq!(
        rig.answer(APP, Said::Idle),
        ["ask Listener Barrier", "ask 40 Barrier", "ask 50 Barrier"]
    );
    assert_eq!(answered(&answers), None);
    rig.answer(Peer::Listener, Said::Idle).nothing();
    rig.answer(APP, Said::Idle).nothing();
    assert_eq!(rig.answer(OTHER, Said::Idle), ["answer Idle"]);
    assert_eq!(answered(&answers), Some(Answered::Given(Idleness::Idle)));
}

/// An utterance Core records that has not ended keeps idle back: no round
/// starts until its end.
#[test]
fn an_utterance_not_ended_keeps_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    let said = rig.does(|cx| {
        cx.say_marked(Speech::at_mark(probe::spoken(5)).then("text"))
            .keep(|core, speech| core.features.probe.keep_speech(5, speech));
    });
    assert_eq!(said, ["say text"]);
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.step(super::inputs::utterance_ended(1)),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(answered(&answers), None);
}

/// A feature's due keeps idle back: no round starts until it has fired
/// and its job has run.
#[test]
fn a_features_due_keeps_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.does(|cx| {
        cx.queue_after(Duration::from_millis(10), probe::fired)
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
    })
    .nothing();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.pass(Duration::from_millis(20)),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(rig.woke(), [probe::Woke::Fired]);
    assert_eq!(answered(&answers), None);
}

/// A rig whose front job waits on the shell's work, with no request out.
fn working() -> (Rig, RequestNumber) {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(super::work::waits), [super::work::BEGUN]);
    let number = rig.work.expect("work began");
    (rig, number)
}

/// A job in the queue, here one waiting on the shell's work with no
/// request out and no due, keeps idle back; the round starts once it has
/// ended.
#[test]
fn a_job_in_the_queue_keeps_idle_back() {
    let (mut rig, number) = working();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.step(Input::worked(number, super::work::DONE)),
        ["ask Listener Barrier", "ask 40 Barrier"]
    );
    assert_eq!(answered(&answers), None);
}

/// A key held behind a job keeps idle back by its due and by its job in
/// the queue; the round starts once the key's job has run and the key has
/// gone.
#[test]
fn a_held_key_keeps_idle_back() {
    let (mut rig, number) = working();
    super::keys::press(&mut rig, 1, says("key")).nothing();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.step(Input::worked(number, super::work::DONE)),
        [
            "say key",
            "keys held 1",
            "ask Listener Barrier",
            "ask 40 Barrier"
        ]
    );
    assert_eq!(answered(&answers), None);
}

/// A watch out, here the focus's, and a ping out are not work: the round
/// starts at once.
#[test]
fn a_watch_or_a_ping_out_does_not_keep_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.focus_app();
    let (input, _answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
    let mut rig = Rig::listening_with(&[APP]);
    let app = rig.generation(APP);
    rig.silent.insert(app);
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    let (input, _answers) = await_idle(None, LONG);
    assert_eq!(rig.step(input), ["ask Listener Barrier", "ask 40 Barrier"]);
}

/// An MSAA event heard and not yet sorted keeps idle back until the pump's
/// 10 ms have passed: a caret event so held said "e selected" after a
/// scenario's step had ended.
#[test]
fn an_event_that_waits_for_the_pump_keeps_idle_back() {
    let mut rig = Rig::listening_with(&[APP]);
    let ids = super::drain::ids(9, verbatim_model::objects::objid::CARET, 0);
    rig.heard(super::drain::win(EventKind::SystemCaret, ids))
        .nothing();
    let (input, answers) = await_idle(None, LONG);
    rig.step(input).nothing();
    assert_eq!(
        rig.pass(Duration::from_millis(20)),
        [super::drain::reads(&[9])]
    );
    assert_eq!(answered(&answers), None);
}
