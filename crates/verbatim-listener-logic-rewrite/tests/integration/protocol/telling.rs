//! What an event is told as: its window, its process and its element.

use verbatim_listener_logic_rewrite::Input;
use verbatim_model::Pid;
use verbatim_protocol::peer::batch::{BatchStep, Missing, Op, Read, ReadSet, StepOutcome};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{
    AppName, EventKind, Id, Keeper, ListenerTell, Outcome, ProcessKey, ProcessRun, Program,
    ReaderKept, ReaderRef, ToListener, WinEvent,
};
use verbatim_reader_rules_rewrite::event::CheckedEvent;
use verbatim_reader_rules_rewrite::rig::Given;

use crate::protocol::rig::{Listening, conhost, running};
use crate::protocol::{
    CHECK, Did, EDIT, HOST, KEY, NEXT, NOTEPAD, PROCESS, READING, RUN, TERMINAL, ended, event,
    first_event, focus_found, focus_told, focused, idle, none_kept, probe, process, read, read_by,
    results, root, token,
};

/// Every `WinEvent` the hook keeps is told as it heard it, with no read of
/// its window and no program: a foreground whose window is not in front
/// yet among them, which Core's drain defers as NVDA does.
/// A `Barrier` waits for
/// none of them.
#[test]
fn every_win_event_the_hook_keeps_is_told_as_it_heard_it() {
    let mut listening = Listening::started(&[]);
    let heard = [
        (WinEvent::Alert, (NOTEPAD, -4)),
        (WinEvent::Destroy, (NOTEPAD, 0)),
        (WinEvent::Foreground, (TERMINAL, -4)),
        (WinEvent::Focus, (TERMINAL, -4)),
    ];
    for (kind, object) in heard {
        let tell = listening.win_event(kind, object);
        assert_eq!(listening.did(), [event(ListenerTell::WinEvent(tell))]);
    }
    listening.barrier(2);
    assert_eq!(listening.did(), [idle(2)]);
}

#[test]
fn an_ignored_process_is_never_told() {
    let mut listening = Listening::started(&[PROCESS]);
    // Its element is released on the registration thread, as it has no
    // workers.
    listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), [Did::ReleasesOnRegistration(1)]);
}

/// The same for a UI Automation event: its element is released by the
/// worker that checked it, never kept for a message not sent, and the
/// ignored owner its check found is not told.
#[test]
fn an_element_in_an_ignored_processs_window_is_released() {
    let mut listening = Listening::started(&[PROCESS]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), []);
}

/// A console's window names its client as its owner, while its events come
/// from its console host: the client is told before the first event that
/// names its window, though it was never an event's process.
#[test]
fn a_windows_owner_is_told_before_the_first_event_that_names_it() {
    let mut listening = Listening::started(&[]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, HOST, 0, none_kept());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
}

/// An owner a batch's worker read, not told yet, is told before the answer
/// that names its window, and one told already is not told again: what Core
/// is told of a process comes before anything that names it.
#[test]
fn a_windows_owner_is_told_before_the_first_answer_that_names_it() {
    let mut listening = Listening::started(&[]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, HOST, 0, none_kept());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    let mut run = listening.steps_job(READING, 3, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    let other = ProcessKey::Run(ProcessRun {
        pid: Pid::of::<7000>(),
        created: 1,
    });
    assert_eq!(run.read_owner(KEY), Ok(()));
    assert_eq!(run.read_owner(other), Ok(()));
    listening.ran(READING, run);
    assert_eq!(listening.did(), [process(other), results(3, vec![done])]);
}

/// A worker reads an owner before what its root has taken since. A process
/// its root knows by that id that was created after the read is left to its
/// events and exit. One created before it has exited, as Windows gives an
/// ended process's id to a later one: the root replaces the known one and
/// tells the new one, before the event that names its window, and leaves the
/// known one's exit to Core's shell's wait.
#[test]
fn an_owners_read_replaces_only_a_process_known_by_its_id_created_before_it() {
    for (created, replaces) in [(2, false), (0, true)] {
        let mut listening = Listening::started(&[]);
        listening.process = (PROCESS, Some(running(created)));
        let known = running(created).key;
        listening.hung(Some(known), Some(known));
        listening.process = conhost();
        let about = listening.uia(EventKind::UiaFocus, "focus");
        assert_eq!(listening.did(), first_event(HOST), "{created}");
        // Its check read run 1 as the window's owner.
        listening.check(CHECK, (&about, "focus"), &[], &[]);
        listening.checked(CHECK, focus_found(&about, "focus"));
        let told = event(focus_told(&about, HOST, 0, none_kept()));
        let did = if replaces {
            vec![process(KEY), told]
        } else {
            vec![told]
        };
        assert_eq!(listening.did(), did, "{created}");
    }
}

/// A focus event is told with its element, kept in the window its check
/// found it in, and what the calls of NVDA's handler found. The next event's
/// check is given the probe and lent the kept element of its runtime id,
/// and Core reads a told element on its application's reading worker, lent
/// it.
#[test]
fn a_focus_event_is_told_with_its_element_and_what_nvdas_handler_reads() {
    let mut listening = focused();
    listening.now = 500_000;
    let next = listening.uia(EventKind::UiaFocus, "next");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&next, "next"), &[probe(EDIT, 0)], &[root(0)]);
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true))],
        ..focus_found(&next, "next")
    };
    listening.checked(CHECK, found);
    let kept = ReaderKept::from_iter([(token(0), Ok(true))]);
    assert_eq!(listening.did(), [event(focus_told(&next, KEY, 1, kept))]);

    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut run = listening.steps_job(READING, 2, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(2, vec![done])]);
}

