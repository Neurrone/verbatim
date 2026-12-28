//! What Core says of each entry as its job starts, for the event stream.
//! The rows a longer sequence gives are asserted in its own test:
//! the drawn focuses in [`super::drain`] and [`super::startup`], the fake
//! focus and the desktop's return in [`super::startup`].

use std::time::Duration;

use verbatim_model::{GestureId, KeySeq, Pid, TextUnit, WindowHandle};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{
    Cached, EventKind, FromListener, HungTell, Id, Keeper, ListenerTell, NoAnswer, ProcessKey,
    ReaderNodeRef, ReaderOutpostTell, ReaderRef, ReaderTerminalTell, ServedBy, Time, fixtures,
};

use super::APP;
use super::inputs::{activated, ask, first, says};
use super::keys::held;
use super::rig::Rig;
use crate::commands::{Chord, Emulated, Pressed, Refused, Resolved};
use crate::features::editable_text;
use crate::machinery::commands::Job as Machinery;
use crate::machinery::started::{place_of_node, place_of_window};
use crate::probe::Job;
use crate::{Cx, Drain, Input, KeySpeech, Peer, Press, Started};
use verbatim_control_protocol::JobPlace;

/// `started` as a test reads it: its job, its event and its place.
fn shown(started: &Started) -> String {
    let program = |key: ProcessKey| match key {
        ProcessKey::Run(run) => run.pid.get().to_string(),
        ProcessKey::Unopenable(pid) => format!("unopenable {}", pid.get()),
    };
    let place = match started.place() {
        JobPlace::Window {
            served_by: served,
            window,
        } => {
            let served = match served {
                ServedBy::Process(key) => program(key),
                ServedBy::Unreadable => "unreadable".to_owned(),
                ServedBy::Plain => "plain".to_owned(),
            };
            format!("window {} of {served}", window.get())
        }
        JobPlace::Program(key) => format!("program {}", program(key)),
        JobPlace::WindowUnread { program: key, why } => {
            format!("program {} unread {why:?}", program(key))
        }
        JobPlace::Nowhere => "nowhere".to_owned(),
    };
    let event = started.event().map_or("no event", |kind| kind.entry().name);
    format!("{}, {event}, {place}", started.job())
}

impl Rig {
    /// Each entry that started since the last call, in order.
    pub(super) fn starts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.started)
            .iter()
            .map(shown)
            .collect()
    }
}

/// An event's entry names its kind and where it was told of, on the trace its
/// teller began and at the step its job started in; a focus the same, once,
/// though its job waits for its reads.
#[test]
fn an_events_entry_names_its_kind_and_place_on_its_trace() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.starts();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(rig.started.len(), 0);
    rig.pass(crate::machinery::pump::PUMP_MAX_DELAY).nothing();
    let [.., started] = rig.started[..] else {
        panic!("it started");
    };
    assert_eq!((started.trace(), started.at()), (rig.told[0], rig.now));
    assert_eq!(
        rig.starts(),
        ["UI Automation element selected, UI Automation element selected, program 40"]
    );
    let mut rig = Rig::listening_with(&[APP]);
    rig.starts();
    first(&mut rig);
    // The probe is the rig's read of what the focus came to.
    assert_eq!(
        rig.starts(),
        [
            "focus, UI Automation focus, window 1 of 40",
            "probe, no event, nowhere"
        ]
    );
}

/// An event in no window names its program alone, and one whose window could
/// not be read says so.
#[test]
fn an_event_with_no_window_is_told_apart_from_one_whose_window_was_not_read() {
    for (window, place) in [
        (Ok(None), "program 40"),
        (Err(NoAnswer::Gone), "program 40 unread Gone"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let watch = rig.last(APP);
        rig.starts();
        let terminal = ReaderTerminalTell {
            trace: fixtures::TRACE,
            node: fixtures::sent(9, 1),
            cached: Cached::default(),
            window,
            process: ProcessKey::Run(fixtures::RUN),
            at: Time(0),
        };
        let tell = ReaderOutpostTell::Terminal(terminal);
        rig.followed_pumped(APP, watch, tell).nothing();
        let name = EventKind::TerminalChanged.entry().name;
        assert_eq!(rig.starts(), [format!("{name}, {name}, {place}")]);
    }
}

/// An event of the desktop window names it as no program's.
#[test]
fn an_event_of_the_desktop_window_is_of_no_program() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.starts();
    let hung = HungTell {
        trace: fixtures::TRACE,
        window: fixtures::window_of_class(1, "#32769"),
        process: ProcessKey::Run(fixtures::RUN),
        at: Time(0),
    };
    rig.heard_pumped(ListenerTell::Hung(hung)).nothing();
    let name = EventKind::HungWindow.entry().name;
    assert_eq!(rig.starts(), [format!("{name}, {name}, window 1 of plain")]);
}

