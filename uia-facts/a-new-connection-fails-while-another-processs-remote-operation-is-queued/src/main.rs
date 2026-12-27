//! A new connection fails while another process's remote operation is
//! queued
//! (`uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/readme.md`).
//!
//! The scene: the provider program P with window 0 on UI thread 0, window
//! 1 on UI thread 1 and window 2 on UI thread 0; process A, a second client
//! that holds window 0's element and has set UIA up in P with one remote
//! operation; and this process, B, which makes the call under test. A
//! queued operation: P's UI thread 0 busy until released, A's remote
//! operation on window 0 sent, and P's log showing a message reaching the
//! busy thread after it was sent. B's call follows; a call that sends the
//! window a message is released once P logs that message, any other after
//! a deliberate 100 ms, since nothing marks a request waiting in UIA's
//! channel. Every trial has a new P and a new A.
//!
//! Cases run by default (what Verbatim relies on):
//!
//! - `collision`: B's `ElementFromHandleBuildCache` and B's
//!   `UiaHasServerSideProvider` of window 0, each in a trial of its own,
//!   and each with no operation queued as the control.
//! - `spared`: during the queued operation, each in a trial of its own:
//!   B's read of an element it holds; A's own lookup and probe; B's remote
//!   operation; B's MSAA call through UIA's bridge; B's raw probe; B's
//!   walk up from window 2, made window 0's child.
//!
//! Cases run only when named:
//!
//! - `proxy-id`: the runtime id of what B's lookup of window 0 answers
//!   during the queued operation, beside the id of the element that the same
//!   lookup answers once the operation is done.
//! - `again`: B's probe of window 0 once before the operation, then again
//!   during it.
//! - `whole-process`: B's probe of window 1, on the idle UI thread.
//! - `order`: B's lookup sent first, waiting for the busy thread, then A's
//!   operation.
//! - `walk-up-across`: B's walk up from the window of a second provider
//!   process, made window 0's child.
//! - `delay`: B's read of window 1's element, on the idle thread, during
//!   the queued operation, and with no operation as the control.
//! - `second-form`: 42 trials of a third client's read held in P's
//!   provider while B and a fourth client look window 0 up at once.
//! - `getfocus`, on the unlocked desktop: B's `GetFocusedElement` with
//!   window 0 shown and in front, during the queued operation.
//! - `walk-down-child`, `walk-down-owned`, `register-held`,
//!   `root-walk-child`, `root-walk-child-connected`, `root-walk-owned`,
//!   `root-walk-alone`, `root-walk-child-holding`, `lookup-child`,
//!   `lookup-child-holding` and `lookup-owned`: window 0 shown
//!   with window 2 below it, a child window or an owned top-level window,
//!   or alone; the reads in place of a new connection, and the lookup as
//!   their control ([`walks`]).

// A fact program, never shipped, which may panic as test code does and calls
// Windows directly (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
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

mod walks;

use std::time::Duration;

use uia_facts_support::args::{Args, trials};
use uia_facts_support::precondition;
use uia_facts_support::provider::Provider;
use uia_facts_support::report::{Report, Verdict, deterministic, rate, relation, runs};
use uia_facts_support::role::{self, Role};
use uia_facts_support::stats::summary_ms;
use uia_facts_support::uia::{self, Shared, Timed};
use uia_facts_support::{exit_now, now_us, rop};
use verbatim_windows_calls::api::uia::{Probed, probed};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, IAccessible, IUIAutomation6, IUIAutomationElement,
    UIA_ProviderDescriptionPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;
use windows::core::Interface;

/// P's windows: 0 and 2 on UI thread 0, 1 on UI thread 1.
const LAYOUT: &str = "uia:0,uia:1,uia:0";
/// The pause before a release where nothing marks the call's arrival.
const UNMARKED: Duration = Duration::from_millis(100);
/// A case: its name, whether it runs by default, what it does, and its run.
type Case = (&'static str, bool, &'static str, fn(&mut Report));

