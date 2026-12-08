//! The policy over a tree held here: what it writes must load, and answer a
//! reader that looks where the policy says.

use std::collections::BTreeMap;

use verbatim_world::format::{ElementId, Hwnd, Line, Property, Value, WorldTime};
use verbatim_world::{Access, Condition, Refusal, Server, SimTime, Walk, Why, World};

use super::{Cause, Elements, Failure, Found, Tree};
use crate::names;
use crate::testing::{Time, world};
use crate::text::tests as text;

/// A desktop of two windows: one with a list of three items and a status
/// bar that labels it, and another application's.
#[derive(Clone)]
pub(crate) struct Fake {
    /// Each element's parent and name, in order.
    pub tree: Vec<(&'static str, &'static str, &'static str)>,
    labelled: BTreeMap<&'static str, &'static str>,
    /// Which elements have the runtime id of one that went.
    reused: BTreeMap<&'static str, &'static str>,
    /// What each element with text says.
    pub texts: BTreeMap<&'static str, text::Fake>,
    pub focus: &'static str,
    /// The element of every window.
    pub window: &'static str,
    pub time: Time,
    /// The elements whose events were asked for as the focus's, in order.
    pub followed: Vec<&'static str>,
    /// How many reads were made.
    pub reads: usize,
    /// The control type of each element that has one.
    pub types: BTreeMap<&'static str, i32>,
    /// The elements that are dialogs.
    pub dialogs: Vec<&'static str>,
}

pub(crate) fn desktop() -> Fake {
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
        reused: BTreeMap::new(),
        texts: BTreeMap::new(),
        focus: "b",
        window: "folder",
        time: Time::at(100),
        followed: Vec::new(),
        reads: 0,
        types: BTreeMap::new(),
        dialogs: Vec::new(),
    }
}

impl Fake {
    fn by_runtime_id(&self, id: &'static str) -> ElementId {
        named(self.reused.get(id).unwrap_or(&id))
    }

    pub fn found(&mut self, id: &str, children: bool) -> Found<&'static str> {
        self.time.tick();
        self.reads += 1;
        let place = self.tree.iter().position(|one| one.0 == id);
        let place = place.expect("an element");
        let (id, _, name) = self.tree[place];
        let both = |value: Value| Property {
            plain: value.clone(),
            ex: value,
            remote: None,
        };
        let label = self.labelled.get(id);
        let mut props = BTreeMap::from([
            ("Name".to_owned(), both(Value::Text(name.to_owned()))),
            ("IsControlElement".to_owned(), both(Value::Bool(true))),
            ("IsOffscreen".to_owned(), both(Value::Bool(false))),
            (
                "IsTextPatternAvailable".to_owned(),
                both(Value::Bool(self.texts.contains_key(id))),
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
                both(label.map_or(Value::Empty, |label| {
                    Value::Element(self.by_runtime_id(label))
                })),
            ),
        ]);
        if let Some(control_type) = self.types.get(id) {
            props.insert("ControlType".to_owned(), both(Value::I4(*control_type)));
        }
        let dialog = Value::Bool(self.dialogs.contains(&id));
        props.insert("IsDialog".to_owned(), both(dialog));
        Found {
            node: id,
            id: self.by_runtime_id(id),
            runtime_id: vec![i32::try_from(place).expect("a small tree")],
            props,
            named: label
                .map(|label| (self.by_runtime_id(label), *label))
                .into_iter()
                .collect(),
            began: self.time.now(),
            ended: self.time.now(),
            children: children.then(|| self.inside(id)),
        }
    }

    /// The children of `id`, as a children list reads them.
    fn inside(&mut self, id: &str) -> Vec<Found<&'static str>> {
        let inside = self.tree.iter().filter(|one| one.1 == id).map(|one| one.0);
        let inside: Vec<_> = inside.collect();
        inside
            .into_iter()
            .map(|child| self.sibling(child))
            .collect()
    }

    /// An element as a children list reads it, without
    /// [`names::NOT_OF_SIBLINGS`].
    fn sibling(&mut self, id: &str) -> Found<&'static str> {
        let mut found = self.found(id, false);
        found
            .props
            .retain(|name, _| !names::NOT_OF_SIBLINGS.contains(&name.as_str()));
        found
    }
}