/// An event another replaced while it waited has no start, and its
/// replacement one.
#[test]
fn a_replaced_event_never_starts() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.starts();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    rig.pass(crate::machinery::pump::PUMP_MAX_DELAY).nothing();
    let started = std::mem::take(&mut rig.started);
    let events: Vec<_> = started
        .iter()
        .filter(|each| each.event().is_some())
        .collect();
    assert_eq!(events.len(), 1, "{started:?}");
    assert_eq!(events[0].trace(), rig.told[1]);
    rig.decided();
}

/// A job that waits for an answer starts once, and one that pauses for what
/// waits is not started again after it.
#[test]
fn a_job_starts_once_through_its_waits_and_pauses() {
    let mut rig = Rig::with(&[APP]);
    rig.starts();
    let pumping = Job::new("pumping", |mut cx: Cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.say("resumed");
        Ok(())
    });
    assert_eq!(
        rig.step(Input::Probe(Job::new("asking", |cx| ask(cx, APP, 1)))),
        ["ask 40 Activate"]
    );
    rig.step(Input::Probe(pumping)).nothing();
    rig.step(Input::Probe(says("inside"))).nothing();
    assert_eq!(rig.starts(), ["asking, no event, nowhere"]);
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "say inside", "say resumed"]
    );
    assert_eq!(
        rig.starts(),
        ["pumping, no event, nowhere", "inside, no event, nowhere"]
    );
}

/// An entry that runs directly at its time starts as one that waited does.
#[test]
fn a_direct_entry_starts_ahead_of_the_waiting_ones() {
    let mut rig = Rig::new();
    let wait = Duration::from_millis(10);
    rig.does(move |cx| cx.run_ahead_after(wait, || says("direct")))
        .nothing();
    rig.starts();
    rig.now = crate::machinery::tickets::after(rig.now, wait);
    assert_eq!(
        rig.step(Input::Probe(says("waiting"))),
        ["say direct", "say waiting"]
    );
    assert_eq!(
        rig.starts(),
        ["direct, no event, nowhere", "waiting, no event, nowhere"]
    );
}

/// Each way a key is taken: a bound one's command after the cut of the
/// speech it cancels, an unbound one's `forget`, an emulation, whose own
/// gesture is unbound, and nothing
/// for one passed on or described but the cut, if it cancels.
#[test]
fn a_keys_entries_are_its_cut_and_its_command() {
    let chord = Chord::new(Vec::new(), 0x46, 0x21, false);
    let gesture = GestureId::parse("kb:control+f").expect("a gesture");
    let emulates = Machinery::Emulate(Emulated::new(gesture, chord));
    let cases = [
        (
            KeySpeech::Cancels,
            Resolved::Runs(says("command").into()),
            vec!["say command"],
            vec!["cut", "command"],
        ),
        (
            KeySpeech::Untouched,
            Resolved::Runs(says("command").into()),
            vec!["say command"],
            vec!["command"],
        ),
        (
            KeySpeech::Untouched,
            Resolved::Runs(emulates.into()),
            vec!["press Chord { modifiers: [], vk: 70, scan_code: 33, extended: false }"],
            vec!["emulate", "forget"],
        ),
        (
            KeySpeech::Untouched,
            Resolved::Refused(Refused::Unbound),
            vec![],
            vec!["forget"],
        ),
        (
            KeySpeech::Cancels,
            Resolved::Refused(Refused::Passes),
            vec![],
            vec!["cut"],
        ),
        (
            KeySpeech::Untouched,
            Resolved::Refused(Refused::Passes),
            vec![],
            vec![],
        ),
        (
            KeySpeech::Untouched,
            Resolved::Refused(Refused::Described),
            vec![],
            vec![],
        ),
    ];
    for (speech, resolved, did, jobs) in cases {
        let mut rig = Rig::new();
        rig.starts();
        let case = format!("{speech:?}, {resolved:?}");
        let press = Press::new(KeySeq::new(1), crate::Goes::NOT_NOW, rig.now, speech, false);
        assert_eq!(rig.step(Input::Pressed(press, resolved)), did, "{case}");
        let jobs: Vec<_> = jobs
            .iter()
            .map(|job| format!("{job}, no event, nowhere"))
            .collect();
        let traces: std::collections::BTreeSet<_> = rig
            .started
            .iter()
            .map(|started| started.trace().to_string())
            .collect();
        assert!(traces.len() <= 1, "{case}: {traces:?}");
        assert_eq!(rig.starts(), jobs, "{case}");
    }
}