/// A client object with the cases' timeouts: UIA's default connection
/// timeout, and a transaction timeout longer than any stall.
fn client() -> IUIAutomation6 {
    let client = uia::client();
    uia::set_timeouts(&client, 2_000, 30_000);
    client
}

fn main() {
    let args = Args::parse();
    uia::mta();
    if let Some((name, rest)) = &args.role {
        match name.as_str() {
            "client" => client_role(rest),
            other => panic!("unknown role {other}"),
        }
    }
    let mut report =
        Report::start("a-new-connection-fails-while-another-processs-remote-operation-is-queued");
    let cases: [Case; 21] = [
        (
            "collision",
            true,
            "queueing A's remote operation in the busy provider; B looks window 0 up and probes it, each in a trial of its own, and with nothing queued",
            collision,
        ),
        (
            "spared",
            true,
            "queueing A's remote operation; B reads a held element, A looks up and probes its own window, B runs a remote operation, an MSAA call, the raw probe and walks up from window 0's child window, each in a trial of its own",
            spared,
        ),
        (
            "proxy-id",
            false,
            "queueing A's remote operation; B looks window 0 up and reads the answer's runtime id, then looks it up again once the operation is done",
            proxy_id,
        ),
        (
            "again",
            false,
            "B probes window 0, then queues A's remote operation and probes it again",
            again,
        ),
        (
            "whole-process",
            false,
            "queueing A's remote operation on UI thread 0; B probes window 1, on the idle UI thread",
            whole_process,
        ),
        (
            "order",
            false,
            "B looks window 0 up while the thread is busy, then A's remote operation is queued",
            order,
        ),
        (
            "walk-up-across",
            false,
            "making a second provider process's window window 0's child; queueing A's remote operation; B walks up from it",
            walk_up_across,
        ),
        (
            "delay",
            false,
            "queueing A's remote operation on UI thread 0; B reads an element of window 1, on the idle thread, and the same with nothing queued",
            delay,
        ),
        (
            "second-form",
            false,
            "42 trials: a third client's read held in the provider while B and a fourth client look window 0 up at once",
            second_form,
        ),
        (
            "getfocus",
            false,
            "on the unlocked desktop: window 0 shown and in front; queueing A's remote operation; B reads the focused element",
            getfocus,
        ),
        (
            "walk-down-child",
            false,
            "window 2 a shown child window of window 0; queueing A's remote operation; B finds the keyboard focus below its held window 0",
            |r| walks::walk_down(r, walks::Placement::Child),
        ),
        (
            "walk-down-owned",
            false,
            "window 2 a shown top-level window owned by window 0; queueing A's remote operation; B finds the keyboard focus below its held window 0",
            |r| walks::walk_down(r, walks::Placement::Owned),
        ),
        (
            "register-held",
            false,
            "window 2 a shown child window of window 0; queueing A's remote operation; B registers for text changes on a held element of window 2, then hears one raised after the release",
            walks::register,
        ),
        (
            "root-walk-child",
            false,
            "window 2 a shown child window of window 0; queueing A's remote operation; B, never connected to P, walks from the desktop root to window 0 and finds the focus below it",
            |r| walks::root_walk(r, walks::Placement::Child, walks::Before::Never),
        ),
        (
            "root-walk-child-connected",
            false,
            "as root-walk-child, B having looked window 0 up and released it before",
            |r| walks::root_walk(r, walks::Placement::Child, walks::Before::Released),
        ),
        (
            "root-walk-owned",
            false,
            "window 2 a shown top-level window owned by window 0; as root-walk-child",
            |r| walks::root_walk(r, walks::Placement::Owned, walks::Before::Never),
        ),
        (
            "root-walk-alone",
            false,
            "window 0 shown alone, as in e33; as root-walk-child",
            |r| walks::root_walk(r, walks::Placement::Alone, walks::Before::Never),
        ),
        (
            "root-walk-child-holding",
            false,
            "as root-walk-child, B holding window 0's element from before",
            |r| walks::root_walk(r, walks::Placement::Child, walks::Before::Holding),
        ),
        (
            "lookup-child-holding",
            false,
            "as lookup-child, B holding window 0's element from before",
            |r| walks::lookup(r, walks::Placement::Child, walks::Before::Holding),
        ),
        (
            "lookup-child",
            false,
            "window 2 a shown child window of window 0; queueing A's remote operation; B looks window 0 up, the control",
            |r| walks::lookup(r, walks::Placement::Child, walks::Before::Never),
        ),
        (
            "lookup-owned",
            false,
            "window 2 a shown top-level window owned by window 0; queueing A's remote operation; B looks window 0 up, the control",
            |r| walks::lookup(r, walks::Placement::Owned, walks::Before::Never),
        ),
    ];
    for (name, default, what, run) in cases {
        if (default && args.wants(name)) || args.names(name) {
            report.case(name, what);
            run(&mut report);
        }
    }
    report.finish();
}

