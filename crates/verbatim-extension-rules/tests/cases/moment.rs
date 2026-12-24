//! Broken files: mistakes of what a rule may name, by its backend, action and event.

use super::*;

pub fn cases() -> Vec<Broken> {
    vec![
        (
            "a UI Automation fact in both backends",
            Check::FactNotShared,
            "match.automation-id",
            rule(r#"automation-id = "a""#, r#"clear = "name""#),
        ),
        (
            "a UI Automation fact in both backends on a relative",
            Check::FactNotShared,
            "match.parent.framework",
            rule(
                r#"role = "pane"
parent = { framework = "WPF" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a UI Automation fact in both backends in missing",
            Check::FactNotShared,
            "match.missing",
            rule(r#"missing = "automation-id""#, r#"clear = "name""#),
        ),
        (
            "a focus fact in both backends",
            Check::FactNotShared,
            "match.is-current-focus",
            rule(
                r#"kind = "focus"
is-current-focus = true"#,
                r#""refuse""#,
            ),
        ),
        (
            "a UI Automation fact in MSAA",
            Check::FactBackend,
            "match.uia-class-name",
            msaa(r#"uia-class-name = "a""#, r#"clear = "name""#),
        ),
        (
            "an MSAA fact in UI Automation",
            Check::FactBackend,
            "match.object-id",
            uia(
                r#"kind = "alert"
object-id = -4"#,
                r#""refuse""#,
            ),
        ),
        (
            "a control's fact in a window rule",
            Check::FactAction,
            "match.role",
            rule(
                r#"window-class = "a"
role = "pane""#,
                r#"read-with = "uia""#,
            ),
        ),
        (
            "a relative in a window rule",
            Check::FactAction,
            "match.parent",
            rule(r#"parent = { window-class = "a" }"#, r#"read-with = "uia""#),
        ),
        (
            "a kind in a control rule",
            Check::FactAction,
            "match.kind",
            rule(
                r#"kind = "focus"
role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a property on a focus",
            Check::FactAction,
            "match.property",
            uia(
                r#"kind = ["focus", "name-change"]
property = "name""#,
                r#""refuse""#,
            ),
        ),
        (
            "an activity on a change",
            Check::FactAction,
            "match.activity",
            uia(
                r#"kind = "name-change"
activity = "a""#,
                r#""refuse""#,
            ),
        ),
        (
            "a focus fact on another event",
            Check::FactAction,
            "match.focus-inside",
            msaa(
                r#"kind = "show"
role = "pane"
focus-inside = true"#,
                r#""refuse""#,
            ),
        ),
        (
            "an accept by what only a read tells",
            Check::FactAction,
            "match.role",
            msaa(
                r#"kind = "focus"
role = "pane""#,
                r#""accept""#,
            ),
        ),
        (
            "a relative of the current focus",
            Check::RelativeOfFocus,
            "match.current-focus.parent",
            msaa(
                r#"kind = "focus"
role = "pane"
current-focus = { parent = { role = "pane" } }"#,
                r#""refuse""#,
            ),
        ),
        (
            "a relative of the current focus that is missing",
            Check::RelativeOfFocus,
            "match.current-focus.missing",
            msaa(
                r#"kind = "focus"
role = "pane"
current-focus = { missing = "parent" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "a focus fact after acceptance",
            Check::FactAction,
            "match.is-current-focus",
            msaa(
                r#"kind = "focus"
is-current-focus = true"#,
                r#""silent""#,
            ),
        ),
        (
            "a name before acceptance",
            Check::FactAction,
            "match.name",
            msaa(
                r#"kind = "focus"
name = "a""#,
                r#""refuse""#,
            ),
        ),
        (
            "a description on a UI Automation focus",
            Check::FactAction,
            "match.description",
            uia(
                r#"kind = "focus"
description = "a""#,
                r#""refuse""#,
            ),
        ),
        (
            "a state on a UI Automation focus",
            Check::FactAction,
            "match.states",
            uia(
                r#"kind = "focus"
states = "busy""#,
                r#""refuse""#,
            ),
        ),
        (
            "a role on a UI Automation foreground",
            Check::FactAction,
            "match.role",
            uia(
                r#"kind = "foreground"
role = "pane""#,
                r#""refuse""#,
            ),
        ),
        (
            "a role on a UI Automation foreground on an ancestor",
            Check::FactAction,
            "match.ancestor.value",
            msaa(
                r#"kind = "focus"
ancestor = { value = "a" }"#,
                r#""trust-focus""#,
            ),
        ),
        (
            "a relative on a UI Automation focus",
            Check::FactAction,
            "match.ancestor",
            uia(
                r#"kind = "focus"
ancestor = { role = "list" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "a relative on a UI Automation focus with no backend",
            Check::FactAction,
            "match.ancestor",
            rule(
                r#"kind = "focus"
ancestor = { role = "list" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "the committed focus on a UI Automation focus",
            Check::FactAction,
            "match.current-focus",
            rule(
                r#"kind = "focus"
current-focus = { role = "list" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "a parent on an MSAA focus",
            Check::FactAction,
            "match.parent",
            msaa(
                r#"kind = "focus"
parent = { role = "list" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "accept, with a role on an MSAA alert",
            Check::FactAction,
            "match.role",
            rule(
                r#"kind = "alert"
role = "pane""#,
                r#""accept""#,
            ),
        ),
        (
            "the selection pattern on a focus",
            Check::PatternAtJoin,
            "match.supports",
            uia(
                r#"kind = "focus"
role = "pane"
supports = "selection""#,
                r#""refuse""#,
            ),
        ),
        (
            "the unwrapped class in a control rule",
            Check::UnwrappedClass,
            "match.unwrapped-window-class",
            rule(r#"unwrapped-window-class = "a""#, r#"clear = "name""#),
        ),
        (
            "the unwrapped class where a part is taken",
            Check::UnwrappedClass,
            "match.unwrapped-window-class",
            rule(
                r#"raw-window-class = "a"
unwrapped-window-class = "b""#,
                r#"read-class-as = { after = ":" }"#,
            ),
        ),
        (
            "another fact where a part is taken",
            Check::PartNeedsRaw,
            "match.windows-version",
            rule(
                r#"raw-window-class = "a"
windows-version = 1"#,
                r#"read-class-as = { after = ":" }"#,
            ),
        ),
        (
            "the class while it is decided",
            Check::ClassOfItself,
            "match.window-class",
            rule(
                r#"raw-window-class = "a"
window-class = "b""#,
                r#"read-class-as = "Edit""#,
            ),
        ),
        (
            "the parent's class while classes are decided",
            Check::ClassOfItself,
            "match.parent-window-class",
            rule(
                r#"raw-window-class = "a"
parent-window-class = "b""#,
                r#"read-class-as = "Edit""#,
            ),
        ),
        (
            "a class rename that names no class",
            Check::ClassStep,
            "match",
            rule("control-id = 1", r#"read-class-as = "Edit""#),
        ),
        (
            "a class rename at two steps",
            Check::ClassStep,
            "match",
            rule(
                r#"raw-window-class = "a"
unwrapped-window-class = "b""#,
                r#"read-class-as = "Edit""#,
            ),
        ),
    ]
}
