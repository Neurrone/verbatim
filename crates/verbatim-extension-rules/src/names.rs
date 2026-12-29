//! The names that only reading a rule file needs: the facts, the headings,
//! and the name an author meant by a wrong one.

use verbatim_rule_types::{FurtherName, Text, Vocabulary, names};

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

/// The facts, each below what it belongs to.
macro_rules! facts {
    ($($of:ident { $($variant:ident = $name:literal,)+ })+) => {
        /// A fact a rule can match.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Fact {
            $($(#[doc = concat!("`", $name, "`.")] $variant,)+)+
            /// One of its window beside the classes.
            Further(FurtherName),
        }

        impl Fact {
            /// Every one.
            pub fn all() -> impl Iterator<Item = Self> {
                let further = FurtherName::ALL.iter().copied().map(Self::Further);
                [$($(Self::$variant),+),+].into_iter().chain(further)
            }

            /// Its name in a rule file.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $($(Self::$variant => $name,)+)+
                    Self::Further(fact) => fact.name(),
                }
            }

            pub(crate) const fn of(self) -> FactOf {
                match self {
                    $($(Self::$variant)|+ => FactOf::$of,)+
                    Self::Further(_) => FactOf::Window,
                }
            }
        }

        impl Vocabulary for Fact {
            fn named(name: &str) -> Option<Self> {
                match name {
                    $($($name => Some(Self::$variant),)+)+
                    _ => FurtherName::named(name).map(Self::Further),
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
        WindowClass = "window-class",
        RawWindowClass = "raw-window-class",
        UnwrappedWindowClass = "unwrapped-window-class",
        TopLevelWindowClass = "top-level-window-class",
        ParentWindowClass = "parent-window-class",
    }
    Control {
        Role = "role",
        States = "states",
        Name = "name",
        Value = "value",
        Description = "description",
        Presentation = "presentation",
        IsWindowContent = "is-window-content",
        ChildCount = "child-count",
    }
    UiaControl {
        AutomationId = "automation-id",
        UiaClassName = "uia-class-name",
        Framework = "framework",
        ProviderDescription = "provider-description",
        ControlType = "control-type",
        Supports = "supports",
    }
    MsaaControl {
        Attributes = "attributes",
    }
    Event {
        Kind = "kind",
    }
    UiaEvent {
        Property = "property",
        Activity = "activity",
    }
    MsaaEvent {
        ObjectId = "object-id",
        ChildId = "child-id",
    }
    Focus {
        IsCurrentFocus = "is-current-focus",
        InCurrentFocusWindow = "in-current-focus-window",
        FocusInside = "focus-inside",
        WindowFocused = "window-focused",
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

impl From<Text> for Fact {
    fn from(text: Text) -> Self {
        match text {
            Text::Name => Self::Name,
            Text::Value => Self::Value,
            Text::Description => Self::Description,
            Text::AutomationId => Self::AutomationId,
            Text::UiaClassName => Self::UiaClassName,
            Text::Framework => Self::Framework,
            Text::ProviderDescription => Self::ProviderDescription,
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
