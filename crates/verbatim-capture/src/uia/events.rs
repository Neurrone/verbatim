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

use verbatim_world::format::{Signal, Value, WorldTime};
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

    use windows::Win32::System::Com::SAFEARRAY;
    use windows::Win32::System::Variant::{VARIANT, VT_I4};
    use windows::Win32::UI::Accessibility::{
        IUIAutomationActiveTextPositionChangedEventHandler,
        IUIAutomationActiveTextPositionChangedEventHandler_Impl, IUIAutomationElement,
        IUIAutomationEventHandler, IUIAutomationEventHandler_Impl,
        IUIAutomationFocusChangedEventHandler, IUIAutomationFocusChangedEventHandler_Impl,
        IUIAutomationNotificationEventHandler, IUIAutomationNotificationEventHandler_Impl,
        IUIAutomationPropertyChangedEventHandler, IUIAutomationPropertyChangedEventHandler_Impl,
        IUIAutomationStructureChangedEventHandler, IUIAutomationStructureChangedEventHandler_Impl,
        IUIAutomationTextRange, NotificationKind, NotificationProcessing, StructureChangeType,
        UIA_EVENT_ID, UIA_PROPERTY_ID,
    };
    use windows::core::{AgileReference, BSTR, Ref, Result, implement};

    use super::{Raised, Signal, Sink, Value, names};
    use crate::clock::Clock;
    use crate::variant::value;

    /// The one object that every event comes to.
    #[implement(
        IUIAutomationEventHandler,
        IUIAutomationFocusChangedEventHandler,
        IUIAutomationPropertyChangedEventHandler,
        IUIAutomationStructureChangedEventHandler,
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

    impl IUIAutomationStructureChangedEventHandler_Impl for Handler_Impl {
        fn HandleStructureChangedEvent(
            &self,
            sender: Ref<IUIAutomationElement>,
            change: StructureChangeType,
            runtime_id: *const SAFEARRAY,
        ) -> Result<()> {
            self.raised(&sender, || Signal::Structure {
                change: change.0,
                runtime_id: borrowed(runtime_id),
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

    /// The numbers in an array that stays UI Automation's.
    fn borrowed(array: *const SAFEARRAY) -> Vec<i32> {
        let variant = crate::variant::holding(VT_I4, array.cast_mut());
        let variant = std::mem::ManuallyDrop::new(variant);
        match value(&variant, &mut Vec::new()) {
            Value::I4s(numbers) => numbers,
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use windows::Win32::UI::Accessibility::{
        TreeScope, TreeScope_Ancestors, TreeScope_Element, TreeScope_Subtree,
    };

    use super::{
        CALLS, Call, GLOBAL_EVENTS, GLOBAL_PROPERTIES, GLOBAL_SCOPE, LOCAL_EVENTS,
        LOCAL_PROPERTIES, LOCAL_SCOPE,
    };

    /// NVDA's calls of their own, in `_registerGlobalEventHandlers`, each
    /// with its line.
    const NVDA_CALLS: [(u32, Call); 3] = [
        (593, Call::Focus),
        (629, Call::Notification),
        (635, Call::ActiveTextPosition),
    ];

    /// The global group's scope at 599, 615, 630 and 636, and the local
    /// group's at 650, 656, 664, 670 and 676.
    #[test]
    fn the_recorder_asks_nvdas_handlers_in_nvdas_scopes() {
        assert_eq!(CALLS, NVDA_CALLS.map(|(_, call)| call));
        assert_eq!(GLOBAL_SCOPE, TreeScope_Subtree);
        let near = TreeScope(TreeScope_Ancestors.0 | TreeScope_Element.0);
        assert_eq!(LOCAL_SCOPE, near);
    }

    /// Where NVDA registers each event and property change, as
    /// `nvda/source/UIAHandler/__init__.py` lists them.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Group {
        /// `globalEventHandlerGroupUIAEventIds`, 289.
        GlobalEvent,
        /// `globalEventHandlerGroupUIAPropertyIds`, 241 to 245.
        GlobalProperty,
        /// `localEventHandlerGroupUIAEventIds`, 283 to 287.
        LocalEvent,
        /// `localEventHandlerGroupUIAPropertyIds`, 247 to 249.
        LocalProperty,
    }

    /// NVDA's registrations, each with its line: UI Automation's name and
    /// its group.
    const NVDA: [(u32, &str, Group); 24] = [
        // `UIAEventIdsToNVDAEventNames`, 258 to 274, less the local one.
        (259, "LiveRegionChanged", Group::GlobalEvent),
        (260, "SelectionItem_ElementSelected", Group::GlobalEvent),
        (261, "MenuOpened", Group::GlobalEvent),
        (
            262,
            "SelectionItem_ElementAddedToSelection",
            Group::GlobalEvent,
        ),
        (
            263,
            "SelectionItem_ElementRemovedFromSelection",
            Group::GlobalEvent,
        ),
        (265, "ToolTipOpened", Group::GlobalEvent),
        (268, "Window_WindowOpened", Group::GlobalEvent),
        (269, "SystemAlert", Group::GlobalEvent),
        (270, "LayoutInvalidated", Group::GlobalEvent),
        (271, "Drag_DragStart", Group::GlobalEvent),
        (272, "Drag_DragCancel", Group::GlobalEvent),
        (273, "Drag_DragComplete", Group::GlobalEvent),
        // Added to the events at 280 and made local at 285.
        (285, "Text_TextSelectionChanged", Group::LocalEvent),
        // `UIAPropertyIdsToNVDAEventNames`, 227 to 239, split by 241 to 249.
        (228, "Name", Group::LocalProperty),
        (229, "HelpText", Group::LocalProperty),
        (
            230,
            "ExpandCollapseExpandCollapseState",
            Group::LocalProperty,
        ),
        (231, "ToggleToggleState", Group::LocalProperty),
        (232, "IsEnabled", Group::LocalProperty),
        (233, "ValueValue", Group::LocalProperty),
        (242, "RangeValueValue", Group::GlobalProperty),
        (235, "ControllerFor", Group::LocalProperty),
        (236, "ItemStatus", Group::LocalProperty),
        (243, "DragDropEffect", Group::GlobalProperty),
        (244, "DropTargetDropTargetEffect", Group::GlobalProperty),
    ];

    /// The one registration beyond NVDA's: text changes of every focus,
    /// where NVDA's local group asks for them of some classes only (675,
    /// 714).
    const EXTRA_LOCAL_EVENTS: [&str; 1] = ["Text_TextChanged"];

    fn nvdas(group: Group) -> BTreeSet<&'static str> {
        let named = NVDA.iter().filter(|(_, _, of)| *of == group);
        named.map(|(_, name, _)| *name).collect()
    }

    fn set<'a>(names: &[&'a str]) -> BTreeSet<&'a str> {
        names.iter().copied().collect()
    }

    /// The focus handler (593), notifications (629) and active text
    /// positions (635) are registered by `listen` beside these, each by a
    /// call of its own.
    #[test]
    fn the_recorder_listens_as_nvda_does_and_to_one_event_more() {
        assert_eq!(set(&GLOBAL_EVENTS), nvdas(Group::GlobalEvent));
        assert_eq!(set(&GLOBAL_PROPERTIES), nvdas(Group::GlobalProperty));
        let mut local = nvdas(Group::LocalEvent);
        local.extend(EXTRA_LOCAL_EVENTS);
        assert_eq!(set(&LOCAL_EVENTS), local);
        assert_eq!(set(&LOCAL_PROPERTIES), nvdas(Group::LocalProperty));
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
}
