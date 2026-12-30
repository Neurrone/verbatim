//! The decisions a walk and a focus event's read make, fed their facts.

use std::convert::Infallible;
use verbatim_windows_calls::api::msaa::numbers::role;

use verbatim_model::objects::{MsaaIds, ProviderAnswer, objid};
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_protocol::peer::batch::Verdict;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd as WalkEnd;
use verbatim_protocol::peer::{AppFailure, NoAnswer, ProcessKey, ProcessRun, ServedBy};

use super::choice::{
    Above, Api, ApiChoice, Focused, Into, WalkStep, after_failed_parent, api_of, into_window,
    names_a_list, probed, redirected, walk_step,
};
use crate::answers::windows::AskedProvider;
use crate::platform::Value;

/// A console's provider is used only when its text area shows one
/// visible range whose font name is a string, NVDA's formatted console
/// (`UIAHandler/utils.py` 337 to 396); any other answer, a miss
/// included, reads it through MSAA. The listener, which makes no
/// connection, counts it unchecked.
#[test]
fn a_consoles_provider_is_used_only_when_it_reports_formatting() {
    use verbatim_model::window::ServingProcess;
    use verbatim_protocol::peer::Time;
    use verbatim_protocol::peer::fixtures::raw_window;
    use verbatim_windows_calls::api::uia::{ConditionValue, TreeStep};
    use verbatim_windows_calls::utf16::Utf16;

    use super::{AUTOMATION_ID_TEXT_AREA, probe};
    use crate::platform::{CallError, Condition, GoneBy, WindowNow};
    use crate::scripted::{Scripted, el, scripted, scripted_listener, window_now};
    use verbatim_windows_calls::api::uia::numbers::attribute::FONT_NAME;

    let console = WindowHandle::of::<40>();
    let facts = Some(WindowNow {
        raw: raw_window("ConsoleWindowClass"),
        process: ServingProcess::Process(Pid::of::<70>()),
        program: Pid::of::<71>(),
        ..window_now()
    });
    let world = |platform: &mut Scripted| {
        let script = platform.world();
        script.now(Time(0));
        script.provider(console, Ok::<_, CallError>(AskedProvider::Provider));
        script.window(console, facts.clone());
        script.program(Pid::of::<71>(), None);
    };
    let text_area = Condition::Property(
        crate::values::uia::AUTOMATION_ID,
        ConditionValue::Text(Utf16::from(AUTOMATION_ID_TEXT_AREA)),
    );
    let reads_text = |platform: &mut Scripted, ranges: Vec<&'static str>, font: Value| {
        let script = platform.world();
        script.window_element(console, &[], Ok::<_, CallError>(el("console")));
        let area = Ok::<_, CallError>(Some(el("text area")));
        script.walk(el("console"), TreeStep::FirstChild, &text_area, &[], area);
        let ranges = ranges.into_iter().map(el).collect::<Vec<_>>();
        script.visible(el("text area"), Ok::<_, CallError>(Some(ranges)));
        script.attribute(el("range"), FONT_NAME, Ok::<_, CallError>(font));
    };
    let answer = |platform: &mut Scripted| {
        let seen = platform.seen_window(console);
        let seen = seen.expect("judged").expect("a window");
        probe(platform, &seen).expect("a probe").answer
    };

    let mut formatted = scripted();
    world(&mut formatted);
    reads_text(
        &mut formatted,
        vec!["range"],
        Value::Text("Consolas".to_owned()),
    );
    assert_eq!(answer(&mut formatted), ProviderAnswer::Provider);

    let mut unformatted = scripted();
    world(&mut unformatted);
    reads_text(&mut unformatted, vec!["range"], Value::Absent);
    assert_eq!(answer(&mut unformatted), ProviderAnswer::NoProvider);

    let mut two_ranges = scripted();
    world(&mut two_ranges);
    let script = two_ranges.world();
    script.window_element(console, &[], Ok::<_, CallError>(el("console")));
    let area = Ok::<_, CallError>(Some(el("text area")));
    script.walk(el("console"), TreeStep::FirstChild, &text_area, &[], area);
    let ranges = Some(vec![el("range"), el("other range")]);
    script.visible(el("text area"), Ok::<_, CallError>(ranges));
    assert_eq!(answer(&mut two_ranges), ProviderAnswer::NoProvider);

    let mut unreadable = scripted();
    world(&mut unreadable);
    let gone = Err::<verbatim_windows_calls::object::ObjectId, _>(CallError::Gone(GoneBy::Check));
    unreadable.world().window_element(console, &[], gone);
    assert_eq!(answer(&mut unreadable), ProviderAnswer::NoProvider);

    let mut listener = scripted_listener();
    world(&mut listener);
    assert_eq!(answer(&mut listener), ProviderAnswer::Provider);
}

