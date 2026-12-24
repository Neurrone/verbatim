//! `event UiaTextSelectionChanged`: UI Automation's text selection change,
//! heard by a follow of the element whose text it is.

use std::sync::{Arc, mpsc};

use verbatim_live::reader::platform::Element;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{EventKind, RequestNumber};
use verbatim_reader_rules_rewrite::registration::FollowHeard;

use crate::common::{
    Api, Child, FOLLOW, MockApp, Reader, WAIT, follow, follow_as, node_of, reached,
};

/// A second follow's number.
const OTHER: u64 = FOLLOW + 1;

/// A reader whose follows' events come to the receiver.
fn reader() -> (Reader, mpsc::Receiver<FollowHeard<Element>>) {
    let (sent, heard) = mpsc::channel();
    let reader = Reader::delivering(Arc::new(move |delivered| {
        // The test may have stopped waiting; a later event goes nowhere.
        let _ = sent.send(delivered);
    }));
    (reader, heard)
}

/// The next event's follow and kind.
fn next(heard: &mpsc::Receiver<FollowHeard<Element>>) -> (RequestNumber, EventKind) {
    let heard = heard.recv_timeout(WAIT).expect("an event arrives");
    (heard.number, heard.heard.about.kind())
}

/// A caret's move reaches the follow of its text. Once the follow has ended,
/// the next move reaches no one: the first event to come after it is the
/// later name change of a node followed since.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start(Api::Uia);
    let (mut reader, heard) = reader();
    let (notes, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (level, mut kept_too) = reached(&app, Child::Level, |steps| reader.keep(steps));
    let (notes, _) = node_of(&mut |steps| reader.keep(steps), &notes);
    let (level, _) = node_of(&mut |steps| reader.keep(steps), &level);
    let opened = reader.run(follow(&notes));
    assert_eq!(reader.register(opened).made, Ok(()));
    app.apply("select notes 3");
    let selection = EventKind::UiaTextSelectionChanged;
    assert_eq!(next(&heard), (request(FOLLOW), selection));

    reader.unregister(request(FOLLOW));
    // The registration thread takes what it is asked in order, so its answer
    // comes after the follow's end.
    let opened = reader.run(follow_as(&level, OTHER));
    assert_eq!(reader.register(opened).made, Ok(()));
    app.apply("select notes 7");
    app.apply("set-name level Renamed");
    let property = EventKind::UiaPropertyChanged;
    assert_eq!(next(&heard), (request(OTHER), property));

    reader.unregister(request(OTHER));
    reader.release_all(&mut [&mut kept, &mut kept_too]);
}

/// The caret's moves and the name changes between them are heard in the order
/// the application raised them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start(Api::Uia);
    let (mut reader, heard) = reader();
    let (notes, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (notes, _) = node_of(&mut |steps| reader.keep(steps), &notes);
    let opened = reader.run(follow(&notes));
    assert_eq!(reader.register(opened).made, Ok(()));
    for command in [
        "select notes 3",
        "set-name notes One",
        "select notes 3 7",
        "set-name notes Two",
    ] {
        app.apply(command);
    }
    let selection = EventKind::UiaTextSelectionChanged;
    let property = EventKind::UiaPropertyChanged;
    let kinds: Vec<EventKind> = (0..4).map(|_| next(&heard).1).collect();
    assert_eq!(kinds, [selection, property, selection, property]);
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
}
