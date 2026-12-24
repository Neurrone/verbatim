//! Broken files: mistakes of a rule's keys and its kind of event.

use super::*;

pub fn cases() -> Vec<Broken> {
    vec![
        (
            "no id",
            Check::NoId,
            "id",
            r#"applications = ["notepad"]
[[rules]]
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "an empty id",
            Check::NoId,
            "id",
            r#"applications = ["notepad"]
[[rules]]
id = ""
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "an id twice",
            Check::SameId,
            "id",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
[rules.match]
role = "pane"
[rules.action]
clear = "name"
[[rules]]
id = "a"
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "unknown key of a rule",
            Check::UnknownRuleKey,
            "reason",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
reason = "b"
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "a fact beside the match",
            Check::UnknownRuleKey,
            "role",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
role = "pane"
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "unknown backend",
            Check::UnknownBackend,
            "backend",
            file(NOTEPAD, "java", r#"role = "pane""#, r#"clear = "name""#),
        ),
        (
            "a backend on a window rule",
            Check::WindowBackend,
            "backend",
            uia(r#"window-class = "a""#, r#"read-with = "uia""#),
        ),
        (
            "no match",
            Check::NoMatch,
            "match",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
action.clear = "name""#
                .to_owned(),
        ),
        (
            "no action",
            Check::NoAction,
            "action",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
match.role = "pane""#
                .to_owned(),
        ),
        (
            "an action below the match",
            Check::BelowMatch,
            "match.action",
            r#"applications = ["notepad"]
[[rules]]
id = "a"
[rules.match]
role = "pane"
action = "refuse""#
                .to_owned(),
        ),
        (
            "a backend below the match",
            Check::BelowMatch,
            "match.backend",
            rule(
                r#"role = "pane"
backend = "uia""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an id below the match",
            Check::BelowMatch,
            "match.id",
            r#"applications = ["notepad"]
[[rules]]
[rules.match]
role = "pane"
id = "a"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "a backend below the action",
            Check::BelowMatch,
            "action.backend",
            rule(
                r#"role = "pane""#,
                r#"clear = "name"
backend = "uia""#,
            ),
        ),
        (
            "an any-application rule that names no class",
            Check::NotFindable,
            "match",
            file(ANY, "", r#"role = "pane""#, r#"clear = "name""#),
        ),
        (
            "an any-application rule that names no class only on a relative",
            Check::NotFindable,
            "match",
            file(
                ANY,
                "",
                r#"role = "pane"
parent = { window-class = "a" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an any-application rule that names no class only in a denial",
            Check::NotFindable,
            "match",
            file(
                ANY,
                "",
                r#"not = { window-class = "a" }"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an any-application rule that names no class only in one of two branches",
            Check::NotFindable,
            "match",
            file(
                ANY,
                "",
                r#"any-of = [{ window-class = "a" }, { role = "pane" }]"#,
                r#"clear = "name""#,
            ),
        ),
        (
            "an any-application rule that names no class only as missing",
            Check::NotFindable,
            "match",
            file(
                ANY,
                "",
                r#"missing = "parent-window-class""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "no kind",
            Check::NoKind,
            "match.kind",
            rule(r#"role = "pane""#, r#""refuse""#),
        ),
        (
            "a kind only inside a group",
            Check::NoKind,
            "match.kind",
            rule(
                r#"any-of = [{ kind = "focus" }, { kind = "alert" }]"#,
                r#""refuse""#,
            ),
        ),
        (
            "silent on another event",
            Check::ActionKind,
            "match.kind",
            rule(r#"kind = ["focus", "name-change"]"#, r#""silent""#),
        ),
        (
            "silent on every event",
            Check::ActionKind,
            "match.kind",
            rule(r#"kind = "any""#, r#""silent""#),
        ),
        (
            "trust-focus on another event",
            Check::ActionKind,
            "match.kind",
            rule(r#"kind = "alert""#, r#""trust-focus""#),
        ),
        (
            "allow-repeat on another event",
            Check::ActionKind,
            "match.kind",
            rule(r#"kind = "value-change""#, r#""allow-repeat""#),
        ),
        (
            "silent-in-speech on another event",
            Check::ActionKind,
            "match.kind",
            rule(r#"kind = "value-change""#, r#""silent-in-speech""#),
        ),
        (
            "use-inner-window on another event",
            Check::ActionKind,
            "match.kind",
            msaa(r#"kind = "foreground""#, r#""use-inner-window""#),
        ),
        (
            "use-inner-window in both backends",
            Check::InnerWindow,
            "backend",
            rule(
                r#"kind = "focus"
role = "pane""#,
                r#""use-inner-window""#,
            ),
        ),
        (
            "a kind of one backend with none written",
            Check::KindBackend,
            "match.kind",
            rule(r#"kind = "show""#, r#""accept""#),
        ),
        (
            "a kind the backend never sends",
            Check::KindBackend,
            "match.kind",
            msaa(r#"kind = "notification""#, r#""refuse""#),
        ),
        (
            "a property of another kind",
            Check::PropertyKind,
            "match.property",
            uia(
                r#"kind = "name-change"
property = ["name", "value"]"#,
                r#""refuse""#,
            ),
        ),
        (
            "a kind none of whose properties is named",
            Check::PropertyKind,
            "match.property",
            uia(
                r#"kind = ["name-change", "state-change"]
property = "name""#,
                r#""refuse""#,
            ),
        ),
        (
            "a kind in a group beside the one at the top",
            Check::KindPlace,
            "match.not.kind",
            rule("kind = \"any\"\nnot = { kind = \"alert\" }", "\"refuse\""),
        ),
        (
            "a property in a group that no kind has",
            Check::PropertyKind,
            "match.not.property",
            uia(
                "kind = \"name-change\"\nnot = { property = \"value\" }",
                "\"refuse\"",
            ),
        ),
        (
            "a kind none of whose properties an any-of names",
            Check::PropertyKind,
            "match.property",
            uia(
                "kind = [\"name-change\", \"state-change\"]\nproperty = { any-of = [\"name\"] }",
                "\"refuse\"",
            ),
        ),
    ]
}