/// An event whose program is a later run of its id replaces the record of
/// the one before, with no exit, since only a wait tells one: the first
/// run's workers close, and its check's answer, which comes after, is not
/// told and its element is released where it ran.
#[test]
fn an_event_of_a_process_that_has_ended_is_not_told_as_the_next_ones() {
    let mut listening = Listening::started(&[]);
    let first = listening.uia(EventKind::UiaFocus, "first");
    assert_eq!(listening.did(), first_event(KEY));
    listening.process.1 = Some(running(2));
    listening.now = 100;
    let next = listening.uia(EventKind::UiaFocus, "next");
    let later = running(2).key;
    assert_eq!(
        listening.did(),
        [
            Did::Started(NEXT),
            Did::Started(NEXT + 1),
            process(later),
            Did::Ended(READING),
            Did::Gave(NEXT, Given::Check),
        ]
    );
    listening.check(CHECK, (&first, "first"), &[], &[]);
    listening.checked(CHECK, focus_found(&first, "first"));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
    listening.check(NEXT, (&next, "next"), &[], &[]);
    listening.checked(NEXT, focus_found(&next, "next"));
    let told = focus_told(&next, later, 0, none_kept());
    assert_eq!(listening.did(), [event(told)]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), [Did::Ended(CHECK)]);
}

#[test]
fn it_reads_only_what_it_heard() {
    let mut listening = Listening::started(&[]);
    let focus = Op::Read(BatchStep::boxed(Read {
        subject: focus_subject(),
        set: ReadSet::new(),
    }));
    listening.steps(2, vec![focus]);
    assert_eq!(listening.did(), [ended(2, Outcome::Refused)]);
}

/// What another reader keeps is not there alone, and beside the listener's
/// own it is not lent to the worker that runs the batch. Core takes both
/// answers alike (`an_old_generations_id_is_sent_as_one_that_names_nothing`).
#[test]
fn what_another_reader_keeps_is_not_there_alone_or_beside_its_own() {
    let mut listening = focused();
    let other = ReaderRef::sent(Id::mint(Keeper::Elsewhere, 0), None);
    listening.steps(2, vec![read(&other)]);
    assert_eq!(listening.did(), [ended(2, Outcome::NotThere)]);
    listening.steps(3, vec![read(&other), read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    let mut run = listening.steps_job(READING, 3, &[root(0)]);
    let missing = StepOutcome::NotThere(Missing::Id);
    run.answer_kept(StepOutcome::NotThere(Missing::Id), &[], false);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(3, vec![missing, done])]);
}

/// An element belongs to the process its event came from, though its window
/// is another's, as a web view's host's is: it is read on that process's
/// worker.
#[test]
fn an_element_belongs_to_the_process_its_event_came_from() {
    let web = ProcessRun {
        pid: Pid::of::<7000>(),
        created: 1,
    };
    let mut listening = Listening::started(&[]);
    let program = Program {
        key: ProcessKey::Run(web),
        name: AppName::of("webview"),
    };
    listening.process = (web.pid, Some(program));
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(ProcessKey::Run(web)));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, ProcessKey::Run(web), 0, none_kept());
    assert_eq!(listening.did(), [process(KEY), event(told)]);
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut run = listening.steps_job(READING, 2, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(2, vec![done])]);
}

