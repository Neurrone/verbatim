//! Cross-process UIA tree construction (the scripted provider of the real-API matrix and of recordings, `docs/design/rewrite/design.md`, "Three kinds of test").
//!
//! Spawns `mockapp --backend uia` over `tests/fixtures/tree.json`, then
//! walks the tree through `verbatim-uia`'s real client (`Uia::window_element`
//! and `Uia::children`, every node of the fixture read as the `Node` shape
//! with every detail), and asserts the
//! whole tree read back, every node's role, name, value, whole state set,
//! and details, and every node's children in order, equals the fixture's. This is
//! the scripted provider of the real-API matrix and of recordings
//! (`docs/design/rewrite/design.md`, "Three kinds of test"): COM
//! marshaling, cache requests, and role/state mapping are all exercised for
//! real, with no actual application. The tree dump, a walk down the tree
//! by the request list's executors (`verbatim_uia_rops::batch`), keeps an
//! element's later siblings when the element is gone during it, by either
//! path, and reads no element's location or off-screen state.

// The scripted provider sleeps to stand in for a slow application.
// These tests call Windows directly to drive and observe the program under
// test.
// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

#[path = "common/batch.rs"]
mod batch;
mod common;
#[path = "common/harness.rs"]
mod harness;

use common::outpost::OutpostUnderTest;
use verbatim_model::batch::{Op, Relation, View, Walk};
use verbatim_model::request::{Outcome, WindowVerdict};
use verbatim_model::{NodeDetails, Role, State, StateSet, WindowHandle};
use verbatim_uia::{
    Cached, DialogText, Fill, Live, NodeIdRegistry, PropertyEvent, Request, RoleCore, Shape,
    TextEvent, Uia, map,
};
use verbatim_uia_rops::batch::{Found, Judged, Ran, Segment, run_batch};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    TreeScope_Descendants, TreeScope_Subtree, UIA_NamePropertyId,
};
use windows::core::BSTR;

/// The UI Automation calls the classic dump of a list and its two items
/// makes: the list read, then its children and each item's.
const CLASSIC_DUMP_CALLS: u32 = 4;

/// The UI Automation calls a step by calls makes: the element's nearest
/// window, then the walker's step.
const CLASSIC_STEP_CALLS: u32 = 2;

/// One node of the tree as UIA reads it, with its children in order.
#[derive(Debug, PartialEq)]
struct Node {
    name: Option<String>,
    role: Role,
    value: Option<String>,
    states: StateSet,
    /// Every detail but the rectangle: mockapp scripts no geometry (its
    /// providers answer a zero rectangle, which the client maps to `None`),
    /// but the root element is hwnd-hosted, so UIA merges the real window's
    /// rectangle into it.
    details: NodeDetails,
    children: Vec<Node>,
}

/// A fixture node with no value or details and no children.
fn leaf(name: &str, role: Role, states: &[State]) -> Node {
    Node {
        name: Some(name.to_owned()),
        role,
        value: None,
        states: states.iter().copied().collect(),
        details: NodeDetails::default(),
        children: Vec::new(),
    }
}

/// [`leaf`], with children.
fn parent(name: &str, role: Role, states: &[State], children: Vec<Node>) -> Node {
    Node {
        children,
        ..leaf(name, role, states)
    }
}

/// [`leaf`], with a value.
fn valued(name: &str, role: Role, value: &str) -> Node {
    Node {
        value: Some(value.to_owned()),
        ..leaf(name, role, &[State::Focusable])
    }
}

