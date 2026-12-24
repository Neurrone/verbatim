//! Files that load.

use super::*;

pub fn cases() -> Vec<(&'static str, String)> {
    vec![
        (
            "read-with",
            rule(
                r#"window-class = "SysListView32"
windows-version = { at-least = 22000 }"#,
                r#"read-with = "msaa""#,
            ),
        ),
        (
            "read-class-as, a fixed name for a raw class",
            file(
                ANY,
                "",
                r#"raw-window-class = "TEdit"
control-id = 3"#,
                r#"read-class-as = "Edit""#,
            ),
        ),
        (
            "read-class-as, a fixed name for an unwrapped class",
            file(
                ANY,
                "",
                r#"unwrapped-window-class = ["TEdit", "TMemo"]"#,
                r#"read-class-as = "Edit""#,
            ),
        ),
        (
            "read-class-as, a part",
            file(
                ANY,
                "",
                r#"raw-window-class = { prefix = "WindowsForms" }"#,
                r#"read-class-as = { after = ".", before = ".app." }"#,
            ),
        ),
        (
            "refuse, a focus",
            msaa(
                r#"kind = "focus"
role = "pane"
focus-inside = false
not = { current-focus = { states = "focused" } }
ancestor = { role = "list" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "refuse, every kind",
            rule(
                r#"kind = "any"
window-class = "x""#,
                r#""refuse""#,
            ),
        ),
        (
            "refuse, a change",
            uia(
                r#"kind = ["name-change", "value-change"]
property = ["name", "range-value"]
name = { prefix = ["a", "b"], contains = "c" }
previous = { previous = { role = "tab" } }"#,
                r#""refuse""#,
            ),
        ),
        (
            "silent",
            msaa(
                r#"kind = ["focus", "foreground", "menu-start"]
role = "pane"
missing = "name""#,
                r#""silent""#,
            ),
        ),
        (
            "silent-in-speech, both backends",
            rule(
                r#"kind = ["focus", "foreground"]
blank = "name"
parent = { role = "list" }"#,
                r#""silent-in-speech""#,
            ),
        ),
        (
            "use-inner-window",
            file(
                ANY,
                "msaa",
                r#"kind = "focus"
window-class = { prefix = "bosa_sdm" }
object-id = [-4, 21]
states = "focused""#,
                r#""use-inner-window""#,
            ),
        ),
        (
            "accept, a kind of one backend",
            msaa(
                r#"kind = "show"
is-window-content = true"#,
                r#""accept""#,
            ),
        ),
        (
            "refuse, by an object the program numbers",
            msaa(
                r#"kind = "show"
object-id = [-4, 21]
child-id = 0"#,
                r#""refuse""#,
            ),
        ),
        (
            "refuse, by a name a UI Automation focus carries",
            uia(
                r#"kind = "focus"
name = "a"
supports = "text""#,
                r#""refuse""#,
            ),
        ),
        (
            "accept",
            file(
                ANY,
                "uia",
                r#"kind = "notification"
activity = "a""#,
                r#""accept""#,
            ),
        ),
        (
            "accept, both backends",
            rule(
                r#"kind = "alert"
window-class = "a""#,
                r#""accept""#,
            ),
        ),
        (
            "trust-focus",
            msaa(
                r#"kind = "focus"
role = "pane"
child = { states = { any-of = ["focused", "selected"] } }"#,
                r#""trust-focus""#,
            ),
        ),
        (
            "allow-repeat",
            rule(
                r#"kind = "focus"
role = "pane""#,
                r#""allow-repeat""#,
            ),
        ),
        (
            "set",
            uia(
                r#"role = "pane""#,
                r#"set.role = "editable-text"
set.name = { from = "automation-id" }
set.value = "x"
set.description = "y"
set.presentation = "content""#,
            ),
        ),
        (
            "set, a text of the module and of another control",
            rule(
                r#"role = "pane""#,
                r#"set.name = "a"
set.value = { from = "value", of = "first-child" }
set.level = 2
set.announced-as-container = false"#,
            ),
        ),
        (
            "set, a level from a text",
            rule(
                r#"role = "pane""#,
                r#"set.level = { from = "value" }
clear = "value""#,
            ),
        ),
        (
            "set, a level beside a cleared position",
            rule(
                r#"role = "pane""#,
                r#"set.level = 2
clear = "position""#,
            ),
        ),
        (
            "set and transform of one property",
            rule(
                r#"role = "pane""#,
                r#"set.value = { from = "description" }
transform.value = "strip-ampersand""#,
            ),
        ),
        (
            "attributes",
            msaa(
                r#"attributes = { tag = ["ul", "ol"], xml-roles = { has-word = "treegrid" } }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "clear",
            rule(
                r#"role = "pane""#,
                r#"clear = ["name", "value", "description", "position"]"#,
            ),
        ),
        (
            "transform",
            rule(
                r#"role = "pane""#,
                r#"transform.name = "strip-ampersand"
transform.value = "strip-ampersand"
transform.description = "trim""#,
            ),
        ),
        (
            "add-states and remove-states",
            rule(
                r#"role = "pane""#,
                r#"add-states = "checked"
remove-states = ["busy", "offscreen"]"#,
            ),
        ),
        (
            "add-behaviours and remove-behaviours",
            rule(
                r#"role = "pane""#,
                r#"add-behaviours = "row-navigation"
remove-behaviours = ["progress-bar"]"#,
            ),
        ),
        (
            "redirect-focus",
            rule(r#"role = "pane""#, r#"redirect-focus = "active-child""#),
        ),
        (
            "a read named beside what identifies the control",
            rule(
                r#"any-of = [{ role = "pane", last-child = { role = "list" } }, { value = "b" }]"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a read inside a denial that says which controls",
            rule(
                r#"window-class = "a"
not = { role = "cell", previous = { role = "cell" } }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a denied fact of a relative that the other interface may read",
            uia(
                r#"role = "pane"
not = { parent = { automation-id = "a" } }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "no child, and no first child",
            uia(
                r#"role = "pane"
missing = { any-of = ["child", "first-child"] }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "groups",
            rule(
                r#"any-of = [{ role = "pane" }, { all-of = [{ name = "a" }, { not = { value = "b" } }] }]"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "patterns",
            uia(
                r#"role = "list"
supports = { all-of = ["value", "text"] }
not = { supports = "selection" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "missing",
            rule(
                r#"role = "pane"
missing = { any-of = ["value", "next"] }
parent = { missing = "parent" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "any application, found in each branch",
            file(
                ANY,
                "uia",
                r#"any-of = [{ window-class = "a" }, { framework = "WPF" }]"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "declarations alone",
            "applications = [\"notepad\"]\nsleep-mode = true".to_owned(),
        ),
    ]
}
