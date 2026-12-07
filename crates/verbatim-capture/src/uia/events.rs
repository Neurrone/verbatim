//! The UI Automation events NVDA registers for, where it registers for them
//! on Windows 11 22H2 and later (`source/UIAHandler/__init__.py`,
//! `_registerGlobalEventHandlers`, `_createLocalEventHandlerGroup` and
//! `addLocalEventHandlerGroupToElement`; `_shouldSelectivelyRegister` in
//! `source/UIAHandler/utils.py`): the focus everywhere, a few events of every
//! element, and the rest only of the focused element and its ancestors, moved
//! as the focus moves. An application computes and sends each event for
//! every client that listens to it, on its own UI thread, so listening as
//! NVDA does costs it no more than NVDA's own listening does again.
//!
//! The one difference from NVDA: the focus's group asks for text changes of
//! every focus, where NVDA asks for them only of some classes, since NVDA's
//! class lists count as program exceptions (Dickson, 2026-12-07). An extra event changes
//! no replay of NVDA, which is given only what it registers for.

use std::sync::Arc;

use verbatim_world::format::{Signal, WorldTime};
use windows::Win32::Foundation::E_ILLEGAL_METHOD_CALL;
use windows::Win32::UI::Accessibility::{
    IUIAutomationActiveTextPositionChangedEventHandler, IUIAutomationCacheRequest,
    IUIAutomationElement, IUIAutomationEventHandler, IUIAutomationEventHandlerGroup,
    IUIAutomationFocusChangedEventHandler, IUIAutomationNotificationEventHandler,
    IUIAutomationPropertyChangedEventHandler, TreeScope, TreeScope_Ancestors, TreeScope_Element,
    TreeScope_Subtree, UIA_EVENT_ID, UIA_PROPERTY_ID,
};
use windows::core::{AgileReference, Error, Interface, Result};

use super::{Uia, is_gone, mapping};
use crate::clock::Clock;
use crate::names;

/// The events asked for of every element, NVDA's
/// `globalEventHandlerGroupUIAEventIds`.
pub const GLOBAL_EVENTS: [&str; 12] = [
    "LiveRegionChanged",
    "SelectionItem_ElementSelected",
    "MenuOpened",
    "SelectionItem_ElementAddedToSelection",
    "SelectionItem_ElementRemovedFromSelection",
    "ToolTipOpened",
    "Window_WindowOpened",
    "SystemAlert",
    "LayoutInvalidated",
    "Drag_DragStart",
    "Drag_DragCancel",
    "Drag_DragComplete",
];

/// The properties whose changes are asked for of every element, NVDA's
/// `globalEventHandlerGroupUIAPropertyIds`.
pub const GLOBAL_PROPERTIES: [&str; 3] = [
    "RangeValueValue",
    "DragDropEffect",
    "DropTargetDropTargetEffect",
];

/// The events asked for of the focus and its ancestors, NVDA's
/// `localEventHandlerGroupUIAEventIds`, with a text's changes.
pub const LOCAL_EVENTS: [&str; 2] = ["Text_TextSelectionChanged", "Text_TextChanged"];

/// The properties whose changes are asked for of the focus and its
/// ancestors, NVDA's `localEventHandlerGroupUIAPropertyIds`.
pub const LOCAL_PROPERTIES: [&str; 8] = [
    "Name",
    "HelpText",
    "ExpandCollapseExpandCollapseState",
    "ToggleToggleState",
    "IsEnabled",
    "ValueValue",
    "ControllerFor",
    "ItemStatus",
];

/// UI Automation's number for a property's change.
const PROPERTY_CHANGED: i32 = 20004;

/// The ids of these events.
fn event_ids(events: &[&str]) -> Vec<i32> {
    let ids = events.iter().map(|name| names::event_id(name));
    ids.map(|id| id.expect("an event UI Automation names"))
        .collect()
}

/// The ids of these properties.
fn property_ids(properties: &[&str]) -> Vec<i32> {
    let ids = properties.iter().map(|name| names::property_id(name));
    ids.map(|id| id.expect("a property UI Automation names"))
        .collect()
}

