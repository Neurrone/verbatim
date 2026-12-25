//! `event UiaPropertyChanged`: UI Automation's change of a property, heard by a
//! follow of the element whose property it is.

use std::sync::{Arc, mpsc};

use verbatim_live::reader::platform::Element;
use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{PropertyChange, UiaEvent};
use verbatim_reader_rules_rewrite::event::{FOLLOWED, Said};
use verbatim_reader_rules_rewrite::registration::FollowHeard;

use crate::common::{Child, FOLLOW, MockApp, Reader, WAIT, follow_as, node_of, reached, text};

/// Follows of each control of the fixture, and what they hear.
struct Follows {
    reader: Reader,
    heard: mpsc::Receiver<FollowHeard<Element>>,
    kept: Vec<Vec<StepOutcome>>,
}

impl Follows {
    fn of(app: &MockApp) -> Self {
        let (sent, heard) = mpsc::channel();
        let mut reader = Reader::delivering(Arc::new(move |delivered| {
            // The test may have stopped waiting; a later event goes nowhere.
            let _ = sent.send(delivered);
        }));
        let mut all = Vec::new();
        for (number, child) in (FOLLOW..).zip([Child::Notes, Child::Level, Child::Bare]) {
            let (node, kept) = reached(app, child, |steps| reader.keep(steps));
            all.push(kept);
            let (node, _) = node_of(&mut |steps| reader.keep(steps), &node);
            let opened = reader.run(follow_as(&node, number));
            assert_eq!(reader.register(opened).made, Ok(()));
        }
        Self {
            reader,
            heard,
            kept: all,
        }
    }

    /// The next change heard.
    fn next(&self) -> PropertyChange {
        let heard = self.heard.recv_timeout(WAIT).expect("a change arrives");
        let Said::Uia(UiaEvent::PropertyChanged(change)) = heard.heard.about.said else {
            panic!("not a change: {:?}", heard.heard.about.said);
        };
        change
    }

    fn end(mut self) {
        for number in (FOLLOW..).take(self.kept.len()) {
            self.reader.unregister(request(number));
        }
        let mut kept: Vec<_> = self.kept.iter_mut().collect();
        self.reader.release_all(&mut kept);
    }
}

/// The property a change tells, and its value.
fn told(change: &PropertyChange) -> (PropertyId, Option<PropertyValue>) {
    let value = change.value().clone().expect("a value that could be read");
    (change.changed().id(), value)
}

/// Each followed property's change is told with what its control says of the
/// property, whether the event brings none, as a program may, or another. A
/// range value's change tells the value, a text where the control has one and
/// else the rounded number, and none for a control with neither. What a control
/// controls is a call, which Core asks for.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_changes();
    let follows = Follows::of(&app);
    let milk = (PropertyId::Value, text("Milk"));
    let mut wrong = Vec::new();
    for (node, number, other, expected) in [
        (
            "notes",
            30005,
            r#""Old""#,
            (PropertyId::Name, text("Notes")),
        ),
        ("notes", 30045, r#""Old""#, milk.clone()),
        ("level", 30047, "7.5", (PropertyId::Value, text("42"))),
        ("notes", 30047, "7.5", milk),
        ("bare", 30047, "7.5", (PropertyId::Value, None)),
        (
            "notes",
            30013,
            r#""Old""#,
            (PropertyId::Description, text("What to buy")),
        ),
        (
            "notes",
            30026,
            r#""Old""#,
            (PropertyId::ItemStatus, text("Saved")),
        ),
        // Its new value is of elements, which mockapp's line cannot name.
        ("notes", 30104, "", (PropertyId::Suggestions, None)),
    ] {
        for value in ["", other] {
            app.apply(format!("raise {node} {number} {value}").trim());
            let told = told(&follows.next());
            if told != expected {
                wrong.push(format!(
                    "{number} with {value:?} told {told:?}, not {expected:?}"
                ));
            }
        }
    }
    // The states are told whichever of the three changed.
    for (number, other) in [(30086, "0"), (30010, "false"), (30070, "1")] {
        for value in ["", other] {
            app.apply(format!("raise bare {number} {value}").trim());
            let (property, value) = told(&follows.next());
            assert_eq!(property, PropertyId::States);
            let Some(PropertyValue::States(states)) = value else {
                panic!("no states: {value:?}");
            };
            assert!(states.contains(State::Checked), "{states:?}");
            assert!(!states.contains(State::Disabled), "{states:?}");
        }
    }
    assert_eq!(wrong, [""; 0]);
    assert_eq!(FOLLOWED.len(), 9, "each followed property is raised here");
    follows.end();
}

/// Changes made one after another are heard in the order they were made, each
/// with the value of its own time.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_changes();
    let follows = Follows::of(&app);
    for command in [
        "set-name notes One",
        "raise notes 30045",
        "set-name notes Two",
        "raise bare 30086",
    ] {
        app.apply(command);
    }
    let heard: Vec<_> = (0..3).map(|_| told(&follows.next())).collect();
    let name = |name| (PropertyId::Name, text(name));
    let value = (PropertyId::Value, text("Milk"));
    assert_eq!(heard, [name("One"), value, name("Two")]);
    assert_eq!(told(&follows.next()).0, PropertyId::States);
    follows.end();
}