/// `tree.json` as UIA reports it, every detail the fixture scripts
/// included, for a window titled `title`. The root's first child is not the fixture's: it is the title
/// bar of mockapp's frame, which UIA's own proxy for the window adds, and
/// whose subtree, the frame's buttons, is Windows' and named in the
/// machine's language, so the walk does not go into it.
fn expected_tree(title: &str, window: verbatim_model::WindowHandle) -> Node {
    use State::{
        Checkable, Checked, Collapsed, Disabled, Expanded, Focusable, Mixed, Offscreen, Pressed,
    };
    // The title bar's value is the window's title.
    let title_bar = Node {
        name: None,
        role: Role::TitleBar,
        value: Some(title.to_owned()),
        states: [Focusable].into_iter().collect(),
        details: NodeDetails::default(),
        children: Vec::new(),
    };
    let mut root = parent(
        "Mockapp Tree Fixture",
        Role::Window,
        &[],
        vec![
            title_bar,
            parent(
                "Group One",
                Role::Group,
                &[],
                vec![
                    Node {
                        details: NodeDetails {
                            description: Some(
                                "Applies the changes and closes the dialog".to_owned(),
                            ),
                            keyboard_shortcut: Some("Alt+O".to_owned()),
                            ..NodeDetails::default()
                        },
                        ..leaf("OK", Role::Button, &[Focusable])
                    },
                    leaf("Cancel", Role::Button, &[Focusable, Disabled]),
                    leaf("Enable feature", Role::CheckBox, &[Focusable, Checked]),
                    leaf("Partial", Role::CheckBox, &[Focusable, Mixed]),
                    // A radio button can be checked, as UIA maps its
                    // selection item pattern.
                    leaf(
                        "Option A",
                        Role::RadioButton,
                        &[Focusable, Checked, Checkable],
                    ),
                    leaf("Wireless", Role::ToggleButton, &[Focusable, Pressed]),
                    leaf("Airplane mode", Role::ToggleButton, &[Focusable]),
                ],
            ),
            parent(
                "Items",
                Role::List,
                &[],
                vec![
                    Node {
                        details: NodeDetails {
                            position_in_set: Some(1),
                            set_size: Some(2),
                            ..NodeDetails::default()
                        },
                        ..leaf("First", Role::ListItem, &[Focusable])
                    },
                    Node {
                        details: NodeDetails {
                            position_in_set: Some(2),
                            set_size: Some(2),
                            level: Some(1),
                            ..NodeDetails::default()
                        },
                        ..leaf("Second", Role::ListItem, &[Focusable, Offscreen])
                    },
                ],
            ),
            parent(
                "Choices",
                Role::ComboBox,
                &[Focusable, Expanded],
                vec![leaf("Alpha", Role::MenuItem, &[])],
            ),
            valued("Notes", Role::EditableText, "Hello world"),
            valued("Volume", Role::Slider, "50"),
            valued("Count", Role::SpinButton, "3"),
            parent(
                "Sections",
                Role::TabControl,
                &[Collapsed],
                vec![
                    leaf("General", Role::Tab, &[Focusable]),
                    leaf("Advanced", Role::Tab, &[Focusable]),
                ],
            ),
            leaf("Learn more", Role::Link, &[Focusable]),
            leaf("Main Toolbar", Role::ToolBar, &[]),
            leaf("Ready", Role::StatusBar, &[]),
            leaf("Popup", Role::Menu, &[]),
        ],
    );
    // The window's element is its window's own.
    root.details.window = Some(window);
    root
}

/// Reads `element`, filled as a node with every detail, and everything
/// below it: its children are found by one read of their roles, and each
/// is then read as a node, but for the frame's title bar, read alone and
/// as a dialog's child is, every property but its location and whether it
/// is off the screen (see [`expected_tree`]). Those two have UIA ask the
/// window's thread (`WM_GETTITLEBARINFOEX`), whose answer waits on the
/// Desktop Window Manager, seconds behind while the other tests make and
/// destroy windows (`books/dev/src/how-to/troubleshooting.md`), so a read of them
/// would outlast UIA's timeout under the full run.
fn walk(
    uia: &Uia,
    element: &Cached<verbatim_uia::Node>,
    requests: (&Request<verbatim_uia::Node>, &Request<RoleCore>),
    registry: &NodeIdRegistry,
) -> Node {
    let (nodes, roles) = requests;
    let snapshot = element.snapshot(registry);
    let mut details = snapshot.details;
    details.rect = None;
    let children = uia
        .children(element.live(), roles)
        .expect("the element's children")
        .iter()
        .map(|child| {
            if child.read().role() == Role::TitleBar {
                title_bar(uia, child.live())
            } else {
                let child = child
                    .live()
                    .refresh(nodes)
                    .expect("a child, read as a node");
                walk(uia, &child, requests, registry)
            }
        })
        .collect();
    Node {
        name: snapshot.name,
        role: snapshot.role,
        value: snapshot.value,
        states: snapshot.states,
        details,
        children,
    }
}

/// The frame's title bar, read as a dialog's child is ([`DialogText`]),
/// without its children, which are Windows' and named in the machine's
/// language.
fn title_bar(uia: &Uia, element: &Live) -> Node {
    let request = uia
        .request_fixed::<DialogText>()
        .expect("a dialog child's request");
    let read = element.refresh(&request).expect("the title bar");
    let parts = read.read().parts(read.runtime_id());
    Node {
        name: parts.name,
        role: parts.role,
        value: parts.value,
        states: parts.states,
        details: parts.details,
        children: Vec::new(),
    }
}

