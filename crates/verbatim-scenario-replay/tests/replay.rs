//! Verbatim replayed over recordings of real programs.

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, channel};

use verbatim_core_rewrite::probe::Happened;
use verbatim_core_rewrite::{Clipboard, Cx, probe};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Filters, Subject};
use verbatim_model::peer::{NoAnswer, property_set, props, step};
use verbatim_model::request::NodeWindow;
use verbatim_scenario_replay::Replay;
use verbatim_world::format::ElementId;
use verbatim_world::{Deed, Due, SimTime, What};

macro_rules! recording {
    ($file:literal) => {
        include_str!(concat!(
            "../../verbatim-core-rewrite/src/features/",
            $file,
            ".jsonl"
        ))
    };
}

const SWITCHING: &str = recording!("focus/scenarios/switching_windows/world-1");
const SWITCHING_AGAIN: &str = recording!("focus/scenarios/switching_windows/world-2");
const CARET: &str = recording!("editable_text/scenarios/notepad_caret/world-1");
const CARET_AGAIN: &str = recording!("editable_text/scenarios/notepad_caret/world-2");

property_set! {
    /// What a test reads of the focus.
    struct Named, NamedFields { name: props::Name }
}

fn replay(world: &str) -> Replay {
    Replay::new(world).expect("the recording loads")
}

/// Replays up to a time.
fn until(replay: &mut Replay, at: u64) {
    while replay.release().is_some_and(|due| due.at.0 < at) {}
}

/// Has Core ask, at `at`, which element has the focus, of the reader of the
/// program that had it last. Gives the element's name.
fn ask_focus(replay: &mut Replay, at: u64) -> Receiver<Result<Option<String>, NoAnswer>> {
    let (tell, told) = channel();
    let job = probe::Job::new("asks", move |mut cx: Cx| async move {
        let window: Option<NodeWindow> = cx.read(|core| {
            let (element, _) = core.features.probe.elements().last()?;
            element.object()?.window()
        });
        let window = window.expect("Core was told of a focus");
        let read = step::Read::<Named>::of(Subject::Focus);
        let read = cx.ask(&window, read).await;
        let name = read.map(|read| read.name().cloned());
        tell.send(name).expect("the test waits for it");
        Ok(())
    });
    replay.probe(SimTime(at), job);
    told
}

/// Goes on, passing each key to the program as it comes.
fn release(replay: &mut Replay) -> Option<Due> {
    let due = replay.release()?;
    if let What::Key(key) = &due.what {
        let deed = Deed::Pass {
            vk: key.vk,
            extended: key.flags & 1 != 0,
            released: key.flags & 0x80 != 0,
        };
        let done = replay.server.borrow_mut().did(due.at, deed);
        done.expect("the recording has the key");
    }
    Some(due)
}

/// What Core was told of.
fn told(replay: &Replay) -> Vec<Happened> {
    let core = replay.driver().core();
    core.features.probe.told().to_vec()
}

fn setup_replays(world: &str) {
    let mut replay = replay(world);
    while let Some(due) = replay.release()
        && !matches!(due.what, What::Step(_))
    {}
    println!("{:?}", replay.misses());
    assert!(!told(&replay).is_empty(), "Core was told of no focus");
}

#[test]
fn the_setup_of_switching_windows_replays() {
    setup_replays(SWITCHING);
    setup_replays(SWITCHING_AGAIN);
}

#[test]
fn the_setup_of_notepad_caret_replays() {
    setup_replays(CARET);
    setup_replays(CARET_AGAIN);
}

/// Replays to the end, and checks that no step missed anything.
fn every_step_replays(replay: &mut Replay) {
    let mut ended = Vec::new();
    while let Some(due) = release(replay) {
        if let What::End(end) = due.what {
            ended.push(end.n);
        }
    }
    assert_eq!(ended, [1, 2, 3]);
    let mut misses = replay.misses();
    misses.retain(|miss| miss.step.is_some());
    assert_eq!(misses, []);
}

