//! The thread a reader's registrations and stray releases are made on:
//! an element dropped on its way is released on
//! that thread, never the dropping one, and a follow's registration and its
//! removal are made there, in the order the root asked.

// Test code may panic, index, cast and compute freely.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::mpsc;
use verbatim_live::reader::worker::InTurn;
use verbatim_recording::recorder::{Carrier, carrier};

use verbatim_live::reader::events::{Hearing, Registering};
use verbatim_live::reader::platform::{Element, WinApis, end, worker};
use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::FromOutpost;
use verbatim_reader_rules_rewrite::platform::{
    CallbackApis as _, ReadsBy, Runs, UnopenedElement, Windows as _,
};
use verbatim_reader_rules_rewrite::registration::{Asked, FollowHeard, Following};
use verbatim_reader_rules_rewrite::run::FollowedElement;
use verbatim_reader_rules_rewrite::shell::Item;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Kind, Line, Origin};
use verbatim_recording::memory::Memory;
use verbatim_win32::threads::Mta;

/// A recorder of an outpost's log, in memory, kept for the test binary's
/// life, so that the test's threads read it.
fn memory() -> &'static Memory {
    let memory = Memory::start(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    Box::leak(Box::new(memory))
}

/// The lines written so far.
fn lines(memory: &Memory) -> Vec<Line> {
    memory
        .log()
        .expect("the log")
        .lines
        .into_iter()
        .map(|numbered| numbered.line)
        .collect()
}

/// A line's kind as its debug text, to find a typed call by its name.
fn names(line: &Line, call: &str) -> bool {
    matches!(&line.kind, Kind::Typed(_)) && format!("{:?}", line.kind).contains(call)
}

/// Waits until the thread that may block has run everything asked of it
/// before, which it runs in order.
fn blocked() {
    let (done, waited) = mpsc::channel();
    WinApis::blocking(Box::new(move || {
        let _ = done.send(());
    }));
    waited.recv().expect("the thread that may block ran it");
}

#[test]
fn an_element_dropped_on_its_way_is_released_off_the_dropping_thread() {
    let memory = memory();
    let recorder = memory.recorder;
    let (dropper, released) = std::thread::spawn(move || {
        let mta = Mta::join().expect("the apartment");
        let (lease, leased) = verbatim_live::Lease::new();
        let mut platform =
            worker(mta, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a client");
        let desktop = platform
            .desktop()
            .expect("a live read misses nothing")
            .expect("the desktop's window");
        let element = platform
            .window_element(desktop, &[])
            .expect("the desktop's element");
        let before = lines(memory);
        let dropper = before.last().expect("the element's answer").th;
        drop(UnopenedElement::of::<WinApis>(element));
        blocked();
        let after = lines(memory);
        end(platform).leave();
        drop(lease);
        let released: Vec<Origin> = after[before.len()..]
            .iter()
            .filter(|line| matches!(line.kind, Kind::Release(_)))
            .map(|line| line.th)
            .collect();
        (dropper, released)
    })
    .join()
    .expect("the dropping thread");
    assert_eq!(released.len(), 1, "the stray element's one release");
    assert_ne!(released[0], dropper, "released off the dropping thread");
}

#[test]
fn a_follows_registration_its_removal_and_a_stray_are_made_in_order_on_one_thread() {
    let memory = memory();
    let recorder = memory.recorder;
    let number = verbatim_protocol::peer::fixtures::request(1);
    let (root, answered, strayed) = std::thread::spawn(move || {
        let mta = Mta::join().expect("the apartment");
        let hearing = Hearing::<FollowHeard<Element>>::new(
            Arc::new(|_| {}),
            verbatim_protocol::peer::fixtures::TRACE.origin(),
            recorder,
        );
        let (answer, answers) = mpsc::channel();
        let registering =
            Registering::<FromOutpost>::start(&hearing, move |item, _: &InTurn<'_>| match item {
                Item::Answered(made) => {
                    let _ = answer.send(made);
                }
                other @ (Item::Completed(..)
                | Item::Panicked(_)
                | Item::Unstarted(..)
                | Item::RegistrationPanicked
                | Item::Delivered(_)
                | Item::RecordingBegun) => panic!("no registration item panics here: {other:?}"),
            })
            .expect("the registration thread");
        let (lease, leased) = verbatim_live::Lease::new();
        let mut platform = worker(
            Mta::join().expect("the apartment"),
            Runs::Outpost(ReadsBy::Calls),
            leased,
            recorder,
        )
        .expect("a client");
        let desktop = platform
            .desktop()
            .expect("a live read misses nothing")
            .expect("the desktop's window");
        let element = platform
            .window_element(desktop, &[])
            .expect("the desktop's element");
        let root = lines(memory).last().expect("the element's answer").th;
        let by = Carrier::<carrier::Start>::of(recorder);
        registering.ask(
            Asked::register(Following {
                number,
                elements: vec![FollowedElement {
                    element: UnopenedElement::of::<WinApis>(element),
                    window: desktop,
                }],
                group: FollowGroup::Base,
                trace: verbatim_protocol::peer::fixtures::TRACE,
            }),
            &by,
        );
        registering.ask(Asked::unregister(number), &by);
        let answered = answers.recv().expect("the registration's answer");
        // A stray, once the removal is made: its release follows it there.
        let stray = platform
            .window_element(desktop, &[])
            .expect("the desktop's element");
        blocked();
        let before = lines(memory).len();
        drop(UnopenedElement::of::<WinApis>(stray));
        blocked();
        let strayed: Vec<Origin> = lines(memory)[before..]
            .iter()
            .filter(|line| matches!(line.kind, Kind::Release(_)))
            .map(|line| line.th)
            .collect();
        registering.end();
        end(platform).leave();
        drop(lease);
        drop(hearing);
        mta.leave();
        (root, answered, strayed)
    })
    .join()
    .expect("the root's thread");
    assert_eq!(answered.number, number);
    assert!(answered.made.is_ok(), "{:?}", answered.made);
    let lines = lines(memory);
    let added = lines
        .iter()
        .position(|line| names(line, "UiaAddGroup"))
        .expect("the follow's group added");
    let removed = lines
        .iter()
        .position(|line| names(line, "UiaRemoveGroup"))
        .expect("the follow's group removed");
    assert!(added < removed, "added, then removed");
    assert_eq!(lines[added].th, lines[removed].th, "on one thread");
    assert_ne!(lines[added].th, root, "off the root's thread");
    assert_eq!(
        strayed,
        [lines[added].th],
        "the stray released on that thread"
    );
}
