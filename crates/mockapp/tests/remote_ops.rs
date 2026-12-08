//! UIA remote operations against mockapp's real, out-of-process UIA
//! provider (`verbatim-uia-rops`): the remote focus ancestry must return
//! exactly what the classic walk returns, the same ancestors with the same
//! cached properties, and the two must fail the same way when the provider
//! is stalled or gone. A walk that hits UIA's transaction timeout is a
//! failure either way, which the outpost reports as a focus whose
//! containers are unknown. mockapp's providers are server-side, so
//! programs run in its process.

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

use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::outpost::{Focused, OutpostUnderTest};
use verbatim_model::{Role, State};
use verbatim_process::arguments::OutpostOptions;
use verbatim_uia::map::{add_legacy_checked_state, wants_legacy_checked_state};
use verbatim_uia::{
    Ancestor, Cached, ElementExt, Fill, FocusInput, ListenerEvent, Live, Node, Shape, Uia,
};
use verbatim_uia_rops::{
    Ancestry, Error, FailedHop, FocusAncestry, FocusAncestryFn, FocusQuery, Status, focus_ancestry,
    focus_ancestry_classic, focus_ancestry_remote,
};
use windows::Win32::Foundation::{E_POINTER, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, IAccessible, IUIAutomation2, IUIAutomationElement,
    TreeScope_Descendants, UIA_E_ELEMENTNOTAVAILABLE, UIA_E_TIMEOUT,
    UIA_LegacyIAccessibleStatePropertyId, UIA_NamePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{OBJID_CLIENT, PostMessageW, WM_CLOSE};
use windows::core::{BSTR, Interface};

const BOTH: [(&str, FocusAncestryFn); 2] = [
    ("remote", focus_ancestry_remote),
    ("classic", focus_ancestry_classic),
];

/// A running ancestry fixture and a client reading it.
struct Fixture {
    app: common::MockApp,
    uia: Uia,
    root: IUIAutomationElement,
    hwnd: isize,
    /// How a focus query fills the elements it returns, with every detail,
    /// as the focus listener reads.
    fill: Fill<Ancestor>,
}

impl Fixture {
    /// A fixture of the ancestry fixture.
    fn start(prefix: &str) -> Self {
        Self::with(prefix, "ancestry.json")
    }

    /// A fixture of `file`.
    fn with(prefix: &str, file: &str) -> Self {
        let title = common::unique_title(prefix);
        let app = common::spawn(file, "uia", &title);
        let hwnd = common::find_window(&title).0 as isize;
        let uia = Uia::new().expect("Uia::new");
        let root = uia
            .window_live(hwnd)
            .expect("mockapp's window element")
            .element()
            .clone();
        let ancestors = Fill::new(
            &uia.request::<Ancestor>(Ancestor::all_on())
                .expect("the ancestors' cache request"),
        );
        Self {
            app,
            uia,
            root,
            hwnd,
            fill: ancestors,
        }
    }

    /// The element named `name`, read as a node, as the outpost reads the
    /// focus it hands the focus query.
    fn find_node(&self, name: &str) -> Cached<Node> {
        let value = VARIANT::from(BSTR::from(name));
        let condition = self
            .uia
            .property_condition(UIA_NamePropertyId, &value)
            .expect("condition");
        let request = self
            .uia
            .request::<Node>(Node::all_on())
            .expect("the node's cache request");
        Live::new(self.root.clone())
            .find_first(TreeScope_Descendants, &condition, &request)
            .unwrap_or_else(|error| panic!("no element named {name:?}: {error}"))
            .unwrap_or_else(|| panic!("no element named {name:?}"))
    }

    /// The element named `name`, for its runtime id or a call into its
    /// application: nothing of its cache is read.
    fn find(&self, name: &str) -> IUIAutomationElement {
        self.find_node(name).live().element().clone()
    }

    /// Focuses fixture node `id`, named `name`, and returns its element,
    /// which the provider then reports focused, as the focus query reads
    /// it: mockapp acknowledges the command once it has taken effect.
    fn focus(&mut self, id: &str, name: &str) -> Cached<FocusInput> {
        self.app.send(&format!("focus {id}"));
        let element = self.find_node(name);
        assert_eq!(
            element.live().element().has_keyboard_focus().ok(),
            Some(true),
            "{name} has the keyboard focus"
        );
        element.narrow()
    }

    /// [`focus`](Self::focus), the element filled as the focus listener's
    /// registration fills a focus event's sender.
    fn focus_delivered(&mut self, id: &str, name: &str) -> Cached<ListenerEvent> {
        self.app.send(&format!("focus {id}"));
        let element = self.delivered(name);
        assert_eq!(
            element.live().element().has_keyboard_focus().ok(),
            Some(true),
            "{name} has the keyboard focus"
        );
        element
    }

    /// The element named `name`, filled as the focus listener's
    /// registration fills a focus event's sender at this moment, whether or
    /// not it has the keyboard focus.
    fn delivered(&self, name: &str) -> Cached<ListenerEvent> {
        let value = VARIANT::from(BSTR::from(name));
        let condition = self
            .uia
            .property_condition(UIA_NamePropertyId, &value)
            .expect("condition");
        let request = self
            .uia
            .request_fixed::<ListenerEvent>()
            .expect("the listener's cache request");
        Live::new(self.root.clone())
            .find_first(TreeScope_Descendants, &condition, &request)
            .unwrap_or_else(|error| panic!("no element named {name:?}: {error}"))
            .unwrap_or_else(|| panic!("no element named {name:?}"))
    }
}

fn query<'a>(
    element: &'a Cached<FocusInput>,
    known: &'a [Vec<i32>],
    fill: &'a Fill<Ancestor>,
) -> FocusQuery<'a> {
    FocusQuery {
        element,
        known,
        depth_limit: 50,
        fill,
        element_fill: fill,
        require_focus: true,
        refresh: false,
        nearest_window: None,
        before_call: None,
        value_available: None,
        is_cell: None,
        plain: None,
        progress: None,
    }
}

fn focused(answer: Result<FocusAncestry, Error>, label: &str) -> Ancestry {
    match answer {
        Ok(FocusAncestry::Focused(ancestry)) => ancestry,
        Ok(FocusAncestry::NotFocused) => panic!("{label}: reported not focused"),
        Err(error) => panic!("{label}: {error}"),
    }
}

/// Everything a caller reads from a returned element without another
/// cross-process call: its runtime id, every field of its shape, each the
/// read of a cached property, and what the shape's read maps to, `mapped`.
///
/// Two fields are compared only where their pattern is available, as the
/// shape's mapping reads them (`unset_where_meaningless`): read ignoring
/// defaults, a remotely filled cache gives a property's default where a
/// locally built one gives UIA's "not supported" value, so `ValueIsReadOnly`
/// and `RangeValueValue` read as read-only and zero remotely, and as absent
/// locally, for an element without the `Value` or `RangeValue` pattern. The
/// remote program leaves `IsDataValidForForm` out when unsupported
/// (`LEFT_OUT_WHEN_UNSUPPORTED`), recording it as absent, so it reads as
/// absent either way.
fn cached_view<S: Shape + std::fmt::Debug>(
    element: &Cached<S>,
    unset_where_meaningless: impl FnOnce(&mut S),
    mapped: impl FnOnce(&S) -> String,
) -> String {
    let read = element.read();
    let mut fields = element.read();
    unset_where_meaningless(&mut fields);
    format!("{:?}\n{fields:?}\n{}", element.runtime_id(), mapped(&read))
}

/// A node's value and state fields with the two read ignoring defaults
/// unset where their pattern is not available ([`cached_view`]).
fn unset_node_fields(node: &mut Node) {
    if !node.value.range_available {
        node.value.range = None;
    }
    if !node.states.value_available {
        node.states.value_read_only = None;
    }
}

/// [`cached_view`] of an ancestor: its node's parts, whether it is a
/// control and content, and its description for the layout judgment.
fn ancestor_view(element: &Cached<Ancestor>) -> String {
    cached_view(
        element,
        |ancestor| unset_node_fields(&mut ancestor.node),
        |ancestor| {
            format!(
                "{:?}\n{}\n{:?}",
                ancestor.node.parts(Vec::new()),
                ancestor.is_control_and_content(),
                ancestor.layout_description()
            )
        },
    )
}

/// [`cached_view`] of a node: its parts.
fn node_view(element: &Cached<Node>) -> String {
    cached_view(element, unset_node_fields, |node| {
        format!("{:?}", node.parts(Vec::new()))
    })
}