const WINDOW: WindowHandle = WindowHandle::of::<22>();
const OTHER: WindowHandle = WindowHandle::of::<23>();

const fn verdict(window: WindowHandle, backend: Backend) -> Verdict {
    Verdict { window, backend }
}

/// A hung window is read by plain calls whatever its class or Core's
/// verdict says, and is not probed: NVDA returns before any API class
/// once `isHungAppWindow` is true (`nvda/source/NVDAObjects/window/__init__.py`
/// 97 to 98).
#[test]
fn a_hung_window_is_read_plain_whatever_else_is_known() {
    let sent = [verdict(WINDOW, Backend::Uia)];
    assert_eq!(
        api_of(WINDOW, true, Some(Backend::Uia), &sent),
        ApiChoice::Plain
    );
    assert_eq!(api_of(WINDOW, true, None, &[]), ApiChoice::Plain);
}

/// The rules on a window decide before Core's verdict on it, as NVDA's
/// `isUIAWindow` judges its class lists before its cached answer and
/// its probe (`nvda/source/NVDAObjects/window/__init__.py` 113 to 116,
/// `nvda/source/UIAHandler/__init__.py` 1344 to 1361).
#[test]
fn a_rule_on_a_window_decides_before_a_verdict() {
    let sent = [verdict(WINDOW, Backend::Msaa)];
    let by_rules = Some(Backend::Uia);
    assert_eq!(
        api_of(WINDOW, false, by_rules, &sent),
        ApiChoice::Of(Backend::Uia)
    );
}

/// Core's verdict on the window decides when no rule does; a
/// verdict on another window decides nothing, and with none the window
/// is probed, as NVDA asks `UiaHasServerSideProvider` when its cache has
/// no answer (`nvda/source/UIAHandler/__init__.py` 1344 to 1361).
#[test]
fn a_verdict_on_the_window_decides_before_a_probe() {
    let sent = [verdict(OTHER, Backend::Msaa), verdict(WINDOW, Backend::Uia)];
    assert_eq!(
        api_of(WINDOW, false, None, &sent),
        ApiChoice::Of(Backend::Uia)
    );
    let elsewhere = [verdict(OTHER, Backend::Uia)];
    assert_eq!(api_of(WINDOW, false, None, &elsewhere), ApiChoice::Probe);
    assert_eq!(api_of(WINDOW, false, None, &[]), ApiChoice::Probe);
}

/// A probe that found a provider reads the window through UI
/// Automation; one that found none, timed out or failed reads it
/// through MSAA, as NVDA's helper answers "no provider" on a cancelled
/// or failed call (`docs/parity/backends.md`, "The UIA provider
/// probe").
#[test]
fn a_probe_decides_ui_automation_only_for_a_provider() {
    assert_eq!(probed(ProviderAnswer::Provider), Backend::Uia);
    for answer in [
        ProviderAnswer::NoProvider,
        ProviderAnswer::TimedOut,
        ProviderAnswer::Failed,
    ] {
        assert_eq!(probed(answer), Backend::Msaa, "{answer:?}");
    }
    for backend in [Backend::Uia, Backend::Msaa] {
        assert_eq!(probed(ProviderAnswer::ByRule(backend)), backend);
    }
}

/// A step into a window keeps the object it reached when that is in the
/// window's API, and otherwise takes the window's own element or its
/// client object (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 564 to 578); a hung window is read plain, and the listener's walk
/// stops at a window read through MSAA (ADR 0003, "A UI Automation
/// focus read").
#[test]
fn a_step_into_a_window_reaches_its_apis_object() {
    let uia = Api::Of(Backend::Uia);
    let msaa = Api::Of(Backend::Msaa);
    let cases = [
        (Api::Plain, Some((Backend::Uia, 1)), false, Into::Plain),
        (uia, Some((Backend::Uia, 1)), false, Into::Reached(1)),
        (msaa, Some((Backend::Msaa, 1)), true, Into::Reached(1)),
        (uia, Some((Backend::Msaa, 1)), false, Into::Element),
        (uia, None, true, Into::Element),
        (msaa, Some((Backend::Uia, 1)), false, Into::Object),
        (msaa, None, false, Into::Object),
        (msaa, Some((Backend::Uia, 1)), true, Into::Stop),
        (msaa, None, true, Into::Stop),
    ];
    for (api, reached, stops, into) in cases {
        assert_eq!(
            into_window(api, reached, stops),
            into,
            "{api:?} {reached:?} {stops}"
        );
    }
}

