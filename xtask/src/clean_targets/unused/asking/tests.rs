use std::collections::BTreeMap;

use verbatim_test_temp::TempFolder;

use super::super::tests::{unit as make_unit, write};
use super::*;

fn words(command: &str) -> Vec<String> {
    command.split_whitespace().map(str::to_owned).collect()
}

/// Every step of `ci`, the programs that [`commands`] adds and both aliases of this repository are
/// asked about, each once.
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
    let steps = Part::ALL.map(|part| part.steps(&workspace)).concat();
    let usual = steps.into_iter().map(|(_, command)| command);
    let usual = usual.chain([
        replay::command(REPLAY, &[]),
        replay::command(replay::E2E_COMMANDS, &[]),
        MATRIX_SCAN.map(str::to_owned).to_vec(),
    ]);
    let usual = usual.chain(aliases(config).expect("the aliases"));
    let builds = usual.filter_map(|command| asked(&command).expect("a known command"));
    let found = commands(&workspace, config).expect("every command is known");
    assert_eq!(
        found.iter().collect::<BTreeSet<_>>(),
        builds.collect::<Vec<_>>().iter().collect()
    );
    let once: BTreeSet<_> = found.iter().collect();
    assert_eq!(once.len(), found.len(), "{found:?}");
}

/// A command is asked about by what builds the same and runs nothing, the tests as
/// cargo-nextest builds them; one that builds nothing is not asked about.
#[test]
fn a_command_is_asked_about_by_what_it_builds() {
    let json = "--message-format=json-render-diagnostics";
    for (command, builds) in [
        ("fmt --all", None),
        ("hakari generate", None),
        ("build -p a", Some(format!("build -p a {json}"))),
        (
            "clippy -p a -- -D warnings",
            Some(format!("clippy -p a {json} -- -D warnings")),
        ),
        (
            "nextest run -p a --test-threads 1 -E x",
            Some(format!("test --no-run -p a {json}")),
        ),
        (
            "run --quiet --bin a -- --checks",
            Some(format!("build --quiet --bin a {json}")),
        ),
        ("test -p a --doc", Some(format!("build -p a --lib {json}"))),
    ] {
        let builds = builds.map(|command| words(&command));
        assert_eq!(asked(&words(command)), Ok(builds), "{command}");
    }
}

/// Every alias is a command. One of a kind not known here is an error, never left out.
#[test]
fn an_unknown_command_is_refused() {
    for command in ["bench --workspace", "test --workspace", "nextest list"] {
        assert!(asked(&words(command)).is_err(), "{command}");
    }
    let both = aliases("[alias]\na = \"build -p a\"\nb = \"run -p b --\"");
    assert_eq!(both, Ok(vec![words("build -p a"), words("run -p b --")]));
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