fn uia_client_reads_the_scripted_tree() {
    let title = common::unique_title("mockapp-uia-tree");
    let app = common::spawn("tree.json", "uia", &title);
    let hwnd = common::find_window(&title);

    let uia = Uia::new().expect("Uia::new");
    let nodes = uia
        .request::<verbatim_uia::Node>(verbatim_uia::Node::all_on())
        .expect("the node's request");
    let root = uia
        .window_element(hwnd.0 as isize, &nodes)
        .expect("mockapp's window element");
    let roles = uia.request_fixed::<RoleCore>().expect("the role's request");
    let registry = NodeIdRegistry::new(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1)));
    assert_eq!(
        walk(&uia, &root, (&nodes, &roles), &registry),
        expected_tree(
            &title,
            verbatim_model::WindowHandle(u64::from_ne_bytes((hwnd.0 as isize).to_ne_bytes()))
        )
    );

    app.quit();
}

/// Every element of the scripted tree, filled with each event shape's own
/// request, reads as the shape the same role, name, value, states, and
/// window handle that the full read of the element gives, as a
/// `verbatim_uia::Node` with every detail, for the fields the shape
/// carries: a property event's parts, which have no details and are never
/// off the screen, since no event registration's cache holds where its
/// element is (`verbatim_uia::Place`), and its window handle; a text
/// event's window handle. The frame's title bar and its
/// buttons, Windows' and not the fixture's, are left out: reading their
/// location or whether they are off the screen has UIA ask the window's
/// thread (`WM_GETTITLEBARINFOEX`), whose answer waits on the Desktop
/// Window Manager, seconds behind while the other tests make and destroy
/// windows (`books/dev/src/how-to/troubleshooting.md`).
fn event_shapes_read_what_the_full_read_gives() {
    let title = common::unique_title("mockapp-uia-event-shapes");
    let app = common::spawn("tree.json", "uia", &title);
    let hwnd = common::find_window(&title);

    let uia = Uia::new().expect("Uia::new");
    let nodes = uia
        .request::<verbatim_uia::Node>(verbatim_uia::Node::all_on())
        .expect("the node's request");
    let roles = uia.request_fixed::<RoleCore>().expect("the role's request");
    let root = uia
        .window_live(hwnd.0 as isize)
        .expect("mockapp's window element");
    // SAFETY: a live client; the condition takes no arguments.
    let condition = unsafe { uia.client().CreateTrueCondition() }.expect("CreateTrueCondition");
    let mut elements = vec![root.element().clone()];
    for child in uia
        .children(&root, &roles)
        .expect("the window's children")
        .iter()
        .filter(|child| child.read().role() != Role::TitleBar)
    {
        // SAFETY: `child` is a live element on this client's own apartment
        // thread; the search reads no cache.
        let found = unsafe {
            child
                .live()
                .element()
                .FindAll(TreeScope_Subtree, &condition)
        }
        .expect("FindAll");
        elements.extend(verbatim_uia::elements_of(&found));
    }
    assert_eq!(elements.len(), 24, "every element of the scripted tree");
    let property_request = uia
        .request_fixed::<PropertyEvent>()
        .expect("the property event's request");
    let text_request = uia
        .request_fixed::<TextEvent>()
        .expect("the text event's request");
    for element in &elements {
        let live = Live::new(element.clone());
        let node = live.refresh(&nodes).expect("the element filled as a node");
        let full_node = node.read();
        let full = full_node.parts(node.runtime_id());
        let full_hwnd = full_node.role.hwnd;

        let property = live
            .refresh(&property_request)
            .expect("the element filled as a property event");
        let fields = property.read();
        let mut states = full.states;
        states.remove(State::Offscreen);
        let expected = map::CachedUiaParts {
            details: verbatim_model::NodeDetails {
                window: full.details.window,
                ..verbatim_model::NodeDetails::default()
            },
            states,
            ..full.clone()
        };
        assert_eq!(fields.parts(property.runtime_id()), expected);
        assert_eq!(fields.role.hwnd, full_hwnd, "{full:?}");

        let text = live
            .refresh(&text_request)
            .expect("the element filled as a text event");
        assert_eq!(text.read().hwnd, full_hwnd, "{full:?}");
    }

    app.quit();
}

