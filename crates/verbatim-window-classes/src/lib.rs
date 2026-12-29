//! What NVDA's classes of windows mean to Verbatim beside the interface each is
//! read through: which are tree views, which edit text, and whose shows are
//! heard. The first two judge the class a window is seen as
//! ([`SeenClass`]), which the rules of extensions decide,
//! as they do the interface.
//!
//! Tier: logic. Strings and pure functions only, with no thread and no Windows
//! bindings, which run on Core's reducer thread and in the readers' code, so
//! the replay runs them as they run live.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

use verbatim_rule_matcher::SeenClass;

/// The class of a standard tooltip, help balloons included.
pub const TOOLTIP_CLASS: &str = "tooltips_class32";

/// The classes whose shows NVDA accepts (`eventHandler.py` 506 to 515):
/// Core's acceptance judges by them, and the readers' hook tells the
/// shows of no other class.
pub const SHOW_CLASSES: [&str; 6] = [
    "Frame Notification Bar",
    TOOLTIP_CLASS,
    "mscandui21.candidate",
    "mscandui40.candidate",
    "MSCandUIWindow_Candidate",
    "TTrayAlert",
];

/// Whether a window of `class` is a Win32 tree view, whose outline and menu
/// items are tree view items to NVDA's static map: it is seen as
/// `SysTreeView32` (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 2866 to 2868, `_staticMap`).
#[must_use]
pub fn is_tree_view(class: &SeenClass) -> bool {
    class.is("SysTreeView32")
}

/// Whether NVDA gives a window seen as `class` a class that edits text by the
/// window's class alone (`nvda/source/NVDAObjects/window/__init__.py` 128 to 137,
/// and for Word's windows and a console's,
/// `nvda/source/NVDAObjects/IAccessible/__init__.py` 622 to 646 and 731 to 734),
/// so that it is not asked whether its thread's caret is in it (138 to 148).
#[must_use]
pub fn edits_text(class: &SeenClass) -> bool {
    matches!(
        class.name(),
        Some(
            "Edit"
                | "RichEdit"
                | "RichEdit20"
                | "REComboBox20W"
                | "RICHEDIT50W"
                | "Scintilla"
                | "TScintilla"
                | "AkelEditW"
                | "AkelEditA"
                | "_WwG"
                | "_WwN"
                | "_WwO"
                | "ConsoleWindowClass"
        )
    )
}

#[cfg(test)]
mod tests {
    use verbatim_model::class::Class;
    use verbatim_rule_matcher::{Answer, RawWindow, WindowJudge, WindowOutcome};

    #[test]
    fn a_tree_view_is_the_class_seen() {
        let seen = |class: &str| {
            let judge = WindowJudge {
                rules: std::iter::empty(),
                windows_build: Answer::Unreadable,
                version: None,
            };
            let window = RawWindow {
                class: &Class::of(class),
                control_id: None,
            };
            match judge.seen(window) {
                WindowOutcome::Judged(seen) => seen,
                WindowOutcome::Open(open) => panic!("{open:?}"),
            }
        };
        assert!(super::is_tree_view(&seen("SysTreeView32")));
        for class in ["SysTreeView32Ex", "SysListView32", ""] {
            assert!(!super::is_tree_view(&seen(class)), "{class}");
        }
    }
}