fn views(elements: &[Cached<Ancestor>]) -> Vec<String> {
    elements.iter().map(ancestor_view).collect()
}

/// Runs both implementations and asserts they agree, returning the
/// remote answer.
fn both_agree(uia: &Uia, query: &FocusQuery<'_>) -> Ancestry {
    let remote = focused(focus_ancestry_remote(uia, query), "remote");
    let classic = focus_ancestry_classic(uia, query);
    let classic = focused(classic, "classic");
    let (remote_views, classic_views) = (views(&remote.ancestors), views(&classic.ancestors));
    assert_eq!(
        remote_views.len(),
        classic_views.len(),
        "the number of ancestors"
    );
    for (remote_view, classic_view) in remote_views.iter().zip(&classic_views) {
        let differences: Vec<(&str, &str)> = remote_view
            .lines()
            .zip(classic_view.lines())
            .filter(|(remote_line, classic_line)| remote_line != classic_line)
            .collect();
        assert!(
            differences.is_empty(),
            "an ancestor's cached properties differ, remote then classic: {differences:#?}"
        );
    }
    assert_eq!(
        remote.met_known, classic.met_known,
        "the known ancestor met"
    );
    assert_eq!(
        remote.depth_limited, classic.depth_limited,
        "the depth limit"
    );
    assert_eq!(remote.window, classic.window, "the nearest window");
    assert!(
        remote.window.is_some(),
        "every fixture element has a window"
    );
    assert_eq!(
        remote.selected_child.as_ref().map(ancestor_view),
        classic.selected_child.as_ref().map(ancestor_view),
        "the selected child and its cached properties"
    );
    remote
}

fn names(elements: &[Cached<Ancestor>]) -> Vec<String> {
    elements
        .iter()
        .map(|element| element.read().node.name.unwrap_or_default())
        .collect()
}

fn a_deep_chain_reads_the_same_both_ways() {
    let mut fixture = Fixture::start("mockapp-rops-deep");
    let deep = fixture.focus("deep", "Deep button");
    let ancestry = both_agree(&fixture.uia, &query(&deep, &[], &fixture.fill));
    assert_eq!(
        names(&ancestry.ancestors),
        [
            "Inner group",
            "Tools",
            "Outer group",
            "",
            "Mockapp Ancestry Fixture"
        ],
        "nearest first, up to the top-level window and not the desktop"
    );
    assert_eq!(ancestry.met_known, None);
    assert!(!ancestry.depth_limited);
    assert!(ancestry.selected_child.is_none());

    // Other properties on the way: a value, a checked box.
    for (id, name) in [("notes", "Notes"), ("check", "Remember")] {
        let element = fixture.focus(id, name);
        both_agree(&fixture.uia, &query(&element, &[], &fixture.fill));
    }
    fixture.app.quit();
}

/// A remotely read element that does not support `IsDataValidForForm`,
/// which the program leaves out of its cache, reads as a valid entry, as
/// UI Automation reads "not supported", and its read makes no failed
/// cached read: the program's absent record answers it
/// (`books/dev/src/explanation/design/uia-shapes.md`, section 7, decision 3). Every
/// ancestor, none of which mockapp gives the property.
fn a_remotely_read_element_without_validity_reads_valid_with_no_failed_read() {
    let mut fixture = Fixture::start("mockapp-rops-absent");
    let deep = fixture.focus("deep", "Deep button");
    let ancestry = focused(
        focus_ancestry_remote(&fixture.uia, &query(&deep, &[], &fixture.fill)),
        "remote",
    );
    let _ = verbatim_uia::calls::take_failed_reads();
    let reads: Vec<Ancestor> = ancestry.ancestors.iter().map(Cached::read).collect();
    assert_eq!(verbatim_uia::calls::take_failed_reads(), 0);
    assert_eq!(reads.len(), 5, "the focus's five ancestors");
    for read in &reads {
        let node = &read.node;
        assert_eq!(node.states.data_valid, None, "{:?}", node.name);
        assert!(
            !node
                .states
                .states(node.role.role(), false)
                .contains(State::InvalidEntry),
            "{:?}",
            node.name
        );
    }
    fixture.app.quit();
}

/// A focused list's or tab control's selected child is read neither way,
/// since a focused list's selected item is not spoken (Dickson's ruling of
/// 2026-11-17, `docs/parity/changes-and-selection.md`): only a node whose
/// value is its first selected item reads it.
fn a_list_and_a_tab_control_read_no_selected_child() {
    let mut fixture = Fixture::start("mockapp-rops-selection");
    for (id, name) in [("fruits", "Fruits"), ("pages", "Pages")] {
        let container = fixture.focus(id, name);
        let ancestry = both_agree(&fixture.uia, &query(&container, &[], &fixture.fill));
        assert_eq!(
            (
                ancestry.selected_child.is_none(),
                names(&ancestry.ancestors)
            ),
            (true, vec!["Mockapp Ancestry Fixture".to_owned()]),
            "{name}"
        );
    }
    fixture.app.quit();
}

/// A combo box without the `Value` pattern whose selected item is gone,
/// the combo box still naming it (`disconnect`), is read both ways with its
/// ancestors and without the item, never failing for it: the selected item
/// is optional (`books/dev/src/reference/crates/verbatim-uia-rops.md`,
/// "Layer 3: the focus ancestry"), as NVDA's walk reads no selection.
fn a_focus_whose_selected_item_is_gone_is_reported_without_it() {
    let mut fixture = Fixture::with("mockapp-rops-selection-gone", "combo_box.json");
    fixture.app.send("disconnect nine");
    let hour = fixture.focus("hour", "Hour");
    for (label, ancestry) in BOTH {
        let ancestry = focused(
            ancestry(&fixture.uia, &query(&hour, &[], &fixture.fill)),
            label,
        );
        assert!(
            ancestry.selected_child.is_none(),
            "{label}: the gone item is left out"
        );
        assert_eq!(
            names(&ancestry.ancestors),
            ["Mockapp Combo Box Fixture"],
            "{label}"
        );
        assert!(
            !ancestry.ancestors_unknown(),
            "{label}: the ancestors are known"
        );
        assert_eq!(ancestry.window, Some(fixture.hwnd), "{label}");
    }
    fixture.app.quit();
}

/// A combo box's selected item is read, both ways alike, only when the
/// combo box has no `Value` pattern: the remote program asks the combo
/// box inside the provider, and the classic walk, with no fresh copy of
/// the element, asks it live. A looping selector's is read always.
fn a_combo_box_reads_its_selected_item_only_without_the_value_pattern() {
    let mut fixture = Fixture::with("mockapp-rops-combo-box", "combo_box.json");
    let hour = fixture.focus("hour", "Hour");
    let ancestry = both_agree(&fixture.uia, &query(&hour, &[], &fixture.fill));
    assert_eq!(
        names(&[ancestry.selected_child.expect("the selected item")]),
        ["Nine"]
    );
    let size = fixture.focus("size", "Size");
    let ancestry = both_agree(&fixture.uia, &query(&size, &[], &fixture.fill));
    assert!(
        ancestry.selected_child.is_none(),
        "a combo box with the Value pattern has its own value"
    );
    // A looping selector's first selected item is its value too.
    let minute = fixture.focus("minute", "Minute");
    let ancestry = both_agree(&fixture.uia, &query(&minute, &[], &fixture.fill));
    assert_eq!(
        names(&[ancestry.selected_child.expect("the selected item")]),
        ["Five"]
    );
    fixture.app.quit();
}

fn the_walk_stops_at_a_known_ancestor_or_the_depth_limit() {
    let mut fixture = Fixture::start("mockapp-rops-known");
    let outer = fixture.find("Outer group");
    let tools = fixture.find("Tools");
    let deep = fixture.focus("deep", "Deep button");
    // An unrelated id first, so the index reported is the one met.
    let known = vec![
        vec![1, 2, 3],
        verbatim_uia::runtime_id(&outer).expect("a runtime id"),
        verbatim_uia::runtime_id(&tools).expect("a runtime id"),
    ];
    let ancestry = both_agree(&fixture.uia, &query(&deep, &known, &fixture.fill));
    assert_eq!(names(&ancestry.ancestors), ["Inner group", "Tools"]);
    assert_eq!(ancestry.met_known, Some(2));

    let limited = FocusQuery {
        depth_limit: 2,
        ..query(&deep, &[], &fixture.fill)
    };
    let ancestry = both_agree(&fixture.uia, &limited);
    assert_eq!(names(&ancestry.ancestors), ["Inner group", "Tools"]);
    assert!(ancestry.depth_limited);
    fixture.app.quit();
}