/// A node whose kept element came from a text event, whose cache holds its
/// process, window and class name alone, is navigated remotely as the
/// outpost navigates it: the step query reads the kept element as `Kept`,
/// the shape every kept element covers, so neither the step nor the read of
/// the neighbour it reaches makes a failed cached read.
fn a_node_kept_from_a_text_event_navigates_remotely_with_no_failed_read() {
    let title = common::unique_title("mockapp-uia-kept-text-event");
    let app = common::spawn("tree.json", "uia", &title);
    let hwnd = common::find_window(&title).0 as isize;

    let uia = Uia::new().expect("Uia::new");
    let root = uia.window_live(hwnd).expect("mockapp's window element");
    let condition = uia
        .property_condition(UIA_NamePropertyId, &VARIANT::from(BSTR::from("Notes")))
        .expect("a condition");
    let text_event = uia
        .request_fixed::<TextEvent>()
        .expect("the text event's request");
    let notes = root
        .find_first(TreeScope_Descendants, &condition, &text_event)
        .expect("the search")
        .expect("the Notes document, as a text event delivers it");
    let registry = NodeIdRegistry::new(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1)));
    let node = registry.id_for_element(&notes.runtime_id(), &notes.narrow());
    let kept = registry
        .element_of(node)
        .expect("the node's kept element")
        .resolve()
        .expect("the kept element resolves");
    let fill = Fill::new(
        &uia.request::<verbatim_uia::Node>(verbatim_uia::Node::all_on())
            .expect("the node's request"),
    );

    let _ = verbatim_uia::calls::take_failed_reads();
    let _ = verbatim_win32::calls::take();
    let step = related(
        &uia,
        (kept.live().element(), kept.read().hwnd),
        (Relation::NextSibling, &fill),
        (true, false),
    );
    let calls = verbatim_win32::calls::take().uia;
    let failed_reads = verbatim_uia::calls::take_failed_reads();
    let Ran::Done(Found::Related(step)) = step else {
        panic!("the step answered {step:?}");
    };
    let neighbor: Vec<_> = step
        .nodes
        .iter()
        .map(|neighbor| neighbor.read().name)
        .collect();

    assert_eq!(calls, 1, "one remote program");
    assert_eq!(neighbor, [Some("Volume".to_owned())]);
    assert_eq!(step.window, Some(hwnd));
    assert_eq!(failed_reads, 0);
    app.quit();
}

/// One step `relation` from `element`, whose own window is `window`, by
/// the request list's executors, programs when `remote`, by calls alone
/// when `calls_only`: the step's outcome.
fn related(
    uia: &Uia,
    (element, window): (
        &windows::Win32::UI::Accessibility::IUIAutomationElement,
        isize,
    ),
    (relation, fill): (Relation, &Fill<verbatim_uia::Node>),
    (remote, calls_only): (bool, bool),
) -> Ran {
    let mut shape = batch::Shape::of(None);
    let subject = shape.object_in(element, window);
    shape.fills = vec![fill];
    shape.calls_only = calls_only;
    shape.step(Op::Related {
        subject,
        relation,
        set: Vec::new(),
    });
    let answer = run_batch(&Segment {
        remote,
        ..shape.segment(uia)
    });
    answer.steps.into_iter().next().expect("the step's outcome")
}

/// The tree under the node at `at` of `names`, each node's name and its
/// parent's place.
fn tree(at: usize, names: &[(Option<String>, Option<u32>)]) -> Named {
    Named {
        name: names[at].0.clone(),
        children: names
            .iter()
            .enumerate()
            .filter(|(_, (_, parent))| *parent == u32::try_from(at).ok())
            .map(|(child, _)| tree(child, names))
            .collect(),
    }
}

/// The tree dump's walk of `root` and every node below it, at most `nodes`
/// of them, by the request list's executors, programs when `remote`: the
/// tree answered, its nodes' snapshots, and whether the walk was complete.
fn dump(
    uia: &Uia,
    root: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    (fill, nodes): (&Fill<verbatim_uia::Node>, u32),
    remote: bool,
) -> (Named, Vec<verbatim_model::NodeSnapshot>, bool) {
    let every = |_: &Cached<verbatim_uia::Node>| Judged {
        matched: true,
        pruned: false,
    };
    let registry = NodeIdRegistry::new(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1)));
    let mut shape = batch::Shape::of(None);
    let subject = shape.object(root);
    shape.fills = vec![fill];
    shape.judge = Some(&every);
    shape.step(Op::Descendants {
        subject,
        walk: Box::new(Walk {
            depth: 64,
            view: View::Raw,
            matcher: None,
            prune: None,
            include_subject: true,
            limit: nodes,
            nodes,
            set: Vec::new(),
        }),
    });
    let answer = run_batch(&Segment {
        remote,
        ..shape.segment(uia)
    });
    let walked = match answer.steps.into_iter().next() {
        Some(Ran::Done(Found::Descendants(walked))) => walked,
        other => panic!("the walk answered {other:?}"),
    };
    let names: Vec<(Option<String>, Option<u32>)> = walked
        .nodes
        .iter()
        .map(|descendant| (descendant.node.read().name, descendant.parent))
        .collect();
    let snapshots = walked
        .nodes
        .iter()
        .map(|descendant| descendant.node.snapshot(&registry))
        .collect();
    (tree(0, &names), snapshots, walked.complete)
}

