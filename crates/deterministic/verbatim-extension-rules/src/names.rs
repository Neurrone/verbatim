//! The names that only reading a rule file needs: the facts, the headings,
//! and the name an author meant by a wrong one.

use verbatim_rule_types::{
    Event, FurtherName, MsaaKnown, Says, Text, UiaKind, UiaKnown, Vocabulary, names,
};

/// What one fact belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FactOf {
    /// The window, which any rule may use.
    Window,
    /// A control, in both backends.
    Control,
    /// A control in UI Automation alone.
    UiaControl,
    /// A control in MSAA alone.
    MsaaControl,
    /// An event, in both backends.
    Event,
    /// A UI Automation event.
    UiaEvent,
    /// An MSAA event.
    MsaaEvent,
    /// An MSAA focus before it is accepted.
    Focus,
}

/// What is known of one fact beside its name.
#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub(crate) of: FactOf,
    /// When a UI Automation element or its event has it, or `None` for a fact of
    /// MSAA's controls alone. It is the moment only: a fact of an MSAA event has one
    /// here too, and `of` tells the interface.
    uia: Option<UiaKnown>,
    /// When an MSAA object or its event has it, or `None` for a fact of UI
    /// Automation's controls alone. It is the moment only, as `uia` is.
    pub(crate) msaa: Option<MsaaKnown>,
    pub(crate) says: Says,
    /// Which events have it, for one that some of a backend's lack.
    pub(crate) only: Option<Only>,
}

impl Row {
    const fn of_text(text: Text) -> Self {
        let msaa = text.msaa_known();
        Self {
            of: if msaa.is_some() {
                FactOf::Control
            } else {
                FactOf::UiaControl
            },
            uia: Some(text.uia_known()),
            msaa,
            says: text.says(),
            only: None,
        }
    }

    /// Whether it is known as this event arrives ("What each kind of event
    /// carries" in the design).
    pub(crate) fn is_carried_by(self, event: Event) -> bool {
        match event {
            // Windows tells a foreground of a window, with no element.
            Event::Msaa(_) | Event::Uia(UiaKind::Foreground) => self.msaa == Some(MsaaKnown::Event),
            Event::Uia(_) => self.uia == Some(UiaKnown::Event),
        }
    }
}

/// The UI Automation events that alone have a fact.
#[derive(Clone, Copy)]
pub(crate) struct Only {
    is_one: fn(UiaKind) -> bool,
    /// Such an event, as a refusal names it.
    pub(crate) an_event: &'static str,
}

impl Only {
    pub(crate) fn has(self, event: Event) -> bool {
        match event {
            Event::Uia(kind) => (self.is_one)(kind),
            Event::Msaa(_) => false,
        }
    }
}

/// The [`Row`] of a fact, from what it belongs to and its words: when each
/// interface that has it knows it, and what it says.
macro_rules! row {
    ($of:ident, $uia:expr, $msaa:expr, $says:ident, $only:expr) => {
        Row {
            of: FactOf::$of,
            uia: $uia,
            msaa: $msaa,
            says: Says::$says,
            only: $only,
        }
    };
    // Of the window or the event itself, so known as the event arrives.
    ($of:ident, $says:ident, $only:expr) => {
        row!(
            $of,
            Some(UiaKnown::Event),
            Some(MsaaKnown::Event),
            $says,
            $only
        )
    };
    (Window($says:ident)) => {
        row!(Window, $says, None)
    };
    (Event($says:ident)) => {
        row!(Event, $says, None)
    };
    (MsaaEvent($says:ident)) => {
        row!(MsaaEvent, $says, None)
    };
    (UiaEvent($says:ident, $is_one:expr, $an_event:literal)) => {
        row!(
            UiaEvent,
            $says,
            Some(Only {
                is_one: $is_one,
                an_event: $an_event
            })
        )
    };
    (Control($uia:ident, $msaa:ident, $says:ident)) => {
        row!(
            Control,
            Some(UiaKnown::$uia),
            Some(MsaaKnown::$msaa),
            $says,
            None
        )
    };
    (UiaControl($uia:ident, $says:ident)) => {
        row!(UiaControl, Some(UiaKnown::$uia), None, $says, None)
    };
    (MsaaControl($msaa:ident, $says:ident)) => {
        row!(MsaaControl, None, Some(MsaaKnown::$msaa), $says, None)
    };
    (Focus($says:ident)) => {
        row!(Focus, None, Some(MsaaKnown::Focus), $says, None)
    };
}

