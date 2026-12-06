//! Every UI Automation event of every application.

use std::sync::Arc;

use verbatim_world::format::{Signal, Value, WorldTime};
use windows::Win32::UI::Accessibility::{
    IUIAutomationActiveTextPositionChangedEventHandler, IUIAutomationElement,
    IUIAutomationEventHandler, IUIAutomationEventHandlerGroup,
    IUIAutomationFocusChangedEventHandler, IUIAutomationNotificationEventHandler,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationStructureChangedEventHandler,
    TreeScope_Subtree, UIA_EVENT_ID, UIA_PROPERTY_ID,
};
use windows::core::{AgileReference, Interface, Result};

use super::Uia;
use crate::clock::Clock;
use crate::names;

/// The events that come to handlers of their own, or as a focus change.
const ELSEWHERE: [&str; 7] = [
    "AutomationPropertyChanged",
    "AutomationFocusChanged",
    "StructureChanged",
    "Changes",
    "Notification",
    "ActiveTextPositionChanged",
    "TextEdit_TextChanged",
];

/// The properties whose changes are not asked for: an application raises
/// them for each frame of a scroll or a move, no reader registers for them,
/// and each would cost a read of its sender (Claude, 2026-12-04).
const GEOMETRY: [&str; 8] = [
    "BoundingRectangle",
    "CenterPoint",
    "ClickablePoint",
    "IsOffscreen",
    "ScrollHorizontalScrollPercent",
    "ScrollHorizontalViewSize",
    "ScrollVerticalScrollPercent",
    "ScrollVerticalViewSize",
];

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

/// Asks for the events until the process ends, as NVDA registers: the focus
/// first, then one group on the desktop's element.
///
/// # Errors
///
/// When UI Automation refuses.
pub fn listen(uia: &Uia, clock: Clock, sink: Sink) -> Result<()> {
    // SAFETY: a local call on the live client.
    let root = unsafe { uia.client.GetRootElement() }?;
    let (focus, group) = asked(uia, clock, sink)?;
    // SAFETY: a live client, request and handler.
    unsafe { uia.client.AddFocusChangedEventHandler(&uia.one, &focus) }?;
    // SAFETY: a live client, element and group.
    unsafe { uia.client.AddEventHandlerGroup(&root, &group) }
}

/// The handler of focus changes and the group of every other event, each
/// with everything cached of its sender. Local.
///
/// # Errors
///
/// When UI Automation refuses.
pub fn asked(
    uia: &Uia,
    clock: Clock,
    sink: Sink,
) -> Result<(
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationEventHandlerGroup,
)> {
    let handler = handler::Handler {
        properties: uia.properties.clone(),
        clock,
        sink,
    };
    let events: IUIAutomationEventHandler = handler.into();
    let (all, one) = (TreeScope_Subtree, &uia.one);
    // SAFETY: a local call on the live client.
    let group = unsafe { uia.client.CreateEventHandlerGroup() }?;
    let listed = names::EVENTS.iter().zip(names::FIRST_EVENT..);
    for (_, id) in listed.filter(|(name, _)| !ELSEWHERE.contains(name)) {
        // SAFETY: a local call on a live group, request and handler.
        unsafe { group.AddAutomationEventHandler(UIA_EVENT_ID(id), all, one, &events) }?;
    }
    let properties = uia.properties.iter();
    let properties = properties.filter(|(_, name)| !GEOMETRY.contains(&name.as_str()));
    let properties: Vec<UIA_PROPERTY_ID> = properties.map(|(id, _)| *id).collect();
    let changes: IUIAutomationPropertyChangedEventHandler = events.cast()?;
    // SAFETY: as above.
    unsafe { group.AddPropertyChangedEventHandler(all, one, &changes, &properties) }?;
    let structure: IUIAutomationStructureChangedEventHandler = events.cast()?;
    // SAFETY: as above.
    unsafe { group.AddStructureChangedEventHandler(all, one, &structure) }?;
    let notices: IUIAutomationNotificationEventHandler = events.cast()?;
    // SAFETY: as above.
    unsafe { group.AddNotificationEventHandler(all, one, &notices) }?;
    let moves: IUIAutomationActiveTextPositionChangedEventHandler = events.cast()?;
    // SAFETY: as above.
    unsafe { group.AddActiveTextPositionChangedEventHandler(all, one, &moves) }?;
    Ok((events.cast()?, group))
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