/// A dumped tree's names, each node's with its children's in order.
#[derive(Debug, PartialEq)]
struct Named {
    name: Option<String>,
    children: Vec<Named>,
}

/// [`Named`] for a dumped `node`.
#[allow(dead_code, reason = "the dumps are named from their walks")]
fn named(node: &verbatim_model::TreeNode) -> Named {
    Named {
        name: node.snapshot.name.clone(),
        children: node.children.iter().map(named).collect(),
    }
}

/// A leaf of a [`Named`] tree.
fn item(name: &str) -> Named {
    Named {
        name: Some(name.to_owned()),
        children: Vec::new(),
    }
}

/// A node read among many, as the outposts' tree dump reads one when
/// locations are not asked for: every detail but its place and its cell
/// (`verbatim_uia::Place`, `verbatim_uia::Cell`).
fn many_nodes(uia: &Uia) -> Request<verbatim_uia::Node> {
    uia.request::<verbatim_uia::Node>(verbatim_uia::NodeGates {
        place: None,
        cell: None,
        ..verbatim_uia::Node::all_on()
    })
    .expect("the node's request")
}

/// A tree dump of mockapp's list (`small.json`) whose first item dies where
/// it stands when the dump asks it for its first child, as an element of a
/// menu that closes during a dump does (`disconnect-at-first-child`), after
/// the one read of the list's children has listed it and its later
/// sibling, `remote` naming the path. The walk this replaced stepped to the
/// next sibling from the item that had gone, failed, and lost the sibling.
fn dump_with_an_element_gone_during_it(remote: bool) -> (Named, bool) {
    let title = common::unique_title("mockapp-uia-gone-tree");
    let mut app = common::spawn("small.json", "uia", &title);
    let hwnd = common::find_window(&title);
    let uia = Uia::new().expect("a UIA client");
    let nodes = many_nodes(&uia);
    // The list, a child of the window, found by its name
    // (`common::named_element`), which passes the window's title bar by;
    // the dump starts from the list, since the title bar is Windows' and
    // named in the machine's language.
    let list = Live::new(common::named_element(&uia, hwnd, "Options"))
        .refresh(&nodes)
        .expect("the list, read as a node");
    app.send("disconnect-at-first-child item1");
    let fill = Fill::new(&nodes);
    let (dumped, _, complete) = dump(&uia, list.live().element(), (&fill, 64), remote);
    app.quit();
    (dumped, !complete)
}

/// [`dump_with_an_element_gone_during_it`] by remote programs: the read of
/// the gone item's children fails inside the run, which marks the dump
/// incomplete and leaves the item out, and the sibling is kept.
fn a_remote_dump_keeps_the_sibling_after_an_element_gone_during_it() {
    assert_eq!(
        dump_with_an_element_gone_during_it(true),
        (
            Named {
                name: Some("Options".to_owned()),
                children: vec![item("Second")],
            },
            true,
        )
    );
}

/// [`dump_with_an_element_gone_during_it`] classically: UIA answers the
/// read of the gone item's children as none, so the item is listed as it
/// was read with the list, with no children, and the sibling is kept.
fn a_classic_dump_keeps_the_sibling_after_an_element_gone_during_it() {
    assert_eq!(
        dump_with_an_element_gone_during_it(false),
        (
            Named {
                name: Some("Options".to_owned()),
                children: vec![item("First"), item("Second")],
            },
            false,
        )
    );
}