pub(crate) fn named(id: &str) -> ElementId {
    ElementId(id.to_owned())
}

impl Tree for Fake {
    type Node = &'static str;
    type Text = text::Fake;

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
            return Err(Failure::Gone(self.time.now()));
        }
        Ok(self.found(node, children))
    }

    fn children(&mut self, node: &&'static str) -> Option<Vec<Found<&'static str>>> {
        assert!(*node != "desktop", "every application is asked");
        Some(self.inside(node))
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
        Ok(self.found(self.window, true))
    }

    fn text(&mut self, node: &&'static str) -> Option<text::Fake> {
        self.texts.get(node).cloned()
    }

    fn follow(&mut self, focus: &&'static str) -> Result<(), String> {
        self.followed.push(focus);
        Ok(())
    }
}

/// Events of these senders, among them a focus change.
fn cause(t: u64, senders: &[&'static str]) -> Cause<&'static str> {
    Cause {
        turned: Some(WorldTime(t)),
        ..unmoved(t, senders)
    }
}

/// Events of these senders, none of them a focus or foreground change.
fn unmoved(t: u64, senders: &[&'static str]) -> Cause<&'static str> {
    Cause {
        senders: senders
            .iter()
            .map(|id| (named(id), (WorldTime(t), *id)))
            .collect(),
        turned: None,
        front: None,
    }
}

/// A round is dated by its turn, else by its earliest sender, and by
/// nothing when it has neither.
#[test]
fn a_round_is_dated_by_its_turn_or_its_earliest_sender() {
    let mut two = unmoved(80, &["list"]);
    two.senders.insert(named("c"), (WorldTime(30), "c"));
    assert_eq!(
        (two.first(), two.at()),
        (Some(WorldTime(30)), Some(WorldTime(30)))
    );
    let turned = Cause {
        turned: Some(WorldTime(50)),
        ..two
    };
    assert_eq!(
        (turned.first(), turned.at()),
        (Some(WorldTime(30)), Some(WorldTime(50)))
    );
    let none = unmoved(80, &[]);
    assert_eq!((none.first(), none.at()), (None, None));
}

#[test]
fn the_focus_is_read_and_its_events_asked_for_only_when_it_moves() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    elements.read(&mut fake, &cause(50, &[]));
    assert_eq!(fake.followed, ["b"]);
    // Another event of the same focus moves nothing.
    elements.read(&mut fake, &cause(60, &[]));
    assert_eq!(fake.followed, ["b"]);
    let before = fake.reads;
    let read = elements.read(&mut fake, &unmoved(70, &[]));
    assert_eq!(fake.reads, before, "nothing is read for no event");
    assert!(read.lines.is_empty());
    fake.focus = "a";
    elements.read(&mut fake, &cause(80, &[]));
    assert_eq!(fake.followed, ["b", "a"]);
}

/// A dialog's box: a pane holding the focused button, a grouping with a
/// label in it, and a note. NVDA's dialog text reads the label's and the
/// note's whole texts, descending into the pane and the grouping.
fn dialog(is_dialog: bool) -> Fake {
    let mut fake = desktop();
    fake.tree = vec![
        ("desktop", "", "Desktop"),
        ("box", "desktop", "Save changes?"),
        ("body", "box", ""),
        ("ok", "body", "Save"),
        ("group", "box", "Details"),
        ("label", "group", "Untitled has changed."),
        ("note", "box", "Your changes will be lost."),
    ];
    fake.labelled.clear();
    fake.focus = "ok";
    fake.window = "box";
    fake.types = BTreeMap::from([
        ("box", 50032),
        ("body", 50033),
        ("ok", 50000),
        ("group", 50026),
        ("label", 50020),
        ("note", 50020),
    ]);
    for id in ["label", "note"] {
        fake.texts.insert(id, text::fake("a line"));
    }
    if is_dialog {
        fake.dialogs.push("box");
    }
    fake
}

#[test]
fn a_dialog_in_the_focuss_chain_is_read_with_what_its_text_walks() {
    let mut fake = dialog(true);
    let mut elements = Elements::new(&fake.found("desktop", false));
    let read = elements.read(&mut fake, &cause(50, &[]));
    let texts: Vec<_> = read.texts.iter().map(|(id, _)| id.0.as_str()).collect();
    assert_eq!(texts, ["ok", "note", "label"]);
    let mut server = Server::new(world(elements.defaults(), &read.lines));
    let now = SimTime(50);
    let mut first = |id: &str| server.walk(now, named(id), Walk::FirstChild, Condition::All);
    assert_eq!(first("box"), Ok(Some(named("body"))));
    assert_eq!(first("group"), Ok(Some(named("label"))));
    assert_eq!(server.misses(), []);
}

#[test]
fn an_ancestor_that_is_no_dialog_is_read_without_its_children() {
    let mut fake = dialog(false);
    let mut elements = Elements::new(&fake.found("desktop", false));
    let read = elements.read(&mut fake, &cause(50, &[]));
    let texts: Vec<_> = read.texts.iter().map(|(id, _)| id.0.as_str()).collect();
    assert_eq!(texts, ["ok"]);
    let mut server = Server::new(world(elements.defaults(), &read.lines));
    let first = server.walk(SimTime(50), named("box"), Walk::FirstChild, Condition::All);
    assert_eq!(first, Err(Refusal::Miss(Why::ListIncomplete)));
}

#[test]
fn a_reader_of_what_the_policy_covers_meets_no_miss() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let lines = elements.read(&mut fake, &cause(50, &["b"])).lines;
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
    let lines = elements.read(&mut fake, &cause(200, &["b"])).lines;
    assert!(lines.is_empty(), "{lines:?}");
    fake.tree[7].2 = "d.txt";
    let lines = elements.read(&mut fake, &cause(300, &["b"])).lines;
    let [Line::Element(item)] = lines.as_slice() else {
        panic!("{lines:?}");
    };
    assert_eq!((&item.id, item.t0), (&named("c"), WorldTime(300)));
}

/// File Explorer gives a new item the runtime id of one it destroyed.
#[test]
fn a_new_element_is_told_from_the_one_whose_runtime_id_it_took() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = elements.read(&mut fake, &cause(50, &["c"])).lines;
    let mut opened = |t, place: usize, id, name| {
        fake.reused.insert(id, "c");
        fake.tree[place] = (id, "list", name);
        fake.focus = id;
        fake.labelled.insert("a", id);
        fake.time.0.set(t);
        let mut sender = fake.found(id, false);
        elements.sender(&mut fake, WorldTime(t), &mut sender, true);
        let cause = Cause {
            senders: BTreeMap::from([(sender.id, (WorldTime(t), id))]),
            turned: Some(WorldTime(t)),
            front: None,
        };
        lines.extend(elements.read(&mut fake, &cause).lines);
    };
    opened(300, 7, "d", "d.txt");
    opened(500, 7, "e", "e.txt");
    let mut server = Server::new(world(elements.defaults(), &lines));
    let mut read = |t, id: &str, name: &str| {
        server.property(SimTime(t), named(id), name.to_owned(), Access::Plain)
    };
    let text = |text: &str| Ok(Value::Text(text.to_owned()));
    assert_eq!(read(250, "c", "Name"), text("c.txt"));
    assert_eq!(read(300, "c", "Name"), Err(Refusal::Gone));
    assert_eq!(read(300, "c 2", "Name"), text("d.txt"));
    assert_eq!(read(500, "c 2", "Name"), Err(Refusal::Gone));
    assert_eq!(read(500, "c 3", "Name"), text("e.txt"));
    let label = read(500, "a", "LabeledBy");
    assert_eq!(label, Ok(Value::Element(named("c 3"))));
    assert_eq!(server.focused(SimTime(500)), Ok(named("c 3")));
    let next = server.walk(SimTime(500), named("b"), Walk::Next, Condition::All);
    assert_eq!(next, Ok(Some(named("c 3"))));
    // UI Automation compares their runtime ids, which it still has.
    let same = server.same_element(SimTime(500), named("c"), named("c 3"));
    assert_eq!(same, Ok(true));
}

/// The folder's children were read once, as the nearest ancestor of the
/// list; reading them again with each change of the folder's own took File
/// Explorer's window 0.4 to 0.6 s while NVDA waited on it.
#[test]
fn an_ancestor_that_changed_is_read_without_its_children() {
    let mut fake = desktop();
    fake.labelled.clear();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = elements.read(&mut fake, &unmoved(50, &["list"])).lines;
    fake.tree[1].2 = "renamed";
    fake.time.0.set(300);
    let before = fake.reads;
    lines.extend(elements.read(&mut fake, &cause(300, &["b"])).lines);
    // b with its child as the sender and as the focus, the list alone and
    // its three, the folder alone and once more for its new name, which
    // could be another element's, and the desktop.
    assert_eq!(fake.reads - before, 2 + 2 + 1 + 3 + 2 + 1);
    let mut server = Server::new(world(elements.defaults(), &lines));
    let folder = named("folder");
    let mut first = |t| server.walk(SimTime(t), folder.clone(), Walk::FirstChild, Condition::All);
    assert_eq!(first(299), Ok(Some(named("list"))));
    assert_eq!(first(300), Err(Refusal::Miss(Why::ListIncomplete)));
    let name = server.property(SimTime(300), folder, "Name".to_owned(), Access::Plain);
    assert_eq!(name, Ok(Value::Text("renamed".to_owned())));
}

#[test]
fn a_sender_that_went_is_written_once_as_gone() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = elements.read(&mut fake, &cause(50, &["c"])).lines;
    fake.tree.remove(7);
    let at = fake.time.0.get();
    let gone = elements.read(&mut fake, &cause(at, &["c"])).lines;
    lines.extend(gone);
    let again = elements.read(&mut fake, &cause(at + 100, &["c"])).lines;
    assert!(again.is_empty(), "{again:?}");
    let mut server = Server::new(world(elements.defaults(), &lines));
    let name = server.property(SimTime(at), named("c"), "Name".to_owned(), Access::Plain);
    assert_eq!(name, Err(Refusal::Gone));
    let next = server.walk(SimTime(at), named("b"), Walk::Next, Condition::All);
    assert_eq!(next, Ok(None));
}