/// The second client: `<hwnd> <setup> <node>`. When `setup` is `yes`,
/// fetches window `hwnd`'s element and sets UIA up in its process with one
/// remote operation; otherwise it has connected to nothing. When `node` is
/// `yes`, fetches the window's node 1. Then takes commands, each run on a
/// thread of its own and answered when done, after `sent <µs>` as it
/// starts: `rop` (a remote operation reading the window's name), `read`
/// (node 1's name), `lookup <hwnd>` (a lookup by handle, classified) and
/// `probe <hwnd>` (`UiaHasServerSideProvider`).
fn client_role(rest: &[String]) -> ! {
    let hwnd: isize = rest[0].parse().expect("a window handle");
    let mine = client();
    let root = (rest[1] == "yes").then(|| {
        let root = uia::element(&mine, hwnd).expect("the window's element");
        rop::name(&root).expect("the first remote operation");
        root
    });
    let first = (rest[2] == "yes").then(|| {
        let root = root.as_ref().expect("node 1 is fetched after the setup");
        uia::share(&uia::node(&mine, root, 1).expect("node 1"))
    });
    let root = root.map(|r| uia::share(&r));
    role::report("ready");
    for command in role::commands() {
        let words: Vec<String> = command.split(' ').map(str::to_owned).collect();
        let (root, first) = (root.clone(), first.clone());
        uia::spawn(move || {
            role::report(&format!("sent {}", now_us()));
            let answer = match words[0].as_str() {
                "rop" => {
                    let root = root.expect("the window was fetched");
                    let call = Timed::of(|| rop::name(&uia::resolve(&root)));
                    format!("rop {} {}", call.outcome, call.end)
                }
                "read" => {
                    let first = first.expect("node 1 was fetched");
                    let call = Timed::of(|| uia::name(&uia::resolve(&first)));
                    format!("read {} {}", call.outcome, call.end)
                }
                "lookup" => {
                    let start = now_us();
                    let served = uia::lookup(&client(), words[1].parse().expect("a window"));
                    format!("lookup {served} {} {}", now_us() - start, now_us())
                }
                "probe" => {
                    let start = now_us();
                    let yes = uia::has_server_side_provider(words[1].parse().expect("a window"));
                    format!("probe {yes} {} {}", now_us() - start, now_us())
                }
                other => panic!("unknown command {other}"),
            };
            role::report(&answer);
        });
    }
    exit_now(0)
}

/// Starts a client role on window `hwnd`, on `desktop` when given, and
/// waits until it is ready.
fn start_client(desktop: Option<&str>, hwnd: isize, setup: bool, node: bool) -> Role {
    let yes = |b: bool| if b { "yes" } else { "no" }.to_owned();
    let role = Role::start_on(
        desktop,
        "client",
        &[hwnd.to_string(), yes(setup), yes(node)],
    );
    assert_eq!(role.expect_line(), "ready", "the client is ready");
    role
}