/// A listener restarts and the old program's id is reused:
/// the new run is told and
/// recorded, and its events are told as its.
#[test]
fn a_run_whose_id_is_reused_is_told_as_the_new_run() {
    let mut listening = Listening::started(&[]);
    listening.process = (PROCESS, Some(running(2)));
    let later = running(2).key;
    listening.hung(Some(later), Some(later));
    listening.hung(Some(later), None);
}

/// A read of a later run of an id replaces its record and is told, with no
/// exit, and an event read of the old run is dropped.
#[test]
fn a_process_with_a_reused_id_replaces_the_one_before() {
    let mut listening = Listening::started(&[]);
    listening.hung(Some(KEY), Some(KEY));
    listening.process.1 = Some(running(2));
    let later = running(2).key;
    listening.hung(Some(later), Some(later));
    // An event read of the old run, which has exited, is dropped.
    listening.process.1 = Some(running(1));
    listening.hung(None, None);
    listening.process.1 = Some(running(2));
    listening.hung(Some(later), None);
}

/// An unopenable record names an event whose read failed while it holds an
/// opened run of its id, and ends at an opened run's read, with no exit.
#[test]
fn an_unopenable_record_ends_at_a_process_of_an_opened_run_of_its_id() {
    let unopenable = Program {
        key: ProcessKey::Unopenable(PROCESS),
        name: AppName::NotRead,
    };
    let mut listening = Listening::started(&[]);
    listening.process = (PROCESS, Some(unopenable.clone()));
    listening.hung(Some(unopenable.key), Some(unopenable.key));
    listening.process = (PROCESS, Some(running(2)));
    let later = running(2).key;
    listening.hung(Some(later), Some(later));
    // A failed read cannot show the opened run to have exited.
    listening.process = (PROCESS, Some(unopenable));
    listening.hung(Some(later), None);
}

/// Core's `Exited` of the recorded run drops it: the request running on its
/// reading worker and the one waiting there are each answered `NotThere`
/// once, the running one's late completion answers nothing, its workers
/// end, and its next event makes the record and its workers again.
#[test]
fn an_exited_run_is_forgotten_and_its_requests_answered_not_there_once() {
    let mut listening = focused();
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut running = listening.steps_job(READING, 2, &[root(0)]);
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), []);
    listening.input(Input::Core(ToListener::Exited(RUN)));
    assert_eq!(
        listening.did(),
        [
            ended(2, Outcome::NotThere),
            ended(3, Outcome::NotThere),
            Did::Ended(CHECK),
        ]
    );
    read_by(&mut running, READING, 0);
    listening.ran(READING, running);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(0, 1))]);
    // The element it was lent, then the object it kept, each released on
    // its own worker before the worker ends.
    listening.release(READING, (0, 1));
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(1, 0))]);
    listening.release(READING, (1, 0));
    assert_eq!(listening.did(), [Did::Ended(READING)]);
    let about = listening.uia(EventKind::UiaFocus, "again");
    assert_eq!(
        listening.did(),
        [
            Did::Started(NEXT),
            Did::Started(NEXT + 1),
            process(KEY),
            Did::Gave(NEXT, Given::Check),
        ]
    );
    listening.check(NEXT, (&about, "again"), &[], &[]);
    listening.checked(NEXT, focus_found(&about, "again"));
    let told = focus_told(&about, KEY, 1, none_kept());
    assert_eq!(listening.did(), [event(told)]);
}

/// `Exited` drops only the run it names: one never recorded, or an earlier
/// run of an id recorded as a later one, changes nothing, and the later
/// run's own exit drops it.
#[test]
fn an_exit_of_a_run_not_recorded_changes_nothing() {
    let mut listening = Listening::started(&[]);
    listening.input(Input::Core(ToListener::Exited(RUN)));
    assert_eq!(listening.did(), []);
    listening.process.1 = Some(running(2));
    let later = running(2).key;
    listening.hung(Some(later), Some(later));
    listening.input(Input::Core(ToListener::Exited(RUN)));
    assert_eq!(listening.did(), []);
    // The record is still the later run's, so it is not told again.
    listening.hung(Some(later), None);
    let ProcessKey::Run(later_run) = later else {
        unreachable!("an opened run")
    };
    listening.input(Input::Core(ToListener::Exited(later_run)));
    assert_eq!(listening.did(), []);
    listening.hung(Some(later), Some(later));
}

