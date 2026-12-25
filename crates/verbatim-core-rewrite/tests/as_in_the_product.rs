//! Core built with the `sim` feature, as every other crate's tests and a
//! workspace's build of the replay have it, does what the product's Core
//! does. This crate's own unit tests cannot show it, since they build Core
//! as no other crate does.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::wildcard_enum_match_arm
)]

use std::num::NonZeroU32;

use verbatim_core_rewrite::{ChildKind, Effect, Input, Integrity, Reducer};
use verbatim_model::{Pid, ReaderSettings};
use verbatim_protocol::peer::{EventKind, FromListener, ProcessRun, Time, fixtures};

/// Core keeps no element of an event once the event's job has run, so it
/// releases the element at its reader then. The probe's record kept the last
/// two, and a replay in a build with the feature asked a reader for releases
/// at other places than its recording held (`verbatim_menu_exit`, 2026-12-22).
#[test]
fn an_events_element_is_let_go_of_once_its_job_has_run() {
    let own = ProcessRun {
        pid: Pid::of::<4>(),
        created: 1,
    };
    let level = Integrity::Level(0x2000);
    let mut core = Reducer::new(
        Time(0),
        (
            &ReaderSettings::default(),
            verbatim_model::synth::SpeechSettings::default(),
        ),
        own,
        NonZeroU32::MIN,
        level,
        None,
    );
    let launched = core.step(Input::Time, Time(0));
    let ticket = launched.into_iter().find_map(|effect| {
        if let Effect::Launch(ticket, ChildKind::Listener) = effect {
            Some(ticket)
        } else {
            None
        }
    });
    let ticket = ticket.expect("Core launches its listener at its start");
    let listener = ticket.generation();
    let _ = core.step(
        Input::Launched(ticket.launched(|_| {}), Pid::of::<8>()),
        Time(1),
    );
    let tell = fixtures::tell(EventKind::UiaElementSelected, 7);
    let _ = core.step(
        Input::Listener(listener, FromListener::Event(Box::new(tell))),
        Time(2),
    );
    assert!(core.quiet().is_err(), "the event waits for its pump");
    let _ = core.step(Input::Time, Time(1_000_000));
    assert_eq!(objects(&core), Vec::<serde_json::Value>::new());
}

/// The objects of its readers' that `core` holds, as its saved form lists
/// them.
fn objects(core: &Reducer) -> Vec<serde_json::Value> {
    let quiet = core.quiet().expect("Core is quiet");
    let saved = core.core().save(quiet).expect("it saves");
    let mut saved: serde_json::Value = serde_json::from_str(saved.as_str()).expect("JSON");
    serde_json::from_value(saved["objects"].take()).expect("a list")
}