/// Sends `command` to `role` and answers the `sent` time it reports.
fn send(role: &mut Role, command: &str) -> u64 {
    role.send(command);
    let line = role.expect_line();
    line.strip_prefix("sent ")
        .and_then(|t| t.parse().ok())
        .unwrap_or_else(|| panic!("the client reports its start: {line}"))
}

/// The words of `role`'s next answer.
fn answer(role: &Role) -> Vec<String> {
    role.expect_line().split(' ').map(str::to_owned).collect()
}

/// Waits for P's busy thread to log a message arriving after `after`, a
/// sent message only when `sent`; answers the entry's time.
fn reached(provider: &mut Provider, after: u64, sent: bool) -> u64 {
    let wanted = |e: &uia_facts_support::provider::Entry| {
        e.kind == "queued" && e.start >= after && (!sent || e.name == "sent")
    };
    let (entries, found) = provider.log_until(Duration::from_secs(10), wanted);
    assert!(found, "the message reaches the busy thread");
    entries
        .iter()
        .find(|e| wanted(e))
        .map(|e| e.start)
        .expect("the entry found")
}

/// A scene: P with its layout, and A set up in P.
struct Scene {
    provider: Provider,
    a: Role,
    /// When P logged A's queued operation reaching the busy thread, 0
    /// before it is queued.
    marked: u64,
}

impl Scene {
    fn new() -> Self {
        let provider = Provider::launch(&["--windows", LAYOUT, "--bridge"]);
        let a = start_client(None, provider.hwnd(0), true, false);
        uia_facts_support::args::pause_here(&[
            ("provider", provider.pid),
            ("A", a.pid),
            ("B, this program", std::process::id()),
        ]);
        Self {
            provider,
            a,
            marked: 0,
        }
    }

    /// Makes UI thread 0 busy and, when `operation`, queues A's remote
    /// operation, by P's log.
    fn queue(&mut self, operation: bool) {
        self.provider.log();
        self.provider.request("busy 0");
        if operation {
            let sent = send(&mut self.a, "rop");
            self.marked = reached(&mut self.provider, sent, false);
        }
    }

    /// Releases the busy thread; answers when.
    fn release(&mut self) -> u64 {
        let released = now_us();
        self.provider.request("release");
        released
    }

    /// A's operation's answer, after the release.
    fn operation_done(&self) {
        let words = answer(&self.a);
        assert_eq!(words[0], "rop", "A's operation answers");
    }
}

/// Runs B's call `call` on a thread during A's queued operation (or the
/// busy thread alone, without `operation`), releasing once P logs the call's
/// message when `marked`, or after [`UNMARKED`]; answers the call's value
/// and time and the release.
fn during<T: Send + 'static>(
    scene: &mut Scene,
    operation: bool,
    marked: bool,
    call: impl FnOnce() -> T + Send + 'static,
) -> (T, f64, u64) {
    scene.queue(operation);
    let start = now_us();
    let thread = uia::spawn(move || {
        let (value, took) = uia::timed(call);
        (value, uia::ms(took))
    });
    if marked {
        // B's own message, sent after A's operation reached the thread.
        reached(&mut scene.provider, start.max(scene.marked), true);
    } else {
        uia::pause(UNMARKED, "before the release");
    }
    let released = scene.release();
    let (value, ms) = thread.join().expect("B's call");
    if operation {
        scene.operation_done();
    }
    (value, ms, released)
}

/// The note before a call that may wait out UIA's answer of about 2 or 3
/// seconds.
fn about(seconds: u32) {
    uia_facts_support::note::waiting(&format!(
        "up to about {seconds} s, B's call answering wrongly after the release"
    ));
}

