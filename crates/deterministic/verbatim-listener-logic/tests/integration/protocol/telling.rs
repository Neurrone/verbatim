//! What an event is told as: its window, its process and its element.

use verbatim_listener_logic::Input;
use verbatim_model::Pid;
use verbatim_model::objects::objid;
use verbatim_model::window::ServingProcess;
use verbatim_protocol::peer::batch::{BatchStep, Missing, Op, Read, ReadSet, StepOutcome};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{
    AppFailure, AppName, DesktopEvent, EventKind, Id, InNoWindowTell, Keeper, ListenerTell,
    NoAnswer, NoWindow, Outcome, ProcessKey, ProcessRun, Program, ReaderDesktopElement, ReaderRef,
    ToListener, WinEvent,
};
use verbatim_reader_process::rig::{Element, Given, unopened};
use verbatim_reading::event::{
    About, CheckedEvent, DesktopSaid, FoundEvent, PlacedElement, RefusedBy, UnplacedEvent,
};
use verbatim_rule_types::{ModuleName, RulesGeneration};

use crate::protocol::rig::{Listening, conhost, running};
use crate::protocol::{
    CHECK, Did, Expected, HOST, KEY, NEXT, NOTEPAD, PROCESS, READING, RUN, TERMINAL, edit_facts,
    ended, event, first_event, focus_found, focus_told, focused, idle, job_worked, named,
    none_kept, placed, process, read, read_by, results, root, runtime_id, token,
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
        (WinEvent::Alert, (NOTEPAD, objid::CLIENT)),
        (WinEvent::Destroy, (NOTEPAD, objid::WINDOW)),
        (WinEvent::Foreground, (TERMINAL, objid::CLIENT)),
        (WinEvent::Focus, (TERMINAL, objid::CLIENT)),
    ];
    for (kind, object) in heard {
        let tell = listening.win_event(kind, object);
        assert_eq!(listening.did(), [event(ListenerTell::WinEvent(tell))]);
    }
    listening.barrier(2);
    assert_eq!(listening.did(), [idle(2)]);
}

/// What UI Automation tells as the listener's handlers are added is not told, nor is
/// its process: it can be a focus that a window behind the one in front still has.
/// The hooks' `WinEvent`s are.
#[test]
fn a_uia_event_that_comes_before_the_registration_is_made_is_not_told() {
    let mut listening = Listening::new(&[]);
    listening.hooks_set();
    listening.uia(EventKind::UiaFocus, "stale");
    listening.uia(EventKind::UiaToolTipOpened, "stale");
    let released = || Did::ReleasesOnRegistration(1);
    assert_eq!(listening.did(), [released(), released()]);
    let tell = listening.win_event(WinEvent::Focus, (NOTEPAD, objid::CLIENT));
    assert_eq!(listening.did(), [event(ListenerTell::WinEvent(tell))]);
    listening.registered(Ok(()));
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, KEY, 0, none_kept());
    assert_eq!(listening.did(), [event(told)]);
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

/// An ignored process that owns an event's window is not told with an event that
/// is, where its top-level window is another's.
#[test]
fn an_ignored_owner_is_not_told_with_an_event_that_is() {
    let mut listening = Listening::started(&[PROCESS]);
    listening.process = conhost();
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(HOST));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    let window = || {
        let mut facts = edit_facts();
        facts.root.process = ServingProcess::Process(HOST.pid());
        facts
    };
    // The window's owner is the ignored process.
    let found = FoundEvent {
        element: placed("focus", window()),
        ..focus_found(&about, "focus")
    };
    listening.checked(CHECK, found);
    let told = Expected {
        window: window(),
        ..focus_told(&about, HOST, 0, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);
}

/// A hung window is not told where its top-level window is an ignored process's,
/// though the event came from another, which is told.
#[test]
fn a_hung_window_of_an_ignored_process_is_not_told() {
    for (ignored, told) in [(vec![], Some(HOST)), (vec![PROCESS], None)] {
        let mut listening = Listening::started(&ignored);
        listening.process = conhost();
        listening.hung(told, Some(HOST));
    }
}