#[test]
fn every_step_of_switching_windows_replays() {
    every_step_replays(&mut replay(SWITCHING));
    every_step_replays(&mut replay(SWITCHING_AGAIN));
}

/// Core hears of the kinds it asks for, from `WinEvent`s too.
#[test]
fn what_a_focus_is_told_by_replays() {
    let wanted = [EventKind::MsaaFocus, EventKind::Foreground];
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        let asks = probe::Job::new("asks", move |mut cx: Cx| async move {
            let others = [
                EventKind::ShellForeground,
                EventKind::MenuStart,
                EventKind::MenuEnd,
                EventKind::PopupStart,
                EventKind::PopupEnd,
                EventKind::SwitchEnd,
                EventKind::Show,
                EventKind::Destroy,
                EventKind::UiaFocus,
                EventKind::UiaMenuOpened,
            ];
            cx.change(move |core| {
                core.features.probe.set_filters(Filters {
                    kinds: wanted.into_iter().chain(others).collect(),
                    ignored: BTreeSet::new(),
                });
            });
            Ok(())
        });
        replay.probe(SimTime(0), asks);
        every_step_replays(&mut replay);
        let told = told(&replay);
        for kind in wanted {
            assert!(told.contains(&Happened::new(kind, None)), "{kind:?}");
        }
    }
}

/// The element has a newer read, which does not count until the next key is
/// passed.
#[test]
fn an_events_sender_always_has_its_runtime_id() {
    const SELECTED: u64 = 79_117_855;
    let mut replay = replay(SWITCHING);
    while release(&mut replay).is_some_and(|due| due.at.0 < SELECTED) {}
    let sender = ElementId("7416.563885056.0".to_owned());
    let id = replay
        .server
        .borrow_mut()
        .runtime_id(SimTime(SELECTED), sender);
    assert_eq!(id, Ok(vec![7416, 563_885_056, 0]));
}

/// When the trace has a line with `what`.
fn when(replay: &Replay, what: &str) -> u64 {
    let mut lines = replay.trace.iter();
    let line = lines.find(|line| line.contains(what)).expect("it happened");
    let (at, _) = line.split_once(' ').expect("a time");
    at.parse().expect("a time")
}

#[test]
fn an_answer_comes_5_ms_after_its_request() {
    const ASKED: u64 = 20_000_000;
    let mut replay = replay(SWITCHING);
    let told = ask_focus(&mut replay, ASKED);
    until(&mut replay, 25_000_000);
    assert_eq!(told.recv(), Ok(Ok(Some("Text editor".to_owned()))));
    assert_eq!(when(&replay, "subject: Focus"), ASKED);
    assert_eq!(when(&replay, "Done(Read("), ASKED + 5_000);
}

/// The focus goes from Notepad to a folder's window 3 ms after the question.
#[test]
fn calls_are_made_as_they_are_asked_for() {
    const MOVED: u64 = 31_944_348;
    let mut replay = replay(SWITCHING);
    let told = ask_focus(&mut replay, MOVED - 3_000);
    let later = ask_focus(&mut replay, MOVED + 3_000);
    until(&mut replay, 33_000_000);
    assert_eq!(told.recv(), Ok(Ok(Some("Text editor".to_owned()))));
    assert_ne!(later.recv(), Ok(Ok(Some("Text editor".to_owned()))));
}

#[test]
#[should_panic(expected = "stopped at 20000000 in setup: ReadClipboard")]
fn what_is_not_supported_stops_the_run_by_name() {
    let mut replay = replay(SWITCHING);
    let job = probe::Job::new("reads the clipboard", |mut cx: Cx| async move {
        cx.blocking(Clipboard::read()).await?;
        Ok(())
    });
    replay.probe(SimTime(20_000_000), job);
    until(&mut replay, 25_000_000);
}