fn collision(report: &mut Report) {
    let mut lookups = Vec::new();
    let mut lookup_ms = Vec::new();
    let mut probes = Vec::new();
    let mut probe_ms = Vec::new();
    let mut controls = Vec::new();
    for _ in 0..trials() {
        for operation in [true, false] {
            let mut scene = Scene::new();
            let hwnd = scene.provider.hwnd(0);
            if operation {
                about(2);
            }
            let (served, ms, _) = during(&mut scene, operation, true, move || {
                uia::lookup(&client(), hwnd)
            });
            let mut scene_b = Scene::new();
            let hwnd_b = scene_b.provider.hwnd(0);
            if operation {
                about(3);
            }
            let (yes, probe_took, _) = during(&mut scene_b, operation, true, move || {
                uia::has_server_side_provider(hwnd_b)
            });
            if operation {
                lookups.push(served);
                lookup_ms.push(ms);
                probes.push(yes);
                probe_ms.push(probe_took);
            } else {
                controls.push((served, yes));
            }
        }
    }
    report.claim(
        "B's ElementFromHandleBuildCache during A's queued remote operation answers",
        &runs(&lookups),
        "UIA's window proxy",
        deterministic(&lookups, &"proxy".to_owned()),
    );
    report.claim(
        "its time from the call",
        &summary_ms(&lookup_ms),
        "about 2 s (2,300 to 2,337 ms after a 300 ms busy period)",
        Verdict::Trend,
    );
    report.claim(
        "B's UiaHasServerSideProvider during A's queued remote operation answers",
        &runs(&probes),
        "false",
        deterministic(&probes, &false),
    );
    report.claim(
        "its time from the call",
        &summary_ms(&probe_ms),
        "about 3 s",
        Verdict::Trend,
    );
    report.claim(
        "control, nothing queued: (lookup, probe)",
        &runs(&controls),
        "its own provider, true",
        deterministic(&controls, &("own".to_owned(), true)),
    );
}

/// `AccessibleObjectFromWindow` of `hwnd`'s client object, then its name.
fn msaa_name(hwnd: isize) -> String {
    let mut object: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: any window handle; `object` receives an interface pointer of
    // the IID asked for.
    let made = unsafe {
        AccessibleObjectFromWindow(
            HWND(hwnd as *mut _),
            OBJID_CLIENT.0.cast_unsigned(),
            &IAccessible::IID,
            &raw mut object,
        )
    };
    if let Err(error) = made {
        return uia::hresult(error.code());
    }
    // SAFETY: AccessibleObjectFromWindow returned an IAccessible with a
    // reference this takes over.
    let object = unsafe { IAccessible::from_raw(object) };
    // SAFETY: a live object; CHILDID_SELF, an I4 of 0.
    match unsafe { object.get_accName(&VARIANT::from(0_i32)) } {
        Ok(name) => name.to_string(),
        Err(error) => uia::hresult(error.code()),
    }
}

/// The parent of `child` in the raw view, its provider description
/// cached, classified.
fn walk_up(client: &IUIAutomation6, child: &IUIAutomationElement) -> String {
    let request =
        uia::cache_request(client, &[UIA_ProviderDescriptionPropertyId]).expect("a cache request");
    // SAFETY: a live client object.
    let walker = unsafe { client.RawViewWalker() }.expect("the raw view walker");
    // SAFETY: a live walker, element and cache request.
    uia::served_by(&unsafe { walker.GetParentElementBuildCache(child, &request) })
}