#[test]
fn an_ancestor_chain_that_never_ends_is_left() {
    let mut fake = desktop();
    // The list's parent is its own item.
    fake.tree[3].1 = "b";
    let mut elements = Elements::new(&fake.found("desktop", false));
    let lines = elements.read(&mut fake, &cause(50, &["b"])).lines;
    // Each element of the loop is read once, the list again for its
    // children, and the walk goes on from the list's siblings' parent to
    // the desktop, whose parent is none; the focus line follows.
    let read = |line: &Line| match line {
        Line::Element(element) => {
            let children = &element.raw_children;
            let ids = children.items.iter().map(|id| id.0.as_str());
            let ids = ids.collect::<Vec<_>>().join(" ");
            let complete = if children.complete { "" } else { " incomplete" };
            format!(
                "{} of {:?}: [{ids}]{complete}",
                element.id.0, element.raw_parent
            )
        }
        other @ (Line::Header(_)
        | Line::Process(_)
        | Line::Window(_)
        | Line::Foreground(_)
        | Line::Thread(_)
        | Line::Desktop(_)
        | Line::Focus(_)
        | Line::Gone(_)
        | Line::Msaa(_)
        | Line::Text(_)
        | Line::Message(_)
        | Line::Event(_)
        | Line::Key(_)
        | Line::Act(_)
        | Line::Step(_)
        | Line::End(_)
        | Line::Resumed(_)
        | Line::Reader(_)
        | Line::Say(_)
        | Line::Speech(_)
        | Line::Clipboard(_)) => format!("{other:?}"),
    };
    let read: Vec<String> = lines.iter().map(read).collect();
    assert_eq!(
        read,
        [
            "b of Is(ElementId(\"list\")): [list icon]",
            "list of Is(ElementId(\"b\")): [] incomplete",
            "icon of Is(ElementId(\"b\")): [] incomplete",
            "list of Is(ElementId(\"b\")): [a b c]",
            "a of Is(ElementId(\"list\")): [] incomplete",
            "c of Is(ElementId(\"list\")): [] incomplete",
            "status of Is(ElementId(\"folder\")): [] incomplete",
            "folder of Is(ElementId(\"desktop\")): [status]",
            "desktop of None: [] incomplete",
            "Focus(Focus { t: WorldTime(50), ended: Some(WorldTime(102)), id: ElementId(\"b\") })",
        ]
    );
    let _: World = world(elements.defaults(), &lines);
}

