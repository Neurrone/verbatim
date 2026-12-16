//! The cases `event-runtime-id` and `focused-runtime-id`: the runtime id of
//! an event's sender, read as its cached property 30000 in place of
//! `GetRuntimeId`.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use uia_facts_support::args::trials;
use uia_facts_support::events::{self, Handler};
use uia_facts_support::note;
use uia_facts_support::now_us;
use uia_facts_support::provider::Provider;
use uia_facts_support::report::{Report, deterministic, relation, runs};
use uia_facts_support::uia::{self, Shared};
use windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationCacheRequest, IUIAutomationElement, TreeScope_Descendants,
    TreeScope_Subtree, UIA_AutomationFocusChangedEventId, UIA_EVENT_ID, UIA_MenuOpenedEventId,
    UIA_NamePropertyId, UIA_ProcessIdPropertyId, UIA_RuntimeIdPropertyId,
    UIA_SelectionItem_ElementSelectedEventId, UIA_Text_TextChangedEventId,
    UIA_Text_TextSelectionChangedEventId, UIA_Window_WindowOpenedEventId,
};

use crate::{calls_between, counted, runtime_id};

/// How a kind of event is registered for.
#[derive(Clone, Copy)]
enum Listen {
    /// The desktop's focus handler.
    Focus,
    /// The focus event in a group on the window, which hears a UIA window
    /// that is not in front.
    FocusGroup,
    Name,
    Structure,
    Notification,
    Automation(UIA_EVENT_ID),
}

/// The provider's windows, by index.
const WINDOWS: &str = "uia:0,msaa:0";
const UIA: usize = 0;
const MSAA: usize = 1;

/// A kind of event raised on one object.
struct Kind {
    name: &'static str,
    /// The provider's word for it.
    raise: &'static str,
    /// The window and node it is raised on.
    on: (usize, usize),
    listen: Listen,
}

const fn kind(name: &'static str, raise: &'static str, on: (usize, usize), listen: Listen) -> Kind {
    Kind {
        name,
        raise,
        on,
        listen,
    }
}

impl Kind {
    /// Whether its object is a UIA provider's fragment, whose runtime id
    /// comes from the provider, so a lapsed copy shows as provider calls.
    fn fragment(&self) -> bool {
        let (window, node) = self.on;
        window == UIA && node != 0
    }
}

/// Each fragment's kind has a node of its own, so that reading one renews no
/// copy of another's.
const KINDS: [Kind; 12] = [
    kind("focus", "focus", (UIA, 5), Listen::FocusGroup),
    kind("focus, an MSAA object", "focus", (MSAA, 0), Listen::Focus),
    kind("focus, an MSAA child", "focus", (MSAA, 1), Listen::Focus),
    kind("property", "name", (UIA, 6), Listen::Name),
    kind("property, a window", "name", (UIA, 0), Listen::Name),
    kind("structure", "structure", (UIA, 7), Listen::Structure),
    kind(
        "notification",
        "notification",
        (UIA, 8),
        Listen::Notification,
    ),
    kind(
        "text changed",
        "text",
        (UIA, 9),
        Listen::Automation(UIA_Text_TextChangedEventId),
    ),
    kind(
        "selection changed",
        "selection",
        (UIA, 10),
        Listen::Automation(UIA_Text_TextSelectionChangedEventId),
    ),
    kind(
        "element selected",
        "selected",
        (UIA, 11),
        Listen::Automation(UIA_SelectionItem_ElementSelectedEventId),
    ),
    kind(
        "menu opened",
        "menu-opened",
        (UIA, 12),
        Listen::Automation(UIA_MenuOpenedEventId),
    ),
    kind(
        "window opened",
        "window-opened",
        (UIA, 13),
        Listen::Automation(UIA_Window_WindowOpenedEventId),
    ),
];

/// What a callback found of its sender.
struct Found {
    sender: Shared,
    /// The cached read's answer, and when it began and ended.
    cached: Vec<i32>,
    span: (u64, u64),
    /// What `GetRuntimeId` answered in the callback, after the cached read.
    live: Vec<i32>,
}