/// An event a rule refused is not told, and its element is released by the worker
/// that checked it.
#[test]
fn an_event_a_rule_refused_is_not_told() {
    let mut listening = Listening::started(&[]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    let found = CheckedEvent::Refused {
        trace: about.trace,
        by: RefusedBy {
            module: ModuleName::new("Test").unwrap(),
            rule: serde_json::from_value(serde_json::json!("a")).unwrap(),
        },
        element: unopened("focus"),
    };
    listening.checked(CHECK, found);
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Release(0, 1))]);
    listening.release(CHECK, (0, 1));
    assert_eq!(listening.did(), []);
}

/// A progress bar's change is told with its runtime id alone, as it is spoken from
/// what came with it: its element, though found in a window, is released.
#[test]
fn a_progress_bars_element_is_not_kept() {
    let console = || (conhost(), HOST);
    let notepad = || ((PROCESS, Some(running(1))), KEY);
    for ((served_by, server), owner, name, learnt) in [
        (notepad(), Some(named(KEY)), "notepad", vec![]),
        (console(), Some(named(KEY)), "notepad", vec![process(KEY)]),
        (console(), None, "", vec![]),
    ] {
        let mut listening = Listening::started(&[]);
        listening.process = served_by;
        let about = listening.uia(EventKind::UiaProgress, "bar");
        assert_eq!(listening.did(), first_event(server));
        listening.check(CHECK, (&about, "bar"), &[], &[]);
        let programs = (Some(named(server)), owner);
        let found = FoundEvent {
            element: PlacedElement::of_test(unopened("bar"), edit_facts(), programs),
            ..focus_found(&about, "bar")
        };
        listening.checked(CHECK, found);
        let told = Expected {
            element: ReaderDesktopElement::Unkept {
                runtime_id: runtime_id(),
                program: AppName::of(name),
            },
            ..focus_told(&about, server, 0, none_kept())
        };
        let release = Did::Gave(CHECK, Given::Release(0, 1));
        let did: Vec<Did> = learnt.into_iter().chain([event(told), release]).collect();
        assert_eq!(listening.did(), did, "{name}");
        listening.release(CHECK, (0, 1));
        assert_eq!(listening.did(), []);
    }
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
    assert_eq!(run.read_owner(named(KEY)), Ok(()));
    assert_eq!(run.read_owner(named(other)), Ok(()));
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

/// What a check finds of `about`'s element `element`, which is in no window by `why`.
fn in_no_window(
    about: &About<DesktopSaid>,
    element: &'static str,
    why: NoWindow,
) -> CheckedEvent<Element> {
    CheckedEvent::InNoWindow(UnplacedEvent {
        rules: RulesGeneration::FIRST,
        about: about.clone(),
        runtime_id: runtime_id(),
        element: unopened(element),
        why,
    })
}

/// An event in no window found is told with why, its program by its name, or by none
/// for a process known from an event before that had ended as this one came.
#[test]
fn an_event_in_no_window_found_is_told_with_why() {
    let failed = NoWindow::Unread(NoAnswer::Failed(AppFailure::TimedOut));
    for why in [NoWindow::InNone, failed] {
        let mut listening = Listening::started(&[]);
        let first = listening.uia(EventKind::UiaElementSelected, "item");
        assert_eq!(listening.did(), first_event(KEY));
        told_in_none(&mut listening, &first, why, "notepad");
        listening.process.1 = None;
        let second = listening.uia(EventKind::UiaElementSelected, "item");
        assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
        told_in_none(&mut listening, &second, why, "");
    }
}

/// The check of `about`'s event finds no window for it, which is told as `why`, of
/// Notepad's process by the name `name`.
#[track_caller]
fn told_in_none(listening: &mut Listening, about: &About<DesktopSaid>, why: NoWindow, name: &str) {
    listening.check(CHECK, (about, "item"), &[], &[]);
    listening.checked(CHECK, in_no_window(about, "item", why));
    let program = Program {
        key: KEY,
        name: AppName::of(name),
    };
    let told = InNoWindowTell {
        event: DesktopEvent::ElementSelected,
        runtime_id: runtime_id(),
        cached: about.cached.clone(),
        why,
        program,
        worked: job_worked(),
        stamp: about.stamp(),
    };
    let release = Did::Gave(CHECK, Given::Release(0, 1));
    let told = event(ListenerTell::UiaInNoWindow(told));
    assert_eq!(listening.did(), [told, release]);
    listening.release(CHECK, (0, 1));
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
    let found = in_no_window(&about, "focus", NoWindow::InNone);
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
