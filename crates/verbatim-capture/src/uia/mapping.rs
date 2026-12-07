//! UI Automation's client-side proxies, which turn an application's
//! `WinEvent`s into UI Automation events in the client's process. Each one
//! they turn costs calls into the application's UI thread, the thread a
//! screen reader beside the recorder is waiting on. NVDA asks them to turn
//! none for the events it registers for (`source/UIAHandler/__init__.py`,
//! `MTAThreadFunc`, its `ignoreWinEventsMap`, #7345), so the recorder asks
//! the same.

use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayGetUBound};
use windows::Win32::System::Variant::VT_UI4;
use windows::Win32::UI::Accessibility::{IUIAutomation6, UIA_EVENT_ID, UIA_PROPERTY_ID};
use windows::core::Result;

/// Has every client-side proxy turn no `WinEvent` into `events`, each an
/// event id with a property id, the property id 0 but for a property's
/// change. Answers how many proxies were changed.
///
/// # Errors
///
/// When UI Automation refuses.
pub fn unmapped(client: &IUIAutomation6, events: &[(i32, i32)]) -> Result<u32> {
    // SAFETY: local calls on the live client and its table.
    let table = unsafe { client.ProxyFactoryMapping() }?;
    // SAFETY: as above.
    let count = unsafe { table.Count() }?;
    let mut changed: u32 = 0;
    for index in 0..count {
        // SAFETY: as above, with an index inside the table.
        let entry = unsafe { table.GetEntry(index) }?;
        let mut turned = false;
        for &(event, property) in events {
            let (event, property) = (UIA_EVENT_ID(event), UIA_PROPERTY_ID(property));
            // SAFETY: as above; the array is the caller's, freed below.
            let had = unsafe { entry.GetWinEventsForAutomationEvent(event, property) };
            // A proxy that maps none answers an empty array, or none.
            let Ok(had) = had else { continue };
            if had.is_null() {
                continue;
            }
            let any = !is_empty(had);
            // SAFETY: the array this call answered, freed once.
            unsafe { SafeArrayDestroy(had) }?;
            if any {
                let none = Empty::new()?;
                // SAFETY: a live entry and a live array, which the entry copies.
                unsafe { entry.SetWinEventsForAutomationEvent(event, property, none.0) }?;
                turned = true;
            }
        }
        if turned {
            // A changed entry is taken up only when it is put back.
            // SAFETY: as above.
            unsafe { table.RemoveEntry(index) }?;
            // SAFETY: as above.
            unsafe { table.InsertEntry(index, &entry) }?;
            changed = changed.saturating_add(1);
        }
    }
    Ok(changed)
}

/// Whether a one-dimensional array holds nothing.
fn is_empty(array: *const SAFEARRAY) -> bool {
    // SAFETY: a live array.
    let last = unsafe { SafeArrayGetUBound(array, 1) };
    last.is_ok_and(|last| last < 0)
}

/// An empty array of numbers, freed when dropped.
struct Empty(*mut SAFEARRAY);

impl Empty {
    fn new() -> Result<Self> {
        // SAFETY: creates an array this value owns.
        // UI Automation's lists of `WinEvent`s are of unsigned numbers, and
        // it refuses any other.
        let array = unsafe { SafeArrayCreateVector(VT_UI4, 0, 0) };
        if array.is_null() {
            return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
        }
        Ok(Self(array))
    }
}

impl Drop for Empty {
    fn drop(&mut self) {
        // SAFETY: the array this value made, freed once.
        let _ = unsafe { SafeArrayDestroy(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::Accessibility::CUIAutomation8;

    use super::*;

    /// A property's change, which the MSAA proxy turns `EVENT_OBJECT_NAMECHANGE`
    /// into.
    const NAME_CHANGED: (i32, i32) = (20004, 30005);

    fn client() -> IUIAutomation6 {
        // SAFETY: joins this thread to the apartment.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .expect("COM");
        // SAFETY: creates a system class in this process.
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.expect("client")
    }

    fn mapped(client: &IUIAutomation6, (event, property): (i32, i32)) -> usize {
        // SAFETY: local calls on the live client and its table.
        let table = unsafe { client.ProxyFactoryMapping() }.expect("table");
        // SAFETY: as above.
        let count = unsafe { table.Count() }.expect("count");
        (0..count)
            .filter(|index| {
                // SAFETY: as above, with an index inside the table.
                let entry = unsafe { table.GetEntry(*index) }.expect("entry");
                // SAFETY: as above; the array is freed below.
                let had = unsafe {
                    entry.GetWinEventsForAutomationEvent(
                        UIA_EVENT_ID(event),
                        UIA_PROPERTY_ID(property),
                    )
                };
                had.is_ok_and(|had| {
                    let any = !had.is_null() && !is_empty(had);
                    if !had.is_null() {
                        // SAFETY: the array this call answered, freed once.
                        let _ = unsafe { SafeArrayDestroy(had) };
                    }
                    any
                })
            })
            .count()
    }

    #[test]
    fn the_proxies_turn_no_win_event_into_an_event_asked_for() {
        let client = client();
        assert!(
            mapped(&client, NAME_CHANGED) > 0,
            "a proxy maps a name's change"
        );
        let changed = unmapped(&client, &[NAME_CHANGED]).expect("unmapped");
        assert!(changed > 0);
        assert_eq!(mapped(&client, NAME_CHANGED), 0);
    }
}