/// The list raised an event after the focus did, and is its parent.
#[test]
fn what_two_events_lead_to_is_dated_by_the_first() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let both = Cause {
        turned: Some(WorldTime(50)),
        ..cause(80, &["list"])
    };
    let lines = elements.read(&mut fake, &both).lines;
    let mut server = Server::new(world(elements.defaults(), &lines));
    let parent = server.walk(SimTime(50), named("b"), Walk::Parent, Condition::All);
    assert_eq!(parent, Ok(Some(named("list"))));
    let name = server.property(SimTime(50), named("list"), "Name".to_owned(), Access::Plain);
    assert_eq!(name, Ok(Value::Text("Items".to_owned())));
}

/// A terminal's control raises its events under its window's runtime id.
#[test]
fn an_element_is_told_from_its_window_with_the_same_runtime_id() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut arrived = |class: &str, runtime_id: &[i32]| {
        let mut sender = fake.found("b", false);
        sender.id = named("42.9");
        sender.runtime_id = runtime_id.to_vec();
        let class = Value::Text(class.to_owned());
        let class = Property {
            plain: class.clone(),
            ex: class,
            remote: None,
        };
        sender.props.insert("ClassName".to_owned(), class);
        elements.sender(&mut fake, WorldTime(50), &mut sender, true);
        sender.id.0
    };
    assert_eq!(arrived("InputSite", &[42, 9]), "42.9");
    assert_eq!(arrived("Terminal", &[42, 9]), "42.9 Terminal");
    assert_eq!(arrived("InputSite", &[42, 9]), "42.9");
    // Its window closed.
    assert_eq!(arrived("", &[42, 9]), "42.9");
    // A page's element may change its class.
    assert_eq!(arrived("open", &[42, 9, 1]), "42.9");
    assert_eq!(arrived("", &[]), "unnamed 1");
    assert_eq!(arrived("", &[]), "unnamed 2");
}

