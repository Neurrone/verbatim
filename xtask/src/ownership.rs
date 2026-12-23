//! The `cargo xtask ci` checks that the owners keep their rules, by rules
//! over named modules:
//!
//! - The hook rule: the modules whose code runs on the keyboard hook's
//!   thread may name nothing that takes a lock, waits, logs, does I/O or
//!   dispatches sent messages, and nothing that would have the thread take
//!   work from another thread as a message: the hook thread takes only
//!   keys and the restart it posts itself after a panic, whose number
//!   `lib.rs` defines outside the start-up. Their test modules, which collect reports under a lock, are
//!   skipped. The hook thread's start-up in `lib.rs`, `hook_thread`, is
//!   read alone by the same rule, but may report on a channel and log once
//!   before the loop, and may not run a message loop of its own.
//! - The audio rule: the module of the audio thread's pass may
//!   name nothing that takes a lock, waits, allocates, formats or logs, and
//!   may use only atomics, `Arc`, time, `VecDeque`, `rtrb` and the audio
//!   crate's own device, record and store types. A method that allocates
//!   inside an allowed type is a review rule, held by the mixer's
//!   allocation test.
//! - The determinism rule, over every crate on a reducer's path, which the tier
//!   check derives from the dependency graph ([`determinism`](fn@determinism)): each keeps
//!   a `clippy.toml` identical to `verbatim-core-rewrite`'s, with which Clippy
//!   rejects hash collections, clocks, files, processes, the network, threads, the environment, a
//!   minted trace id and the platform's floating-point functions; nothing
//!   silences those lints but an `expect` in a listed exception; and the
//!   crates name no path in a module of `std` Clippy cannot close function
//!   by function, nor `tracing`'s and `proptest`'s calls that read hidden
//!   state.
//!
//! Each checked module may `use` only the paths its allow-list names, and
//! no identifier or path on its rule's forbidden list may appear in its
//! code, imported or written out in full. The check reads text, outside
//! comments and string literals, so a re-export could hide what it looks
//! for, and a type allowed in could offer a method that locks: a review
//! rule covers that, and the modules' own tests are the real check.

mod determinism;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::waits::{cfg_test_marks, item_end, strip_comments, strip_strings};

pub use determinism::determinism;

/// A module the check reads, a file or, ending in `/`, every file of a
/// directory, the paths it may `use`, what it may not name, whether its
/// `#[cfg(test)]` module is read, and the one function read, when only that
/// function's body is checked.
struct Checked {
    path: &'static str,
    allowed: &'static [&'static str],
    forbidden: &'static [&'static [&'static str]],
    skip_tests: bool,
    within: Option<&'static str>,
}

/// The modules checked: the hook thread's modules, by the hook rule, the
/// hook thread's body in `lib.rs`, by the hook thread's start-up rule, and
/// the audio thread's pass, by the audio rule.
const CHECKED: [Checked; 5] = [
    Checked {
        path: "crates/verbatim-input-windows/src/hook.rs",
        allowed: &HOOK_ALLOWED,
        forbidden: &[&HOOK_FORBIDDEN, &HOOK_LOOP_FORBIDDEN, &LOG_CALLS],
        skip_tests: true,
        within: None,
    },
    Checked {
        path: "crates/verbatim-input-windows/src/typed.rs",
        allowed: &HOOK_ALLOWED,
        forbidden: &[&HOOK_FORBIDDEN, &HOOK_LOOP_FORBIDDEN, &LOG_CALLS],
        skip_tests: true,
        within: None,
    },
    Checked {
        path: "crates/verbatim-input-windows/src/ports.rs",
        allowed: &HOOK_ALLOWED,
        forbidden: &[&HOOK_FORBIDDEN, &HOOK_LOOP_FORBIDDEN, &LOG_CALLS],
        skip_tests: true,
        within: None,
    },
    Checked {
        path: "crates/verbatim-input-windows/src/lib.rs",
        allowed: &[],
        forbidden: &[&HOOK_FORBIDDEN, &["GetMessageW"]],
        skip_tests: true,
        within: Some("hook_thread"),
    },
    Checked {
        path: "crates/verbatim-audio/src/mixer/run.rs",
        allowed: &AUDIO_ALLOWED,
        forbidden: &[&AUDIO_FORBIDDEN, &LOG_CALLS],
        skip_tests: false,
        within: None,
    },
];

