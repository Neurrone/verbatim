//! The policy over a tree held here: what it writes must load, and answer a
//! reader that looks where the policy says.

use std::collections::BTreeMap;

use verbatim_world::format::{ElementId, Hwnd, Line, Property, Value, WorldTime};
use verbatim_world::{Access, Condition, Refusal, Server, SimTime, Walk, Why, World};

use super::{Cause, Elements, Failure, Found, Tree};
use crate::testing::world;

/// A desktop of two windows: one with a list of three items and a status
/// bar that labels it, and another application's.
#[derive(Clone)]
struct Fake {
    /// Each element's parent and name, in order.
    tree: Vec<(&'static str, &'static str, &'static str)>,
    labelled: BTreeMap<&'static str, &'static str>,
    focus: &'static str,
    now: u64,
}

fn desktop() -> Fake {
    Fake {
        tree: vec![
            ("desktop", "", "Desktop"),
            ("folder", "desktop", "files"),
            ("other", "desktop", "Other"),
            ("list", "folder", "Items"),
            ("status", "folder", "3 items"),
            ("a", "list", "a.txt"),
            ("b", "list", "b.txt"),
            ("c", "list", "c.txt"),
            ("icon", "b", "icon"),
        ],
        labelled: BTreeMap::from([("b", "status")]),
        focus: "b",
        now: 100,
    }
}

impl Fake {
    fn found(&mut self, id: &str, children: bool) -> Found<&'static str> {
        self.now += 1;
        let place = self.tree.iter().position(|one| one.0 == id);
        let place = place.expect("an element");
        let (id, _, name) = self.tree[place];
        let both = |value: Value| Property {
            plain: value.clone(),
            ex: value,
            remote: None,
        };
        let label = self.labelled.get(id);
        let props = BTreeMap::from([
            ("Name".to_owned(), both(Value::Text(name.to_owned()))),
            ("IsControlElement".to_owned(), both(Value::Bool(true))),
            (
                "IsTextPatternAvailable".to_owned(),
                both(Value::Bool(false)),
            ),
            (
                "HelpText".to_owned(),
                Property {
                    plain: Value::Text(String::new()),
                    ex: Value::NotSupported,
                    remote: None,
                },
            ),
            (
                "LabeledBy".to_owned(),
                both(label.map_or(Value::Empty, |label| Value::Element(named(label)))),
            ),
        ]);
        let inside: Vec<_> = self.tree.iter().filter(|one| one.1 == id).collect();
        let inside: Vec<_> = inside.into_iter().map(|one| one.0).collect();
        Found {
            node: id,
            id: named(id),
            runtime_id: vec![i32::try_from(place).expect("a small tree")],
            props,
            named: label
                .map(|label| (named(label), *label))
                .into_iter()
                .collect(),
            ended: WorldTime(self.now),
            children: children.then(|| {
                let found = inside.into_iter().map(|child| self.found(child, false));
                found.collect()
            }),
        }
    }
}

fn named(id: &str) -> ElementId {
    ElementId(id.to_owned())
}

impl Tree for Fake {
    type Node = &'static str;

    fn read(
        &mut self,
        node: &&'static str,
        children: bool,
    ) -> Result<Found<&'static str>, Failure> {
        assert!(
            !children || *node != "desktop",
            "every application is asked"
        );
        if !self.tree.iter().any(|one| one.0 == *node) {
            return Err(Failure::Gone(WorldTime(self.now)));
        }
        Ok(self.found(node, children))
    }

    fn parent(&mut self, node: &&'static str) -> Result<Found<&'static str>, Failure> {
        let parent = self.tree.iter().find(|one| one.0 == *node);
        let parent = parent.map(|one| one.1).filter(|parent| !parent.is_empty());
        Ok(self.found(parent.ok_or(Failure::Failed)?, false))
    }

    fn focused(&mut self) -> Result<Found<&'static str>, Failure> {
        Ok(self.found(self.focus, true))
    }

    fn of_window(&mut self, _: Hwnd) -> Result<Found<&'static str>, Failure> {
        Ok(self.found("folder", true))
    }
}