fn spared(report: &mut Report) {
    let mut held = Vec::new();
    let mut own = Vec::new();
    let mut operation = Vec::new();
    let mut msaa = Vec::new();
    let mut raw = Vec::new();
    let mut up = Vec::new();
    for _ in 0..trials() {
        // B's read of an element it holds.
        let mut scene = Scene::new();
        let b = client();
        let root = uia::element(&b, scene.provider.hwnd(0)).expect("window 0");
        let first: Shared = uia::share(&uia::node(&b, &root, 1).expect("node 1"));
        let (read, _, released) = during(&mut scene, true, false, move || {
            Timed::of(|| uia::name(&uia::resolve(&first)))
        });
        held.push(read.outcome == "ok" && read.end >= released);

        // A's own lookup and probe during its own operation.
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        scene.queue(true);
        // A's lookup of a window it is connected to sends it no message,
        // so nothing marks its arrival (e12 answered in 1.1 ms).
        let _ = send(&mut scene.a, &format!("lookup {hwnd}"));
        uia::pause(UNMARKED, "before the release");
        scene.release();
        let mut lines = [answer(&scene.a), answer(&scene.a)];
        lines.sort_by_key(|w| w[0] == "rop");
        assert_eq!(lines[1][0], "rop", "A's operation answers");
        let looked = lines[0][1].clone();
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        scene.queue(true);
        let _ = send(&mut scene.a, &format!("probe {hwnd}"));
        uia::pause(UNMARKED, "before the release");
        scene.release();
        let mut lines = [answer(&scene.a), answer(&scene.a)];
        lines.sort_by_key(|w| w[0] == "rop");
        uia_facts_support::note::evidence(&format!(
            "A's own lookup {looked:?}, probe {:?}",
            lines[0]
        ));
        own.push((looked, lines[0][1].clone()));

        // B's remote operation, its first into P, reading window 0's name.
        let mut scene = Scene::new();
        let b = client();
        let root: Shared = uia::share(&uia::element(&b, scene.provider.hwnd(0)).expect("window 0"));
        let (named, _, _) = during(&mut scene, true, false, move || {
            rop::name(&uia::resolve(&root)).unwrap_or_else(|e| uia::hresult(e.code()))
        });
        operation.push(named);

        // B's MSAA call through UIA's bridge.
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        let (named, _, _) = during(&mut scene, true, true, move || msaa_name(hwnd));
        msaa.push(named);

        // B's raw probe.
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        let (answered, _, _) = during(&mut scene, true, true, move || {
            probed(verbatim_uia::raw_probe_parts(hwnd)) == Probed::Provider
        });
        raw.push(answered);

        // B's walk up from window 2, window 0's child.
        let mut scene = Scene::new();
        let (zero, two) = (scene.provider.hwnd(0), scene.provider.hwnd(2));
        scene.provider.request(&format!("parent 2 {zero}"));
        let b = client();
        let child: Shared = uia::share(&uia::element(&b, two).expect("window 2"));
        let (served, _, _) = during(&mut scene, true, false, move || {
            walk_up(&client(), &uia::resolve(&child))
        });
        up.push(served);
    }
    report.claim(
        "B's read of an element it holds is only delayed: answered after the release",
        &runs(&held),
        "true",
        relation(&held),
    );
    report.claim(
        "A's own lookup and probe during its own queued operation: (lookup, probe)",
        &runs(&own),
        "its own provider, true",
        deterministic(&own, &("own".to_owned(), "true".to_owned())),
    );
    report.claim(
        "B's remote operation reads the provider's own name",
        &runs(&operation),
        "window 0, the provider's own (not the proxy's title)",
        deterministic(&operation, &"window 0".to_owned()),
    );
    report.claim(
        "B's MSAA name through UIA's bridge",
        &runs(&msaa),
        "window 0, the provider's own",
        deterministic(&msaa, &"window 0".to_owned()),
    );
    report.claim(
        "B's raw probe answers 0x10000",
        &runs(&raw),
        "true",
        deterministic(&raw, &true),
    );
    report.claim(
        "B's walk up from window 0's child window, within the process, reaches",
        &runs(&up),
        "its own provider",
        deterministic(&up, &"own".to_owned()),
    );
}

/// What a lookup of window `hwnd` answers, with its runtime id.
fn looked_up_id(hwnd: isize) -> (String, Vec<i32>) {
    let client = client();
    let request = uia::cache_request(&client, &[UIA_ProviderDescriptionPropertyId]);
    let found = uia::element_cached(&client, hwnd, &request.expect("a cache request"));
    let served = uia::served_by(&found);
    let id = verbatim_uia::runtime_id(&found.expect("the lookup answers an element"));
    (served, id.expect("its runtime id"))
}

