//! Each call Verbatim makes that fills a cache answers when the element it
//! starts from, or the one it would answer, has gone, and none ends the
//! process, as `GetChildrenBuildCache` does, which Verbatim therefore never
//! calls (`experiments/a-ranges-children-with-a-cache-end-the-process-when-one-has-gone`).
//! nextest gives each test a process of its own, so one that ended it would
//! name its call.
//!
//! Left out is `GetRootElementBuildCache`, whose element, the desktop's, does
//! not go.

use std::sync::mpsc;

use verbatim_live::reader::platform::WinPlatform;
use verbatim_model::WindowHandle;
use verbatim_reader_rules_rewrite::platform::{Access, Call, CallError, Condition, Value, cached};
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_uia::{ElementExt as _, Uia};
use verbatim_windows_calls::api::uia::{ConditionValue, TreeStep, UiaPropertyId};
use verbatim_windows_calls::utf16::Utf16;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationTextPattern, IUIAutomationTextRange3, TreeScope_Descendants,
    UIA_AutomationIdPropertyId, UIA_TextPatternId,
};
use windows::core::{BSTR, Interface as _};

use super::named;
use crate::common::{Api, Child, MockApp, OwnWindow, WAIT, bring_to_front, on_platform};

/// What is read of an element answered: what Verbatim asks of any.
const CACHE: &[UiaPropertyId] = &[uia::CONTROL_TYPE, uia::AUTOMATION_ID, uia::NATIVE_WINDOW];

/// How a call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// It answered an element.
    Element,
    /// It answered that there is none.
    None,
    /// It failed as on an element that has gone.
    Gone,
    /// It failed otherwise.
    Failed,
}

#[expect(clippy::needless_pass_by_value, reason = "what a call answered")]
fn ended<T>(answer: Call<Option<T>>) -> Ended {
    match answer {
        Ok(Some(_)) => Ended::Element,
        Ok(None) => Ended::None,
        Err(CallError::Gone(_)) => Ended::Gone,
        Err(
            CallError::Failed(_) | CallError::Refused | CallError::Defect | CallError::Missed(_),
        ) => Ended::Failed,
    }
}

/// How `then` ends on a platform, given what `first` found of `app` there
/// before `change` was made to it.
fn after<T>(
    app: &mut MockApp,
    first: impl FnOnce(&mut WinPlatform, WindowHandle) -> T + Send + 'static,
    change: &str,
    then: impl FnOnce(&mut WinPlatform, T) -> Ended + Send + 'static,
) -> Ended {
    let window = app.window();
    let (tell, told) = mpsc::channel();
    let (go, gone) = mpsc::channel();
    let ended = std::thread::spawn(move || {
        on_platform(move |platform| {
            let found = first(platform, window);
            tell.send(()).expect("the test waits");
            gone.recv_timeout(WAIT).expect("the change is made");
            then(platform, found)
        })
    });
    told.recv_timeout(WAIT).expect("the platform finds it");
    app.apply(change);
    go.send(()).expect("the platform waits");
    ended.join().expect("the platform answers")
}

/// How `step` from the element `from` ends once `gone` has gone where it
/// stands, which its parent still lists.
fn stepped(
    from: &'static str,
    step: TreeStep,
    view: impl FnOnce() -> Condition + Send + 'static,
    gone: &'static str,
) -> Ended {
    after(
        &mut MockApp::start_page(),
        move |platform, window| named(platform, window, from, &[]),
        &format!("disconnect {gone}"),
        move |platform, start| ended(platform.walk(&start, step, &view(), CACHE)),
    )
}