fn cause(t: u64, senders: &[&'static str]) -> Cause<&'static str> {
    Cause {
        first: WorldTime(t),
        last: WorldTime(t),
        senders: senders.iter().map(|id| (named(id), *id)).collect(),
        windows: Vec::new(),
    }
}

#[test]
fn a_reader_of_what_the_policy_covers_meets_no_miss() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let (lines, focus) = elements.read(&mut fake, &cause(50, &["b"]));
    assert_eq!(focus, Some("b"));
    let mut server = Server::new(world(elements.defaults(), &lines));
    let now = SimTime(50);
    assert_eq!(server.focused(now), Ok(named("b")));
    let mut walk = |from: &str, to| server.walk(now, named(from), to, Condition::Control);
    assert_eq!(walk("b", Walk::Next), Ok(Some(named("c"))));
    assert_eq!(walk("b", Walk::Previous), Ok(Some(named("a"))));
    assert_eq!(walk("b", Walk::FirstChild), Ok(Some(named("icon"))));
    assert_eq!(walk("b", Walk::Parent), Ok(Some(named("list"))));
    assert_eq!(walk("list", Walk::Parent), Ok(Some(named("folder"))));
    assert_eq!(walk("folder", Walk::Parent), Ok(Some(named("desktop"))));
    assert_eq!(walk("desktop", Walk::Parent), Ok(None));
    let mut read = |id: &str, name: &str, access| {
        let name = name.to_owned();
        server.property(now, named(id), name, access)
    };
    // What labels the focus is not among its ancestors or siblings.
    let label = read("b", "LabeledBy", Access::Plain);
    assert_eq!(label, Ok(Value::Element(named("status"))));
    let name = read("status", "Name", Access::Plain);
    assert_eq!(name, Ok(Value::Text("3 items".to_owned())));
    let help = read("c", "HelpText", Access::IgnoreDefault);
    assert_eq!(help, Ok(Value::NotSupported));
    assert_eq!(
        server.pattern(now, named("a"), "Text".to_owned()),
        Ok(false)
    );
    assert_eq!(server.misses(), []);
    // A walk further than the policy is one.
    let beyond = server.walk(now, named("folder"), Walk::Next, Condition::Control);
    assert_eq!(beyond, Err(Refusal::Miss(Why::ListIncomplete)));
}

#[test]
fn only_what_changed_is_written_again() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    elements.read(&mut fake, &cause(50, &["b"]));
    let (lines, _) = elements.read(&mut fake, &cause(200, &["b"]));
    assert!(lines.is_empty(), "{lines:?}");
    fake.tree[7].2 = "d.txt";
    let (lines, _) = elements.read(&mut fake, &cause(300, &["b"]));
    let [Line::Element(item)] = lines.as_slice() else {
        panic!("{lines:?}");
    };
    assert_eq!((&item.id, item.t0), (&named("c"), WorldTime(300)));
}

#[test]
fn an_ancestor_that_changed_keeps_its_children() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let (mut lines, _) = elements.read(&mut fake, &cause(50, &["list"]));
    fake.tree[1].2 = "renamed";
    lines.extend(elements.read(&mut fake, &cause(300, &["b"])).0);
    let mut server = Server::new(world(elements.defaults(), &lines));
    let now = SimTime(300);
    let name = server.property(now, named("folder"), "Name".to_owned(), Access::Plain);
    assert_eq!(name, Ok(Value::Text("renamed".to_owned())));
    let first = server.walk(now, named("folder"), Walk::FirstChild, Condition::All);
    assert_eq!(first, Ok(Some(named("list"))));
}

#[test]
fn a_sender_that_went_is_written_once_as_gone() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let (mut lines, _) = elements.read(&mut fake, &cause(50, &["c"]));
    fake.tree.remove(7);
    let at = fake.now;
    let (gone, _) = elements.read(&mut fake, &cause(at, &["c"]));
    lines.extend(gone);
    let (again, _) = elements.read(&mut fake, &cause(at + 100, &["c"]));
    assert!(again.is_empty(), "{again:?}");
    let mut server = Server::new(world(elements.defaults(), &lines));
    let runtime_id = server.runtime_id(SimTime(at), named("c"));
    assert_eq!(runtime_id, Err(Refusal::Gone));
    let next = server.walk(SimTime(at), named("b"), Walk::Next, Condition::All);
    assert_eq!(next, Ok(None));
}

#[test]
fn an_ancestor_chain_that_never_ends_is_left() {
    let mut fake = desktop();
    // The list's parent is its own item.
    fake.tree[3].1 = "b";
    let mut elements = Elements::new(&fake.found("desktop", false));
    let (lines, _) = elements.read(&mut fake, &cause(50, &["b"]));
    let _: World = world(elements.defaults(), &lines);
}