#[test]
fn a_window_answers_with_the_element_it_gave_last() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = Vec::new();
    for (t, window) in [(200, "folder"), (300, "other")] {
        fake.time.0.set(t);
        fake.window = window;
        let read = elements.focused(&mut fake, WorldTime(t), Hwnd(9));
        lines.extend(read.lines);
    }
    let mut server = Server::new(world(elements.defaults(), &lines));
    let mut given = |t| server.element_from_window(SimTime(t), Hwnd(9));
    assert_eq!(given(250), Ok(named("folder")));
    assert_eq!(given(350), Ok(named("other")));
}

#[test]
fn a_read_takes_as_long_as_its_calls_did() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    // The event arrived while the recorder still read for others.
    fake.time.0.set(5000);
    let lines = elements.read(&mut fake, &cause(50, &["b"])).lines;
    let mut server = Server::new(world(elements.defaults(), &lines));
    let ends = server.element_read_ends(SimTime(50), named("b"));
    assert!(ends.as_ref().is_ok_and(|ends| ends.0 < 60), "{ends:?}");
}

/// The focus, read whole, comes again in its parent's children, which are
/// read without `IsOffscreen`: the narrower read leaves the fuller one in
/// force unless it says something the fuller one does not, and then takes
/// `IsOffscreen` from it.
#[test]
fn a_childs_read_replaces_a_whole_read_only_when_it_changed() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = elements.read(&mut fake, &cause(50, &[])).lines;
    fake.time.0.set(200);
    lines.extend(elements.read(&mut fake, &unmoved(200, &["list"])).lines);
    fake.tree[6].2 = "renamed";
    fake.time.0.set(300);
    lines.extend(elements.read(&mut fake, &unmoved(300, &["list"])).lines);
    let mut server = Server::new(world(elements.defaults(), &lines));
    let mut read =
        |t, name: &str| server.property(SimTime(t), named("b"), name.to_owned(), Access::Plain);
    assert_eq!(read(250, "IsOffscreen"), Ok(Value::Bool(false)));
    assert_eq!(read(250, "Name"), Ok(Value::Text("b.txt".to_owned())));
    assert_eq!(read(300, "Name"), Ok(Value::Text("renamed".to_owned())));
    assert_eq!(read(300, "IsOffscreen"), Ok(Value::Bool(false)));
}