/// What the audio thread's pass may `use`.
const AUDIO_ALLOWED: [&str; 16] = [
    "std::collections::VecDeque",
    "std::sync::Arc",
    "std::sync::atomic",
    "std::time",
    "rtrb",
    // The mixer's records and store, the device's state, and what the audio
    // thread publishes.
    "super::records",
    "super::state",
    "super::store",
    "super::Shared",
    "super::SourceShared",
    "super::source_capacity",
    // The device seam.
    "crate::AudioDevice",
    "crate::AudioError",
    "crate::AudioTap",
    "crate::OpenOn",
    "crate::Signal",
];

/// The crates that write the log, and the calls of the one every process
/// uses (`crates/verbatim-log`), named however the crate is imported.
const LOG_CALLS: [&str; 11] = [
    "tracing",
    "verbatim_log",
    "defect!",
    "error!",
    "warning!",
    "info!",
    "handled!",
    "uia_classic_fallback!",
    "io!",
    "latency!",
    "debug!",
];

/// What the audio thread's pass may not name: identifiers, matched whole,
/// macros, matched as the word followed by `!`, and paths, matched as
/// written.
const AUDIO_FORBIDDEN: [&str; 20] = [
    "Mutex",
    "RwLock",
    "Condvar",
    "lock",
    "mpsc",
    "crossbeam",
    "crossbeam_channel",
    "park",
    "sleep",
    "recv",
    "wait",
    "Vec::new",
    "vec!",
    "Box::new",
    "to_vec",
    "to_owned",
    "collect",
    "format!",
    "String",
    "std::fs",
];

/// What the hook thread's modules may `use`.
const HOOK_ALLOWED: [&str; 25] = [
    "std::cell",
    "std::collections",
    // Types of a value alone, which the reads of a key's decision give
    // (Claude, 2026-12-22): the counter's frequency, and that no live read
    // is missed.
    "std::convert::Infallible",
    "std::num::NonZeroU64",
    "std::sync::Arc",
    "std::sync::atomic",
    "std::time::Instant",
    "windows::Win32",
    "verbatim_input",
    "verbatim_model",
    // The time a key's cause carries, which moved with the messages.
    "verbatim_protocol::peer::Time",
    // The last key as the latency line reads it, a plain value that moved
    // beside the cause; it goes from here with `LastKey`.
    "verbatim_protocol::cause::SeenKey",
    "verbatim_process::clock",
    // Core's busy stamp, one relaxed load of an atomic.
    "verbatim_process::guardian::page::StampReader",
    // The procedure's and the loop's one catch, which takes no lock, nor
    // does the panic hook it runs on this thread: the direct line is one
    // raw write past std's lock on standard error, and the recording's line
    // is written only when the recorder's lock is free.
    "verbatim_process::panics::Panicked",
    "verbatim_process::panics::catching",
    "verbatim_process::port_queue::Poster",
    // Core's ring, whose push is wait-free, for the rewrite's Core.
    "verbatim_process::link::RingPoster",
    "verbatim_process::link::RingRefused",
    "verbatim_process::link::RingSent",
    // Its cancel and pause toggle, posted to the speech queue's completion port.
    "verbatim_speech::QueueItem",
    // A post's stamp, its key's number and place. It holds no recorder, so
    // it writes no line and takes no lock; no carrier is here.
    "verbatim_recording::recorder::Stamped",
    "verbatim_recording::recorder::carrier::HookStamp",
    "crate",
    "super",
];

/// What the hook thread's modules and its start-up may not name:
/// identifiers, matched whole, and paths, matched as written. The private
/// message ranges and the other loops that take messages are forbidden:
/// the thread's one `GetMessageW` loop dispatches only what its apartment's
/// hidden COM window is sent, and another thread hands it no work, so every
/// number it mints is a key's. The start-up in `lib.rs`, around the one
/// loop in `hook.rs`, may also not name `GetMessageW`, since its one loop
/// is `hook.rs`'s.
const HOOK_FORBIDDEN: [&str; 22] = [
    "Mutex",
    "RwLock",
    "Condvar",
    "OnceLock",
    "LazyLock",
    "lock",
    "sleep",
    "std::thread",
    "std::fs",
    "std::net",
    "std::process",
    "SendMessageW",
    "SendMessageTimeoutW",
    "PeekMessageW",
    "PeekMessageA",
    "DispatchMessageA",
    "GetMessageA",
    "MsgWaitForMultipleObjects",
    "MsgWaitForMultipleObjectsEx",
    "WaitForSingleObject",
    "WM_APP",
    "WM_USER",
];