fn an_element_that_lost_the_focus_returns_early() {
    let mut fixture = Fixture::start("mockapp-rops-stale");
    let deep = fixture.focus("deep", "Deep button");
    fixture.focus("notes", "Notes");
    for (label, ancestry) in BOTH {
        assert!(
            matches!(
                ancestry(&fixture.uia, &query(&deep, &[], &fixture.fill)),
                Ok(FocusAncestry::NotFocused)
            ),
            "{label}: the stale focus is reported as not focused"
        );
    }
    fixture.app.quit();
}

/// An object-navigation step reads the same neighbor, with the same cached
/// properties and snapshot, and the same nearest window, both ways: parent,
/// siblings, first child, and an edge with no neighbor.
fn a_navigation_step_reads_the_same_both_ways() {
    let fixture = Fixture::start("mockapp-rops-navigation");
    let nodes = Fill::new(
        &fixture
            .uia
            .request::<Node>(Node::all_on())
            .expect("the node's cache request"),
    );
    for (from, direction, expected) in [
        (
            "Deep button",
            verbatim_model::batch::Relation::Parent,
            Some("Inner group"),
        ),
        (
            "Deep button",
            verbatim_model::batch::Relation::NextSibling,
            Some("Notes"),
        ),
        (
            "Notes",
            verbatim_model::batch::Relation::PreviousSibling,
            Some("Deep button"),
        ),
        (
            "Inner group",
            verbatim_model::batch::Relation::FirstChild,
            Some("Deep button"),
        ),
        (
            "Remember",
            verbatim_model::batch::Relation::NextSibling,
            None,
        ),
    ] {
        let element = fixture.find_node(from);
        let element = (element.live().element(), element.read().role.hwnd);
        let remote = related_step(&fixture.uia, element, (direction, &nodes), true);
        let classic = related_step(&fixture.uia, element, (direction, &nodes), false);
        let label = format!("{direction:?} from {from}");
        assert_eq!(remote.window, Some(fixture.hwnd), "{label}");
        assert_eq!(classic.window, Some(fixture.hwnd), "{label}");
        let view = |step: &verbatim_uia_rops::batch::Related| step.nodes.first().map(node_view);
        assert_eq!(view(&remote), view(&classic), "{label}");
        assert_eq!(
            remote
                .nodes
                .first()
                .and_then(|neighbor| neighbor.read().name),
            expected.map(str::to_owned),
            "{label}"
        );
    }
    fixture.app.quit();
}

/// One step `relation` from `element`, whose own window is `window`, filled
/// as `fill` asks, run by programs when `remote`, else by calls.
fn related_step(
    uia: &verbatim_uia::Uia,
    (element, window): (
        &windows::Win32::UI::Accessibility::IUIAutomationElement,
        isize,
    ),
    (relation, fill): (verbatim_model::batch::Relation, &Fill<Node>),
    remote: bool,
) -> verbatim_uia_rops::batch::Related {
    use verbatim_uia_rops::batch::{Found, Ran, Segment, run_batch};
    let mut shape = batch::Shape::of(None);
    let subject = shape.object_in(element, window);
    shape.fills = vec![fill];
    shape.step(verbatim_model::batch::Op::Related {
        subject,
        relation,
        set: Vec::new(),
    });
    let answer = run_batch(&Segment {
        remote,
        ..shape.segment(uia)
    });
    match answer.steps.into_iter().next() {
        Some(Ran::Done(Found::Related(related))) => related,
        other => panic!("the step answered {other:?}"),
    }
}

/// A UIA error constant as the HRESULT it is.
fn hresult(code: u32) -> windows::core::HRESULT {
    windows::core::HRESULT(i32::from_ne_bytes(code.to_ne_bytes()))
}

/// A failed run's extended error, when the run failed to execute.
fn execution_failure(error: &Error) -> Option<windows::core::HRESULT> {
    match error {
        Error::Failed(failure) if failure.status == Status::ExecutionFailure => {
            Some(failure.extended_error)
        }
        Error::Unavailable(_)
        | Error::Import(_)
        | Error::Unsupported(_)
        | Error::Execute(_)
        | Error::Failed(_)
        | Error::MissingResult(_)
        | Error::ResultType { .. }
        | Error::Uia(_) => None,
    }
}

/// The finding that decides where the outpost may run a program: against a
/// stalled provider, `Execute` waits exactly as a classic call does. UIA's
/// connection timeout does not bound it; its transaction timeout does, and
/// the run then ends with an execution failure carrying `UIA_E_TIMEOUT`,
/// where the classic walk's calls each end by it, its step to the parent
/// ending the walk at a failed step. Both are process-wide.
fn a_stalled_provider_holds_execute_until_the_transaction_timeout() {
    const STALL: Duration = Duration::from_millis(4000);
    // The transaction timeout is process-wide; the test runs in a process
    // of its own (`harness::run_isolated`), so it reaches no other test.
    const TIMEOUT: Duration = Duration::from_millis(1000);
    let mut fixture = Fixture::start("mockapp-rops-stall");
    let deep = fixture.focus("deep", "Deep button");

    // Each run starts once mockapp has acknowledged that its window thread
    // is stalled, and is judged by when it returned against when mockapp
    // says the stall ended.
    let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
    let connection = ProcessTimeout::set(&client, Kind::Connection, TIMEOUT);
    fixture.app.stall(STALL);
    let answer = focus_ancestry_remote(&fixture.uia, &query(&deep, &[], &fixture.fill));
    let returned = common::now_us();
    assert!(
        matches!(answer, Ok(FocusAncestry::Focused(_))),
        "the connection timeout did not end the run"
    );
    let ended = fixture.app.stall_ended(STALL);
    assert!(
        returned >= ended,
        "the run waited for the stalled provider: it returned at {returned} us, before the stall ended at {ended} us"
    );
    drop(connection);

    let _restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);
    for (label, ancestry) in BOTH {
        fixture.app.stall(STALL);
        let answer = ancestry(&fixture.uia, &query(&deep, &[], &fixture.fill));
        let returned = common::now_us();
        // Waited for, too, so the next run starts against a window thread
        // that is answering again.
        let ended = fixture.app.stall_ended(STALL);
        assert!(
            returned < ended,
            "{label}: the transaction timeout ended the call: it returned at {returned} us, after the stall ended at {ended} us"
        );
        if label == "remote" {
            assert_eq!(
                answer.as_ref().err().and_then(Error::hresult),
                Some(hresult(UIA_E_TIMEOUT)),
                "{label}: {answer:?}"
            );
            assert!(
                answer.as_ref().err().and_then(execution_failure).is_some(),
                "{answer:?}"
            );
        } else {
            // The keyboard focus read times out and lets the focus through,
            // and the step to the parent times out and ends the walk.
            assert_eq!(
                timed_out_hop(&answer),
                Some(FailedHop::Error(hresult(UIA_E_TIMEOUT))),
                "{label}: {answer:?}"
            );
        }
    }
    fixture.app.quit();
}

/// The HRESULT a run failed with, `None` when it answered.
fn failure(answer: &Result<impl std::fmt::Debug, Error>) -> Option<windows::core::HRESULT> {
    answer.as_ref().err().and_then(Error::hresult)
}

/// How a classic walk that answered ended at a failed step, with no
/// ancestor read before it; `None` for any other answer.
fn timed_out_hop(answer: &Result<FocusAncestry, Error>) -> Option<FailedHop> {
    match answer {
        Ok(FocusAncestry::Focused(ancestry)) if ancestry.ancestors.is_empty() => {
            ancestry.failed_hop
        }
        _ => None,
    }
}