/// The facts that have no list of their own, as [`Text`] and [`FurtherName`]
/// are, each below what it belongs to, with the words of its [`row!`]: of a
/// control, when UI Automation knows it, when MSAA does, and what it says.
macro_rules! facts {
    ($($of:ident { $($variant:ident = $name:literal: $words:tt,)+ })+) => {
        /// A fact a rule can match.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Fact {
            /// A text of a control.
            Text(Text),
            $($(#[doc = concat!("`", $name, "`.")] $variant,)+)+
            /// One of its window beside the classes.
            Further(FurtherName),
        }

        impl Fact {
            /// Every one.
            pub fn all() -> impl Iterator<Item = Self> {
                let texts = Text::ALL.iter().copied().map(Self::Text);
                let further = FurtherName::ALL.iter().copied().map(Self::Further);
                texts.chain([$($(Self::$variant),+),+]).chain(further)
            }

            /// Its name in a rule file.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $($(Self::$variant => $name,)+)+
                    Self::Text(text) => text.name(),
                    Self::Further(fact) => fact.name(),
                }
            }

            pub(crate) const fn row(self) -> Row {
                match self {
                    $($(Self::$variant => row!($of $words),)+)+
                    Self::Text(text) => Row::of_text(text),
                    Self::Further(_) => row!(Window(Nothing)),
                }
            }

            pub(crate) const fn of(self) -> FactOf {
                self.row().of
            }
        }

        impl Vocabulary for Fact {
            fn named(name: &str) -> Option<Self> {
                match name {
                    $($($name => Some(Self::$variant),)+)+
                    _ => Text::named(name)
                        .map(Self::Text)
                        .or_else(|| FurtherName::named(name).map(Self::Further)),
                }
            }

            fn names() -> Vec<String> {
                Self::all().map(|each| each.name().to_owned()).collect()
            }
        }
    };
}

facts! {
    Window {
        WindowClass = "window-class": (Where),
        RawWindowClass = "raw-window-class": (Where),
        UnwrappedWindowClass = "unwrapped-window-class": (Where),
        TopLevelWindowClass = "top-level-window-class": (Where),
        ParentWindowClass = "parent-window-class": (Where),
    }
    Control {
        Role = "role": (Event, Focus, Which),
        States = "states": (Turn, Focus, Which),
        Presentation = "presentation": (Turn, Turn, Which),
        IsWindowContent = "is-window-content": (Event, Event, Which),
        ChildCount = "child-count": (Turn, Focus, Asks),
    }
    UiaControl {
        ControlType = "control-type": (Event, Which),
        // For a pattern that is a request of its own, `needs_identifying` asks more.
        Supports = "supports": (Event, Nothing),
    }
    MsaaControl {
        Attributes = "attributes": (Focus, Which),
    }
    Event {
        Kind = "kind": (Nothing),
    }
    UiaEvent {
        Property = "property": (Nothing, |kind| !kind.properties().is_empty(), "a change"),
        Activity = "activity": (Where, |kind| matches!(kind, UiaKind::Notification), "a notification"),
    }
    MsaaEvent {
        ObjectId = "object-id": (Nothing),
        ChildId = "child-id": (Nothing),
    }
    Focus {
        IsCurrentFocus = "is-current-focus": (Nothing),
        InCurrentFocusWindow = "in-current-focus-window": (Nothing),
        FocusInside = "focus-inside": (Asks),
        WindowFocused = "window-focused": (Nothing),
    }
}

names! {
    /// What a rule is about, as the heading above it says.
    RuleKind {
        Window = "window-rules",
        Event = "event-rules",
        Control = "control-rules",
    }
}

impl RuleKind {
    /// A rule of this kind, as a refusal names it.
    pub(crate) const fn rule(self) -> &'static str {
        match self {
            Self::Window => "window rule",
            Self::Event => "event rule",
            Self::Control => "control rule",
        }
    }

    /// The same with its article.
    pub(crate) const fn a_rule(self) -> &'static str {
        match self {
            Self::Window => "a window rule",
            Self::Event => "an event rule",
            Self::Control => "a control rule",
        }
    }
}