/// Every event asked for, each with its property for a property's change
/// and 0 for any other, which no client-side proxy may make from a
/// `WinEvent`, as NVDA's `ignoreWinEventsMap` asks.
fn unmapped() -> Vec<(i32, i32)> {
    let properties = GLOBAL_PROPERTIES.iter().chain(&LOCAL_PROPERTIES);
    let properties: Vec<_> = properties.copied().collect();
    let changed = property_ids(&properties).into_iter();
    let changed = changed.map(|property| (PROPERTY_CHANGED, property));
    let events = GLOBAL_EVENTS.iter().chain(&LOCAL_EVENTS);
    let events: Vec<_> = events.copied().collect();
    let events = event_ids(&events).into_iter().map(|event| (event, 0));
    changed.chain(events).collect()
}

/// An event as it arrived.
pub struct Raised {
    /// When.
    pub t: WorldTime,
    /// What it was.
    pub signal: Signal,
    /// Its sender, with everything cached.
    pub sender: AgileReference<IUIAutomationElement>,
}

/// What is done with each event, on UI Automation's threads: it must not
/// block.
pub type Sink = Arc<dyn Fn(Result<Raised>) + Send + Sync>;

/// The group of events asked for of the focus and its ancestors, and the
/// element it is asked of.
pub struct Listening {
    /// The group.
    near: IUIAutomationEventHandlerGroup,
    /// The focused element the group is asked of, if any.
    on: Option<IUIAutomationElement>,
}

/// The handlers asked for by a call of their own, beside the groups' events
/// and property changes, in NVDA's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    /// The focus, from the client.
    Focus,
    /// Notifications, in the global group.
    Notification,
    /// Active text positions, in the global group.
    ActiveTextPosition,
}

const CALLS: [Call; 3] = [Call::Focus, Call::Notification, Call::ActiveTextPosition];

/// The global group's scope, from the desktop's element.
const GLOBAL_SCOPE: TreeScope = TreeScope_Subtree;

/// The local group's scope, from the focused element.
const LOCAL_SCOPE: TreeScope = TreeScope(TreeScope_Ancestors.0 | TreeScope_Element.0);

/// Asks for the events until the process ends, as NVDA does: client-side
/// proxies are told to make none of them, then the focus is asked for, and
/// one group on the desktop's element. The focus's own group is asked for
/// by [`Uia::follow_focus`].
///
/// # Errors
///
/// When UI Automation refuses.
pub fn listen(uia: &mut Uia, clock: Clock, sink: Sink) -> Result<()> {
    mapping::unmapped(&uia.client, &unmapped())?;
    // SAFETY: a local call on the live client.
    let root = unsafe { uia.client.GetRootElement() }?;
    let handler = handler::Handler {
        properties: uia.properties.clone(),
        clock,
        sink,
    };
    let events: IUIAutomationEventHandler = handler.into();
    let base = &uia.base;
    let all = GLOBAL_SCOPE;
    let everywhere = group(uia, &events, all, &GLOBAL_EVENTS, &GLOBAL_PROPERTIES)?;
    for call in CALLS {
        match call {
            Call::Focus => {
                let focus: IUIAutomationFocusChangedEventHandler = events.cast()?;
                // SAFETY: a live client, request and handler.
                unsafe { uia.client.AddFocusChangedEventHandler(base, &focus) }?;
            }
            Call::Notification => {
                let notices: IUIAutomationNotificationEventHandler = events.cast()?;
                // SAFETY: a local call on a live group, request and handler.
                unsafe { everywhere.AddNotificationEventHandler(all, base, &notices) }?;
            }
            Call::ActiveTextPosition => {
                let moves: IUIAutomationActiveTextPositionChangedEventHandler = events.cast()?;
                // SAFETY: as above.
                unsafe { everywhere.AddActiveTextPositionChangedEventHandler(all, base, &moves) }?;
            }
        }
    }
    let listening = Listening {
        near: group(uia, &events, LOCAL_SCOPE, &LOCAL_EVENTS, &LOCAL_PROPERTIES)?,
        on: None,
    };
    // SAFETY: a live client, element and group.
    unsafe { uia.client.AddEventHandlerGroup(&root, &everywhere) }?;
    uia.listening = Some(listening);
    Ok(())
}