/// A focus walk that hits UIA's transaction timeout is never a success with
/// ancestors read past it: the classic walk's hop that times out ends the
/// walk with the ancestors unknown (`Ancestry::failed_hop`), as any failed
/// step does, so the chain goes on from the parent window, and a remote
/// program that times out is a failure, not answered by the classic walk,
/// which would wait on the application a second time
/// (`books/dev/src/reference/crates/verbatim-uia-rops.md`, "Fallback rules"). With every
/// provider call slow (`slow`), the live focus read answers in time but a
/// hop that fills an ancestor's cache, many calls, does not; with the
/// window thread stalled (`stall`) for less than two timeouts, the classic
/// walk after the program's timeout would have waited the stall out and
/// read the ancestors.
fn a_focus_walk_that_times_out_fails() {
    const TIMEOUT: Duration = Duration::from_millis(1000);
    const SLOW_CALL: Duration = Duration::from_millis(50);
    const STALL: Duration = Duration::from_millis(1500);
    let mut fixture = Fixture::start("mockapp-rops-timed-out");
    let deep = fixture.focus("deep", "Deep button");
    let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
    let _restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);

    fixture.app.send(&format!("slow {}", SLOW_CALL.as_millis()));
    let classic = focus_ancestry_classic(&fixture.uia, &query(&deep, &[], &fixture.fill));
    assert_eq!(
        timed_out_hop(&classic),
        Some(FailedHop::Error(hresult(UIA_E_TIMEOUT))),
        "classic: {classic:?}"
    );
    let picked = focus_ancestry(&fixture.uia, &query(&deep, &[], &fixture.fill), true);
    assert_eq!(
        failure(&picked),
        Some(hresult(UIA_E_TIMEOUT)),
        "remote: {picked:?}"
    );
    assert!(
        picked.as_ref().err().and_then(execution_failure).is_some(),
        "the program's own failure: {picked:?}"
    );
    fixture.app.send("slow 0");

    fixture.app.stall(STALL);
    let picked = focus_ancestry(&fixture.uia, &query(&deep, &[], &fixture.fill), true);
    let returned = common::now_us();
    let ended = fixture.app.stall_ended(STALL);
    assert_eq!(
        failure(&picked),
        Some(hresult(UIA_E_TIMEOUT)),
        "stalled: {picked:?}"
    );
    assert!(
        returned < ended,
        "the program's timeout was answered without waiting again: it returned at {returned} us, after the stall ended at {ended} us"
    );
    fixture.app.quit();
}

/// The check thread's walk to a focus's nearest window answers a lookup
/// that does not answer within UIA's transaction timeout as failed, by the
/// timeout and not by the application's late answer, with that lookup its
/// one call; the check then drops the focus with no other call into the
/// application (`verbatim-listener-logic`'s
/// `a_focus_whose_walk_finds_no_window_makes_no_other_call`). NVDA's
/// lookup answers no window when it fails, and NVDA drops a focus with
/// none (`UIAHandler/__init__.py` 1437 to 1444). The lookup's first step
/// to the parent waits past the timeout (`slow-parent`), and returns
/// before mockapp's wait ends.
fn a_timed_out_nearest_window_lookup_fails_at_the_timeout_with_one_call() {
    const TIMEOUT: Duration = Duration::from_millis(1_200);
    const SLOW_PARENT: Duration = Duration::from_millis(1_800);
    let mut fixture = Fixture::start("mockapp-rops-lookup-timed-out");
    let deep = fixture.focus_delivered("deep", "Deep button");
    let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
    let restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);
    fixture
        .app
        .send(&format!("slow-parent deep {}", SLOW_PARENT.as_millis()));
    let _ = verbatim_win32::calls::take();
    let lookup = verbatim_uia::nearest_window_lookup(deep.live().element());
    let calls = verbatim_win32::calls::take();
    let returned = common::now_us();
    let ended = {
        fixture.app.stamped_line("slow-parent started");
        fixture.app.stamped_line("slow-parent ended")
    };
    fixture.app.send("slow-parent deep 0");
    drop(restored);
    assert!(
        returned < ended,
        "the transaction timeout ended the lookup: it returned at {returned} us, after the wait ended at {ended} us"
    );
    match lookup {
        Err(error) => assert!(
            verbatim_uia::timed_out(&error),
            "the lookup failed by the timeout, not by {error}"
        ),
        Ok(found) => panic!("the lookup answered {found:?}, not its timeout"),
    }
    assert_eq!(
        calls,
        verbatim_model::CallCounts {
            uia: 1,
            msaa: 0,
            window_messages: 0,
            connections: 0,
        },
        "the lookup is the walk's only call"
    );
    fixture.app.quit();
}

/// A focus whose read fails is answered by the listener's read and the
/// outpost's completion as the focus, from its event, its only state
/// focused, whatever the event's cache says of its keyboard focus: NVDA's
/// last check reads the sender's keyboard focus live
/// (`shouldAllowUIAFocusEvent`), and once that has said it has the focus,
/// nothing NVDA does consults the event's cached value. Here the event's
/// cache is filled before the sender has the focus, the focus then moves to
/// it, raising no event, so that its live read says it has it, and the read
/// times out, every pattern request slow (`slow-patterns`) as in
/// `a_focus_whose_walk_times_out_is_reported_below_its_window`, which
/// reads a focus before it for the reason given there. Its chain goes on
/// from the parent window of mockapp's window, its nearest, no ancestor
/// read.
fn a_focus_whose_read_fails_is_answered_whatever_its_event_says_of_its_focus() {
    const TIMEOUT: Duration = Duration::from_millis(300);
    const SLOW_CALL: Duration = Duration::from_millis(40);
    let mut fixture = Fixture::start("mockapp-rops-failed-unfocused");
    let outpost = OutpostUnderTest::new(&fixture.app);
    let check = fixture.focus_delivered("check", "Remember");
    let before = outpost.uia_focus_answer(&check);
    assert_eq!(before.name(), Some("Remember"), "the focus before");
    outpost.settled();
    let deep = fixture.delivered("Deep button");
    assert_eq!(
        deep.live().element().has_keyboard_focus().ok(),
        Some(false),
        "the event's cache is filled before the sender has the keyboard focus"
    );
    fixture.app.send("set-focus deep");
    assert_eq!(
        deep.live().element().has_keyboard_focus().ok(),
        Some(true),
        "the sender has the keyboard focus, read live"
    );
    let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
    let restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);
    fixture
        .app
        .send(&format!("slow-patterns {}", SLOW_CALL.as_millis()));
    let (focus, _) = outpost.listener_focus(&deep);
    // Acknowledged once mockapp has answered the calls still queued.
    fixture.app.send("slow-patterns 0");
    drop(restored);
    let (outcome, calls) = outpost.complete_focus(focus);
    let focused = Focused::of(outcome, calls);
    assert_eq!(focused.name(), Some("Deep button"));
    assert_eq!(
        focused.states(),
        verbatim_model::StateSet::new().with(State::Focused),
        "answered as the focus, whatever its event's cache said"
    );
    assert_eq!(
        focused.ancestor_names(),
        [] as [Option<&str>; 0],
        "nothing above it, the chain going on from the parent window of mockapp's window"
    );
    outpost.settled();
    drop(outpost);
    fixture.app.quit();
}

/// The focus listener, the focus walk's caller, and the outpost handle a
/// walk that timed out: with every pattern request slow (`slow-patterns`),
/// so that filling an element's cache outlasts UIA's transaction timeout
/// while the walk to its nearest window and the live read of its keyboard
/// focus, which request no pattern, do not, the focus is reported from its
/// event, as NVDA lets a focus through whose read fails, its chain going on
/// from the parent window of mockapp's window, its nearest, as NVDA's
/// failed parent read goes on by `Window._get_parent`, so that window is
/// not in it, whether remote operations are on or off. (With every provider call slow, the walk to the nearest
/// window times out first, and the focus is dropped, as
/// `a_timed_out_nearest_window_lookup_fails_at_the_timeout_with_one_call`
/// shows.)
/// The timeout is short, and the requests only a little slow, since
/// mockapp goes on answering a timed-out program's calls, each that much
/// late, before it takes the next command.
fn a_focus_whose_walk_times_out_is_reported_below_its_window() {
    const TIMEOUT: Duration = Duration::from_millis(300);
    const SLOW_CALL: Duration = Duration::from_millis(40);
    for remote in [true, false] {
        let path = if remote { "remote" } else { "classic" };
        let mut fixture = Fixture::start(&format!("mockapp-rops-unknown-{path}"));
        let outpost = OutpostUnderTest::with_options(
            &fixture.app,
            OutpostOptions {
                remote_operations: remote,
            },
        );
        // A focus before, in the same window, read at mockapp's own pace:
        // the outpost probes the window for arbitration within that
        // request. (Here the
        // listener's read shares the outpost's process, whose UI Automation
        // answers a probe of the window that it has no provider once a
        // transaction with it has timed out; a listener of its own does not
        // touch the outpost's.)
        let check = fixture.focus_delivered("check", "Remember");
        let before = outpost.uia_focus_answer(&check);
        assert_eq!(before.name(), Some("Remember"), "{path}: the focus before");
        outpost.settled();
        let deep = fixture.focus_delivered("deep", "Deep button");
        let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
        let restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);

        fixture
            .app
            .send(&format!("slow-patterns {}", SLOW_CALL.as_millis()));
        // The listener's read runs in this process, under the timeout set
        // for it.
        let (focus, _) = outpost.listener_focus(&deep);
        // Acknowledged once mockapp has answered the calls still queued,
        // among them the rest of a program UIA stopped waiting for: until
        // then its window, busy, answers the outpost's probe that it has no
        // UIA provider.
        fixture.app.send("slow-patterns 0");
        drop(restored);
        let (outcome, calls) = outpost.complete_focus(focus);
        let focused = Focused::of(outcome, calls);
        assert_eq!(focused.name(), Some("Deep button"), "{path}");
        assert_eq!(
            focused.ancestor_names(),
            [] as [Option<&str>; 0],
            "{path}: nothing above it, the chain going on from the desktop"
        );
        outpost.settled();
        drop(outpost);
        fixture.app.quit();
    }
}