/// An event replaces one of its kind and element whose calls wait, whose
/// element is released on the check worker; a focus replaces none.
#[test]
fn an_event_replaces_one_whose_calls_wait() {
    let mut listening = Listening::started(&[]);
    let selected = EventKind::UiaElementSelected;
    let first = listening.uia(selected, "s1");
    assert_eq!(listening.did(), first_event(KEY));
    for element in ["s2", "s3"] {
        listening.uia(selected, element);
    }
    let last = listening.uia(selected, "s4");
    let focus = listening.uia(EventKind::UiaFocus, "f1");
    let refocus = listening.uia(EventKind::UiaFocus, "f2");
    assert_eq!(listening.did(), []);
    listening.check(CHECK, (&first, "s1"), &[], &[]);
    listening.checked(CHECK, focus_found(&first, "s1"));
    let told = focus_told(&first, KEY, 0, none_kept());
    let release = Did::Gave(CHECK, Given::Release(0, 1));
    assert_eq!(listening.did(), [event(told), release]);
    listening.release(CHECK, (0, 1));
    let release = Did::Gave(CHECK, Given::Release(0, 1));
    assert_eq!(listening.did(), [release]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    // Each was heard before the first's probe came.
    let probes = [];
    listening.check(CHECK, (&last, "s4"), &probes, &[]);
    listening.checked(CHECK, focus_found(&last, "s4"));
    let told = focus_told(&last, KEY, 1, none_kept());
    assert_eq!(
        listening.did(),
        [event(told), Did::Gave(CHECK, Given::Check)]
    );
    listening.check(CHECK, (&focus, "f1"), &probes, &[]);
    listening.checked(CHECK, focus_found(&focus, "f1"));
    let told = focus_told(&focus, KEY, 2, none_kept());
    assert_eq!(
        listening.did(),
        [event(told), Did::Gave(CHECK, Given::Check)]
    );
    // Only the focus before it can be the last queued focus.
    listening.check(CHECK, (&refocus, "f2"), &probes, &[root(2)]);
    listening.checked(CHECK, focus_found(&refocus, "f2"));
    let told = focus_told(&refocus, KEY, 3, none_kept());
    assert_eq!(listening.did(), [event(told)]);
}

/// Each kind Core speaks event by event is merged at the reader all the same,
/// as NVDA's limiter does for every UI Automation event of one element in one
/// flush (`nvdaHelper/local/UIAEventLimiter/eventRecord.h`).
#[test]
fn a_kind_core_never_merges_is_merged_while_its_calls_wait() {
    for kind in [
        EventKind::UiaSystemAlert,
        EventKind::UiaToolTipOpened,
        EventKind::UiaLiveRegionChanged,
        EventKind::UiaDragEffect,
        EventKind::UiaDropTargetEffect,
    ] {
        let mut listening = Listening::started(&[]);
        let first = listening.uia(kind, "s1");
        assert_eq!(listening.did(), first_event(KEY));
        listening.uia(kind, "s2");
        let last = listening.uia(kind, "s3");
        assert_eq!(listening.did(), []);
        listening.check(CHECK, (&first, "s1"), &[], &[]);
        listening.checked(CHECK, focus_found(&first, "s1"));
        let told = focus_told(&first, KEY, 0, none_kept());
        let release = Did::Gave(CHECK, Given::Release(0, 1));
        assert_eq!(listening.did(), [event(told), release], "{kind:?}");
        listening.release(CHECK, (0, 1));
        assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
        listening.check(CHECK, (&last, "s3"), &[], &[]);
        listening.checked(CHECK, focus_found(&last, "s3"));
        let told = focus_told(&last, KEY, 1, none_kept());
        assert_eq!(listening.did(), [event(told)], "{kind:?}");
    }
}

/// An event whose window was hung as it arrived is dropped, its element
/// released, and the hang reported in its place.
#[test]
fn a_hung_windows_event_is_dropped_and_reported() {
    let mut listening = Listening::started(&[]);
    listening.hung(Some(KEY), Some(KEY));
}

/// A focus whose check found no window is not told, as NVDA's handler
/// takes none outside a window it found (`UIAHandler/__init__.py` 874 to
/// 958): its element is released where it was checked.
#[test]
fn a_focus_in_no_window_found_is_not_told() {
    let mut listening = Listening::started(&[]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    let found = CheckedEvent {
        window: Ok(None),
        ..focus_found(&about, "focus")
    };
    listening.checked(CHECK, found);
    assert_eq!(
        listening.did(),
        [
            Did::Logged("a focus in no window found is not told"),
            Did::Gave(CHECK, Given::Release(0, 1)),
        ]
    );
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), []);
}
