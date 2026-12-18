//! The reads a client can make in place of a new connection, during a
//! queued operation, with P's window 2 shown below window 0 as a child
//! window or as an owned top-level window, as a dialog is: a find of the
//! keyboard focus down from a held window, an event registration on a held
//! element of the child window, and the same find walked down from the
//! desktop root with nothing held. A lookup by handle in the same scene is
//! the positive control.

use std::sync::mpsc;
use std::time::Duration;

use uia_facts_support::events::{Handler, Report as Heard};
use uia_facts_support::report::{Report, Verdict, deterministic, rate, runs};
use uia_facts_support::stats::summary_ms;
use uia_facts_support::uia::{self, Shared, Timed};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationElement, TreeScope_Children, TreeScope_Subtree,
    UIA_HasKeyboardFocusPropertyId, UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId,
    UIA_ProviderDescriptionPropertyId, UIA_Text_TextChangedEventId,
};

use super::{Scene, about, client, during};

/// Where window 2 is shown.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Placement {
    /// A child window of window 0.
    Child,
    /// A top-level window owned by window 0.
    Owned,
    /// Hidden, as in `e33`: window 0 shown alone.
    Alone,
}

impl Placement {
    /// The elements with the keyboard focus below window 0, in tree order:
    /// window 2's target, when it is shown, then window 0's node 4, each
    /// from its own provider; UIA lists a window's child and owned windows
    /// before its provider's fragments.
    fn expected(self) -> String {
        match self {
            Self::Child | Self::Owned => "target own, node 4 own",
            Self::Alone => "node 4 own",
        }
        .to_owned()
    }
}

/// Window 0 shown, window 2 placed below it, the keyboard focus of
/// window 0's tree on its node 4 and of window 2's on its node 3, renamed
/// `target`.
fn arrange(scene: &mut Scene, placement: Placement) {
    let zero = scene.provider.hwnd(0);
    // A refused request panics in `request`.
    scene.provider.request("show 0");
    match placement {
        Placement::Child => scene.provider.request(&format!("parent 2 {zero}")),
        Placement::Owned => scene.provider.request(&format!("own 2 {zero}")),
        Placement::Alone => String::new(),
    };
    for request in ["focus 0 4", "rename 2 3 target", "focus 2 3"] {
        scene.provider.request(request);
    }
}