/// A focus whose walk's step to a parent fails, or finds no parent, below
/// the desktop root goes on from the parent window of its outermost
/// element's nearest window, as NVDA reads the window hierarchy when its
/// parent read fails (`NVDAObjects/UIA/__init__.py` 2142 to 2145,
/// `Window._get_parent`), never left unknown: the listener, which connects
/// to no window, names that window, here the desktop, the parent of the
/// focus's top-level window, and the outpost reports the focus with the
/// ancestors read and nothing above them. The listener's read is always
/// the classic walk, so remote operations, an outpost option, are left at
/// their default. Its classic read steps from the focus to its parent after
/// its nearest window has been found, as File Explorer's "Working on it..."
/// placeholder answers its properties after it has left the tree. UIA
/// hands the client no parent both when the provider's `Navigate` fails and
/// when it answers none (verified), so a step that fails with a code is
/// covered by the walk's own unit test.
fn a_focus_whose_parent_step_fails_goes_on_from_its_windows_parent() {
    use verbatim_model::WindowHandle;
    use verbatim_model::request::RouteEnd;
    use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
    // SAFETY: GetDesktopWindow has no preconditions.
    let desktop = unsafe { GetDesktopWindow() }.0 as isize;
    for case in ["fail", "none"] {
        let mut fixture = Fixture::start(&format!("mockapp-rops-parent-{case}"));
        let outpost = OutpostUnderTest::new(&fixture.app);
        // A focus before, in the same window, whose containers are known.
        let check = fixture.focus_delivered("check", "Remember");
        let before = outpost.uia_focus_answer(&check);
        assert_eq!(before.name(), Some("Remember"), "{case}: the focus before");
        outpost.settled();
        let deep = fixture.focus_delivered("deep", "Deep button");
        // Core names the focus's nearest window, which the listener's
        // check thread found at delivery, so the read's first step is its
        // walk's.
        let nearest = common::outpost::nearest_window(&deep);
        fixture.app.send(&format!("answer-parent deep {case}"));
        let (focus, _) = outpost.listener_focus_in(&deep, nearest);
        assert_eq!(
            (
                focus.object.ancestors.len(),
                focus.object.route.as_ref().map(|route| &route.end)
            ),
            (
                0,
                Some(&RouteEnd::ContinueFrom(WindowHandle(
                    desktop.cast_unsigned() as u64
                )))
            ),
            "{case}: the listener names the window its chain goes on from"
        );
        let (outcome, calls) = outpost.complete_focus(focus);
        let focused = Focused::of(outcome, calls);
        assert_eq!(focused.name(), Some("Deep button"), "{case}");
        assert_eq!(focused.ancestor_names(), [] as [Option<&str>; 0], "{case}");
        outpost.settled();
        drop(outpost);
        fixture.app.quit();
    }
}

/// mockapp's `slow-parent`: with `slow-parent deep 300 1`, "Deep button"'s
/// first raw-view step to its parent is answered at once and its second
/// 300 ms late, the wait bracketed by `slow-parent started` and
/// `slow-parent ended` lines on the run's clock, both inside the second
/// step's call, and both steps reach its parent, "Inner group". After
/// `slow-parent deep 0` the step is answered at once again: it prints
/// nothing, so the next line is the next command's acknowledgement.
fn a_slow_parent_answers_the_parent_step_late_after_the_steps_it_lets_pass() {
    let mut fixture = Fixture::start("mockapp-rops-slow-parent");
    let deep = fixture.find("Deep button");
    let walker = fixture.uia.raw_view_walker().expect("the raw-view walker");
    let parent_name = || {
        // SAFETY: the walker and the element are live COM objects.
        let parent = unsafe { walker.GetParentElement(&deep) }.expect("the step to the parent");
        // SAFETY: as above.
        unsafe { parent.CurrentName() }
            .expect("the parent's name")
            .to_string()
    };
    fixture.app.send("slow-parent deep 300 1");
    assert_eq!(parent_name(), "Inner group", "the step let pass");
    let second_from = common::now_us();
    assert_eq!(parent_name(), "Inner group", "the late step");
    let returned = common::now_us();
    let started = fixture.app.stamped_line("slow-parent started");
    let ended = fixture.app.stamped_line("slow-parent ended");
    assert!(
        second_from <= started && ended <= returned,
        "the wait, {started} to {ended}, is inside the second step, {second_from} to {returned}"
    );
    assert!(
        ended - started >= 300_000,
        "the wait, {started} to {ended}, lasts 300 ms"
    );
    fixture.app.send("slow-parent deep 0");
    assert_eq!(parent_name(), "Inner group", "the step restored");
    fixture.app.send("slow-parent deep 0");
    fixture.app.quit();
}

/// What the focus-now query answers for "Deep button" when the step from
/// its container "Inner group" to that container's parent answers
/// `answer`, after `setup`'s further mockapp commands, with remote
/// operations on or off: the focus's name, the names of its ancestors,
/// outermost first, and the UIA calls the read made.
fn focus_now_with_a_missing_grandparent(
    remote: bool,
    answer: &str,
    setup: &[&str],
) -> (Option<String>, Vec<Option<String>>, u32) {
    let path = if remote { "remote" } else { "classic" };
    let mut fixture = Fixture::start(&format!("mockapp-rops-now-{answer}-{path}"));
    let outpost = OutpostUnderTest::with_options(
        &fixture.app,
        OutpostOptions {
            remote_operations: remote,
        },
    );
    fixture.app.send("set-focus deep");
    fixture.app.send(&format!("answer-parent group2 {answer}"));
    // The focus is found before `setup`'s commands, since UIA's search
    // through the tree does not pass an element reporting a window handle
    // it does not host.
    outpost.read_focus_as(&fixture.find("Deep button"));
    for command in setup {
        fixture.app.send(command);
    }
    let (outcome, calls) = outpost.current_focus();
    let now = common::outpost::Focused::of(outcome, calls);
    drop(outpost);
    fixture.app.quit();
    let ancestors = now
        .ancestor_names()
        .into_iter()
        .map(|name| name.map(str::to_owned))
        .collect();
    (now.name().map(str::to_owned), ancestors, now.calls.uia)
}

/// A focus-now query whose remote program's walk ends at a missing parent
/// below the top-level window, which the program finds as the window
/// where its walk ends, goes on from the parent window of the outermost
/// element's nearest window, as NVDA reads the window hierarchy when its
/// parent read fails (`NVDAObjects/UIA/__init__.py` 2142 to 2145,
/// `Window._get_parent`): here the desktop, so the chain is the ancestors
/// read, and NVDA's too skips the top-level window. The read's UIA calls
/// are the program's, the focused element's read and the program, one
/// call each, and the foreground window's element, which a focus that met
/// no ancestor Core knows is read with, so a fallback to the classic walk,
/// which steps hop by hop, cannot pass for the program's answer.
fn a_focus_now_whose_program_finds_no_parent_below_the_window_goes_on_from_its_windows_parent() {
    assert_eq!(
        focus_now_with_a_missing_grandparent(true, "none", &[]),
        (
            Some("Deep button".to_owned()),
            vec![Some("Inner group".to_owned())],
            3
        )
    );
}

/// The same when the element above the missing parent, "Inner group", a
/// fragment element, reports a window handle it does not host, of a window
/// that no longer exists, so UIA reads it as that window's element, with
/// no name and no parent: the walk found a window handle but did not reach
/// a top-level window, so it goes on from that window's parent window,
/// which a window that no longer exists has none of, and the chain is the
/// element read. A walk is complete only when it reached the top.
fn a_focus_now_whose_program_ends_below_the_window_at_an_element_reporting_a_handle_goes_on_from_that_window()
 {
    assert_eq!(
        focus_now_with_a_missing_grandparent(true, "none", &["report-window group2"]),
        (Some("Deep button".to_owned()), vec![None], 3)
    );
}