/// A caret key's entry names the focus's window.
#[test]
fn a_caret_keys_entry_names_the_focuss_window() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.focus_app();
    rig.starts();
    let focus = rig.reducer.core().focus().node().expect("a focus");
    let job = editable_text::Job::of(&focus, TextUnit::Line, Pressed::fixture());
    let key = held(1, rig.now);
    let did = rig.step(Input::Pressed(key, Resolved::Runs(job.into())));
    assert_eq!(did, ["ask 40 Caret ReadText"]);
    assert_eq!(rig.starts(), ["caret, no event, window 1 of 40"]);
}

/// An outpost's end names the program it served, at its pipe's end and at
/// its exit; the listener's and an unassigned outpost's names none.
#[test]
fn a_peers_end_names_the_program_it_served() {
    let exit = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    // An unassigned outpost's replacement waits for nothing, so its exit
    // is its last entry.
    for (peer, place, closes, again, exits) in [
        (APP.peer(), "program 40", "close gone", "open 40", 2),
        (
            Peer::Listener,
            "nowhere",
            "close gone",
            "launch Listener",
            2,
        ),
        (
            Peer::UnassignedOutpost,
            "nowhere",
            "close unassigned",
            "launch Outpost",
            1,
        ),
    ] {
        let mut rig = if peer == Peer::UnassignedOutpost {
            Rig::pooled()
        } else {
            Rig::listening_with(&[APP])
        };
        let ends = match peer {
            Peer::UnassignedOutpost => super::pool::pooled(&rig)[0],
            Peer::Listener | Peer::Outpost(_) => rig.generation(peer),
        };
        rig.lingering.insert(ends);
        rig.starts();
        assert_eq!(rig.step(Input::PipeEnded(ends)), [closes]);
        let entry = format!("peers, no event, {place}");
        assert_eq!(rig.starts(), [entry.as_str()], "{peer:?} closed");
        let exited = rig.step(Input::Exited(ends, exit));
        let did = exited.and(rig.pass(Duration::ZERO));
        assert_eq!(did.lines.first().map(String::as_str), Some(again));
        assert_eq!(did, did.lines.clone());
        // Its exit, and the end of the wait before it is run again.
        assert_eq!(rig.starts(), vec![entry; exits], "{peer:?} exited");
        rig.decided();
        rig.ended();
    }
}

/// A program's start names it.
#[test]
fn a_programs_start_names_it() {
    let mut rig = Rig::listening_with(&[]);
    rig.starts();
    let key = ProcessKey::Unopenable(Pid::of::<50>());
    rig.tells(FromListener::Process(crate::tests::rig::named(key)))
        .nothing();
    assert_eq!(
        rig.starts(),
        ["applications, no event, program unopenable 50"]
    );
    assert_eq!(rig.decided(), ["unnamed 50"]);
}

/// A new outpost's reattach names the program it serves.
#[test]
fn a_reattach_names_its_program() {
    let mut rig = Rig::listening_with(&[APP]);
    let reattach = "reattach, no event, program 40".to_owned();
    assert!(rig.starts().contains(&reattach));
}

/// A focus drawn from a node in no window names no place; one in a window, and
/// the window alone, names it and what serves it.
#[test]
fn a_place_is_a_window_and_what_serves_it_or_nowhere() {
    let node = |window| {
        fixtures::held(
            verbatim_protocol::peer::PeerGeneration(fixtures::request(2)),
            window,
        )
    };
    let id = Id::mint(Keeper::Root, 1);
    let nowhere = node(ReaderNodeRef::Uia(ReaderRef::sent(id, None)));
    let windowed = node(fixtures::node(1, 1));
    assert_eq!(place_of_node(&nowhere), JobPlace::Nowhere);
    let place = JobPlace::Window {
        served_by: ServedBy::Process(ProcessKey::Run(fixtures::RUN)),
        window: WindowHandle::of::<1>(),
    };
    assert_eq!(place_of_node(&windowed), place);
    assert_eq!(place_of_window(&fixtures::window(1)), place);
}