/// Reads `element`'s runtime id as its cached property 30000, as Verbatim's
/// cached reads are made (`GetCachedPropertyValueEx`). An element without
/// one answers UIA's "not supported", where `GetRuntimeId` answers an empty
/// array: both are no id here.
fn cached_id(element: &IUIAutomationElement) -> Vec<i32> {
    // SAFETY: a live element; `true` asks that a default not be answered.
    let read = unsafe { element.GetCachedPropertyValueEx(UIA_RuntimeIdPropertyId, true) }
        .expect("the element was fetched with a cache");
    let read = verbatim_uia::Variant::of(&read);
    if let verbatim_uia::Variant::I4s(id) = read {
        return id;
    }
    assert!(
        matches!(read, verbatim_uia::Variant::NotSupported),
        "property 30000 answered {read:?}"
    );
    Vec::new()
}

/// Registers for events of `listen`'s kind on the subtree of `root`, or of
/// the desktop for its focus handler, as Verbatim does, its senders cached
/// by `request`; what each callback finds of a sender, of process `pid`
/// when given, comes to the receiver.
fn register(
    client: &IUIAutomation6,
    root: &IUIAutomationElement,
    listen: Listen,
    request: &IUIAutomationCacheRequest,
    pid: Option<u32>,
) -> Receiver<Found> {
    let (send, found) = channel();
    let (handler, _reports) = Handler::calling(Some(Box::new(move |sender| {
        // SAFETY: a live element with its process cached.
        let process = unsafe { sender.CachedProcessId() }.unwrap_or(0);
        if pid.is_some_and(|pid| u32::try_from(process).ok() != Some(pid)) {
            return;
        }
        let from = now_us();
        let cached = cached_id(sender);
        let _ = send.send(Found {
            sender: uia::share(sender),
            cached,
            span: (from, now_us()),
            live: runtime_id(sender),
        });
    })));
    match listen {
        Listen::Focus => {
            let handler = events::as_focus_handler(&handler);
            // SAFETY: a live client, cache request and handler.
            unsafe { client.AddFocusChangedEventHandler(request, &handler) }
        }
        Listen::FocusGroup => {
            // SAFETY: a live client.
            let group = unsafe { client.CreateEventHandlerGroup() }.expect("a group");
            let event = UIA_AutomationFocusChangedEventId;
            // SAFETY: a live group, cache request and handler.
            unsafe { group.AddAutomationEventHandler(event, TreeScope_Subtree, request, &handler) }
                .expect("the group's handler");
            // SAFETY: a live client, element and group.
            unsafe { client.AddEventHandlerGroup(root, &group) }
        }
        Listen::Name => {
            let handler = events::as_property_handler(&handler);
            // SAFETY: a live client, element, cache request and handler.
            unsafe {
                client.AddPropertyChangedEventHandlerNativeArray(
                    root,
                    TreeScope_Subtree,
                    request,
                    &handler,
                    &[UIA_NamePropertyId],
                )
            }
        }
        Listen::Structure => {
            let handler = events::as_structure_handler(&handler);
            // SAFETY: a live client, element, cache request and handler.
            unsafe {
                client.AddStructureChangedEventHandler(root, TreeScope_Subtree, request, &handler)
            }
        }
        Listen::Notification => {
            let handler = events::as_notification_handler(&handler);
            // SAFETY: a live client, element, cache request and handler.
            unsafe {
                client.AddNotificationEventHandler(root, TreeScope_Subtree, request, &handler)
            }
        }
        // SAFETY: a live client, element, cache request and handler.
        Listen::Automation(event) => unsafe {
            client.AddAutomationEventHandler(event, root, TreeScope_Subtree, request, &handler)
        },
    }
    .expect("the registration");
    found
}

/// One event's figures.
struct Event {
    /// The provider calls from the raise until the callback began to read.
    cost: usize,
    /// Those of the callback's cached read.
    reading: usize,
    found: Found,
}

