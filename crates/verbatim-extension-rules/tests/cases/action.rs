//! Broken files: mistakes of an action's form.

use super::*;

pub fn cases() -> Vec<Broken> {
    vec![
        (
            "unknown action",
            Check::UnknownAction,
            "action",
            rule(
                r#"kind = "focus"
"#,
                r#""ignore""#,
            ),
        ),
        (
            "unknown change",
            Check::UnknownAction,
            "action.rename",
            rule(r#"role = "pane""#, r#"rename = "a""#),
        ),
        (
            "two actions on an event",
            Check::SeveralActions,
            "action",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
action = ["refuse", "silent"]
[rules.match]
kind = "focus""#
                .to_owned(),
        ),
        (
            "two actions on a window",
            Check::SeveralActions,
            "action",
            rule(
                r#"raw-window-class = "a""#,
                r#"read-with = "uia"
read-class-as = "Edit""#,
            ),
        ),
        (
            "a window's and a control's action",
            Check::MixedActions,
            "action",
            rule(
                r#"window-class = "a""#,
                r#"read-with = "uia"
clear = "name""#,
            ),
        ),
        (
            "an event's action as a table",
            Check::ActionForm,
            "action.refuse",
            rule(
                r#"kind = "focus"
"#,
                "refuse = true",
            ),
        ),
        (
            "a control's action as one word",
            Check::ActionForm,
            "action",
            rule(r#"role = "pane""#, r#""clear""#),
        ),
        (
            "an empty action",
            Check::ActionForm,
            "action",
            rule(r#"role = "pane""#, ""),
        ),
        (
            "read-with another interface",
            Check::ActionValue,
            "action.read-with",
            rule(r#"window-class = "a""#, r#"read-with = "java""#),
        ),
        (
            "a class part with an unknown mark",
            Check::ActionValue,
            "action.read-class-as.until",
            rule(
                r#"raw-window-class = "a""#,
                r#"read-class-as = { after = ":", until = "." }"#,
            ),
        ),
        (
            "an empty mark",
            Check::ActionValue,
            "action.read-class-as.after",
            rule(
                r#"raw-window-class = "a""#,
                r#"read-class-as = { after = "" }"#,
            ),
        ),
        (
            "an empty class",
            Check::ActionValue,
            "action.read-class-as",
            rule(r#"raw-window-class = "a""#, r#"read-class-as = """#),
        ),
        (
            "set, an unknown property",
            Check::UnknownProperty,
            "action.set.states",
            rule(r#"role = "pane""#, r#"set.states = "busy""#),
        ),
        (
            "transform, a property it cannot change",
            Check::UnknownProperty,
            "action.transform.role",
            rule(r#"role = "pane""#, r#"transform.role = "trim""#),
        ),
        (
            "set, an unknown role",
            Check::ActionValue,
            "action.set.role",
            rule(r#"role = "pane""#, r#"set.role = "edit""#),
        ),
        (
            "set, an unknown presentation",
            Check::ActionValue,
            "action.set.presentation",
            rule(r#"role = "pane""#, r#"set.presentation = "none""#),
        ),
        (
            "set, a number for a name",
            Check::ActionValue,
            "action.set.name",
            rule(r#"role = "pane""#, "set.name = 1"),
        ),
        (
            "an unknown transform",
            Check::ActionValue,
            "action.transform.name",
            rule(r#"role = "pane""#, r#"transform.name = "upper-case""#),
        ),
        (
            "clear, an unknown property",
            Check::ActionValue,
            "action.clear",
            rule(r#"role = "pane""#, r#"clear = "role""#),
        ),
        (
            "an unknown state to add",
            Check::ActionValue,
            "action.add-states",
            rule(r#"role = "pane""#, r#"add-states = "ticked""#),
        ),
        (
            "an unknown behaviour",
            Check::ActionValue,
            "action.add-behaviours",
            rule(r#"role = "pane""#, r#"add-behaviours = "list""#),
        ),
        (
            "an unknown target",
            Check::ActionValue,
            "action.redirect-focus",
            rule(r#"role = "pane""#, r#"redirect-focus = "next""#),
        ),
        (
            "a copy of an unknown fact",
            Check::CopySource,
            "action.set.name",
            rule(r#"role = "pane""#, r#"set.name = { from = "help-text" }"#),
        ),
        (
            "a copy of itself",
            Check::CopySource,
            "action.set.name",
            rule(r#"role = "pane""#, r#"set.name = { from = "name" }"#),
        ),
        (
            "a copy of a fact not shared",
            Check::CopySource,
            "action.set.name",
            rule(
                r#"role = "pane""#,
                r#"set.name = { from = "automation-id" }"#,
            ),
        ),
        (
            "one property set and cleared",
            Check::ChangedTwice,
            "action.clear",
            rule(
                r#"role = "pane""#,
                r#"set.name = "a"
clear = "name""#,
            ),
        ),
        (
            "both kinds of edit field",
            Check::TwoEditable,
            "action.add-behaviours",
            rule(
                r#"role = "pane""#,
                r#"add-behaviours = ["editable-text", "editable-text-without-selection-events"]"#,
            ),
        ),
        (
            "a program with .bin",
            Check::Applications,
            "applications",
            file(
                r#"applications = ["soffice.bin"]"#,
                "",
                r#"role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an empty name",
            Check::ActionValue,
            "action.set.name",
            rule(r#"role = "pane""#, r#"set.name = """#),
        ),
        (
            "an empty message",
            Check::NotYet,
            "action.set.name",
            rule(r#"role = "pane""#, r#"set.name = { message = "" }"#),
        ),
        (
            "a level below 1",
            Check::ActionValue,
            "action.set.level",
            rule(r#"role = "pane""#, "set.level = 0"),
        ),
        (
            "a level from a description",
            Check::CopySource,
            "action.set.level",
            rule(
                r#"role = "pane""#,
                r#"set.level = { from = "description" }"#,
            ),
        ),
        (
            "a container that is not true or false",
            Check::ActionValue,
            "action.set.announced-as-container",
            rule(r#"role = "pane""#, r#"set.announced-as-container = "no""#),
        ),
        (
            "a copy from any ancestor",
            Check::CopySource,
            "action.set.name",
            rule(
                r#"role = "pane""#,
                r#"set.name = { from = "name", of = "ancestor" }"#,
            ),
        ),
        (
            "two texts joined",
            Check::ActionValue,
            "action.set.name",
            rule(
                r#"role = "pane""#,
                r#"set.name = { from = "name", and = "value" }"#,
            ),
        ),
        (
            "one state added and removed",
            Check::ChangedTwice,
            "action.remove-states",
            rule(
                r#"role = "pane""#,
                r#"add-states = "busy"
remove-states = "busy""#,
            ),
        ),
        (
            "one name twice in a list",
            Check::ChangedTwice,
            "action.clear",
            rule(r#"role = "pane""#, r#"clear = ["name", "name"]"#),
        ),
        (
            "a message, which comes later",
            Check::NotYet,
            "action.set.name",
            rule(r#"role = "pane""#, r#"set.name = { message = "a" }"#),
        ),
        (
            "one text transformed and cleared",
            Check::ChangedTwice,
            "action.clear",
            rule(
                r#"role = "pane""#,
                "transform.name = \"trim\"\nclear = \"name\"",
            ),
        ),
    ]
}
