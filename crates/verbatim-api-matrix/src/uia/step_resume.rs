//! `step Resume` through UI Automation: a walk down goes on from where it paused.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::walk::Budget;
use verbatim_reader_rules::run::Run;

use crate::common::{
    Api, Child, Job, MockApp, Outcome, Reader, Way, batch, below, hung_after, paused, reached,
    read, walked,
};

/// The ways this API has down.
const WAYS: &[Way] = &[Way::Children, Way::Walker];

/// A walk read a node at a time gives what it gives read at once.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    for &way in WAYS {
        let app = MockApp::start_tree(Api::Uia);
        let mut reader = Reader::new();
        let (start, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
        let mut whole = reader.keep(vec![below(&start, way, Budget::MAX)]);
        let mut part = reader.keep(vec![below(&start, way, Budget::of::<1>())]);
        let (mut nodes, mut end) = walked(&part[0]);
        let mut parts = 1;
        while let Some(resume) = paused(&part[0], Budget::of::<1>()) {
            assert_eq!(end, "Budget", "{way:?}");
            let next = reader.keep(vec![resume]);
            kept.append(&mut part);
            part = next;
            let (more, then) = walked(&part[0]);
            nodes.extend(more);
            end = then;
            parts += 1;
        }
        let at_once = walked(&whole[0]);
        assert!(parts >= at_once.0.len(), "{way:?}: {parts} parts");
        assert_eq!((nodes, end), at_once, "{way:?}");
        reader.release_all(&mut [&mut kept, &mut whole, &mut part]);
    }
}

/// A walk paused at a node that has gone since has nothing below it, and
/// goes on.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    for &way in WAYS {
        let mut app = MockApp::start_tree(Api::Uia);
        let mut reader = Reader::new();
        let (start, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
        let mut first = reader.keep(vec![below(&start, way, Budget::of::<2>())]);
        app.apply("disconnect box");
        let resume = paused(&first[0], Budget::MAX).expect("a pause");
        let mut rest = reader.keep(vec![resume]);
        assert_eq!(walked(&rest[0]), (Vec::new(), "Done".to_owned()), "{way:?}");
        reader.release_all(&mut [&mut kept, &mut first, &mut rest]);
    }
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start_tree(Api::Uia);
    let (held, outcome) = hung_after(&mut app, Child::Notes, |run, start| {
        let first = batch(vec![below(&start, Way::Children, Budget::of::<2>())]);
        let Outcome::Ran(first) = run(Job::Steps(Run::new(
            request(1),
            None,
            first,
            verbatim_protocol::peer::fixtures::TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        ))) else {
            panic!("the first part did not run");
        };
        let resume = paused(&first.finish()[0], Budget::MAX).expect("a pause");
        let reads = (0..8).map(|_| read(start.clone(), &[PropertyId::Name]));
        std::iter::once(resume).chain(reads).collect()
    });
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