/// What the hook thread's modules may not name beside [`HOOK_FORBIDDEN`]
/// and [`LOG_CALLS`],
/// though its start-up may: it reports its readiness or its error on a
/// channel and logs a failure to make the text services' profile manager,
/// each once, before the loop takes a key.
const HOOK_LOOP_FORBIDDEN: [&str; 2] = ["mpsc", "std::io"];

/// Runs the check from the workspace root `root`, returning the findings
/// as the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut report = String::new();
    for checked in &CHECKED {
        for (path, source) in sources(root, checked.path)? {
            for finding in findings(&source, checked) {
                let _ = writeln!(report, "  {path}:{finding}");
            }
        }
    }
    if report.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "a checked module names something outside its rule (ADR 0006, \"One owner for every fact\"):\n{report}"
        ))
    }
}

/// The sources `path` names under `root`, each with its path: the file, or,
/// for a path ending in `/`, every `.rs` file of the directory but the test
/// modules in files of their own its files declare
/// ([`crate::coverage::test_module_files`]).
fn sources(root: &Path, path: &str) -> Result<Vec<(String, String)>, String> {
    let read = |file: &Path| {
        fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
    };
    if !path.ends_with('/') {
        return Ok(vec![(path.to_owned(), read(&root.join(path))?)]);
    }
    let directory = root.join(path);
    let mut files = BTreeMap::new();
    let entries =
        fs::read_dir(&directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        {
            files.insert(format!("{path}{name}"), read(&entry.path())?);
        }
    }
    let tests = crate::coverage::test_module_files(&files);
    files.retain(|file, _| !tests.contains(file));
    Ok(files.into_iter().collect())
}

/// The findings in `source`, checked as `checked` says, each its line
/// number and what was found.
fn findings(source: &str, checked: &Checked) -> Vec<String> {
    let mut found = Vec::new();
    let mut code: Vec<String> = source
        .lines()
        .map(|line| strip_strings(&strip_comments(line)))
        .collect();
    if checked.skip_tests {
        blank_test_modules(&mut code);
    }
    if let Some(function) = checked.within
        && !keep_only_function(&mut code, function)
    {
        found.push(format!("0: has no function `{function}`"));
    }
    let allowed = checked.allowed;
    for (index, line) in code.iter().enumerate() {
        for &forbidden in checked.forbidden.iter().copied().flatten() {
            if names(line, forbidden) {
                found.push(format!("{}: names `{forbidden}`", index + 1));
            }
        }
    }
    for (line, path) in uses(&code) {
        if !allowed
            .iter()
            .any(|allowed| path == *allowed || path.starts_with(&format!("{allowed}::")))
        {
            found.push(format!("{line}: uses `{path}`"));
        }
    }
    found
}

/// Blanks each item of `code` marked `#[cfg(test)]`, a test module inline
/// or declared in a file of its own, or a test-only function.
fn blank_test_modules(code: &mut [String]) {
    let marked = cfg_test_marks(code);
    for (line, marked) in code.iter_mut().zip(marked) {
        if marked {
            line.clear();
        }
    }
}

/// Blanks every line of `code` but those of the function `function`, from
/// its `fn` to the item's end ([`item_end`]). Returns whether the function
/// was found; when not, every line is blank.
fn keep_only_function(code: &mut [String], function: &str) -> bool {
    let signature = format!("fn {function}(");
    let start = code.iter().position(|line| line.contains(&signature));
    let kept = start.map_or(0..0, |start| start..item_end(code, start));
    for (index, line) in code.iter_mut().enumerate() {
        if !kept.contains(&index) {
            line.clear();
        }
    }
    start.is_some()
}