const fn ids(object: i32, child: i32) -> MsaaIds {
    MsaaIds {
        window: WINDOW,
        object,
        child,
    }
}

const LIST: Value = Value::I4(role::LIST);

/// A focus event at child 0 of an object whose role is a list, or on
/// the client object of a window whose class holds `SysListView32`, may
/// be about its focused child; any other may not
/// (`nvda/source/IAccessibleHandler/__init__.py` 741 to 743).
#[test]
fn a_focus_on_a_list_or_a_list_views_client_may_be_redirected() {
    let cases = [
        (ids(objid::CLIENT, 0), Some(&LIST), Some("Static"), true),
        (ids(3, objid::WINDOW), Some(&LIST), None, true),
        // The role is not a list's, or is of a child.
        (
            ids(3, objid::WINDOW),
            Some(&Value::I4(role::LISTITEM)),
            Some("Static"),
            false,
        ),
        (ids(3, objid::WINDOW), None, Some("Static"), false),
        (ids(3, 2), Some(&LIST), Some("Static"), false),
        // A list view's client, at any child.
        (ids(objid::CLIENT, 2), None, Some("SysListView32"), true),
        (
            ids(objid::CLIENT, 0),
            None,
            Some("WindowsForms10.SysListView32.app"),
            true,
        ),
        // A list view's object other than its client.
        (
            ids(objid::WINDOW, objid::WINDOW),
            None,
            Some("SysListView32"),
            false,
        ),
        (ids(objid::CLIENT, 0), None, None, false),
    ];
    for (ids, role, class, list) in cases {
        assert_eq!(
            names_a_list(ids, role, class),
            list,
            "{ids:?} {role:?} {class:?}"
        );
    }
}

/// A list's focus redirects the event to an integer child above 0
/// other than the event's, as NVDA builds its `realObj`; an object of
/// its own (child 0), the event's own child, a focus in another window
/// or one that could not be read redirect nothing
/// (`nvda/source/IAccessibleHandler/__init__.py` 744 to 757).
#[test]
fn a_lists_focused_child_redirects_the_event() {
    let focused = |child, window| Some(Focused { child, window });
    let here = Some(WINDOW);
    assert_eq!(redirected(ids(objid::CLIENT, 0), focused(1, here)), Some(1));
    assert_eq!(redirected(ids(objid::CLIENT, 2), focused(1, here)), Some(1));
    assert_eq!(redirected(ids(objid::CLIENT, 0), focused(0, here)), None);
    assert_eq!(redirected(ids(objid::CLIENT, 1), focused(1, here)), None);
    assert_eq!(
        redirected(ids(objid::CLIENT, 0), focused(1, Some(OTHER))),
        None
    );
    assert_eq!(redirected(ids(objid::CLIENT, 0), focused(1, None)), None);
    assert_eq!(redirected(ids(objid::CLIENT, 0), None), None);
}

const NOTEPAD: ServedBy = ServedBy::Process(ProcessKey::Run(ProcessRun {
    pid: Pid::of::<8120>(),
    created: 1,
}));
const HOST: ServedBy = ServedBy::Process(ProcessKey::Run(ProcessRun {
    pid: Pid::of::<7000>(),
    created: 1,
}));
const TOP: WindowHandle = WindowHandle::of::<30>();
const CHILD: WindowHandle = WindowHandle::of::<31>();

const fn node(process: ServedBy) -> Above<&'static str> {
    Above::Node {
        node: "above",
        process,
    }
}

/// A walk takes each container of its own process, as NVDA's walk up
/// the focus's containers does (`nvda/source/api.py` 109 to 147), and
/// ends at the top and at the desktop, which NVDA reaches as its last
/// container.
#[test]
fn a_walk_takes_its_processs_containers_to_the_top() {
    let step = |above| walk_step(Some(NOTEPAD), (CHILD, TOP), above);
    assert_eq!(step(node(NOTEPAD)), WalkStep::Take("above"));
    assert_eq!(
        step(node(ServedBy::Plain)),
        WalkStep::End(WalkEnd::Exhausted)
    );
    assert_eq!(step(Above::Top), WalkStep::End(WalkEnd::Exhausted));
}