fn proxy_id(report: &mut Report) {
    let mut served = Vec::new();
    let mut ids = Vec::new();
    for _ in 0..trials() {
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        about(2);
        let ((during_by, during_id), ..) =
            during(&mut scene, true, true, move || looked_up_id(hwnd));
        let (after_by, after_id) = looked_up_id(hwnd);
        served.push(format!("{during_by}, then {after_by}"));
        ids.push(during_id == after_id);
        uia_facts_support::note::trace(&format!(
            "window {hwnd}: {during_by} {during_id:?}, then {after_by} {after_id:?}"
        ));
    }
    report.claim(
        "B's lookup during A's queued remote operation, then after it, answers",
        &runs(&served),
        "UIA's window proxy, then the provider's own element",
        deterministic(&served, &"proxy, then own".to_owned()),
    );
    report.claim(
        "the two have one runtime id",
        &runs(&ids),
        "true",
        deterministic(&ids, &true),
    );
}

fn again(report: &mut Report) {
    let mut outcomes = Vec::new();
    for _ in 0..trials() {
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        let before = uia::has_server_side_provider(hwnd);
        about(3);
        let (after, _, _) = during(&mut scene, true, true, move || {
            uia::has_server_side_provider(hwnd)
        });
        outcomes.push((before, after));
    }
    report.claim(
        "B's probe before the operation, then during it",
        &runs(&outcomes),
        "true, then false",
        deterministic(&outcomes, &(true, false)),
    );
}

fn whole_process(report: &mut Report) {
    let mut outcomes = Vec::new();
    let mut times = Vec::new();
    for _ in 0..trials() {
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(1);
        about(3);
        let (yes, ms, _) = during(&mut scene, true, false, move || {
            uia::has_server_side_provider(hwnd)
        });
        outcomes.push(yes);
        times.push(ms);
    }
    report.claim(
        "B's probe of the idle UI thread's window answers",
        &runs(&outcomes),
        "false",
        deterministic(&outcomes, &false),
    );
    report.claim(
        "its time",
        &summary_ms(&times),
        "about 3,015 ms",
        Verdict::Trend,
    );
}

fn order(report: &mut Report) {
    let mut outcomes = Vec::new();
    for _ in 0..trials() {
        let mut scene = Scene::new();
        let hwnd = scene.provider.hwnd(0);
        scene.provider.log();
        scene.provider.request("busy 0");
        let start = now_us();
        about(2);
        let lookup = uia::spawn(move || uia::lookup(&client(), hwnd));
        let looked = reached(&mut scene.provider, start, true);
        let sent = send(&mut scene.a, "rop");
        reached(&mut scene.provider, sent.max(looked), false);
        scene.release();
        outcomes.push(lookup.join().expect("B's lookup"));
        scene.operation_done();
    }
    report.claim(
        "B's lookup sent before A's operation answers",
        &runs(&outcomes),
        "UIA's window proxy",
        deterministic(&outcomes, &"proxy".to_owned()),
    );
}

fn walk_up_across(report: &mut Report) {
    let mut outcomes = Vec::new();
    let mut times = Vec::new();
    for _ in 0..trials() {
        let mut scene = Scene::new();
        let mut other = Provider::launch(&["--windows", "uia:0"]);
        other.request(&format!("parent 0 {}", scene.provider.hwnd(0)));
        let b = client();
        let child: Shared = uia::share(&uia::element(&b, other.hwnd(0)).expect("the child window"));
        about(2);
        let (served, ms, _) = during(&mut scene, true, false, move || {
            walk_up(&client(), &uia::resolve(&child))
        });
        outcomes.push(served);
        times.push(ms);
    }
    report.claim(
        "B's walk up from another process's child window into window 0 reaches",
        &runs(&outcomes),
        "UIA's window proxy",
        deterministic(&outcomes, &"proxy".to_owned()),
    );
    report.claim(
        "its time",
        &summary_ms(&times),
        "about 2,045 ms",
        Verdict::Trend,
    );
}