/// Words that NVDA, UI Automation or ARIA use, with this format's for the
/// same. A word whose letters are the same but for case, hyphens and the
/// like needs no line here.
const MEANINGS: &[(&str, &str)] = &[
    // Roles: NVDA's or UI Automation's names, then ARIA's.
    ("edit", "editable-text"),
    ("text", "static-text"),
    ("hyperlink", "link"),
    ("image", "graphic"),
    ("spinner", "spin-button"),
    ("tabitem", "tab"),
    ("textbox", "editable-text"),
    ("searchbox", "editable-text"),
    ("img", "graphic"),
    ("listbox", "list"),
    ("option", "list-item"),
    ("tablist", "tab-control"),
    ("tabpanel", "property-page"),
    ("grid", "table"),
    ("gridcell", "cell"),
    ("alertdialog", "dialog"),
    ("menuitemcheckbox", "check-menu-item"),
    ("menuitemradio", "radio-menu-item"),
    // States.
    ("unavailable", "disabled"),
    ("hidden", "invisible"),
    // Facts.
    ("classname", "uia-class-name"),
    ("windowclassname", "window-class"),
    ("uiaautomationid", "automation-id"),
    ("frameworkid", "framework"),
    ("ia2attributes", "attributes"),
    ("helptext", "description"),
    ("title", "name"),
    // Relatives.
    ("nextsibling", "next"),
    ("previoussibling", "previous"),
    ("container", "parent"),
    ("children", "child"),
    // Kinds of event.
    ("gainfocus", "focus"),
    ("itemstatus", "item-status-change"),
    ("windowopened", "window-open"),
    ("tooltipopened", "tool-tip-open"),
];

/// A word without its case and its marks, so that `CHECKBOX`, `CheckBox`
/// and `check-box` are one.
fn plain(word: &str) -> String {
    let letters = word.chars().filter(|each| each.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// `; did you mean "..."?` for the one of `known` that means the same, or
/// else the nearest, or else the first that `word` is the start of; nothing
/// if there is none.
pub(crate) fn near(word: &str, known: &[String]) -> String {
    let length = word.chars().count();
    let plain_word = plain(word);
    let same = known
        .iter()
        .find(|each| !plain_word.is_empty() && plain(each) == plain_word)
        .or_else(|| {
            let mut meant = MEANINGS.iter().filter(|(other, _)| *other == plain_word);
            meant.find_map(|(_, name)| known.iter().find(|each| each == name))
        });
    let nearest = known
        .iter()
        .map(|each| (distance(word, each), each))
        .filter(|(distance, _)| *distance <= (length / 3).max(1))
        .min()
        .map(|(_, each)| each);
    let begun = || {
        known
            .iter()
            .find(|each| length > 2 && each.starts_with(word))
    };
    same.or(nearest)
        .or_else(begun)
        .map_or_else(String::new, |each| format!("; did you mean \"{each}\"?"))
}

/// How many characters must be added, left out or changed to make `b` of `a`.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (above, x) in a.chars().enumerate() {
        let mut diagonal = above;
        let mut left = above.saturating_add(1);
        let mut next = vec![left];
        for (up, y) in row.iter().skip(1).copied().zip(b.chars()) {
            let changed = diagonal.saturating_add(usize::from(x != y));
            left = changed
                .min(up.saturating_add(1))
                .min(left.saturating_add(1));
            next.push(left);
            diagonal = up;
        }
        row = next;
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_near_name_is_suggested_and_a_far_one_is_not() {
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("", "ab"), 2);
        let known = Fact::names();
        assert_eq!(near("roll", &known), "; did you mean \"role\"?");
        assert_eq!(
            near("window-clas", &known),
            "; did you mean \"window-class\"?"
        );
        assert_eq!(near("xyzzy", &known), "");
        // The skeleton's `edit-bar` begins so too, but comes later.
        let roles = verbatim_rule_types::RoleName::names();
        assert_eq!(near("edit", &roles), "; did you mean \"editable-text\"?");
    }
}