/// A walk ends at the edge of its subject's process: past a top-level
/// window the top, and below one a boundary the chain goes on from by
/// plain windows (ADR 0003, "A UI Automation focus read"); a node of
/// another process, or of one not known to be its own, is not taken.
#[test]
fn a_walk_ends_at_the_edge_of_its_process() {
    let from_top = walk_step(Some(NOTEPAD), (TOP, TOP), node(HOST));
    assert_eq!(from_top, WalkStep::End(WalkEnd::Exhausted));
    let from_child = walk_step(Some(NOTEPAD), (CHILD, TOP), node(HOST));
    assert_eq!(from_child, WalkStep::End(WalkEnd::ProcessBoundary));
    let unread = walk_step(Some(NOTEPAD), (CHILD, TOP), node(ServedBy::Unreadable));
    assert_eq!(unread, WalkStep::End(WalkEnd::ProcessBoundary));
    // Two processes that cannot be read are not known to be one.
    let unread = ServedBy::Unreadable;
    let both_unread = walk_step(Some(unread), (CHILD, TOP), node(unread));
    assert_eq!(both_unread, WalkStep::End(WalkEnd::ProcessBoundary));
    let plain = Above::Plain {
        at: OTHER,
        process: HOST,
    };
    let crossed = walk_step(Some(NOTEPAD), (CHILD, TOP), plain);
    assert_eq!(crossed, WalkStep::<&str>::End(WalkEnd::ProcessBoundary));
}

/// A walk past the edge takes the window it found there, whether or not the
/// process that serves its start can be read.
#[test]
fn a_walk_past_the_edge_takes_the_window_above() {
    for from in [NOTEPAD, ServedBy::Unreadable] {
        let step = walk_step(Some(from), (CHILD, TOP), Above::PastEdge("above"));
        assert_eq!(step, WalkStep::Take("above"), "{from:?}");
    }
}

/// Within its process, a walk ends at a hung window, which the chain
/// goes on from by plain calls, as NVDA reads a hung window as a plain
/// window (`nvda/source/NVDAObjects/window/__init__.py` 97 to 98), and
/// the listener's at a window read through MSAA, which the outpost goes
/// on from (ADR 0003, "A UI Automation focus read").
#[test]
fn a_walk_ends_at_a_hung_window_and_the_listeners_at_an_msaa_one() {
    let plain = Above::Plain {
        at: OTHER,
        process: NOTEPAD,
    };
    let hung = walk_step(Some(NOTEPAD), (CHILD, TOP), plain);
    assert_eq!(hung, WalkStep::<&str>::End(WalkEnd::PlainFrom(OTHER)));
    let msaa = Above::Msaa {
        at: OTHER,
        process: NOTEPAD,
    };
    let stopped = walk_step(Some(NOTEPAD), (CHILD, TOP), msaa);
    assert_eq!(stopped, WalkStep::<&str>::End(WalkEnd::Msaa(OTHER)));
}

/// A step up not answered in time ends the walk, naming the window above,
/// unless the subject itself is at its top-level window with nothing taken,
/// when the step's failure is the walk's.
#[test]
fn a_step_up_not_answered_in_time_ends_the_walk_naming_the_window_above() {
    let why = NoAnswer::Failed(AppFailure::TimedOut);
    let above = || Ok::<_, Infallible>(Some(TOP));
    let on = Ok(Some(WalkEnd::ParentFailed {
        why,
        from: Some(TOP),
    }));
    assert_eq!(after_failed_parent(0, (CHILD, TOP), why, above), on);
    assert_eq!(after_failed_parent(1, (TOP, TOP), why, above), on);
    assert_eq!(
        after_failed_parent(1, (CHILD, TOP), why, || Ok::<_, Infallible>(None)),
        Ok(Some(WalkEnd::ParentFailed { why, from: None }))
    );
    // A walk that fails with the read asks for no parent window.
    let unread = || -> Result<_, Infallible> { panic!("the parent window is read") };
    assert_eq!(after_failed_parent(0, (TOP, TOP), why, unread), Ok(None));
}