/// The same with remote operations off: the outpost's classic walk's
/// step to a parent that fails, or answers none, below the desktop root
/// goes on from the parent window of the outermost element's nearest
/// window, the desktop here. UIA hands the client no parent both ways
/// (verified), so both are asked of the provider.
fn a_focus_now_whose_classic_walk_finds_no_parent_below_the_root_goes_on_from_its_windows_parent() {
    for answer in ["fail", "none"] {
        let (name, ancestors, _) = focus_now_with_a_missing_grandparent(false, answer, &[]);
        assert_eq!(
            (name, ancestors),
            (
                Some("Deep button".to_owned()),
                vec![Some("Inner group".to_owned())]
            ),
            "{answer}"
        );
    }
}

/// A focus whose walk's step to a parent fails has a chain that goes on
/// from the parent window of its window, here the desktop, so nothing is
/// above it: the next focus, inside it, meets that chain at it and is
/// reported with it as its outermost container, as NVDA's focus line,
/// built from the previous one where the two meet (`api.setFocusObject`),
/// keeps the failed focus's ancestry. Core names its committed focus first
/// among the ancestors it already knows, as NVDA's walk meets its focus
/// object, so the next focus's walk meets the group at its first step.
fn a_focus_inside_one_whose_parent_step_failed_meets_its_chain_there() {
    let mut fixture = Fixture::start("mockapp-rops-after-unknown");
    let outpost = OutpostUnderTest::new(&fixture.app);
    let group = fixture.focus_delivered("group2", "Inner group");
    // Core names the focus's nearest window, which the check thread found
    // at delivery, so the read's first parent step is its walk's.
    let nearest = common::outpost::nearest_window(&group);
    fixture.app.send("answer-parent group2 fail");
    let focused = outpost.uia_focus_answer_in(&group, nearest);
    assert_eq!(
        focused.ancestor_names(),
        [] as [Option<&str>; 0],
        "the group's chain: nothing above it"
    );
    outpost.settled();
    fixture.app.send("answer-parent group2 usual");
    let deep = fixture.focus_delivered("deep", "Deep button");
    let focused = outpost.uia_focus_answer(&deep);
    assert_eq!(focused.name(), Some("Deep button"));
    // The walk meets the group, the focus Core committed, at once.
    assert_eq!(focused.ancestor_names(), [] as [Option<&str>; 0]);
    assert_eq!(
        outpost.committed_ancestor_names(),
        [Some("Inner group".to_owned())]
    );
    outpost.settled();
    drop(outpost);
    fixture.app.quit();
}

/// Reading a list's or a tab control's selected item, the read the classic
/// focus walk makes for a selection container (`Uia::selected`),
/// fails when the application does not answer within UIA's transaction
/// timeout, never answering that nothing is selected: with every provider
/// call slow (`slow`), and with the window thread stalled (`stall`) for
/// longer than the timeout, returning before the stall ended. It fails as
/// well once the list is gone, with its provider's process. An element with
/// no `Selection` pattern still answers that nothing is selected.
fn a_selection_read_that_times_out_or_finds_the_list_gone_fails() {
    const TIMEOUT: Duration = Duration::from_millis(1000);
    const SLOW_CALL: Duration = Duration::from_millis(50);
    const STALL: Duration = Duration::from_millis(1500);
    let mut fixture = Fixture::start("mockapp-rops-selection-timeout");
    let request = fixture
        .uia
        .request::<Node>(Node::all_on())
        .expect("cache request");
    let read = |element: &Live| fixture.uia.selected(element, &request);
    let containers = [
        Live::new(fixture.find("Fruits")),
        Live::new(fixture.find("Pages")),
    ];
    let button = Live::new(fixture.find("Deep button"));
    assert_eq!(
        read(&containers[0])
            .expect("read")
            .expect("selected")
            .read()
            .name
            .as_deref(),
        Some("Banana")
    );
    assert!(
        read(&button).expect("read").is_none(),
        "no Selection pattern"
    );
    let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
    let restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);

    fixture.app.send(&format!("slow {}", SLOW_CALL.as_millis()));
    for container in &containers {
        let answer = read(container);
        assert_eq!(
            answer.as_ref().err().map(windows::core::Error::code),
            Some(hresult(UIA_E_TIMEOUT)),
            "slow: {answer:?}"
        );
    }
    fixture.app.send("slow 0");

    for container in &containers {
        fixture.app.stall(STALL);
        let answer = read(container);
        let returned = common::now_us();
        let ended = fixture.app.stall_ended(STALL);
        assert_eq!(
            answer.as_ref().err().map(windows::core::Error::code),
            Some(hresult(UIA_E_TIMEOUT)),
            "stalled: {answer:?}"
        );
        assert!(
            returned < ended,
            "the transaction timeout ended the read: it returned at {returned} us, after the stall ended at {ended} us"
        );
    }
    drop(restored);

    let Fixture { app, uia, .. } = fixture;
    // Returns once the process has exited.
    drop(app);
    for container in &containers {
        let answer = uia.selected(container, &request);
        assert_eq!(
            answer.as_ref().err().map(windows::core::Error::code),
            Some(hresult(UIA_E_ELEMENTNOTAVAILABLE)),
            "gone: {answer:?}"
        );
    }
}

/// Which of UIA's process-wide timeouts a [`ProcessTimeout`] sets.
#[derive(Clone, Copy)]
enum Kind {
    Connection,
    Transaction,
}

/// One of UIA's timeouts, set for a while and restored when dropped,
/// whether the test passed or not.
struct ProcessTimeout {
    client: IUIAutomation2,
    kind: Kind,
    usual: u32,
}

impl ProcessTimeout {
    fn set(client: &IUIAutomation2, kind: Kind, timeout: Duration) -> Self {
        let usual = Self::read(client, kind);
        let timeout = u32::try_from(timeout.as_millis()).expect("milliseconds");
        Self::write(client, kind, timeout).expect("set the timeout");
        Self {
            client: client.clone(),
            kind,
            usual,
        }
    }

    fn read(client: &IUIAutomation2, kind: Kind) -> u32 {
        match kind {
            // SAFETY: reading a timeout returns a plain integer.
            Kind::Connection => unsafe { client.ConnectionTimeout() },
            // SAFETY: as above.
            Kind::Transaction => unsafe { client.TransactionTimeout() },
        }
        .expect("the timeout")
    }

    fn write(client: &IUIAutomation2, kind: Kind, timeout: u32) -> windows::core::Result<()> {
        match kind {
            // SAFETY: setting a timeout takes a plain integer.
            Kind::Connection => unsafe { client.SetConnectionTimeout(timeout) },
            // SAFETY: as above.
            Kind::Transaction => unsafe { client.SetTransactionTimeout(timeout) },
        }
    }
}

impl Drop for ProcessTimeout {
    fn drop(&mut self) {
        let restored = Self::write(&self.client, self.kind, self.usual);
        if !std::thread::panicking() {
            restored.expect("restore the timeout");
        }
    }
}

/// A remote operation, and the classic reads, on an element whose process
/// has exited fail with `UIA_E_ELEMENTNOTAVAILABLE`, so the call ended on
/// the broken connection, not by waiting out a timeout, which ends a call
/// with `UIA_E_TIMEOUT`: the program's run, and the classic walk's step to
/// the parent, its keyboard focus read failing first and letting the focus
/// through, as NVDA's COM error rule does.
fn a_provider_that_has_exited_fails_at_once() {
    let mut fixture = Fixture::start("mockapp-rops-exited");
    let deep = fixture.focus("deep", "Deep button");
    let Fixture { app, uia, fill, .. } = fixture;
    // Returns once the process has exited.
    drop(app);
    let answer = focus_ancestry_remote(&uia, &query(&deep, &[], &fill));
    assert_eq!(
        answer.as_ref().err().and_then(execution_failure),
        Some(hresult(UIA_E_ELEMENTNOTAVAILABLE)),
        "{answer:?}"
    );
    let answer = focus_ancestry_classic(&uia, &query(&deep, &[], &fill));
    assert!(
        matches!(
            &answer,
            Ok(FocusAncestry::Focused(Ancestry {
                failed_hop: Some(FailedHop::Error(code)),
                ..
            })) if *code == hresult(UIA_E_ELEMENTNOTAVAILABLE)
        ),
        "{answer:?}"
    );
}