/// A tree dump of mockapp's list (`small.json`), `remote` naming the
/// path, whose second item is gone where it stands (`disconnect`) before
/// the dump reaches it: its parent still lists it, so the step to it from
/// the first item finds it, and the read of it fails. The tree dumped,
/// and whether the dump was complete.
fn dump_with_a_child_gone_before_its_read(remote: bool) -> (Named, bool) {
    let title = common::unique_title("mockapp-uia-gone-child");
    let mut app = common::spawn("small.json", "uia", &title);
    let hwnd = common::find_window(&title);
    let uia = Uia::new().expect("a UIA client");
    let nodes = many_nodes(&uia);
    let list = Live::new(common::named_element(&uia, hwnd, "Options"))
        .refresh(&nodes)
        .expect("the list, read as a node");
    app.send("disconnect item2");
    let fill = Fill::new(&nodes);
    let (dumped, _, complete) = dump(&uia, list.live().element(), (&fill, 64), remote);
    app.quit();
    (dumped, complete)
}

/// The dump's start and the child read before the gone one are kept and
/// the dump is incomplete, by programs and by calls alike.
fn a_dump_keeps_its_start_and_earlier_children_when_a_child_is_gone() {
    let kept = (
        Named {
            name: Some("Options".to_owned()),
            children: vec![item("First")],
        },
        false,
    );
    assert_eq!(
        dump_with_a_child_gone_before_its_read(true),
        kept,
        "by programs"
    );
    assert_eq!(
        dump_with_a_child_gone_before_its_read(false),
        kept,
        "by calls"
    );
}

/// The tree dump of mockapp's whole window (`small.json`), asked as Core
/// asks it of the window's outpost (`verbatim_core::outside::dump`), with
/// locations not asked for: no element's location or off-screen state is
/// read, so the title bar UIA adds for the window's frame and its buttons
/// cost mockapp's window thread no `WM_GETTITLEBARINFOEX`, of which a dump
/// reading them made 8, and no node, the title bar first among them, has a
/// rectangle or is off the screen. Windows answers that message for one
/// window at a time across every desktop, so a walk reading it waits on
/// every other window's.
fn a_dump_reads_nothing_the_title_bar_asks_the_window_for() {
    common::init_com();
    let title = common::unique_title("mockapp-uia-dump-title-bar");
    let app = common::spawn("small.json", "uia", &title);
    let hwnd = common::find_window(&title);
    let outpost = OutpostUnderTest::new(&app);
    common::reset_hits(hwnd);
    let asked = verbatim_core::outside::dump(WindowHandle(hwnd.0 as u64), false);
    let number = outpost.request_with(hwnd, WindowVerdict::Uia, asked.question());
    let Outcome::Result(reply) = outpost.answer(number).outcome else {
        panic!("the dump is answered");
    };
    let dumped = verbatim_core::outside::dumped(&asked, reply, false).expect("the tree");
    let title_bar_requests = common::read_hits(hwnd)
        .into_iter()
        .find(|(method, _)| *method == "WM_GETTITLEBARINFOEX");
    let mut snapshots = Vec::new();
    let mut waiting = vec![&dumped.root];
    while let Some(node) = waiting.pop() {
        snapshots.push(&node.snapshot);
        waiting.extend(node.children.iter().rev());
    }
    let placed = snapshots
        .iter()
        .filter(|node| node.details.rect.is_some() || node.states.contains(State::Offscreen))
        .count();
    assert_eq!(
        (
            title_bar_requests,
            snapshots[1].role,
            placed,
            dumped.truncated,
        ),
        (None, Role::TitleBar, 0, false)
    );
    outpost.settled();
    drop(outpost);
    app.quit();
}

/// The classic dump of mockapp's list (`tree.json`'s "Items") reads each
/// listed element's children in one call: the list's, and each of its two
/// items', 3 UIA calls.
fn a_classic_dump_reads_each_elements_children_in_one_call() {
    let title = common::unique_title("mockapp-uia-dump-calls");
    let app = common::spawn("tree.json", "uia", &title);
    let hwnd = common::find_window(&title);
    let uia = Uia::new().expect("a UIA client");
    let nodes = many_nodes(&uia);
    let list = Live::new(common::named_element(&uia, hwnd, "Items"))
        .refresh(&nodes)
        .expect("the list, read as a node");
    let fill = Fill::new(&nodes);
    let _ = verbatim_win32::calls::take();
    let (dumped, _, complete) = dump(&uia, list.live().element(), (&fill, 64), false);
    let calls = verbatim_win32::calls::take().uia;
    assert_eq!(
        (dumped, complete, calls),
        (
            Named {
                name: Some("Items".to_owned()),
                children: vec![item("First"), item("Second")],
            },
            true,
            CLASSIC_DUMP_CALLS,
        )
    );
    app.quit();
}