/// Registers as `kind` says with `request`, raises its event twice, so that
/// the second finds its connection made, and gives the second's figures;
/// `None` when it was not heard.
fn one_event(
    provider: &mut Provider,
    client: &IUIAutomation6,
    kind: &Kind,
    request: &IUIAutomationCacheRequest,
) -> Option<Event> {
    let (window, node) = kind.on;
    let root = uia::element(client, provider.hwnd(window)).expect("the window's element");
    if window == UIA && matches!(kind.listen, Listen::FocusGroup) {
        provider.request(&format!("focus {window} {node}"));
    }
    let found = register(client, &root, kind.listen, request, Some(provider.pid));
    let raise = format!("raise {} {window} {node}", kind.raise);
    let mut heard = || {
        provider.log();
        let from = now_us();
        provider.request(&raise);
        let heard = found.recv_timeout(Duration::from_secs(5)).ok()?;
        Some((heard, from, provider.log()))
    };
    let event = heard().and_then(|_| heard()).map(|(found, from, log)| {
        let cost = calls_between(&log, from, found.span.0);
        note::evidence(&format!("{raise}: {}", cost.join(" ")));
        Event {
            cost: cost.len(),
            reading: calls_between(&log, found.span.0, found.span.1).len(),
            found,
        }
    });
    // SAFETY: a live client object.
    unsafe { client.RemoveAllEventHandlers() }.expect("the removal");
    event
}

/// A client object, with a cache request of the name and the process, and
/// one that also holds the runtime id.
fn client() -> (
    IUIAutomation6,
    IUIAutomationCacheRequest,
    IUIAutomationCacheRequest,
) {
    let client = uia::client();
    uia::set_timeouts(&client, 2_000, 5_000);
    let request = |ids: &[_]| uia::cache_request(&client, ids).expect("a cache request");
    let without = request(&[UIA_NamePropertyId, UIA_ProcessIdPropertyId]);
    let with = request(&[
        UIA_NamePropertyId,
        UIA_ProcessIdPropertyId,
        UIA_RuntimeIdPropertyId,
    ]);
    (client, without, with)
}

/// Whether the cached read of every element UIA's proxies serve in the MSAA
/// window, its title bar's parts, answers as `GetRuntimeId` with no
/// provider call.
fn proxied(
    provider: &mut Provider,
    client: &IUIAutomation6,
    request: &IUIAutomationCacheRequest,
) -> bool {
    let root = uia::element(client, provider.hwnd(MSAA)).expect("the window's element");
    // SAFETY: a live client object.
    let all = unsafe { client.CreateTrueCondition() }.expect("a condition");
    // SAFETY: live element, condition and cache request.
    let found = unsafe { root.FindAllBuildCache(TreeScope_Descendants, &all, request) }
        .expect("its descendants");
    let mut answers = Vec::new();
    // SAFETY: a live array.
    for at in 0..unsafe { found.Length() }.expect("the array's length") {
        // SAFETY: an index inside the array.
        let element = unsafe { found.GetElement(at) }.expect("a descendant");
        let (cached, calls) = counted(provider, || cached_id(&element));
        let live = runtime_id(&element);
        // The window's own two MSAA children have no id.
        if !live.is_empty() {
            answers.push(cached == live && calls.is_empty());
        }
    }
    !answers.is_empty() && answers.iter().all(|same| *same)
}