/// Whether `code` names `forbidden`: a path, with `::`, as written; a
/// macro, ending in `!`, as its name as a whole word followed by `!`; an
/// identifier as a whole word, or for `Atomic`, as the start of one; and
/// any other text, such as a call `name(` or a field read `a.b()`, as
/// written.
fn names(code: &str, forbidden: &str) -> bool {
    let in_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    if forbidden.contains("::") {
        return code.contains(forbidden);
    }
    if let Some(name) = forbidden.strip_suffix('!') {
        return code.match_indices(name).any(|(at, _)| {
            let before = code[..at].chars().next_back();
            let after = code[at + name.len()..].chars().next();
            !before.is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
                && after == Some('!')
        });
    }
    if !forbidden.chars().all(in_word) {
        return code.contains(forbidden);
    }
    code.split(|character: char| !in_word(character))
        .any(|word| {
            if forbidden == "Atomic" {
                word.starts_with(forbidden)
            } else {
                word == forbidden
            }
        })
}

/// Each path a `use` declaration of `code`'s lines brings in, with the
/// line it starts on: `a::{b, c::d}` is `a::b` and `a::c::d`.
fn uses(code: &[String]) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < code.len() {
        let trimmed = code[index].trim_start();
        let declaration = trimmed
            .strip_prefix("pub(crate) use ")
            .or_else(|| trimmed.strip_prefix("pub use "))
            .or_else(|| trimmed.strip_prefix("use "));
        let Some(first) = declaration else {
            index += 1;
            continue;
        };
        let start = index + 1;
        let mut text = first.to_owned();
        while !text.contains(';') && index + 1 < code.len() {
            index += 1;
            text.push(' ');
            text.push_str(code[index].trim());
        }
        let text = text.split(';').next().unwrap_or_default();
        for path in expand(text) {
            found.push((start, path));
        }
        index += 1;
    }
    found
}