/// `forms_menu.cs`, compiled by mockapp's build script, showing a Windows
/// Forms window whose menu bar holds one menu item, "View", checked:
/// Windows Forms says a menu item is checked only in its legacy MSAA
/// state, which NVDA reads for menu items
/// (`verbatim_uia::map::wants_legacy_checked_state`). Every Windows 11 has
/// the .NET Framework that compiles and runs it. Closed through its window,
/// the process exiting, by [`close`](Self::close); ended on drop otherwise.
struct FormsMenu {
    child: Child,
    hwnd: HWND,
}

impl FormsMenu {
    /// Opens the window, titled `title`, and waits for the program's word
    /// that it is shown.
    fn open(title: &str) -> Self {
        common::contain_children();
        let mut child = Command::new(env!("MOCKAPP_FORMS_MENU"))
            .arg(title)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the Windows Forms program starts");
        let stdout = child.stdout.take().expect("its output");
        let (lines, received) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        let line = received
            .recv_timeout(common::WAIT_TIMEOUT)
            .expect("the window is shown");
        assert_eq!(line, "shown", "the program's word");
        let hwnd = common::find_window(title);
        Self { child, hwnd }
    }

    /// Closes the window and waits for the program to exit, which it must
    /// do cleanly.
    fn close(mut self) {
        // SAFETY: posting a message to a window handle is sound whatever
        // the handle; the window is the program's, live until it closes.
        unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
            .expect("the close message is posted");
        let handle = HANDLE(self.child.as_raw_handle());
        let timeout = u32::try_from(common::WAIT_TIMEOUT.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the child's process handle, live while `self` owns it.
        let waited = unsafe { WaitForSingleObject(handle, timeout) };
        assert_eq!(
            waited, WAIT_OBJECT_0,
            "the Windows Forms program did not exit"
        );
        let status = self.child.wait().expect("its exit is read");
        assert!(
            status.success(),
            "the Windows Forms program exited with {status}"
        );
    }
}

impl Drop for FormsMenu {
    fn drop(&mut self) {
        let killed = self.child.kill();
        let ended = self.child.wait();
        if !std::thread::panicking() {
            if let Err(error) = &killed {
                assert!(
                    matches!(self.child.try_wait(), Ok(Some(_))),
                    "the Windows Forms program {} could not be ended: {error}",
                    self.child.id()
                );
            }
            ended.expect("the Windows Forms program is reaped");
        }
    }
}

/// Gets `window`'s MSAA client object, as UI Automation's MSAA proxy does
/// first, and releases it at once.
fn client_object(window: HWND) -> windows::core::Result<()> {
    let mut object: Option<IAccessible> = None;
    // SAFETY: any window handle, a stale one failing the call; the out
    // pointer receives an `IAccessible` or stays `None`, and is dropped,
    // releasing it, when this returns.
    unsafe {
        AccessibleObjectFromWindow(
            window,
            OBJID_CLIENT.0.cast_unsigned(),
            &IAccessible::IID,
            (&raw mut object).cast::<*mut std::ffi::c_void>(),
        )
    }?;
    match object {
        Some(_) => Ok(()),
        None => Err(windows::core::Error::from(E_POINTER)),
    }
}

/// A Windows Forms menu item, which no pattern makes checkable, says it is
/// checked only in its legacy MSAA state. Its element can be imported into
/// a remote operation (found on 2026-10-17, Windows PowerShell 5.1's
/// Windows Forms on Windows 11 26200), so the focus read takes the remote
/// program, which reads that state in its one round trip: the checked and
/// focusable bits (`STATE_SYSTEM_CHECKED`, `STATE_SYSTEM_FOCUSABLE`), the
/// same bits the live read the listener made before answers. The classic
/// walk reads none, leaving the live read to its caller.
fn a_windows_forms_menu_item_is_checked_from_the_remote_read() {
    let title = common::unique_title("mockapp-rops-forms-menu");
    let forms = FormsMenu::open(&title);
    let uia = Uia::new().expect("Uia::new");
    // The program has no native UI Automation provider (it answers
    // `UiaRootObjectId` with 0), so UI Automation reads it through its MSAA
    // proxy. On GitHub's runners the first lookup has run past UI
    // Automation's timeout (`docs/flaky-tests.md`); which step is slow is
    // not yet known, so the window's first MSAA object and then the lookup
    // are each timed, and a failure names both. Neither is part of what
    // the test asserts, and both come before it.
    let started = Instant::now();
    let msaa = client_object(forms.hwnd);
    let msaa_took = started.elapsed();
    let started = Instant::now();
    let root = uia.window_live(forms.hwnd.0 as isize);
    let lookup_took = started.elapsed();
    let root = match (msaa, root) {
        (Ok(()), Ok(root)) => root,
        (msaa, root) => panic!(
            "the form's window was not read: its MSAA client object took {msaa_took:?} ({:?}), \
             then its UI Automation element {lookup_took:?} ({:?})",
            msaa,
            root.map(|_| ())
        ),
    };
    let value = VARIANT::from(BSTR::from("View"));
    let condition = uia
        .property_condition(UIA_NamePropertyId, &value)
        .expect("condition");
    let request = uia
        .request::<Node>(Node::all_on())
        .expect("the node's cache request");
    let view = root
        .find_first(TreeScope_Descendants, &condition, &request)
        .expect("the search")
        .expect("the menu item");
    let parts = view.read().parts(view.runtime_id());
    assert_eq!(parts.role, Role::MenuItem);
    assert!(
        wants_legacy_checked_state(parts.role, parts.states),
        "no pattern makes it checkable: {:?}",
        parts.states
    );

    let input: Cached<FocusInput> = view.narrow();
    let fill = Fill::new(
        &uia.request::<Ancestor>(Ancestor::all_on())
            .expect("the ancestors' cache request"),
    );
    let query = FocusQuery {
        require_focus: false,
        ..query(&input, &[], &fill)
    };
    let (answer, path) = focus_ancestry(&uia, &query, true).expect("the focus ancestry");
    assert!(matches!(path, verbatim_uia_rops::Path::Remote), "{path:?}");
    let ancestry = focused(Ok(answer), "remote");
    let legacy = ancestry.legacy_state.expect("read for a menu item");
    assert_eq!(legacy, Some(0x0010_0010), "checked and focusable");
    let classic = focused(focus_ancestry_classic(&uia, &query), "classic");
    assert_eq!(classic.legacy_state, None, "the classic walk reads none");

    let live = view
        .live()
        .element()
        .current_i32_ignoring_default(UIA_LegacyIAccessibleStatePropertyId)
        .expect("the legacy state's read");
    assert_eq!(live, legacy, "the live read answers the same");
    let mut states = parts.states;
    add_legacy_checked_state(&mut states, legacy);
    assert_eq!(
        states,
        parts.states.with(State::Checkable).with(State::Checked),
        "checked, from its legacy state {legacy:?}"
    );

    forms.close();
}

/// Runs this file's tests through the UIA test runner, which explains why
/// these binaries do not exit normally (`common/harness.rs`).
/// What the focus-now query answers for "Deep button" when a step to the
/// parent of its container "Inner group" waits past UIA's transaction
/// timeout (`slow-parent`), with remote operations on or off: the focus's
/// name and the names of its ancestors, outermost first. The classic walk's
/// first step, to "Inner group", times out too, since filling the parent's
/// cache steps on from it.
fn focus_now_with_a_slow_grandparent(remote: bool) -> (Option<String>, Vec<Option<String>>) {
    const TIMEOUT: Duration = Duration::from_millis(300);
    const SLOW_PARENT: Duration = Duration::from_millis(600);
    let path = if remote { "remote" } else { "classic" };
    let mut fixture = Fixture::start(&format!("mockapp-rops-now-slow-{path}"));
    let outpost = OutpostUnderTest::with_options(
        &fixture.app,
        OutpostOptions {
            remote_operations: remote,
        },
    );
    fixture.app.send("set-focus deep");
    outpost.read_focus_as(&fixture.find("Deep button"));
    let client: IUIAutomation2 = fixture.uia.client().cast().expect("IUIAutomation2");
    let restored = ProcessTimeout::set(&client, Kind::Transaction, TIMEOUT);
    fixture
        .app
        .send(&format!("slow-parent group2 {}", SLOW_PARENT.as_millis()));
    let (outcome, calls) = outpost.current_focus();
    drop(restored);
    let now = common::outpost::Focused::of(outcome, calls);
    drop(outpost);
    fixture.app.quit();
    (
        now.name().map(str::to_owned),
        now.ancestor_names()
            .into_iter()
            .map(|name| name.map(str::to_owned))
            .collect(),
    )
}

/// The outpost's own classic walk whose step to a parent times out goes on
/// from the parent window of its outermost element's nearest window, by
/// that window's own object read live, as any failed step does and as
/// NVDA's parent read falls back to `Window._get_parent`: here the desktop,
/// so the focus has no ancestor. Completed by plain windows from that
/// nearest window, as a cut walk is, mockapp's window would be its one
/// ancestor.
fn a_failed_uia_ancestry_continues_from_the_parent_window_live() {
    assert_eq!(
        focus_now_with_a_slow_grandparent(false),
        (Some("Deep button".to_owned()), Vec::new())
    );
}

/// The same with remote operations on: the program, one transaction, fails
/// by UIA's transaction timeout, and the focus's chain goes on from the
/// parent window of its nearest window, mockapp's, here the desktop, so it
/// has no ancestor. Completed by plain windows, as before, mockapp's window
/// would be its one ancestor.
fn a_failed_remote_program_continues_from_the_parent_window_live() {
    assert_eq!(
        focus_now_with_a_slow_grandparent(true),
        (Some("Deep button".to_owned()), Vec::new())
    );
}

#[expect(clippy::too_many_lines, reason = "the list of this binary's tests")]
fn main() {
    harness::run_isolated(&[
        (
            "a_windows_forms_menu_item_is_checked_from_the_remote_read",
            a_windows_forms_menu_item_is_checked_from_the_remote_read,
        ),
        (
            "a_navigation_step_reads_the_same_both_ways",
            a_navigation_step_reads_the_same_both_ways,
        ),
        (
            "a_deep_chain_reads_the_same_both_ways",
            a_deep_chain_reads_the_same_both_ways,
        ),
        (
            "a_remotely_read_element_without_validity_reads_valid_with_no_failed_read",
            a_remotely_read_element_without_validity_reads_valid_with_no_failed_read,
        ),
        (
            "a_list_and_a_tab_control_read_no_selected_child",
            a_list_and_a_tab_control_read_no_selected_child,
        ),
        (
            "a_focus_whose_selected_item_is_gone_is_reported_without_it",
            a_focus_whose_selected_item_is_gone_is_reported_without_it,
        ),
        (
            "a_combo_box_reads_its_selected_item_only_without_the_value_pattern",
            a_combo_box_reads_its_selected_item_only_without_the_value_pattern,
        ),
        (
            "the_walk_stops_at_a_known_ancestor_or_the_depth_limit",
            the_walk_stops_at_a_known_ancestor_or_the_depth_limit,
        ),
        (
            "an_element_that_lost_the_focus_returns_early",
            an_element_that_lost_the_focus_returns_early,
        ),
        (
            "a_stalled_provider_holds_execute_until_the_transaction_timeout",
            a_stalled_provider_holds_execute_until_the_transaction_timeout,
        ),
        (
            "a_provider_that_has_exited_fails_at_once",
            a_provider_that_has_exited_fails_at_once,
        ),
        (
            "a_focus_walk_that_times_out_fails",
            a_focus_walk_that_times_out_fails,
        ),
        (
            "a_focus_whose_walk_times_out_is_reported_below_its_window",
            a_focus_whose_walk_times_out_is_reported_below_its_window,
        ),
        (
            "a_timed_out_nearest_window_lookup_fails_at_the_timeout_with_one_call",
            a_timed_out_nearest_window_lookup_fails_at_the_timeout_with_one_call,
        ),
        (
            "a_focus_whose_read_fails_is_answered_whatever_its_event_says_of_its_focus",
            a_focus_whose_read_fails_is_answered_whatever_its_event_says_of_its_focus,
        ),
        (
            "a_focus_whose_parent_step_fails_goes_on_from_its_windows_parent",
            a_focus_whose_parent_step_fails_goes_on_from_its_windows_parent,
        ),
        (
            "a_slow_parent_answers_the_parent_step_late_after_the_steps_it_lets_pass",
            a_slow_parent_answers_the_parent_step_late_after_the_steps_it_lets_pass,
        ),
        (
            "a_focus_now_whose_program_finds_no_parent_below_the_window_goes_on_from_its_windows_parent",
            a_focus_now_whose_program_finds_no_parent_below_the_window_goes_on_from_its_windows_parent,
        ),
        (
            "a_focus_now_whose_program_ends_below_the_window_at_an_element_reporting_a_handle_goes_on_from_that_window",
            a_focus_now_whose_program_ends_below_the_window_at_an_element_reporting_a_handle_goes_on_from_that_window,
        ),
        (
            "a_focus_now_whose_classic_walk_finds_no_parent_below_the_root_goes_on_from_its_windows_parent",
            a_focus_now_whose_classic_walk_finds_no_parent_below_the_root_goes_on_from_its_windows_parent,
        ),
        (
            "a_failed_uia_ancestry_continues_from_the_parent_window_live",
            a_failed_uia_ancestry_continues_from_the_parent_window_live,
        ),
        (
            "a_failed_remote_program_continues_from_the_parent_window_live",
            a_failed_remote_program_continues_from_the_parent_window_live,
        ),
        (
            "a_focus_inside_one_whose_parent_step_failed_meets_its_chain_there",
            a_focus_inside_one_whose_parent_step_failed_meets_its_chain_there,
        ),
        (
            "a_selection_read_that_times_out_or_finds_the_list_gone_fails",
            a_selection_read_that_times_out_or_finds_the_list_gone_fails,
        ),
        (
            "a_cells_table_is_read_alike_by_the_program_and_the_classic_way",
            a_cells_table_is_read_alike_by_the_program_and_the_classic_way,
        ),
    ]);
}

/// A cell's table is answered alike by the program and the classic walk,
/// for the focus and a navigation step's neighbour; a
/// grid's other cell is in the same table and another grid's is not, and
/// nothing is read of an element that is no cell or when the theme leaves
/// cell coordinates out.
fn a_cells_table_is_read_alike_by_the_program_and_the_classic_way() {
    use verbatim_uia::NodeGates;

    let mut fixture = Fixture::with("mockapp-grid-tables", "grid.json");
    let both = |fixture: &Fixture, input: &Cached<FocusInput>, is_cell: bool| {
        let query = FocusQuery {
            is_cell: Some(is_cell),
            ..query(input, &[], &fixture.fill)
        };
        let remote = focused(focus_ancestry_remote(&fixture.uia, &query), "remote");
        let classic = focused(focus_ancestry_classic(&fixture.uia, &query), "classic");
        assert_eq!(remote.element_table, classic.element_table);
        remote
    };
    let first = fixture.focus("first", "First");
    let first_table = both(&fixture, &first, true)
        .element_table
        .expect("a cell has a table");
    let second = fixture.focus("second", "Second");
    assert_eq!(
        both(&fixture, &second, true).element_table,
        Some(first_table)
    );
    let other = fixture.focus("other", "Other");
    let other_table = both(&fixture, &other, true).element_table;
    assert!(other_table.is_some());
    assert_ne!(other_table, Some(first_table));

    let plain = fixture.focus("plain", "Plain");
    assert_eq!(both(&fixture, &plain, false).element_table, None);

    // The theme leaves cell coordinates out: the program reads no table.
    let off = Fill::new(
        &fixture
            .uia
            .request::<Ancestor>(verbatim_uia::AncestorGates {
                node: NodeGates {
                    cell: None,
                    ..Node::all_on()
                },
                ..Ancestor::all_on()
            })
            .expect("the cache request"),
    );
    let second = fixture.focus("second", "Second");
    let query_off = FocusQuery {
        element_fill: &off,
        is_cell: Some(true),
        ..query(&second, &[], &fixture.fill)
    };
    assert_eq!(
        focused(focus_ancestry_remote(&fixture.uia, &query_off), "remote").element_table,
        None
    );

    // A neighbour's table, each way.
    let from = fixture.find_node("First");
    let nodes = Fill::new(
        &fixture
            .uia
            .request::<Node>(Node::all_on())
            .expect("the node's cache request"),
    );
    let from = (from.live().element(), from.read().role.hwnd);
    let next = (verbatim_model::batch::Relation::NextSibling, &nodes);
    let remote = related_step(&fixture.uia, from, next, true);
    let classic = related_step(&fixture.uia, from, next, false);
    assert_eq!(remote.table, Some(first_table));
    assert_eq!(classic.table, Some(first_table));
    fixture.app.quit();
}
