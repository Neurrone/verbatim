use std::collections::BTreeMap;

use verbatim_test_temp::TempFolder;

use super::super::tests::{unit as make_unit, write};
use super::*;

fn words(command: &str) -> Vec<String> {
    command.split_whitespace().map(str::to_owned).collect()
}

/// Every step of `ci` that builds, and both aliases of this repository, are
/// asked about once each, the tests as cargo-nextest builds them.
#[test]
fn the_usual_commands_are_asked_about() {
    let own = |name: &str, own: &[&str]| {
        let own: BTreeSet<String> = own.iter().map(|one| (*one).to_owned()).collect();
        (name.to_owned(), own)
    };
    let workspace = Workspace {
        programs: BTreeMap::from([own("app", &["program"]), own("tests", &[])]),
        runs: BTreeMap::from([own("tests", &["program"])]),
        ..Workspace::default()
    };
    let config = include_str!("../../../../../.cargo/config.toml");
    let config = config.replace("\r\n", "\n");
    let json = "--message-format=json-render-diagnostics";
    let product = config
        .lines()
        .find_map(|line| line.strip_prefix("verbatim-build = \""))
        .expect("the alias")
        .trim_end_matches('"');
    let expected = [
        format!("clippy --workspace --all-targets {json} -- -D warnings"),
        format!("clippy -p verbatim-core-rewrite --lib {json} -- -D warnings"),
        format!("test --no-run --workspace --exclude tests {json}"),
        format!("build -p app -p verbatim-test-features --bin program {json}"),
        format!("test --no-run -p tests -p verbatim-test-features {json}"),
        format!("build --quiet --bin {REPLAY} {json}"),
        format!("build --workspace --lib {json}"),
        format!("build --quiet --package {REPLAY} {json}"),
        format!("{product} {json}"),
        format!("build --package xtask {json}"),
    ];
    let asked = commands(&workspace, &config).expect("every command is known");
    let sorted = |mut commands: Vec<Vec<String>>| {
        commands.sort();
        commands
    };
    assert_eq!(
        sorted(asked),
        sorted(expected.iter().map(|command| words(command)).collect())
    );
}

/// A command of a kind not known here is an error, never left out.
#[test]
fn an_unknown_command_is_refused() {
    for command in ["bench --workspace", "test --workspace", "nextest list"] {
        assert!(asked(&words(command)).is_err(), "{command}");
    }
    assert!(aliases("[build]\njobs = 1").is_err());
    assert!(aliases("[alias]\nb = [\"build\"]").is_err());
}

const HASHES: [&str; 3] = ["00000000000000aa", "00000000000000bb", "00000000000000cc"];

/// Cargo's message that it made `file` for the target `name`.
fn artifact(package: &str, name: &str, file: &Path) -> String {
    serde_json::json!({
        "reason": "compiler-artifact",
        "package_id": package,
        "target": { "name": name },
        "filenames": [file],
    })
    .to_string()
}

const FINISHED: &str = r#"{"reason":"build-finished","success":true}"#;

/// Each unit is found from its files, a program's from its bytes, with the
/// crate name only for a package of this repository.
#[test]
fn messages_name_their_units() {
    let temp = TempFolder::new("xtask-clean-targets-messages");
    let debug = temp.path();
    let build = debug.join("build");
    make_unit(debug, "app", HASHES[0], ("app.exe", b"old one"));
    let made = make_unit(debug, "app", HASHES[1], ("app.exe", b"new one"));
    write(&debug.join("my-app.exe"), b"new one");
    let folder = |package: &str| build.join(package).join(HASHES[2]);
    let script = serde_json::json!({
        "reason": "build-script-executed",
        "out_dir": folder("script").join("out"),
    });
    let messages = [
        artifact(
            "registry+https://github.com/rust-lang/crates.io-index#memchr@2.7.0",
            "memchr",
            &folder("memchr").join("out").join("libmemchr.rlib"),
        ),
        artifact(
            "path+file:///F:/v/crates/my-model#0.1.0",
            "my-model",
            &folder("my-model").join("out").join("libmy_model.rmeta"),
        ),
        script.to_string(),
        r#"{"reason":"compiler-message"}"#.to_owned(),
        artifact(
            "path+file:///F:/v/crates/app#0.1.0",
            "my-app",
            &debug.join("my-app.exe"),
        ),
        FINISHED.to_owned(),
    ];
    let mut used = Used::new();
    assert_eq!(read(&messages.join("\n"), &build, &mut used), Ok(()));
    let expected = Used::from([
        (folder("memchr"), None),
        (folder("my-model"), Some("my_model".to_owned())),
        (folder("script"), None),
        (made, Some("my_app".to_owned())),
    ]);
    assert_eq!(used, expected);
}

/// Messages that are not cargo's, are cut short, or name a program no unit
/// made, are errors.
#[test]
fn unreadable_messages_are_refused() {
    let temp = TempFolder::new("xtask-clean-targets-unreadable");
    let build = temp.path().join("build");
    make_unit(
        temp.path(),
        "app",
        HASHES[0],
        ("app.exe", b"another program"),
    );
    let program = temp.path().join("app.exe");
    write(&program, b"program");
    let lost = artifact("path+file:///F:/v/crates/app#0.1.0", "app", &program);
    for messages in [
        String::new(),
        "warning: text".to_owned(),
        format!("{{\"reason\":\"new-kind\"}}\n{FINISHED}"),
        format!("{{\"reason\":\"compiler-artifact\"}}\n{FINISHED}"),
        r#"{"reason":"build-finished","success":false}"#.to_owned(),
        format!("{lost}\n{FINISHED}"),
    ] {
        let read = read(&messages, &build, &mut Used::new());
        assert!(read.is_err(), "{messages}");
    }
}

/// A package's name is the last part of its address, or given with the
/// version.
#[test]
fn package_names_are_read_from_cargos_ids() {
    for (id, name) in [
        ("path+file:///F:/v/xtask#0.1.0", Some("xtask")),
        ("path+file:///F:/v/folder#app@0.1.0", Some("app")),
        ("git+https://a.b/c/wx?branch=x#0.1.0", Some("wx")),
        ("no version", None),
    ] {
        assert_eq!(package_name(id), name, "{id}");
    }
}