/// The paths of one `use` tree, each without its rename.
fn expand(tree: &str) -> Vec<String> {
    let tree = tree.trim();
    let Some(open) = tree.find('{') else {
        let path = tree.split(" as ").next().unwrap_or(tree).trim();
        return vec![path.trim_end_matches("::*").to_owned()];
    };
    let prefix = tree[..open].trim().trim_end_matches("::");
    let inner = &tree[open + 1..tree.rfind('}').unwrap_or(tree.len())];
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for (at, character) in inner.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[from..]);
    parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .flat_map(|part| {
            expand(part).into_iter().map(move |path| {
                if path == "self" {
                    prefix.to_owned()
                } else {
                    format!("{prefix}::{path}")
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module checked by the hook rule.
    const HOOK: Checked = Checked {
        path: "hook.rs",
        allowed: &HOOK_ALLOWED,
        forbidden: &[&HOOK_FORBIDDEN, &HOOK_LOOP_FORBIDDEN, &LOG_CALLS],
        skip_tests: true,
        within: None,
    };

    /// The hook thread's start-up, `start_up` in its module.
    const HOOK_START: Checked = Checked {
        path: "lib.rs",
        allowed: &[],
        forbidden: &[&HOOK_FORBIDDEN, &["GetMessageW"]],
        skip_tests: true,
        within: Some("start_up"),
    };

    #[test]
    fn a_lock_in_a_hook_module_is_found() {
        let source = "fn decide(state: &Mutex<u8>) {\n    let held = state.lock();\n}\n";
        assert_eq!(
            findings(source, &HOOK),
            ["1: names `Mutex`", "2: names `lock`"]
        );
    }

    #[test]
    fn a_private_message_in_a_hook_module_is_found() {
        let source = "fn pump(msg: &MSG) {\n    if msg.message == WM_APP {}\n}\n";
        assert_eq!(findings(source, &HOOK), ["2: names `WM_APP`"]);
    }

    #[test]
    fn only_the_hook_threads_start_up_is_read_in_its_module() {
        let source = "fn other() { let _ = state.lock(); }
fn start_up() {
    if ready {
        WaitForSingleObject(event, 0);
    }
}
fn after() { GetMessageW(); }
";
        assert_eq!(
            findings(source, &HOOK_START),
            ["4: names `WaitForSingleObject`"]
        );
    }

    #[test]
    fn a_hook_modules_test_module_is_skipped_to_its_closing_brace() {
        let source = "fn decide() {}\n#[cfg(test)]\nmod tests {\n    use std::sync::Mutex;\n    fn sink() {\n        let _ = Mutex::new(0);\n    }\n}\nfn after() { tracing::span(); }\n";
        assert_eq!(findings(source, &HOOK), ["9: names `tracing`"]);
    }

    /// A log call is found in a hook module and in the audio pass, whatever
    /// name its crate has there.
    #[test]
    fn a_log_call_is_found_however_its_crate_is_named() {
        let source = "use verbatim_log::{self as log, Category};\nfn a() {\n    log::handled!(Category::Keyboard, \"a key\");\n}\n";
        assert!(
            findings(source, &HOOK).contains(&"1: names `verbatim_log`".to_owned()),
            "{:?}",
            findings(source, &HOOK)
        );
        for checked in [&HOOK, &AUDIO] {
            assert!(findings(source, checked).contains(&"3: names `handled!`".to_owned()));
        }
    }

    #[test]
    fn a_use_of_a_lock_is_found_through_the_hook_allow_list() {
        let source = "use std::sync::{Arc, Mutex};\nuse std::collections::HashSet;\n";
        assert_eq!(
            findings(source, &HOOK),
            ["1: names `Mutex`", "1: uses `std::sync::Mutex`"]
        );
    }

    #[test]
    fn a_use_outside_the_allow_list_is_found() {
        let source =
            "use std::collections::{HashMap, VecDeque};\nuse std::fmt::{Display, Write};\n";
        assert_eq!(
            findings(source, &HOOK),
            ["2: uses `std::fmt::Display`", "2: uses `std::fmt::Write`"]
        );
    }

    #[test]
    fn a_renamed_use_is_judged_by_its_path() {
        let source = "use std::fmt::Write as _;\nuse std::collections::HashMap as Map;\n";
        assert_eq!(findings(source, &HOOK), ["1: uses `std::fmt::Write`"]);
    }

    #[test]
    fn a_use_over_several_lines_is_read_whole() {
        let source = "use crate::keys::{\n    Held,\n    Seen,\n};\nuse verbatim_text::{\n    reader::Reader,\n};\n";
        assert_eq!(
            findings(source, &HOOK),
            ["5: uses `verbatim_text::reader::Reader`"]
        );
    }

    #[test]
    fn a_forbidden_name_is_found_imported_or_written_in_full() {
        let source =
            "fn a() {\n    let me = std::thread::current();\n    let cell = OnceLock::new();\n}\n";
        assert_eq!(
            findings(source, &HOOK),
            ["2: names `std::thread`", "3: names `OnceLock`"]
        );
    }

    #[test]
    fn comments_and_strings_and_longer_words_are_not_findings() {
        let source = "// a hook that sleeps holds a Mutex\nfn a() -> &'static str {\n    let locked = 2;\n    \"the lock was taken\"\n}\n";
        assert_eq!(findings(source, &HOOK), Vec::<String>::new());
    }

    /// The audio thread's pass.
    const AUDIO: Checked = Checked {
        path: "run.rs",
        allowed: &AUDIO_ALLOWED,
        forbidden: &[&AUDIO_FORBIDDEN, &LOG_CALLS],
        skip_tests: false,
        within: None,
    };

    #[test]
    fn a_lock_an_allocation_and_a_format_in_the_audio_pass_are_found_and_a_field_is_not() {
        let source = "fn pass(state: &Mutex<u8>) {\n    let mix = vec![0.0; 8];\n    let line = format!(\"{}\", 1);\n    let rate = state.format.sample_rate;\n}\n";
        assert_eq!(
            findings(source, &AUDIO),
            ["1: names `Mutex`", "2: names `vec!`", "3: names `format!`"]
        );
    }

    /// A test module in a file of its own ends at its declaration, and a
    /// test-only function at its closing brace, so the code after either
    /// is still read.
    #[test]
    fn a_test_module_in_its_own_file_blanks_only_its_declaration() {
        let source = "#[cfg(test)]\nmod tests;\nuse self::charge::{Abandoned, InCharge};\n#[cfg(test)]\nfn helper() {\n}\nfn after() {}\nmod later {}\n";
        let mut code: Vec<String> = source.lines().map(str::to_owned).collect();
        blank_test_modules(&mut code);
        assert_eq!(
            code,
            [
                "",
                "",
                "use self::charge::{Abandoned, InCharge};",
                "",
                "",
                "",
                "fn after() {}",
                "mod later {}",
            ]
        );
    }
}