/// A value that became the header's default is left out of a line, which
/// still says it.
#[test]
fn a_childs_read_of_a_value_that_became_a_default_replaces_a_whole_read() {
    let mut fake = desktop();
    fake.texts.insert("b", text::fake("a line"));
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = elements.read(&mut fake, &cause(50, &[])).lines;
    fake.texts.remove("b");
    fake.time.0.set(200);
    lines.extend(elements.read(&mut fake, &unmoved(200, &["list"])).lines);
    let mut server = Server::new(world(elements.defaults(), &lines));
    let mut text = |t| server.pattern(SimTime(t), named("b"), "Text".to_owned());
    assert_eq!(text(150), Ok(true));
    assert_eq!(text(250), Ok(false));
}

/// An element written at 10 changes at 50, and its event at 80 has it read
/// whole; the focused window's element is then read at the turn, 50, with
/// the element among its children. Between 50 and 80 the child's read
/// answers, and what it did not ask for is the line's before it.
#[test]
fn a_childs_read_dated_between_two_whole_reads_answers_between_them() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let mut lines = elements.read(&mut fake, &unmoved(10, &["c"])).lines;
    fake.tree[7].2 = "d.txt";
    lines.extend(elements.read(&mut fake, &unmoved(80, &["c"])).lines);
    fake.window = "list";
    lines.extend(elements.focused(&mut fake, WorldTime(50), Hwnd(9)).lines);
    let mut server = Server::new(world(elements.defaults(), &lines));
    let mut read =
        |t, name: &str| server.property(SimTime(t), named("c"), name.to_owned(), Access::Plain);
    assert_eq!(read(30, "Name"), Ok(Value::Text("c.txt".to_owned())));
    assert_eq!(read(65, "Name"), Ok(Value::Text("d.txt".to_owned())));
    assert_eq!(read(65, "IsOffscreen"), Ok(Value::Bool(false)));
    assert_eq!(read(90, "Name"), Ok(Value::Text("d.txt".to_owned())));
    assert_eq!(server.misses(), []);
}

/// The focused window's element is read at the turn after a later sender
/// was read whole; the child's read there that says the same leaves the
/// whole read answering.
#[test]
fn a_whole_read_answers_after_a_childs_read_dated_before_it() {
    let mut fake = desktop();
    let mut elements = Elements::new(&fake.found("desktop", false));
    let both = Cause {
        turned: Some(WorldTime(50)),
        ..cause(80, &["c"])
    };
    let mut lines = elements.read(&mut fake, &both).lines;
    fake.window = "a";
    lines.extend(elements.focused(&mut fake, WorldTime(50), Hwnd(9)).lines);
    let mut server = Server::new(world(elements.defaults(), &lines));
    let name = "IsOffscreen".to_owned();
    let offscreen = server.property(SimTime(100), named("c"), name, Access::Plain);
    assert_eq!(offscreen, Ok(Value::Bool(false)));
}