/// The elements below `from` with the keyboard focus, in tree order, each
/// as `<name> <own|proxy>`, or the error.
fn focus_below(client: &IUIAutomation6, from: &IUIAutomationElement) -> String {
    let request = uia::cache_request(
        client,
        &[UIA_ProviderDescriptionPropertyId, UIA_NamePropertyId],
    )
    .expect("a cache request");
    // SAFETY: a live client object; a VT_BOOL VARIANT.
    let condition = unsafe {
        client.CreatePropertyCondition(UIA_HasKeyboardFocusPropertyId, &VARIANT::from(true))
    }
    .expect("a condition");
    // SAFETY: a live element, condition and cache request.
    let found = match unsafe { from.FindAllBuildCache(TreeScope_Subtree, &condition, &request) } {
        Ok(found) => found,
        Err(error) => return uia::hresult(error.code()),
    };
    // SAFETY: a live array.
    let count = unsafe { found.Length() }.expect("its length");
    (0..count)
        .map(|i| {
            // SAFETY: an index below the array's length.
            let element = unsafe { found.GetElement(i) };
            // SAFETY: an element fetched with its name cached.
            let name = element
                .as_ref()
                .ok()
                .and_then(|e| unsafe { e.CachedName() }.ok())
                .map_or_else(|| "?".to_owned(), |n| n.to_string());
            format!("{name} {}", uia::served_by(&element))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A new client's walk from the desktop root: window `hwnd` among the
/// root's children, its provider classified and timed, then the focus
/// below it, timed.
fn from_root(hwnd: isize) -> (String, f64, String, f64) {
    let b = client();
    let request =
        uia::cache_request(&b, &[UIA_ProviderDescriptionPropertyId]).expect("a cache request");
    // SAFETY: a live client object; a VT_I4 VARIANT.
    let condition = unsafe {
        b.CreatePropertyCondition(
            UIA_NativeWindowHandlePropertyId,
            &VARIANT::from(i32::try_from(hwnd).expect("a window handle fits 32 bits")),
        )
    }
    .expect("a condition");
    let ((window, served), took) = uia::timed(|| {
        // SAFETY: a live client object.
        let root = unsafe { b.GetRootElement() }.expect("the desktop root");
        // SAFETY: a live element, condition and cache request.
        let window = unsafe { root.FindFirstBuildCache(TreeScope_Children, &condition, &request) };
        let served = uia::served_by(&window);
        (window, served)
    });
    let Ok(window) = window else {
        return (served, uia::ms(took), String::new(), 0.0);
    };
    let (focus, below) = uia::timed(|| focus_below(&b, &window));
    (served, uia::ms(took), focus, uia::ms(below))
}

/// A find to run on B's thread: its matches and its time.
type Find = Box<dyn FnOnce() -> (String, f64) + Send>;

/// The focus found during the queued operation, and with the busy thread
/// alone as the control, by `find`; answers the outcomes and the times.
fn finds(
    placement: Placement,
    find: fn(&mut Scene) -> Find,
) -> (Vec<String>, Vec<f64>, Vec<String>) {
    let mut during_op = Vec::new();
    let mut times = Vec::new();
    let mut control = Vec::new();
    for _ in 0..uia_facts_support::args::trials() {
        for operation in [true, false] {
            let mut scene = Scene::new();
            arrange(&mut scene, placement);
            let call = find(&mut scene);
            let ((found, ms), _, _) = during(&mut scene, operation, false, call);
            if operation {
                during_op.push(found);
                times.push(ms);
            } else {
                control.push(found);
            }
        }
    }
    (during_op, times, control)
}

/// The find from window 0's element, held from before the operation.
fn held_find(scene: &mut Scene) -> Find {
    let b = client();
    let root: Shared = uia::share(&uia::element(&b, scene.provider.hwnd(0)).expect("window 0"));
    Box::new(move || {
        let (found, took) = uia::timed(|| focus_below(&client(), &uia::resolve(&root)));
        (found, uia::ms(took))
    })
}

pub(crate) fn walk_down(report: &mut Report, placement: Placement) {
    let (found, times, control) = finds(placement, held_find);
    report.claim(
        &format!(
            "B's FindAllBuildCache(Subtree, HasKeyboardFocus) from held window 0, window 2 {placement:?}, during the queued operation, finds"
        ),
        &runs(&found),
        &placement.expected(),
        deterministic(&found, &placement.expected()),
    );
    report.claim(
        "its time",
        &summary_ms(&times),
        "the busy period and less than a connection timeout after it",
        Verdict::Trend,
    );
    report.claim(
        "control, the busy thread alone: it finds",
        &runs(&control),
        &placement.expected(),
        deterministic(&control, &placement.expected()),
    );
}

/// What B did with window 0 before the operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Before {
    /// Nothing: B never connected to P.
    Never,
    /// Looked it up and released it.
    Released,
    /// Looked it up and holds its element until the trial ends.
    Holding,
}

impl Before {
    fn what(self) -> &'static str {
        match self {
            Self::Never => "B, which never connected to P,",
            Self::Released => "B, which looked window 0 up and released it before,",
            Self::Holding => "B, which holds window 0's element from before,",
        }
    }

    /// B's element of window 0 kept for the trial, when it holds one.
    fn prepare(self, hwnd: isize) -> Option<IUIAutomationElement> {
        match self {
            Self::Never => None,
            Self::Released => {
                assert_eq!(uia::lookup(&client(), hwnd), "own", "B's earlier lookup");
                None
            }
            Self::Holding => Some(uia::element(&client(), hwnd).expect("window 0")),
        }
    }
}

/// The walk from the desktop root, with B having done `before`.
pub(crate) fn root_walk(report: &mut Report, placement: Placement, before: Before) {
    let mut windows = Vec::new();
    let mut found = Vec::new();
    let (mut window_ms, mut find_ms) = (Vec::new(), Vec::new());
    for _ in 0..uia_facts_support::args::trials() {
        let mut scene = Scene::new();
        arrange(&mut scene, placement);
        let hwnd = scene.provider.hwnd(0);
        let kept = before.prepare(hwnd);
        let ((window, a, focus, b), _, _) =
            during(&mut scene, true, false, move || from_root(hwnd));
        drop(kept);
        windows.push(window);
        found.push(focus);
        window_ms.push(a);
        find_ms.push(b);
    }
    let what = before.what();
    let claim = format!(
        "{what} walks from the desktop root to window 0, window 2 {placement:?}, during the queued operation"
    );
    // The runs of 2026-12-18 (`recorded/`): with window 2 shown and nothing
    // held, a rate of UIA's window proxy; with window 0 alone, as in `e33`,
    // or held, none.
    let recorded = match (placement, before) {
        (Placement::Child, Before::Never) => Some((9, 54)),
        (Placement::Child, Before::Released) => Some((10, 54)),
        (Placement::Owned, _) => Some((3, 54)),
        (Placement::Alone | Placement::Child, _) => None,
    };
    if let Some((kr, nr)) = recorded {
        let proxies = windows.iter().filter(|w| *w != "own").count();
        report.claim(
            &format!(
                "{claim}: trials in which window 0 is served otherwise than by its own provider"
            ),
            &format!("{proxies} of {} ({})", windows.len(), runs(&windows)),
            &format!("{kr} of {nr}, UIA's window proxy"),
            rate(proxies, windows.len(), kr, nr),
        );
    } else {
        report.claim(
            &format!("{claim}: window 0 served by"),
            &runs(&windows),
            "own",
            deterministic(&windows, &"own".to_owned()),
        );
    }
    report.claim(
        "that walk's time",
        &summary_ms(&window_ms),
        "the busy period when served by its own provider, about 2.1 s after it when not",
        Verdict::Trend,
    );
    report.claim(
        "then FindAllBuildCache(Subtree, HasKeyboardFocus) from it finds",
        &runs(&found),
        &placement.expected(),
        deterministic(&found, &placement.expected()),
    );
    report.claim(
        "the find's time, after the walk",
        &summary_ms(&find_ms),
        "milliseconds",
        Verdict::Trend,
    );
}

/// `AddAutomationEventHandler(TextChanged, Subtree)` on window 2's node 3,
/// a child window's element held from before, during the queued operation;
/// then, after the release, whether a text event it raises is heard.
pub(crate) fn register(report: &mut Report) {
    let mut outcomes = Vec::new();
    let mut times = Vec::new();
    for _ in 0..uia_facts_support::args::trials() {
        let mut scene = Scene::new();
        arrange(&mut scene, Placement::Child);
        let b = client();
        let zero = uia::element(&b, scene.provider.hwnd(0)).expect("window 0");
        let target_name = uia::name_is(&b, "target").expect("a condition");
        // SAFETY: a live element and condition.
        let target: Shared = uia::share(
            &unsafe { zero.FindFirst(TreeScope_Subtree, &target_name) }.expect("window 2's node 3"),
        );
        scene.queue(true);
        let (registered, done) = mpsc::channel();
        let (raised, heard_wait) = mpsc::channel::<()>();
        let thread = uia::spawn(move || {
            let c = client();
            let element = uia::resolve(&target);
            let (handler, reports) = Handler::make();
            let call = Timed::of(|| {
                // SAFETY: live client, element and handler.
                unsafe {
                    c.AddAutomationEventHandler(
                        UIA_Text_TextChangedEventId,
                        &element,
                        TreeScope_Subtree,
                        None,
                        &handler,
                    )
                }
            });
            let _ = registered.send(());
            let _ = heard_wait.recv();
            let mut heard = false;
            while let Ok(report) = reports.recv_timeout(Duration::from_secs(3)) {
                if matches!(report, Heard::Heard(_)) {
                    heard = true;
                    break;
                }
            }
            // SAFETY: as above, removing what was added.
            let _ = unsafe {
                c.RemoveAutomationEventHandler(UIA_Text_TextChangedEventId, &element, &handler)
            };
            (call, heard)
        });
        uia::pause(Duration::from_millis(100), "before the release");
        let released = scene.release();
        done.recv().expect("the registration returns");
        scene.operation_done();
        scene.provider.request("raise text 2 3");
        let _ = raised.send(());
        let (call, heard) = thread.join().expect("B's registration");
        outcomes.push((call.outcome.clone(), call.end >= released, heard));
        times.push(call.ms());
    }
    report.claim(
        "B's AddAutomationEventHandler(TextChanged, Subtree) on a held element of the child window, during the queued operation: (outcome, returned after the release, its event heard)",
        &runs(&outcomes),
        "ok, after the release, heard",
        deterministic(&outcomes, &("ok".to_owned(), true, true)),
    );
    report.claim(
        "its time",
        &summary_ms(&times),
        "the busy period",
        Verdict::Trend,
    );
}

/// The positive control in the same scene: B's lookup of window 0, after
/// `before`.
pub(crate) fn lookup(report: &mut Report, placement: Placement, before: Before) {
    let holding = before == Before::Holding;
    let mut outcomes = Vec::new();
    let mut times = Vec::new();
    for _ in 0..uia_facts_support::args::trials() {
        let mut scene = Scene::new();
        arrange(&mut scene, placement);
        let hwnd = scene.provider.hwnd(0);
        let kept = before.prepare(hwnd);
        about(2);
        // A lookup of a window B holds sends it no message, so nothing
        // marks its arrival, as A's own lookup (`spared`).
        let marked = !holding;
        let (served, ms, _) = during(&mut scene, true, marked, move || {
            uia::lookup(&client(), hwnd)
        });
        drop(kept);
        outcomes.push(served);
        times.push(ms);
    }
    report.claim(
        &format!("{} ElementFromHandleBuildCache of window 0, window 2 {placement:?}, during the queued operation", before.what()),
        &runs(&outcomes),
        if holding { "its own provider" } else { "UIA's window proxy" },
        deterministic(&outcomes, &if holding { "own" } else { "proxy" }.to_owned()),
    );
    report.claim(
        "its time",
        &summary_ms(&times),
        if holding {
            "the busy period"
        } else {
            "about 2 s after the busy period"
        },
        Verdict::Trend,
    );
}