/// A step that reaches an element that has gone, and one from such an element.
#[track_caller]
fn assert_step(step: TreeStep, from: &'static str, to: &'static str, expected: (Ended, Ended)) {
    let reached = stepped(from, step, || Condition::Raw, to);
    let left = stepped(from, step, || Condition::Raw, from);
    assert_eq!((reached, left), expected);
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_parent_answers() {
    assert_step(
        TreeStep::Parent,
        "apple",
        "inner",
        (Ended::Gone, Ended::None),
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_next_sibling_answers() {
    assert_step(TreeStep::Next, "fruit", "bread", (Ended::Gone, Ended::None));
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_previous_sibling_answers() {
    assert_step(
        TreeStep::Previous,
        "bread",
        "fruit",
        (Ended::Gone, Ended::None),
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_first_child_answers() {
    assert_step(
        TreeStep::FirstChild,
        "inner",
        "apple",
        (Ended::Gone, Ended::None),
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_last_child_answers() {
    assert_step(
        TreeStep::LastChild,
        "inner",
        "pear",
        (Ended::Gone, Ended::None),
    );
}

/// The nearest ancestor a condition matches: that ancestor gone, one below it
/// gone, and the start gone, which fails with `E_FAIL`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_normalize_answers() {
    let list = || {
        Condition::Property(
            uia::AUTOMATION_ID,
            ConditionValue::Text(Utf16::from("list")),
        )
    };
    let ends =
        ["list", "inner", "apple"].map(|gone| stepped("apple", TreeStep::Normalize, list, gone));
    assert_eq!(ends, [Ended::Gone, Ended::Gone, Ended::Failed]);
}

/// The cache of an element that has gone, filled again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_cache_filled_again_answers() {
    let end = after(
        &mut MockApp::start_page(),
        |platform, window| named(platform, window, "news", &[]),
        "disconnect news",
        |platform, news| ended(platform.refresh(&news, CACHE).map(Some)),
    );
    assert_eq!(end, Ended::Gone);
}

/// The element around a range, here the link the range is in.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_enclosing_element_answers() {
    let end = after(
        &mut MockApp::start_page(),
        |platform, window| {
            let page = named(platform, window, "page", &[]);
            let news = named(platform, window, "news", &[]);
            let pattern = platform.text_pattern(&page).expect("a read");
            let inside = platform.range_of_child(&pattern.expect("a text"), &news);
            inside.expect("a read").expect("a range")
        },
        "disconnect news",
        |platform, inside| ended(platform.enclosing_element(&inside, CACHE)),
    );
    assert_eq!(end, Ended::Gone);
}

/// A search below an element, for one that has gone, below one that has and
/// from one that has: it finds none each time.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
#[expect(unsafe_code, reason = "a cache request is a raw COM call")]
fn a_search_answers() {
    let found = |from: &'static str, gone: &'static str| {
        let mut app = MockApp::start_page();
        let client = Uia::new().expect("a client");
        // SAFETY: a live client, asked for a request of its own.
        let request = unsafe { client.client().CreateCacheRequest() };
        let request = request.expect("a request");
        let window = client.window_live(isize::from(app.window()));
        let window = window.expect("mockapp's window");
        let id = |id: &str| {
            let id = VARIANT::from(BSTR::from(id));
            let named = client.property_condition(UIA_AutomationIdPropertyId, &id);
            named.expect("a condition")
        };
        let below = TreeScope_Descendants;
        let start = window.find_first(below, &id(from));
        let start = start.expect("a search").expect("the start");
        app.apply(&format!("disconnect {gone}"));
        match start.find_first_build_cache(below, &id("pear"), &request) {
            Ok(Some(_)) => Ended::Element,
            Ok(None) => Ended::None,
            Err(_) => Ended::Failed,
        }
    };
    assert_eq!(found("list", "pear"), Ended::None);
    assert_eq!(found("list", "inner"), Ended::None);
    assert_eq!(found("list", "list"), Ended::None);
}

/// The element of a window that has closed, and of one whose application was
/// killed.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_windows_element_answers() {
    let of = |window: WindowHandle| {
        on_platform(move |platform| ended(platform.window_element(window, CACHE).map(Some)))
    };
    let mut app = MockApp::start_page();
    let closed = app.thread_window();
    app.close(closed);
    assert_eq!(
        of(WindowHandle::new(closed).expect("a window")),
        Ended::Gone
    );
    let killed = app.window();
    drop(app);
    assert_eq!(of(killed), Ended::Gone);
}

/// The focus, an element that has gone where it stands.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn the_focus_answers() {
    let _own = OwnWindow::show_in_front();
    let mut app = MockApp::start_shown(Api::Uia);
    bring_to_front(app.window());
    app.apply(&format!("focus {}", Child::Notes.id()));
    let end = after(
        &mut app,
        |platform, _| {
            let focus = platform.focused(&[uia::NAME]).expect("the focus");
            let kind = cached(platform.api(), &focus, uia::NAME, Access::Plain);
            let name = kind.or_fail().expect("its name");
            assert_eq!(name, Value::Text("Notes".to_owned()));
        },
        &format!("disconnect {}", Child::Notes.id()),
        |platform, ()| ended(platform.focused(CACHE).map(Some)),
    );
    assert_eq!(end, Ended::Gone);
}

/// Set in the process the test below starts, which makes the call.
const CALLS: &str = "VERBATIM_MATRIX_CALLS_CHILDREN_WITH_A_CACHE";

/// `GetChildrenBuildCache` ends the process that calls it when a child of the
/// range has gone, by a C++ exception no caller in Rust can catch, where
/// `GetChildren` fails. When this fails, Windows no longer does so, and
/// `children_in_range` could fill its children's caches in one call.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
#[expect(unsafe_code, reason = "a call Verbatim never makes has no wrapper")]
fn a_ranges_children_with_a_cache_end_the_process() {
    if std::env::var_os(CALLS).is_none() {
        let name = "uia::facts::gone::a_ranges_children_with_a_cache_end_the_process";
        let run = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", name, "--ignored", "--nocapture"])
            .env(CALLS, "1")
            .output()
            .expect("the process that calls it");
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(said.contains("RESULT called once"), "{run:?}");
        assert!(said.contains("RESULT calling again"), "{run:?}");
        assert!(!said.contains("RESULT answered"), "{run:?}");
        println!("RESULT {}", run.status);
        assert!(!run.status.success());
        return;
    }
    let mut app = MockApp::start_page();
    let client = Uia::new().expect("a client");
    let window = client.window_live(isize::from(app.window()));
    let window = window.expect("mockapp's window");
    let page = VARIANT::from(BSTR::from("page"));
    let page = client.property_condition(UIA_AutomationIdPropertyId, &page);
    let page = window.find_first(TreeScope_Descendants, &page.expect("a condition"));
    let page = page.expect("a search").expect("the page");
    // SAFETY: a live element, asked for its text pattern.
    let text = unsafe { page.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) };
    // SAFETY: the live pattern of a live element.
    let whole = unsafe { text.expect("a text").DocumentRange() };
    let whole = whole.expect("its range");
    let whole: IUIAutomationTextRange3 = whole.cast().expect("a range of Windows 10's");
    // SAFETY: a live client, asked for a request of its own.
    let request = unsafe { client.client().CreateCacheRequest() }.expect("a request");
    // SAFETY: a live range and request.
    let children = unsafe { whole.GetChildrenBuildCache(&request) };
    println!("RESULT called once: {}", children.is_ok());
    app.apply("disconnect fruit");
    app.apply("disconnect list");
    println!("RESULT calling again");
    // SAFETY: as above; that it throws is what is tested.
    let children = unsafe { whole.GetChildrenBuildCache(&request) };
    println!("RESULT answered: {}", children.is_ok());
}