/// Runs `event-runtime-id`.
pub fn raised(report: &mut Report) {
    let mut silent = Vec::new();
    let mut held = Vec::new();
    let mut plain_reads = Vec::new();
    let mut sender_reads = Vec::new();
    let mut costs = Vec::new();
    let mut proxies = Vec::new();
    for _ in 0..trials() {
        let mut provider = Provider::launch(&["--windows", WINDOWS]);
        let (client, without, with) = client();
        proxies.push(proxied(&mut provider, &client, &with));
        let mut senders = Vec::new();
        for kind in &KINDS {
            let bare = one_event(&mut provider, &client, kind, &without);
            let event = one_event(&mut provider, &client, kind, &with);
            let (Some(bare), Some(event)) = (bare, event) else {
                report.unmet(kind.name, "the event was not heard");
                continue;
            };
            println!(
                "{}: provider calls of one event {} without the id asked and {} with it; the cached id {:?}",
                kind.name, bare.cost, event.cost, event.found.cached
            );
            costs.push(event.cost == bare.cost);
            held.push(bare.found.cached == bare.found.live);
            let in_callback = event.reading == 0 && event.found.cached == event.found.live;
            // The same node found with nothing cached: the control.
            let plain = kind.fragment().then(|| {
                let root = uia::element(&client, provider.hwnd(UIA)).expect("the window's element");
                let plain = uia::node(&client, &root, kind.on.1).expect("the node");
                let _ = runtime_id(&plain);
                plain
            });
            senders.push((kind, in_callback, event.found, plain));
        }
        uia::pause(
            Duration::from_secs(1),
            "for the copies of the runtime ids to lapse",
        );
        for (kind, in_callback, found, plain) in senders {
            let element = uia::resolve(&found.sender);
            let (cached, calls) = counted(&mut provider, || cached_id(&element));
            silent.push(in_callback && calls.is_empty() && cached == found.live);
            if let Some(plain) = plain {
                plain_reads.push(counted(&mut provider, || runtime_id(&plain)).1.len());
            }
            let read = counted(&mut provider, || runtime_id(&element)).1.len();
            sender_reads.push((kind.name, read));
        }
    }
    report.claim(
        "an event's sender's cached runtime id, each kind of event: no provider call and GetRuntimeId's answer, in the callback and after a pause of 1 s",
        &runs(&silent),
        "true",
        deterministic(&silent, &true),
    );
    report.claim(
        "the control, GetRuntimeId after the pause on the same node found with nothing cached: provider calls",
        &runs(&plain_reads),
        "6",
        deterministic(&plain_reads, &6),
    );
    // Only a sender without an id is asked for it again.
    let asked: Vec<bool> = sender_reads
        .iter()
        .map(|(name, calls)| (*calls > 0) == (*name == "focus, an MSAA child"))
        .collect();
    report.claim(
        "GetRuntimeId of the sender itself after the pause makes provider calls only for the MSAA child, which has no id",
        &runs(&asked),
        "true",
        relation(&asked),
    );
    report.claim(
        "a sender whose cache request does not ask for the runtime id holds it too",
        &runs(&held),
        "true",
        deterministic(&held, &true),
    );
    report.claim(
        "one event costs the same provider calls with the runtime id asked as without",
        &runs(&costs),
        "true",
        deterministic(&costs, &true),
    );
    report.claim(
        "elements UIA's own proxies serve: the cached id is GetRuntimeId's, with no provider call",
        &runs(&proxies),
        "true",
        deterministic(&proxies, &true),
    );
}

/// Runs `focused-runtime-id`: the desktop's focus handler hears the element
/// focused as it is registered, in whichever application is in front, whose
/// calls cannot be counted.
pub fn focused(report: &mut Report) {
    let claim = "the focus in front, heard by the desktop's focus handler: its cached runtime id is GetRuntimeId's, and not empty";
    let mut same = Vec::new();
    for _ in 0..trials() {
        let (client, _, with) = client();
        // SAFETY: a live client object.
        let root = unsafe { client.GetRootElement() }.expect("the desktop");
        let found = register(&client, &root, Listen::Focus, &with, None);
        let heard = found.recv_timeout(Duration::from_secs(5));
        // SAFETY: a live client object.
        unsafe { client.RemoveAllEventHandlers() }.expect("the removal");
        let Ok(found) = heard else {
            report.unmet(claim, "no window is in front, or it has no focus");
            return;
        };
        same.push(found.cached == found.live && !found.cached.is_empty());
    }
    report.claim(claim, &runs(&same), "true", deterministic(&same, &true));
}
