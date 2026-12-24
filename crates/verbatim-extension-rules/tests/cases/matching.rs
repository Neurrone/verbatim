//! Broken files: mistakes of the names and forms of a match.

use super::*;

pub fn cases() -> Vec<Broken> {
    vec![
        (
            "unknown fact",
            Check::UnknownFact,
            "match.roll",
            rule(r#"roll = "pane""#, r#"clear = "name""#),
        ),
        (
            "unknown fact in a relative in a group",
            Check::UnknownFact,
            "match.any-of[2].parent.klass",
            rule(
                r#"any-of = [{ role = "pane" }, { role = "list", parent = { klass = "a" } }]"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "unknown role",
            Check::UnknownValue,
            "match.role",
            rule(r#"role = "client""#, r#"clear = "name""#),
        ),
        (
            "unknown state",
            Check::UnknownValue,
            "match.states",
            rule(r#"states = "ticked""#, r#"clear = "name""#),
        ),
        (
            "unknown event kind",
            Check::UnknownValue,
            "match.kind",
            rule(r#"kind = ["focus", "focused"]"#, r#""refuse""#),
        ),
        (
            "a caret event",
            Check::UnknownValue,
            "match.kind",
            rule(r#"kind = ["focus", "caret-move"]"#, r#""refuse""#),
        ),
        (
            "unknown property",
            Check::UnknownValue,
            "match.property",
            uia(
                r#"kind = "name-change"
property = "title""#,
                r#""refuse""#,
            ),
        ),
        (
            "unknown presentation",
            Check::UnknownValue,
            "match.presentation",
            rule(r#"presentation = "table""#, r#"clear = "name""#),
        ),
        (
            "unknown control type",
            Check::UnknownValue,
            "match.control-type",
            uia(r#"control-type = "combo-box""#, r#"clear = "name""#),
        ),
        (
            "unknown pattern",
            Check::UnknownValue,
            "match.supports",
            uia(r#"supports = "grid""#, r#"clear = "name""#),
        ),
        (
            "unknown name in missing",
            Check::MissingName,
            "match.missing",
            rule(r#"missing = "names""#, r#"clear = "name""#),
        ),
        (
            "missing on a fact that is true or false",
            Check::MissingName,
            "match.missing",
            msaa(
                r#"kind = "focus"
missing = "focus-inside""#,
                r#""refuse""#,
            ),
        ),
        (
            "a match that is no table",
            Check::MatchNotTable,
            "match.parent",
            rule(
                r#"role = "pane"
parent = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an empty match",
            Check::EmptyMatch,
            "match",
            rule("", r#"clear = "name""#),
        ),
        (
            "an empty relative",
            Check::EmptyMatch,
            "match.parent",
            rule(
                r#"role = "pane"
parent = {}"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a plain list of states",
            Check::PlainList,
            "match.states",
            rule(r#"states = ["focused", "selected"]"#, r#"clear = "name""#),
        ),
        (
            "a plain list of patterns",
            Check::PlainList,
            "match.supports",
            uia(r#"supports = ["value", "text"]"#, r#"clear = "name""#),
        ),
        (
            "a plain list in missing",
            Check::PlainList,
            "match.missing",
            msaa(r#"missing = ["name", "value"]"#, r#"clear = "name""#),
        ),
        (
            "a group that is no list",
            Check::GroupNotList,
            "match.any-of",
            rule(r#"any-of = { role = "pane" }"#, r#"clear = "name""#),
        ),
        (
            "a list of names that is no list",
            Check::GroupNotList,
            "match.states.any-of",
            rule(r#"states = { any-of = "focused" }"#, r#"clear = "name""#),
        ),
        (
            "an empty list",
            Check::EmptyList,
            "match.role",
            rule("role = []", r#"clear = "name""#),
        ),
        (
            "a regular expression",
            Check::UnknownTest,
            "match.name.regex",
            rule(r#"name = { regex = "a.*" }"#, r#"clear = "name""#),
        ),
        (
            "not inside a value",
            Check::UnknownTest,
            "match.states.not",
            rule(r#"states = { not = "focused" }"#, r#"clear = "name""#),
        ),
        (
            "all-of on a fact with one value",
            Check::AllOfSingle,
            "match.role.all-of",
            rule(
                r#"role = { all-of = ["pane", "list"] }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "prefix on a number",
            Check::TestType,
            "match.control-id.prefix",
            rule(r#"control-id = { prefix = "1" }"#, r#"clear = "name""#),
        ),
        (
            "prefix on a role",
            Check::TestType,
            "match.role.prefix",
            rule(r#"role = { prefix = "tab" }"#, r#"clear = "name""#),
        ),
        (
            "below on a text",
            Check::TestType,
            "match.name.below",
            rule("name = { below = 3 }", r#"clear = "name""#),
        ),
        (
            "a number for a text",
            Check::WrongType,
            "match.name",
            rule("name = 3", r#"clear = "name""#),
        ),
        (
            "a text for a number",
            Check::WrongType,
            "match.control-id",
            rule(r#"control-id = "10021""#, r#"clear = "name""#),
        ),
        (
            "a fraction for a version",
            Check::WrongType,
            "match.windows-version.below",
            rule("windows-version = { below = 10.10 }", r#"clear = "name""#),
        ),
        (
            "a number for a program's version",
            Check::WrongType,
            "match.application-version.at-least",
            rule(
                "application-version = { at-least = 16 }",
                r#"clear = "name""#,
            ),
        ),
        (
            "a text for Windows' version",
            Check::WrongType,
            "match.windows-version",
            rule(r#"windows-version = "10.0.26100""#, r#"clear = "name""#),
        ),
        (
            "attributes that are no table",
            Check::WrongType,
            "match.attributes",
            msaa(r#"attributes = "tag""#, r#"clear = "name""#),
        ),
        (
            "a number for an attribute",
            Check::WrongType,
            "match.attributes.level",
            msaa("attributes = { level = 1 }", r#"clear = "name""#),
        ),
        (
            "an empty prefix",
            Check::TextTest,
            "match.name.prefix",
            rule(r#"name = { prefix = "" }"#, r#"clear = "name""#),
        ),
        (
            "two words for one",
            Check::TextTest,
            "match.attributes.class.has-word",
            msaa(
                r#"attributes = { class = { has-word = "a b" } }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a missing name in both backends",
            Check::NeverMissing,
            "match.missing",
            rule(r#"missing = "name""#, r#"clear = "name""#),
        ),
        (
            "a missing class name in UI Automation",
            Check::NeverMissing,
            "match.missing",
            uia(r#"missing = "uia-class-name""#, r#"clear = "name""#),
        ),
        (
            "a missing role",
            Check::MissingName,
            "match.missing",
            rule(r#"missing = "role""#, r#"clear = "name""#),
        ),
        (
            "a blank role",
            Check::MissingName,
            "match.blank",
            rule(r#"blank = "role""#, r#"clear = "name""#),
        ),
        (
            "a blank current focus",
            Check::MissingName,
            "match.blank",
            rule(r#"blank = "current-focus""#, r#"clear = "name""#),
        ),
        (
            "a fact that not every kind has",
            Check::FactAction,
            "match.uia-class-name",
            uia(
                r#"kind = "any"
uia-class-name = "a""#,
                r#""refuse""#,
            ),
        ),
        (
            "a plain list in blank",
            Check::PlainList,
            "match.blank",
            rule(r#"blank = ["name", "value"]"#, r#"clear = "name""#),
        ),
        (
            "children read of every control in a window",
            Check::Costly,
            "match.child",
            uia(
                r#"window-class = "EXCEL7"
child = { role = "data-grid" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "children read of every control in a window of every control but some",
            Check::Costly,
            "match.child",
            rule(
                r#"not = { role = "cell" }
child = { role = "table" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "children read of every control in a window in one entry that does not say which controls",
            Check::Costly,
            "match.any-of[2].next",
            rule(
                r#"any-of = [{ role = "pane" }, { next = { role = "pane" } }]"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "children read of every control in a window by a pattern read on demand",
            Check::Costly,
            "match.supports",
            uia(r#"supports = "table""#, r#"clear = "name""#),
        ),
        (
            "children read of every control in a window said only inside a denial beside the read",
            Check::Costly,
            "match.next",
            rule(
                r#"not = { role = "cell" }
next = { role = "pane" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "children read of every control in a window before a focus is accepted",
            Check::Costly,
            "match.child",
            msaa(
                r#"kind = "focus"
window-class = "a"
child = { role = "pane" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "children read of every control in a window by a copied text",
            Check::Costly,
            "action.set",
            rule(
                r#"window-class = "a""#,
                r#"set.name = { from = "name", of = "next" }"#,
            ),
        ),
        (
            "the window's content by its ids",
            Check::ContentByIds,
            "match.object-id",
            msaa(
                r#"kind = "show"
object-id = -4
child-id = 0"#,
                r#""refuse""#,
            ),
        ),
        (
            "a runtime id",
            Check::UnknownFact,
            "match.runtime-id",
            uia(r#"runtime-id = "1""#, r#"clear = "name""#),
        ),
        (
            "a text for true",
            Check::WrongType,
            "match.focus-inside",
            msaa(
                r#"kind = "focus"
role = "pane"
focus-inside = "yes""#,
                r#""refuse""#,
            ),
        ),
        (
            "a list for true",
            Check::WrongType,
            "match.focus-inside",
            msaa(
                r#"kind = "focus"
role = "pane"
focus-inside = [true, false]"#,
                r#""refuse""#,
            ),
        ),
        (
            "three steps of relatives",
            Check::TooDeep,
            "match.parent.parent.parent",
            rule(
                r#"role = "pane"
parent = { parent = { parent = { role = "pane" } } }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a third step in missing",
            Check::TooDeep,
            "match.parent.next.missing",
            rule(
                r#"role = "pane"
parent = { next = { missing = "next" } }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an event's fact in a relative",
            Check::FactInRelative,
            "match.parent.kind",
            rule(
                r#"kind = "alert"
role = "pane"
parent = { kind = "alert" }"#,
                r#""refuse""#,
            ),
        ),
        (
            "a focus's fact in a relative",
            Check::FactInRelative,
            "match.ancestor.focus-inside",
            msaa(
                r#"kind = "focus"
ancestor = { focus-inside = true }"#,
                r#""refuse""#,
            ),
        ),
        (
            "an empty list in missing",
            Check::EmptyList,
            "match.missing.any-of",
            rule(
                "role = \"pane\"\nmissing = { any-of = [] }",
                "clear = \"name\"",
            ),
        ),
    ]
}
