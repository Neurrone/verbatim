//! UIA's MSAA proxy told never to turn `WinEvent`s into the UIA events
//! Verbatim handles, as NVDA tells it (`ignoreWinEventsMap`, applied where
//! `source/UIAHandler/__init__.py` creates its client; NVDA issue 7345).
//!
//! For a window with no UIA provider of its own, UIA's proxies listen to the
//! application's `WinEvent`s and raise UIA events from them, in the client's
//! process, with calls into the application to build them. The outposts
//! handle such a window through MSAA and drop its UIA events, and NVDA found
//! that the mapping can leave the UIA client library unresponsive when an
//! application with a slow message pump raises `WinEvent`s. Focus changes
//! keep their mapping, as NVDA keeps it.

use windows::Win32::Foundation::E_UNEXPECTED;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationProxyFactoryEntry, UIA_ActiveTextPositionChangedEventId,
    UIA_AutomationPropertyChangedEventId, UIA_EVENT_ID, UIA_NotificationEventId, UIA_PROPERTY_ID,
    UIA_StructureChangedEventId,
};

use verbatim_model::objects::FollowGroup;
use verbatim_reader_rules_rewrite::registration::{desktop_parts, follow_parts};
use verbatim_windows_calls::api::Handled;

use crate::com::take_i32_safearray;

/// The events Verbatim registers for that UIA's proxies are told not to
/// raise from `WinEvent`s, each with its property, 0 for an event that is no
/// property's change: what the registration plan's handlers hear, the
/// desktop's and those of a follow with every part, so that no kind is
/// registered and left out here.
fn ignored_events() -> Vec<(UIA_EVENT_ID, UIA_PROPERTY_ID)> {
    let parts = desktop_parts()
        .into_iter()
        .chain(follow_parts(FollowGroup::Extended));
    parts
        .flat_map(|part| {
            let event = |event| vec![(event, UIA_PROPERTY_ID(0))];
            match part.handled {
                Handled::Event { event: id, .. } => event(UIA_EVENT_ID(id)),
                Handled::Properties { properties, .. } => properties
                    .into_iter()
                    .map(|id| (UIA_AutomationPropertyChangedEventId, UIA_PROPERTY_ID(id.0)))
                    .collect(),
                Handled::Structure { .. } => event(UIA_StructureChangedEventId),
                Handled::Notification { .. } => event(UIA_NotificationEventId),
                Handled::ActiveTextPosition { .. } => event(UIA_ActiveTextPositionChangedEventId),
            }
        })
        .collect()
}

/// The `WinEvent`s `entry` maps to UIA event `event` with `property`.
fn mapped(
    entry: &IUIAutomationProxyFactoryEntry,
    (event, property): (UIA_EVENT_ID, UIA_PROPERTY_ID),
) -> windows::core::Result<Vec<i32>> {
    // SAFETY: a local call on a live entry; the array returned is owned
    // here and handed to `take_i32_safearray`, which destroys it.
    let array = unsafe { entry.GetWinEventsForAutomationEvent(event, property) }?;
    // SAFETY: as above.
    unsafe { take_i32_safearray(array) }
        .map_err(|malformed| windows::core::Error::new(E_UNEXPECTED, malformed.to_string()))
}

/// Clears, in `client`'s proxy factory mapping, every `WinEvent` mapped to
/// one of the events Verbatim handles. An entry's changes take effect only
/// once it is put back in the mapping, so a changed entry is removed and
/// inserted again at its place, as NVDA does. A mapping is cleared with no
/// array at all: UIA refuses an empty one as an invalid argument.
pub(crate) fn ignore_win_events(client: &IUIAutomation) -> windows::core::Result<()> {
    // SAFETY: local calls on a live client and the mapping it returns.
    let mapping = unsafe { client.ProxyFactoryMapping() }?;
    // SAFETY: as above.
    let count = unsafe { mapping.Count() }?;
    for index in 0..count {
        // SAFETY: as above, with an index below the count.
        let entry = unsafe { mapping.GetEntry(index) }?;
        let mut changed = false;
        for (event, property) in ignored_events() {
            if mapped(&entry, (event, property))?.is_empty() {
                continue;
            }
            // SAFETY: a local call on a live entry; a null array maps no
            // `WinEvent`.
            unsafe { entry.SetWinEventsForAutomationEvent(event, property, std::ptr::null()) }?;
            changed = true;
        }
        if changed {
            // SAFETY: local calls on the live mapping, putting the entry
            // back where it was.
            unsafe { mapping.RemoveEntry(index) }?;
            // SAFETY: as above.
            unsafe { mapping.InsertEntry(index, &entry) }?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Accessibility::{UIA_AutomationFocusChangedEventId, UIA_PROPERTY_ID};

    use super::*;

    /// Every entry of a new client's mapping, with each event's mapped
    /// `WinEvent`s.
    fn mappings(
        events: &[(UIA_EVENT_ID, UIA_PROPERTY_ID)],
    ) -> Vec<Vec<(UIA_EVENT_ID, UIA_PROPERTY_ID, Vec<i32>)>> {
        let uia = crate::Uia::new().expect("a client");
        // SAFETY: local calls on a live client and its mapping.
        let mapping = unsafe { uia.client().ProxyFactoryMapping() }.expect("the mapping");
        // SAFETY: as above.
        let count = unsafe { mapping.Count() }.expect("the entry count");
        (0..count)
            .map(|index| {
                // SAFETY: as above, with an index below the count.
                let entry = unsafe { mapping.GetEntry(index) }.expect("an entry");
                events
                    .iter()
                    .map(|&(event, property)| {
                        let winevents = mapped(&entry, (event, property)).expect("its mapping");
                        (event, property, winevents)
                    })
                    .collect()
            })
            .collect()
    }

    /// The events the proxies are told not to raise, written out: a kind the
    /// plan registers and this list lacks would reach Verbatim twice from
    /// every classic control.
    #[test]
    fn the_proxies_raise_nothing_the_plan_registers() {
        let mut ignored: Vec<_> = ignored_events()
            .into_iter()
            .map(|(event, property)| (event.0, property.0))
            .collect();
        ignored.sort_unstable();
        ignored.dedup();
        let events = [
            20000, 20003, 20008, 20010, 20011, 20012, 20014, 20015, 20016, 20023, 20024, 20026,
            20027, 20028, 20035, 20036,
        ];
        let properties = [
            30005, 30010, 30013, 30026, 30045, 30047, 30070, 30086, 30104, 30139, 30142,
        ];
        let mut expected: Vec<_> = (events.map(|event| (event, 0)).into_iter())
            .chain(properties.map(|property| (20004, property)))
            .collect();
        expected.sort_unstable();
        assert_eq!(ignored, expected);
    }

    #[test]
    fn a_client_maps_no_win_event_to_the_events_verbatim_handles() {
        for entry in mappings(&ignored_events()) {
            for (event, property, winevents) in entry {
                assert_eq!(winevents, Vec::<i32>::new(), "{event:?} with {property:?}");
            }
        }
        // The mapping was read, and focus changes keep theirs, as NVDA
        // keeps them.
        let focus = mappings(&[(UIA_AutomationFocusChangedEventId, UIA_PROPERTY_ID(0))]);
        assert!(
            focus
                .iter()
                .flatten()
                .any(|(_, _, winevents)| !winevents.is_empty()),
            "some proxy still raises focus changes from WinEvents"
        );
    }
}