fn delay(report: &mut Report) {
    let mut delayed = Vec::new();
    let mut control = Vec::new();
    let mut control_ms = Vec::new();
    for _ in 0..trials() {
        for operation in [true, false] {
            let mut scene = Scene::new();
            let b = client();
            let root = uia::element(&b, scene.provider.hwnd(1)).expect("window 1");
            let first: Shared = uia::share(&uia::node(&b, &root, 1).expect("node 1"));
            let (read, _, released) = during(&mut scene, operation, false, move || {
                Timed::of(|| uia::name(&uia::resolve(&first)))
            });
            if operation {
                delayed.push(read.outcome == "ok" && read.end >= released);
            } else {
                control.push(read.outcome == "ok" && read.end < released);
                control_ms.push(read.ms());
            }
        }
    }
    report.claim(
        "B's read into the idle UI thread waits for the busy thread's release",
        &runs(&delayed),
        "true",
        relation(&delayed),
    );
    report.claim(
        "control, nothing queued: it answers during the busy period",
        &runs(&control),
        "true",
        relation(&control),
    );
    report.claim(
        "the control's time",
        &summary_ms(&control_ms),
        "under 1.1 ms",
        Verdict::Trend,
    );
}

fn second_form(report: &mut Report) {
    const N: usize = 42;
    let mut failed = 0;
    let mut times = Vec::new();
    for _ in 0..N {
        let mut provider = Provider::launch(&["--windows", "uia:0"]);
        let hwnd = provider.hwnd(0);
        let mut x = start_client(None, hwnd, true, true);
        let mut d = start_client(None, hwnd, false, false);
        provider.request("hold GetPropertyValue w=0 n=1");
        let _ = send(&mut x, "read");
        provider
            .held(Duration::from_secs(10))
            .expect("X's read is held");
        let mine = uia::spawn(move || uia::timed(|| uia::lookup(&client(), hwnd)));
        let _ = send(&mut d, &format!("lookup {hwnd}"));
        // The release 300 ms after the lookups, as the original made it:
        // nothing marks a request reaching a held provider.
        uia::pause(Duration::from_millis(300), "before the release");
        provider.request("release");
        let theirs = answer(&d);
        let (mine, took) = mine.join().expect("B's lookup");
        if mine != "own" {
            times.push(uia::ms(took));
        }
        if theirs[1] != "own" {
            times.push(theirs[2].parse::<f64>().expect("a time") / 1000.0);
        }
        if mine != "own" || theirs[1] != "own" {
            failed += 1;
        }
        let _ = answer(&x);
    }
    report.claim(
        "trials in which one of two new connections beside a third client's held call answers otherwise than its own provider",
        &format!("{failed} of {N}"),
        "3 of 42",
        rate(failed, N, 3, 42),
    );
    if !times.is_empty() {
        report.claim(
            "the failed connections' times",
            &summary_ms(&times),
            "2,306.6 to 2,318.6 ms",
            Verdict::Trend,
        );
    }
}

fn getfocus(report: &mut Report) {
    if let Err(reason) = precondition::unlocked_desktop() {
        report.unmet("B's GetFocusedElement during the queued operation", &reason);
        return;
    }
    let mut outcomes = Vec::new();
    for _ in 0..trials() {
        let mut scene = Scene::new();
        assert_eq!(
            scene.provider.request("foreground 0"),
            "true",
            "window 0 is in front"
        );
        let (served, _, _) = during(&mut scene, true, false, move || {
            let b = client();
            let request = uia::cache_request(&b, &[UIA_ProviderDescriptionPropertyId])
                .expect("a cache request");
            // SAFETY: a live client object and cache request.
            uia::served_by(&unsafe { b.GetFocusedElementBuildCache(&request) })
        });
        outcomes.push(served);
    }
    report.claim(
        "B's GetFocusedElement during the queued operation",
        &runs(&outcomes),
        "its own provider (3 of 3)",
        deterministic(&outcomes, &"own".to_owned()),
    );
}
