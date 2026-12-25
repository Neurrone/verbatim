//! `event UiaPropertyChanged`: UI Automation's change of a property, heard by a
//! follow of the element whose property it is.

use std::sync::{Arc, mpsc};

use verbatim_live::reader::platform::Element;
use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{Changed, StateBy, UiaEvent};
use verbatim_reader_rules_rewrite::event::{FOLLOWED, Said};
use verbatim_reader_rules_rewrite::registration::FollowHeard;

use crate::common::{
    Child, FOLLOW, MockApp, Reader, WAIT, follow_as, node_of, property, reached, text,
};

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
    fn next(&self) -> Changed {
        let heard = self.heard.recv_timeout(WAIT).expect("a change arrives");
        let Said::Uia(UiaEvent::PropertyChanged(changed)) = heard.heard.about.said else {
            panic!("not a change: {:?}", heard.heard.about.said);
        };
        changed
    }

    fn end(mut self) {
        for number in (FOLLOW..).take(self.kept.len()) {
            self.reader.unregister(request(number));
        }
        let mut kept: Vec<_> = self.kept.iter_mut().collect();
        self.reader.release_all(&mut kept);
    }
}

/// Each followed property's change tells the property that changed, whether the
/// event brings no value, as a program may, or another than the control's: a
/// range value's the value, and the toggle, enabled and expanded properties' the
/// states, by which of them. A read made as the change is heard, as Core makes
/// it, gives what the control says then: the text of a value where it has one,
/// else the rounded range.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_changes();
    let follows = Follows::of(&app);
    let milk = || Some(text("Milk"));
    let mut wrong = Vec::new();
    let states = Changed::States;
    for (node, number, other, expected, now) in [
        (
            "notes",
            30005,
            r#""Old""#,
            Changed::Name,
            Some(text("Notes")),
        ),
        ("notes", 30045, r#""Old""#, Changed::Value, milk()),
        ("level", 30047, "7.5", Changed::Value, Some(text("42"))),
        ("notes", 30047, "7.5", Changed::Value, milk()),
        ("bare", 30047, "7.5", Changed::Value, None),
        (
            "notes",
            30013,
            r#""Old""#,
            Changed::Description,
            Some(text("What to buy")),
        ),
        (
            "notes",
            30026,
            r#""Old""#,
            Changed::ItemStatus,
            Some(text("Saved")),
        ),
        // Its new value is of elements, which mockapp's line cannot name.
        ("notes", 30104, "", Changed::Suggestions, None),
        ("bare", 30086, "0", states(StateBy::ToggleState), None),
        ("bare", 30010, "false", states(StateBy::IsEnabled), None),
        ("bare", 30070, "1", states(StateBy::ExpandState), None),
    ] {
        let child = match node {
            "notes" => Child::Notes,
            "level" => Child::Level,
            _ => Child::Bare,
        };
        for value in ["", other] {
            app.apply(format!("raise {node} {number} {value}").trim());
            let told = follows.next();
            if told != expected {
                wrong.push(format!(
                    "{number} with {value:?} told {told:?}, not {expected:?}"
                ));
            }
            if let Some(now) = &now {
                let read = property(&app, child, told.id());
                if read != *now {
                    wrong.push(format!(
                        "{number} with {value:?} read {read:?}, not {now:?}"
                    ));
                }
            }
        }
    }
    let states = property(&app, Child::Bare, PropertyId::States);
    let Some(PropertyValue::States(states)) = states else {
        panic!("no states: {states:?}");
    };
    assert!(states.contains(State::Checked), "{states:?}");
    assert!(!states.contains(State::Disabled), "{states:?}");
    assert_eq!(wrong, [""; 0]);
    assert_eq!(FOLLOWED.len(), 9, "each followed property is raised here");
    follows.end();
}

/// Changes of two properties of one element are heard in the order they were
/// made. A read made for the first finds what the control says by then, a name
/// it was given since.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_changes();
    let follows = Follows::of(&app);
    app.apply("set-name notes One");
    app.apply("raise notes 30045");
    assert_eq!(follows.next(), Changed::Name);
    assert_eq!(follows.next(), Changed::Value);
    app.apply("set-name notes Two");
    app.apply("set-name notes Three");
    assert_eq!(follows.next(), Changed::Name);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Name),
        text("Three")
    );
    follows.end();
}
