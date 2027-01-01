//! The table, apart from the records that hold its entries: how long an entry and a
//! node are kept, which control an event's ids are of, and what a restore refuses.

use serde::{Deserialize, Serialize};
use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::fixtures::{self, request};
use verbatim_protocol::peer::{HeldObjects, Identity, IntoCore, NodeApi, NodeRef, PeerGeneration};

use super::{HeldControl, HeldRead, TrackedControls};
use crate::machinery::control::{ControlRef, Lasting};
use crate::machinery::focus::fixture_control;
use crate::machinery::saved::{restore_changed, round_trip};
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// The MSAA object of child `child` in window 1, of which nothing more was read.
fn named(child: i32) -> ControlRef<()> {
    let ids = ids(child);
    let window = Lasting::read_in(fixtures::window(1));
    ControlRef::new(Some(Identity::object(ids)), window, ())
}

fn ids(child: i32) -> MsaaIds {
    MsaaIds {
        window: fixtures::window(1).handle,
        object: -4,
        child,
    }
}

/// A control read whole, entered with `node`.
fn read(table: &mut TrackedControls, node: Option<NodeRef>) -> HeldRead {
    let of = (NodeApi::Window, fixtures::window(1));
    let control = fixture_control(of, crate::tests::OWN, &Generation::none());
    table.enter(control, node)
}

/// An entry and its event ids go with its last holder, however deep that one is in
/// another record.
#[test]
fn an_entry_goes_with_its_last_holder() {
    struct Nested {
        at: Option<Box<[HeldControl; 1]>>,
    }
    let mut table = TrackedControls::default();
    let held = table.enter_named(named(3));
    let mut nested = Nested {
        at: Some(Box::new([held.shared()])),
    };
    drop(held);
    table.sweep();
    let number = nested.at.as_ref().map(|at| at[0].number());
    assert_eq!(table.made_with(ids(3).event_ids()), number);
    assert_eq!(table.len(), 1);
    nested.at = None;
    table.sweep();
    assert_eq!(table.len(), 0);
    assert_eq!(table.made_with(ids(3).event_ids()), None);
}

/// Event ids name the newest control made with them, and none once it goes, though an
/// older one is held: NVDA's `liveNVDAObjectTable`, whose values are weak
/// (`IAccessibleHandler/__init__.py` 73, `NVDAObjects/IAccessible/__init__.py` 861).
#[test]
fn event_ids_name_the_newest_control_made_with_them() {
    let mut table = TrackedControls::default();
    let _older = table.enter_named(named(3));
    let newer = table.enter_named(named(3));
    assert_eq!(table.made_with(ids(3).event_ids()), Some(newer.number()));
    drop(newer);
    table.sweep();
    assert_eq!(table.len(), 1);
    assert_eq!(table.made_with(ids(3).event_ids()), None);
}

/// The end of a reader's run takes each node that it gave, from whatever holds the
/// control, and leaves another run's: what was read and said of each stays.
#[test]
fn a_runs_end_takes_its_nodes_and_leaves_what_was_read() {
    let of = |run| PeerGeneration(request(run));
    let node = |run| fixtures::node(9, 1).into_core(&mut HeldObjects::of(of(run)).holding(None));
    let mut table = TrackedControls::default();
    let ended = [
        read(&mut table, Some(node(4))),
        read(&mut table, Some(node(4))),
    ];
    let other = read(&mut table, Some(node(5)));
    let none = read(&mut table, None);
    let shown = |table: &TrackedControls, held| {
        let read = table.read(held);
        format!("{:?} {:?}", read.control(), read.reported())
    };
    let before = ended.each_ref().map(|held| shown(&table, held));
    let stripped = table.reader_ended(of(4));
    assert_eq!(stripped, ended.iter().map(HeldRead::number).collect());
    assert_eq!(ended.each_ref().map(|held| shown(&table, held)), before);
    let has_node = |held| table.read(held).node().is_some();
    assert!(!ended.iter().any(has_node));
    assert!(has_node(&other) && !has_node(&none));
}

/// A table with two holders, saved after the one and before the other.
#[derive(Serialize, Deserialize)]
struct Records {
    #[serde(with = "crate::machinery::saved::held")]
    first: HeldRead,
    #[serde(with = "crate::machinery::saved::held")]
    table: TrackedControls,
    #[serde(with = "crate::machinery::saved::held")]
    last: Option<HeldControl>,
}

impl Records {
    fn new() -> Self {
        let mut table = TrackedControls::default();
        let first = read(&mut table, None);
        let last = Some(table.enter_named(named(3)));
        Self { first, table, last }
    }
}

/// Each holder restored counts on its entry, whichever of them was met first.
#[test]
fn holders_and_their_entries_meet_again_after_a_restore() {
    let mut restored = round_trip(&Records::new());
    restored.table.sweep();
    assert_eq!(restored.table.len(), 2);
    restored.last = None;
    restored.table.sweep();
    assert_eq!(restored.table.len(), 1);
    assert!(restored.table.read(&restored.first).node().is_none());
}

/// A dump whose table has not what a record holds is refused: no entry, one that was not
/// read whole, or a number that would be given again.
#[test]
fn a_dump_with_no_entry_for_a_holder_is_refused() {
    let records = Records::new();
    let restored = |from: &str, to: &str| {
        let restored = restore_changed(&records, |saved| {
            assert!(saved.contains(from), "{from}: {saved}");
            saved.replacen(from, to, 1)
        });
        restored.map(|_: Records| ()).map_err(|why| why.to_string())
    };
    let says = |restored: Result<(), String>, why: &str| {
        let said = restored.expect_err(why);
        assert!(said.contains(why), "{said}");
    };
    assert_eq!(restored("\"first\":1", "\"first\":1"), Ok(()));
    says(
        restored("\"first\":1", "\"first\":9"),
        "the control 9 held has no entry",
    );
    says(
        restored("\"first\":1", "\"first\":2"),
        "the control 2 held was not read whole",
    );
    says(
        restored("\"next\":3", "\"next\":2"),
        "a control's number would be given again",
    );
}
