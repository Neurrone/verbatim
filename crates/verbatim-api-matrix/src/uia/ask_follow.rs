//! `ask Follow` through UI Automation: the follow of a node of mockapp's
//! fixture, its registration made by the follow's number on the
//! registration thread, as the shell asks for it, and what its callbacks
//! hand the root.

use std::sync::{Arc, mpsc};

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{EventKind, UiaEvent};
use verbatim_reader_rules_rewrite::event::Said;
use verbatim_reader_rules_rewrite::registration::FollowHeard;
use verbatim_reader_rules_rewrite::role::FollowRegistered;

use crate::common::{Api, Child, FOLLOW, MockApp, Reader, WAIT, follow, node_of, reached};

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
    let opened = reader.run(follow(&node));
    let registered = reader.register(opened);
    assert_eq!(
        registered,
        FollowRegistered {
            number: request(FOLLOW),
            made: Ok(())
        }
    );
    app.apply("set-name notes Renamed");
    let delivered = heard
        .recv_timeout(WAIT)
        .expect("the change reaches the root");
    let FollowHeard {
        number,
        window,
        heard,
    } = delivered;
    assert_eq!(number, request(FOLLOW));
    let Ok(Some(facts)) = window else {
        panic!("the node's window was not found: {window:?}");
    };
    assert_eq!(facts.window.handle, app.window());
    assert_eq!(heard.about.kind(), EventKind::UiaPropertyChanged);
    // mockapp raises the change with an empty new value, so the change
    // tells none.
    let Said::Uia(UiaEvent::PropertyChanged(change)) = &heard.about.said else {
        panic!("{:?}", heard.about.said);
    };
    assert_eq!(change.property().id(), PropertyId::Name);
    assert_eq!(change.value(), &Ok(None));
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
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
    let opened = reader.run(follow(&node));
    let registered = reader.register(opened);
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
    assert_eq!(
        registered,
        FollowRegistered {
            number: request(FOLLOW),
            made: Ok(())
        }
    );
}

/// The follow's registration is made on the registration thread, so the
/// thread that asked for it waits on no call: while mockapp holds the
/// registration's call it has no answer, and its one answer comes once the
/// call returns.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (node, _) = node_of(&mut |steps| reader.keep(steps), &subject);
    let opened = reader.run(follow(&node));
    app.hold();
    reader.registers(opened);
    let held = app.held();
    let unanswered = reader.answers().try_recv();
    app.release();
    let registered = reader
        .answers()
        .recv_timeout(WAIT)
        .expect("the registration answers");
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
    assert_eq!(held, "FragmentRoot");
    assert_eq!(unanswered, Err(mpsc::TryRecvError::Empty));
    assert_eq!(
        registered,
        FollowRegistered {
            number: request(FOLLOW),
            made: Ok(())
        }
    );
}