/// The remote dump of the same list reads all three elements' children in
/// one round trip.
fn a_remote_dump_reads_a_small_tree_in_one_call() {
    let title = common::unique_title("mockapp-uia-dump-remote-calls");
    let app = common::spawn("tree.json", "uia", &title);
    let hwnd = common::find_window(&title);
    let uia = Uia::new().expect("a UIA client");
    let nodes = many_nodes(&uia);
    let list = Live::new(common::named_element(&uia, hwnd, "Items"))
        .refresh(&nodes)
        .expect("the list, read as a node");
    let fill = Fill::new(&nodes);
    let _ = verbatim_win32::calls::take();
    let (dumped, _, complete) = dump(&uia, list.live().element(), (&fill, 64), true);
    let calls = verbatim_win32::calls::take().uia;
    assert_eq!(
        (dumped, complete, calls),
        (
            Named {
                name: Some("Items".to_owned()),
                children: vec![item("First"), item("Second")],
            },
            true,
            1,
        )
    );
    app.quit();
}

/// Calls of UIA's activating pattern methods, and the pattern providers
/// asked for, that mockapp counted since its counters were reset.
fn activation_calls(hwnd: windows::Win32::Foundation::HWND) -> Vec<(&'static str, u32)> {
    common::read_hits(hwnd)
        .into_iter()
        .filter(|(method, _)| {
            matches!(
                *method,
                "GetPatternProvider" | "Invoke" | "Toggle" | "Select"
            )
        })
        .collect()
}

/// UIA activation (`Uia::activate`) tries `Invoke`, then `Toggle`, then
/// selecting the element, as NVDA's default action for a UIA element does
/// (`docs/parity/review.md`): each pattern is asked for only when the one
/// before is absent, the first present one is called once, and only
/// `Invoke` has a name to say. An element with none of the three has no
/// action (`activation.json`).
fn uia_activation_invokes_then_toggles_then_selects() {
    use verbatim_uia::Activation;
    common::init_com();
    let title = common::unique_title("mockapp-uia-activate");
    let app = common::spawn("activation.json", "uia", &title);
    let hwnd = common::find_window(&title);
    let uia = Uia::new().expect("a UIA client");
    let cases = [
        (
            "Invoke, toggle or select",
            Activation::Performed(Some(verbatim_model::ActionName::Invoke)),
            vec![("GetPatternProvider", 1), ("Invoke", 1)],
        ),
        (
            "Toggle or select",
            Activation::Performed(None),
            vec![("GetPatternProvider", 2), ("Toggle", 1)],
        ),
        (
            "Select only",
            Activation::Performed(None),
            vec![("GetPatternProvider", 3), ("Select", 1)],
        ),
        (
            "Nothing to do",
            Activation::NoAction,
            vec![("GetPatternProvider", 3)],
        ),
    ];
    for (name, activation, calls) in cases {
        let element = common::named_element(&uia, hwnd, name);
        common::reset_hits(hwnd);
        assert_eq!(uia.activate(&element), Ok(activation), "{name}");
        assert_eq!(activation_calls(hwnd), calls, "{name}");
    }
    app.quit();
}

/// The descent from the root finds a window another process's visible
/// window owns, which UIA's raw view puts under its owner, and not under
/// the root, as a dialog is. With the descent limited to the root's
/// children, it answers nothing.
fn window_element_from_root_finds_an_owned_window() {
    let owner_title = common::unique_title("mockapp-from-root-owner");
    let opener = common::spawn_shown("owner_window.json", &owner_title, None);
    let title = common::unique_title("mockapp-from-root-owned");
    let owned = common::spawn_shown("owned_dialog.json", &title, Some(&owner_title));
    let hwnd = common::find_window(&title).0 as isize;

    let uia = Uia::new().expect("Uia::new");
    let request = uia
        .request_fixed::<verbatim_uia::WindowLookup>()
        .expect("the window lookup's request");
    let found = uia
        .window_element_from_root(hwnd, &request)
        .expect("the descent")
        .expect("the owned window under its owner");
    assert_eq!(found.read().hwnd, hwnd);
    owned.quit();
    opener.quit();
}

