//! Broken files: mistakes of the file itself.

use super::*;

pub fn cases() -> Vec<Broken> {
    vec![
        ("not TOML", Check::Toml, "", "rules = [".to_owned()),
        (
            "the same action key twice",
            Check::Toml,
            "",
            rule(
                r#"role = "pane""#,
                r#"clear = "name"
clear = "value""#,
            ),
        ),
        (
            "unknown key of the file",
            Check::NotYet,
            "component",
            r#"component = "a"
applications = ["notepad"]
[[rules]]
id = "a"
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "a key of the browse phase",
            Check::NotYet,
            "browse-mode",
            r#"browse-mode = "off"
applications = ["notepad"]
[[rules]]
id = "a"
[rules.match]
role = "pane"
[rules.action]
clear = "name""#
                .to_owned(),
        ),
        (
            "no applications",
            Check::Applications,
            "applications",
            file("", "", r#"role = "pane""#, r#"clear = "name""#),
        ),
        (
            "one program not in a list",
            Check::Applications,
            "applications",
            file(
                r#"applications = "notepad""#,
                "",
                r#"role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "no program in the list",
            Check::Applications,
            "applications",
            file(
                "applications = []",
                "",
                r#"role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a program with .exe",
            Check::Applications,
            "applications",
            file(
                r#"applications = ["Notepad.EXE"]"#,
                "",
                r#"role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "any in a list",
            Check::Applications,
            "applications",
            file(
                r#"applications = ["any"]"#,
                "",
                r#"role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "a program that is no text",
            Check::Applications,
            "applications",
            file(
                "applications = [1]",
                "",
                r#"role = "pane""#,
                r#"clear = "name""#,
            ),
        ),
        (
            "sleep mode that is not true or false",
            Check::Declaration,
            "sleep-mode",
            r#"applications = ["notepad"]
sleep-mode = "on""#
                .to_owned(),
        ),
        (
            "typing echo that is not true or false",
            Check::NotYet,
            "typing-echo",
            r#"applications = ["notepad"]
typing-echo = 1"#
                .to_owned(),
        ),
        (
            "sleep mode for every program",
            Check::Declaration,
            "sleep-mode",
            r#"applications = "any"
sleep-mode = true"#
                .to_owned(),
        ),
        (
            "rules as one table",
            Check::RulesForm,
            "rules",
            r#"applications = ["notepad"]
[rules]
id = "a""#
                .to_owned(),
        ),
        (
            "the tables of a collection, which only the porting files are",
            Check::UnknownFileKey,
            "file",
            format!("{NOTEPAD}[[file]]\napplications = \"any\""),
        ),
        (
            "the typed echo, which comes later",
            Check::NotYet,
            "typing-echo",
            format!("{NOTEPAD}typing-echo = true"),
        ),
        (
            "a file of comments alone",
            Check::Applications,
            "applications",
            "# Nothing here is a rule.".to_owned(),
        ),
        (
            "a program named any in other letters",
            Check::Applications,
            "applications",
            "applications = [\"Any\"]".to_owned(),
        ),
    ]
}
