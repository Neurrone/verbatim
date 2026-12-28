//! The rules' generations through Core: what a listener is told as it
//! starts, and the generation an event is judged by.

use std::collections::BTreeMap;

use verbatim_protocol::peer::{EventKind, FromListener, fixtures};
use verbatim_rule_types::RulesGeneration;

use super::saved::{restore_into, restoring};
use super::{APP, drain::win, rig::Rig};
use crate::machinery::links::Peer;

/// Begins a generation in Core, which no reload does yet.
fn begin(rig: &mut Rig) -> RulesGeneration {
    rig.read(|core| {
        let begun = core.rules.begin(BTreeMap::new());
        begun.expect("a generation").number()
    })
}

/// An event told as judged by the generation `rules`.
fn told(rules: RulesGeneration) -> FromListener {
    FromListener::Event {
        rules,
        tell: Box::new(fixtures::tell(EventKind::UiaElementSelected, 7)),
    }
}

/// How many events Core's test feature was told of.
fn events(rig: &mut Rig) -> usize {
    rig.read(|core| core.features.probe.told().len())
}

/// A listener launched in another's place is written the newest rules, which
/// the rig checks come ahead of its first `Ping`, and the older ones go with
/// the one before it.
#[test]
fn a_new_listener_is_told_the_newest_rules_first() {
    let mut rig = Rig::listening_with(&[]);
    let newest = begin(&mut rig);
    assert_eq!(newest.get(), 2);
    let first = rig.read(|core| core.rules.held(RulesGeneration::FIRST).is_some());
    assert!(first, "held while its listener runs");
    let old = rig.generation(Peer::Listener);
    assert_eq!(rig.step(crate::Input::PipeEnded(old)), ["close gone"]);
    assert_eq!(rig.pass(std::time::Duration::ZERO), ["launch Listener"]);
    let new = rig.generation(Peer::Listener);
    drop(rig.ready(Peer::Listener));
    assert_eq!(rig.rules.get(&new), Some(&newest));
    assert_eq!(rig.rules.get(&old), Some(&RulesGeneration::FIRST));
    let first = rig.read(|core| core.rules.held(RulesGeneration::FIRST).is_some());
    assert!(!first, "no listener is left that can name it");
    let ended = rig.decided();
    assert_eq!(
        ended,
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

/// An event names the rules it was judged by: one of an older generation Core
/// holds is taken, one of a generation there is not is malformed and dropped.
#[test]
fn an_event_of_rules_core_does_not_hold_is_dropped() {
    let mut rig = Rig::listening_with(&[]);
    let unknown: RulesGeneration = serde_json::from_str("2").expect("a generation");
    rig.tells(told(unknown)).nothing();
    let decided = rig.decided();
    assert_eq!(decided, ["malformed 2 Some(Generation)"]);
    rig.pass(crate::machinery::pump::PUMP_MAX_DELAY).nothing();
    assert_eq!(events(&mut rig), 0);
    assert_eq!(begin(&mut rig), unknown);
    for (taken, rules) in [RulesGeneration::FIRST, unknown].into_iter().enumerate() {
        drop(rig.tells(told(rules)));
        drop(rig.pass(crate::machinery::pump::PUMP_MAX_DELAY));
        assert_eq!(events(&mut rig), taken + 1);
    }
}

/// An event waiting unsorted is saved with the rules it was judged by, which
/// it shares with Core's record of them, each once.
#[test]
fn a_waiting_event_is_saved_with_the_rules_it_was_judged_by() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        begin(&mut rig);
        let client = super::drain::ids(9, -4, 0);
        rig.heard(win(EventKind::Foreground, client)).nothing();
        rig
    };
    let (kept, mut twin) = (make(), make());
    let holds = [
        r#""rules":[{"number":1,"modules":{}},{"number":2,"modules":{}}]"#,
        r#""rules":{"_not_send":null,"newest":2,"older":[1]}"#,
        r#""rules":1,"cause""#,
    ];
    restore_into(&kept, &mut twin, &holds, restoring());
}