/// A window's title bar, which UIA's MSAA proxy serves inside this
/// process, is stepped from by the classic calls: no remote operation can
/// import it. Before the step judged it, the program's import failed with
/// `E_UNEXPECTED` (`Path::Fallback`), once a run of
/// `object_navigation_over_uia` on GitHub. The window's own element, which
/// mockapp's provider serves, carries a description too and is not judged
/// a proxy's.
fn a_title_bar_is_stepped_from_by_the_classic_calls() {
    let title = common::unique_title("mockapp-uia-title-bar-step");
    let app = common::spawn("tree.json", "uia", &title);
    let hwnd = common::find_window(&title).0 as isize;
    let uia = Uia::new().expect("Uia::new");
    // As a read of many nodes asks, with no place: a title bar's place has
    // UIA ask the window's thread (`WM_GETTITLEBARINFOEX`), which can take
    // seconds while the Desktop Window Manager is busy with a parallel
    // mockapp run (`books/dev/src/how-to/troubleshooting.md`).
    let fill = Fill::new(&many_nodes(&uia));
    let root = uia.window_live(hwnd).expect("mockapp's window element");
    let root = root
        .refresh(&uia.request_fixed::<TextEvent>().expect("a request"))
        .expect("the window read");
    let registry = NodeIdRegistry::new(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1)));
    let kept = |element: &Cached<verbatim_uia::Kept>| {
        let node = registry.id_for_element(&element.runtime_id(), element);
        registry
            .element_of(node)
            .expect("the node's kept element")
            .resolve()
            .expect("the kept element resolves")
    };
    let window = kept(&root.narrow());
    // The outpost steps from a top-level window by calls; its first child
    // is the title bar.
    let Ran::Done(Found::Related(first)) = related(
        &uia,
        (window.live().element(), hwnd),
        (Relation::FirstChild, &fill),
        (true, true),
    ) else {
        panic!("the step from the window answered");
    };
    let title_bar = first.nodes.into_iter().next().expect("the title bar");
    let title_bar_kept = kept(&title_bar.narrow());
    // An element only UI Automation's proxies serve is stepped from by
    // calls, as the outpost marks it, and no program is tried.
    let proxied = title_bar_kept.served_only_by_uia_proxies() == Some(true);
    let _ = verbatim_win32::calls::take();
    let next = related(
        &uia,
        (title_bar_kept.live().element(), 0),
        (Relation::NextSibling, &fill),
        (true, proxied),
    );
    let calls = verbatim_win32::calls::take().uia;
    let Ran::Done(Found::Related(next)) = next else {
        panic!("the step from the title bar answered {next:?}");
    };

    assert_eq!(
        (
            title_bar.read().role.role(),
            proxied,
            calls,
            next.nodes
                .iter()
                .map(|neighbor| neighbor.read().name)
                .collect::<Vec<_>>(),
        ),
        (
            Role::TitleBar,
            true,
            CLASSIC_STEP_CALLS,
            vec![Some("Group One".to_owned())]
        ),
    );
    app.quit();
}

/// Runs this file's tests through the UIA test runner, which explains why
/// these binaries do not exit normally (`common/harness.rs`).
fn main() {
    harness::run_isolated(&[
        (
            "a_title_bar_is_stepped_from_by_the_classic_calls",
            a_title_bar_is_stepped_from_by_the_classic_calls,
        ),
        (
            "window_element_from_root_finds_an_owned_window",
            window_element_from_root_finds_an_owned_window,
        ),
        (
            "uia_activation_invokes_then_toggles_then_selects",
            uia_activation_invokes_then_toggles_then_selects,
        ),
        (
            "uia_client_reads_the_scripted_tree",
            uia_client_reads_the_scripted_tree,
        ),
        (
            "event_shapes_read_what_the_full_read_gives",
            event_shapes_read_what_the_full_read_gives,
        ),
        (
            "a_node_kept_from_a_text_event_navigates_remotely_with_no_failed_read",
            a_node_kept_from_a_text_event_navigates_remotely_with_no_failed_read,
        ),
        (
            "a_remote_dump_keeps_the_sibling_after_an_element_gone_during_it",
            a_remote_dump_keeps_the_sibling_after_an_element_gone_during_it,
        ),
        (
            "a_classic_dump_keeps_the_sibling_after_an_element_gone_during_it",
            a_classic_dump_keeps_the_sibling_after_an_element_gone_during_it,
        ),
        (
            "a_dump_keeps_its_start_and_earlier_children_when_a_child_is_gone",
            a_dump_keeps_its_start_and_earlier_children_when_a_child_is_gone,
        ),
        (
            "a_dump_reads_nothing_the_title_bar_asks_the_window_for",
            a_dump_reads_nothing_the_title_bar_asks_the_window_for,
        ),
        (
            "a_classic_dump_reads_each_elements_children_in_one_call",
            a_classic_dump_reads_each_elements_children_in_one_call,
        ),
        (
            "a_remote_dump_reads_a_small_tree_in_one_call",
            a_remote_dump_reads_a_small_tree_in_one_call,
        ),
    ]);
}
