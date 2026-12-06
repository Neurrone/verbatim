//! `step Follow` through UI Automation: the follow of a node of mockapp's
//! fixture, its registration made by the follow's number on the
//! registering thread, and what its callbacks hand the root.

use std::sync::{Arc, mpsc};

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, StepOutcome};
use verbatim_model::peer::fixtures::request;
use verbatim_model::property::PropertyId;
use verbatim_model::tell::{Payload, TellWindow};
use verbatim_reader_rules_rewrite::worker::{Job, Outcome};
use verbatim_reader_windows::events::Delivered;

use crate::common::{
    Api, Child, FOLLOW, MockApp, Reader, WAIT, abandoned, follow, node_of, reached, register,
};

/// The follow's registration is made, and a change of the node's name
/// reaches the root as the follow's, with its window's facts;
/// it is closed by the follow's number.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Uia);
    let (sent, heard) = mpsc::channel();
    let mut reader = Reader::delivering(Arc::new(move |delivered| {
        // The test may have stopped waiting; a later event goes nowhere.
        let _ = sent.send(delivered);
    }));
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (node, _) = node_of(&mut |steps| reader.keep(steps), &subject);
    let (job, mut followed) = register(reader.run(follow(&node)));
    assert!(
        matches!(followed[..], [StepOutcome::Done(Done::Follow(()))]),
        "{followed:?}"
    );
    let registered = reader.run(job);
    assert!(
        matches!(&registered, Outcome::Registered(number, Ok(())) if *number == request(FOLLOW)),
        "{registered:?}"
    );
    app.apply("set-name notes Renamed");
    let delivered = heard
        .recv_timeout(WAIT)
        .expect("the change reaches the root");
    let Delivered::Element(number, window, heard) = delivered else {
        panic!("not the follow's event: {delivered:?}");
    };
    assert_eq!(number, request(FOLLOW));
    let TellWindow::Found(facts) = window else {
        panic!("the node's window was not found: {window:?}");
    };
    assert_eq!(facts.window.handle, app.window());
    assert_eq!(heard.about.kind, EventKind::UiaPropertyChanged);
    // mockapp raises the change with an empty new value, so the change
    // tells none.
    assert_eq!(
        heard.about.payload,
        Payload::PropertyChanged {
            property: PropertyId::Name,
            value: None,
        }
    );
    let closed = reader.run(Job::Unregister(request(FOLLOW)));
    assert!(matches!(closed, Outcome::Done), "{closed:?}");
    reader.release_all(&mut [&mut followed, &mut kept]);
}

/// A node gone where it stands is followed with no call into its
/// application, and UI Automation registers on it as on any other.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (node, _) = node_of(&mut |steps| reader.keep(steps), &subject);
    app.apply("disconnect notes");
    let (job, mut followed) = register(reader.run(follow(&node)));
    assert!(
        matches!(followed[..], [StepOutcome::Done(Done::Follow(()))]),
        "{followed:?}"
    );
    let registered = reader.run(job);
    reader.run(Job::Unregister(request(FOLLOW)));
    reader.release_all(&mut [&mut followed, &mut kept]);
    assert!(
        matches!(registered, Outcome::Registered(_, Ok(()))),
        "{registered:?}"
    );
}

/// The follow's registration is made on the registering thread, which no
/// lease gates: a worker abandoned while the application holds the
/// registration's call answers that it was made once the call returns.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = abandoned(&mut app, Child::Notes, |run, subject| {
        let (node, _) = node_of(&mut |_| unreachable!("a node is reached"), &subject);
        let (job, followed) = register(run(follow(&node)));
        assert!(
            matches!(followed[..], [StepOutcome::Done(Done::Follow(()))]),
            "{followed:?}"
        );
        job
    });
    verbatim_uia::Registration::close_key(request(FOLLOW).0.get());
    assert_eq!(held, "FragmentRoot");
    assert!(
        matches!(outcome, Outcome::Registered(_, Ok(()))),
        "{outcome:?}"
    );
}