/// A group of these events and properties' changes in `scope`, each with
/// the event cache. Local.
fn group(
    uia: &Uia,
    handler: &IUIAutomationEventHandler,
    scope: TreeScope,
    events: &[&str],
    changed: &[&str],
) -> Result<IUIAutomationEventHandlerGroup> {
    let cache: &IUIAutomationCacheRequest = &uia.base;
    // SAFETY: a local call on the live client.
    let group = unsafe { uia.client.CreateEventHandlerGroup() }?;
    for event in event_ids(events) {
        // SAFETY: a local call on a live group, request and handler.
        unsafe { group.AddAutomationEventHandler(UIA_EVENT_ID(event), scope, cache, handler) }?;
    }
    let on_change: IUIAutomationPropertyChangedEventHandler = handler.cast()?;
    let properties = property_ids(changed).into_iter().map(UIA_PROPERTY_ID);
    let properties: Vec<_> = properties.collect();
    // SAFETY: as above.
    unsafe { group.AddPropertyChangedEventHandler(scope, cache, &on_change, &properties) }?;
    Ok(group)
}

impl Uia {
    /// Moves the focus's group of events to `focus`, as NVDA does when an
    /// element gains the focus: a call into the application each for the
    /// element that had it and for `focus`. A group left on an element that
    /// went is forgotten by UI Automation, so its removal fails only then
    /// without an error.
    ///
    /// # Errors
    ///
    /// When UI Automation refuses, the group staying where it was, and when
    /// [`listen`] has not asked for the events.
    pub(super) fn follow_focus(&mut self, focus: &IUIAutomationElement) -> Result<()> {
        let Some(listening) = self.listening.as_mut() else {
            let why = "the focus's events are followed only once listened to";
            return Err(Error::new(E_ILLEGAL_METHOD_CALL, why));
        };
        if let Some(on) = listening.on.take() {
            // SAFETY: a call on the live client with a live element and group.
            let removed = unsafe { self.client.RemoveEventHandlerGroup(&on, &listening.near) };
            if let Err(error) = removed
                && !is_gone(&error)
            {
                listening.on = Some(on);
                return Err(error);
            }
        }
        // SAFETY: as above.
        unsafe { self.client.AddEventHandlerGroup(focus, &listening.near) }?;
        listening.on = Some(focus.clone());
        Ok(())
    }
}

