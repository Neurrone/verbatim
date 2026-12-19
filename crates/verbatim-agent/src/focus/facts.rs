//! What an element is, for a failure about it: its control type, framework,
//! class, process, window and the patterns it reports, so a wait that ends
//! on an element names what the element was, not only what it lacked.

use std::fmt;

use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsLegacyIAccessiblePatternAvailablePropertyId, UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsSelectionPatternAvailablePropertyId, UIA_IsTextEditPatternAvailablePropertyId,
    UIA_IsTextPattern2AvailablePropertyId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_PROPERTY_ID,
};

/// The patterns [`ElementFacts`] asks an element about, by the name a
/// failure gives each.
const PATTERNS: [(&str, UIA_PROPERTY_ID); 8] = [
    ("Text", UIA_IsTextPatternAvailablePropertyId),
    ("Text2", UIA_IsTextPattern2AvailablePropertyId),
    ("TextEdit", UIA_IsTextEditPatternAvailablePropertyId),
    ("Value", UIA_IsValuePatternAvailablePropertyId),
    (
        "LegacyIAccessible",
        UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
    ),
    ("Invoke", UIA_IsInvokePatternAvailablePropertyId),
    ("Selection", UIA_IsSelectionPatternAvailablePropertyId),
    ("Scroll", UIA_IsScrollPatternAvailablePropertyId),
];

/// One fact read from an element: its value, or why it could not be read,
/// so an unread fact is never shown as an empty one.
type Fact<T> = Result<T, String>;

/// What an element reported of itself when it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ElementFacts {
    control_type: Fact<i32>,
    framework: Fact<String>,
    class: Fact<String>,
    name: Fact<String>,
    pid: Fact<i32>,
    window: Fact<isize>,
    /// Each of [`PATTERNS`] with whether the element reports it.
    patterns: Vec<(&'static str, Fact<bool>)>,
}

impl ElementFacts {
    /// Reads `element`'s facts, each separately, so one that fails is named
    /// and the rest are still read.
    pub(crate) fn of(element: &IUIAutomationElement) -> Self {
        let read = |error: windows::core::Error| format!("unread: {error}");
        // SAFETY: plain COM reads on a live element, here and below.
        let control_type = unsafe { element.CurrentControlType() }
            .map(|kind| kind.0)
            .map_err(read);
        // SAFETY: as above.
        let framework = unsafe { element.CurrentFrameworkId() }
            .map(|text| text.to_string())
            .map_err(read);
        // SAFETY: as above.
        let class = unsafe { element.CurrentClassName() }
            .map(|text| text.to_string())
            .map_err(read);
        // SAFETY: as above.
        let name = unsafe { element.CurrentName() }
            .map(|text| text.to_string())
            .map_err(read);
        // SAFETY: as above.
        let pid = unsafe { element.CurrentProcessId() }.map_err(read);
        // SAFETY: as above.
        let window = unsafe { element.CurrentNativeWindowHandle() }
            .map(|window| window.0 as isize)
            .map_err(read);
        let patterns = PATTERNS
            .iter()
            .map(|(pattern, property)| {
                // SAFETY: as above.
                let value = unsafe { element.GetCurrentPropertyValue(*property) };
                let reported = value
                    .map_err(read)
                    .and_then(|value| bool::try_from(&value).map_err(read));
                (*pattern, reported)
            })
            .collect();
        Self {
            control_type,
            framework,
            class,
            name,
            pid,
            window,
            patterns,
        }
    }
}

/// UI Automation's name for the control type `id`
/// (`UIAutomationClient.h`, `UIA_*ControlTypeId`), for the types a
/// harness's element is likely to be.
fn control_type_name(id: i32) -> Option<&'static str> {
    Some(match id {
        50000 => "Button",
        50003 => "ComboBox",
        50004 => "Edit",
        50007 => "ListItem",
        50008 => "List",
        50011 => "MenuItem",
        50020 => "Text",
        50025 => "Custom",
        50030 => "Document",
        50032 => "Window",
        50033 => "Pane",
        _ => return None,
    })
}

impl fmt::Display for ElementFacts {
    /// `control type Edit (50004), framework "Win32", class "Edit", name
    /// "a", pid 1234, window 0x1a2b, patterns Text Value; not Invoke`, each
    /// unread fact as `unread: <error>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("control type ")?;
        match &self.control_type {
            Ok(id) => match control_type_name(*id) {
                Some(name) => write!(f, "{name} ({id})")?,
                None => write!(f, "{id}")?,
            },
            Err(error) => f.write_str(error)?,
        }
        let quoted = |fact: &Fact<String>| match fact {
            Ok(text) => format!("{text:?}"),
            Err(error) => error.clone(),
        };
        write!(
            f,
            ", framework {}, class {}, name {}",
            quoted(&self.framework),
            quoted(&self.class),
            quoted(&self.name)
        )?;
        match &self.pid {
            Ok(pid) => write!(f, ", pid {pid}")?,
            Err(error) => write!(f, ", pid {error}")?,
        }
        match &self.window {
            Ok(0) => f.write_str(", no window of its own")?,
            Ok(window) => write!(f, ", window {window:#x}")?,
            Err(error) => write!(f, ", window {error}")?,
        }
        let with = |want: bool| {
            self.patterns
                .iter()
                .filter(move |(_, reported)| *reported == Ok(want))
                .map(|(pattern, _)| *pattern)
                .collect::<Vec<_>>()
        };
        let (reported, lacked) = (with(true), with(false));
        let unread: Vec<String> = self
            .patterns
            .iter()
            .filter_map(|(pattern, reported)| {
                reported
                    .as_ref()
                    .err()
                    .map(|error| format!("{pattern} {error}"))
            })
            .collect();
        let list = |names: &[&str]| {
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(" ")
            }
        };
        write!(f, ", patterns {}; not {}", list(&reported), list(&lacked))?;
        if !unread.is_empty() {
            write!(f, "; {}", unread.join(", "))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(control_type: Fact<i32>, window: Fact<isize>) -> ElementFacts {
        ElementFacts {
            control_type,
            framework: Ok("WinForm".to_owned()),
            class: Ok("WindowsForms10.EDIT".to_owned()),
            name: Ok(String::new()),
            pid: Ok(1234),
            window,
            patterns: vec![
                ("Text", Ok(false)),
                ("Value", Ok(true)),
                ("Invoke", Err("unread: gone".to_owned())),
            ],
        }
    }

    #[test]
    fn an_element_is_named_by_its_facts_and_the_patterns_it_lacks() {
        assert_eq!(
            facts(Ok(50033), Ok(0x1a2b)).to_string(),
            "control type Pane (50033), framework \"WinForm\", class \"WindowsForms10.EDIT\", \
             name \"\", pid 1234, window 0x1a2b, patterns Value; not Text; Invoke unread: gone"
        );
    }

    #[test]
    fn an_unread_or_unknown_fact_is_said_as_such() {
        let shown = facts(Err("unread: gone".to_owned()), Ok(0)).to_string();
        assert!(shown.starts_with("control type unread: gone, "), "{shown}");
        assert!(shown.contains(", no window of its own,"), "{shown}");
        assert!(
            facts(Ok(1), Ok(0))
                .to_string()
                .starts_with("control type 1, ")
        );
    }
}