/// The module that the macro's generated code needs its lints off for.
mod handler {
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        IUIAutomationActiveTextPositionChangedEventHandler,
        IUIAutomationActiveTextPositionChangedEventHandler_Impl, IUIAutomationElement,
        IUIAutomationEventHandler, IUIAutomationEventHandler_Impl,
        IUIAutomationFocusChangedEventHandler, IUIAutomationFocusChangedEventHandler_Impl,
        IUIAutomationNotificationEventHandler, IUIAutomationNotificationEventHandler_Impl,
        IUIAutomationPropertyChangedEventHandler, IUIAutomationPropertyChangedEventHandler_Impl,
        IUIAutomationTextRange, NotificationKind, NotificationProcessing, UIA_EVENT_ID,
        UIA_PROPERTY_ID,
    };
    use windows::core::{AgileReference, BSTR, Ref, Result, implement};

    use super::{Raised, Signal, Sink, names};
    use crate::clock::Clock;
    use crate::variant::value;

    /// The one object that every event comes to.
    #[implement(
        IUIAutomationEventHandler,
        IUIAutomationFocusChangedEventHandler,
        IUIAutomationPropertyChangedEventHandler,
        IUIAutomationNotificationEventHandler,
        IUIAutomationActiveTextPositionChangedEventHandler
    )]
    pub(super) struct Handler {
        pub properties: Vec<(UIA_PROPERTY_ID, String)>,
        pub clock: Clock,
        pub sink: Sink,
    }

    impl Handler {
        fn raised(&self, sender: &Ref<IUIAutomationElement>, signal: impl FnOnce() -> Signal) {
            let t = self.clock.now();
            if let Some(sender) = sender.as_ref() {
                let sender = AgileReference::new(sender);
                (self.sink)(sender.map(|sender| Raised {
                    t,
                    signal: signal(),
                    sender,
                }));
            }
        }
    }

    impl IUIAutomationEventHandler_Impl for Handler_Impl {
        fn HandleAutomationEvent(
            &self,
            sender: Ref<IUIAutomationElement>,
            event: UIA_EVENT_ID,
        ) -> Result<()> {
            self.raised(&sender, || Signal::Event(names::event(event.0)));
            Ok(())
        }
    }

    impl IUIAutomationFocusChangedEventHandler_Impl for Handler_Impl {
        fn HandleFocusChangedEvent(&self, sender: Ref<IUIAutomationElement>) -> Result<()> {
            let name = "AutomationFocusChanged".to_owned();
            self.raised(&sender, || Signal::Event(name));
            Ok(())
        }
    }

    impl IUIAutomationActiveTextPositionChangedEventHandler_Impl for Handler_Impl {
        fn HandleActiveTextPositionChangedEvent(
            &self,
            sender: Ref<IUIAutomationElement>,
            _range: Ref<IUIAutomationTextRange>,
        ) -> Result<()> {
            let name = "ActiveTextPositionChanged".to_owned();
            self.raised(&sender, || Signal::Event(name));
            Ok(())
        }
    }

    impl IUIAutomationPropertyChangedEventHandler_Impl for Handler_Impl {
        fn HandlePropertyChangedEvent(
            &self,
            sender: Ref<IUIAutomationElement>,
            property: UIA_PROPERTY_ID,
            new: &VARIANT,
        ) -> Result<()> {
            let mut known = self.properties.iter();
            let known = known.find(|known| known.0 == property);
            self.raised(&sender, || Signal::Property {
                name: known.map_or_else(|| property.0.to_string(), |known| known.1.clone()),
                value: value(new, &mut Vec::new()),
            });
            Ok(())
        }
    }

    impl IUIAutomationNotificationEventHandler_Impl for Handler_Impl {
        fn HandleNotificationEvent(
            &self,
            sender: Ref<IUIAutomationElement>,
            kind: NotificationKind,
            processing: NotificationProcessing,
            text: &BSTR,
            activity: &BSTR,
        ) -> Result<()> {
            self.raised(&sender, || Signal::Notification {
                kind: kind.0,
                processing: processing.0,
                text: String::from_utf16_lossy(text),
                activity: String::from_utf16_lossy(activity),
            });
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::process::Command;

    use windows::Win32::UI::Accessibility::{
        TreeScope, TreeScope_Ancestors, TreeScope_Element, TreeScope_Subtree,
    };

    use super::{
        CALLS, Call, GLOBAL_EVENTS, GLOBAL_PROPERTIES, GLOBAL_SCOPE, LOCAL_EVENTS,
        LOCAL_PROPERTIES, LOCAL_SCOPE,
    };

    /// What git prints, run in this crate's folder.
    fn git(arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("git runs");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {arguments:?}: {error}");
        String::from_utf8(output.stdout).expect("UTF-8")
    }

    /// NVDA's `source/UIAHandler/__init__.py` at the commit the repository
    /// pins under `nvda/`, from the submodule's own repository, whatever it
    /// has checked out, as the port list's generator reads NVDA
    /// (`docs/porting/port-list/generate.py`).
    fn uia_handler() -> String {
        let pinned = git(&["ls-files", "-s", "--", ":/nvda"]);
        let pin = pinned.split_whitespace().nth(1).expect("nvda is pinned");
        let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]);
        let nvda = format!("--git-dir={}/modules/nvda", common.trim());
        let file = format!("{pin}:source/UIAHandler/__init__.py");
        git(&[&nvda, "show", &file])
    }

    /// The UI Automation names in the literal that begins at `start`, up to
    /// the line that closes it, its comments left out: `UIA.UIA_NameEventId`
    /// as `Name`.
    fn named(source: &str, start: &str) -> BTreeSet<String> {
        let (_, after) = source.split_once(start).expect(start);
        let lines = after.lines().skip(1);
        let lines = lines.take_while(|line| !matches!(*line, "}" | ")" | "\t},"));
        let lines = lines.filter(|line| !line.trim_start().starts_with('#'));
        lines.filter_map(name).map(str::to_owned).collect()
    }

    /// The UI Automation name a line of NVDA's names, if any.
    fn name(line: &str) -> Option<&str> {
        let (_, id) = line.split_once("UIA.UIA_")?;
        let id = id
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()?;
        id.strip_suffix("EventId")
            .or_else(|| id.strip_suffix("PropertyId"))
    }

    /// The scopes that NVDA's code names, each line as it is written.
    fn scopes(code: &str) -> BTreeSet<&str> {
        let scoped = code.lines().filter(|line| line.contains("UIA.TreeScope_"));
        scoped.map(str::trim).collect()
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// Each line of NVDA's that the groups are made by, as it is written.
    fn holds(source: &str, line: &str) {
        assert!(
            source.lines().any(|one| one == line),
            "NVDA no longer has {line:?}"
        );
    }

    /// NVDA's global group asks for the events of `UIAEventIdsToNVDAEventNames`
    /// less the local ones, and the changes of the properties it names; the
    /// local group, the rest of `UIAPropertyIdsToNVDAEventNames` and the local
    /// events. The recorder asks for the same, and for text changes of every
    /// focus, where NVDA's local group asks for them of some classes only.
    #[test]
    fn the_recorder_listens_as_nvda_does_and_to_one_event_more() {
        let source = uia_handler();
        let mut events = named(&source, "UIAEventIdsToNVDAEventNames: dict[int, str] = {");
        events.extend(named(&source, "UIAEventIdsToNVDAEventNames.update("));
        let properties = named(&source, "UIAPropertyIdsToNVDAEventNames = {");
        let global_properties = named(&source, "globalEventHandlerGroupUIAPropertyIds = {");
        let local_events = named(&source, "localEventHandlerGroupUIAEventIds.update(");
        holds(
            &source,
            "globalEventHandlerGroupUIAEventIds = set(UIAEventIdsToNVDAEventNames) - localEventHandlerGroupUIAEventIds",
        );
        holds(&source, "localEventHandlerGroupUIAPropertyIds = (");
        holds(
            &source,
            "\tset(UIAPropertyIdsToNVDAEventNames) - globalEventHandlerGroupUIAPropertyIds",
        );
        holds(&source, "localEventHandlerGroupUIAEventIds = set()");
        let global_events = &events - &local_events;
        let local_properties = &properties - &global_properties;
        assert_eq!(set(&GLOBAL_EVENTS), global_events);
        assert_eq!(set(&GLOBAL_PROPERTIES), global_properties);
        let mut local = local_events;
        local.insert("Text_TextChanged".to_owned());
        assert_eq!(set(&LOCAL_EVENTS), local);
        assert_eq!(set(&LOCAL_PROPERTIES), local_properties);
        // Each list names each once.
        let lists = [
            &GLOBAL_EVENTS[..],
            &GLOBAL_PROPERTIES,
            &LOCAL_EVENTS,
            &LOCAL_PROPERTIES,
        ];
        for list in lists {
            assert_eq!(set(list).len(), list.len(), "{list:?}");
        }
    }

    /// NVDA's `_registerGlobalEventHandlers` asks for the focus from the
    /// client, then notifications and active text positions in the global
    /// group, each by a call of its own, the global group in the subtree
    /// scope; `_createLocalEventHandlerGroup` asks in the focus's and its
    /// ancestors' scope.
    #[test]
    fn the_recorder_asks_nvdas_handlers_in_nvdas_scopes() {
        let source = uia_handler();
        let (_, global) = source
            .split_once("def _registerGlobalEventHandlers(")
            .expect("NVDA's global registration");
        let (global, local) = global
            .split_once("def _createLocalEventHandlerGroup(")
            .expect("NVDA's local group");
        let (local, _) = local.split_once("\tdef ").expect("the next method");
        let calls = [
            (
                Call::Focus,
                "self.clientObject.AddFocusChangedEventHandler(",
            ),
            (
                Call::Notification,
                "self.globalEventHandlerGroup.AddNotificationEventHandler(",
            ),
            (
                Call::ActiveTextPosition,
                "self.globalEventHandlerGroup.AddActiveTextPositionChangedEventHandler(",
            ),
        ];
        let mut at: Vec<_> = calls
            .iter()
            .map(|(call, text)| (global.find(text).expect(text), *call))
            .collect();
        at.sort_unstable_by_key(|(at, _)| *at);
        assert_eq!(
            CALLS.to_vec(),
            at.into_iter().map(|(_, call)| call).collect::<Vec<_>>()
        );
        assert_eq!(scopes(global), BTreeSet::from(["UIA.TreeScope_Subtree,"]));
        let near = "UIA.TreeScope_Ancestors | UIA.TreeScope_Element,";
        assert_eq!(scopes(local), BTreeSet::from([near]));
        assert_eq!(GLOBAL_SCOPE, TreeScope_Subtree);
        let near = TreeScope(TreeScope_Ancestors.0 | TreeScope_Element.0);
        assert_eq!(LOCAL_SCOPE, near);
    }
}
