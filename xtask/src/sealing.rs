//! The `cargo xtask ci` check that the rewrite's records are sealed
//! (ADR 0007, "The rewrite", "Verification"), in
//! the sources of each crate [`SEALED`] names, tests left out:
//!
//! - A struct's fields are private. The fields of Core's two roots are
//!   their records, which features name ([`ROOTS`]), and the reducer is one
//!   module in several files, as Core's shell is, so a field may be
//!   `pub(super)` in [`MACHINERY`] and [`SHELL`]. So no struct literal of a
//!   record compiles outside its module, and no flag is set from outside. A
//!   property set's macro seals the fields it declares. What Core's shell
//!   starts Core from ([`GIVEN`]) is no record, and no record keeps one: the
//!   shell writes its fields.
//! - Each record of the roots carries the `NotSend` marker.
//! - Core mints no id.
//! - Core's code outside its machinery ([`OUTSIDE`]) reads no runtime id and
//!   no reference's id: it compares objects with `Identity::is`, since an
//!   MSAA object has no runtime id.
//! - Nor does it make a sealed subject, open a watch, commit a focus or make
//!   a press. The compiler refuses each where the `fixtures` and `sim` features
//!   are off, but a workspace build turns them on, so these name them instead.
//! - Nor does it make an object's identity from an event's ids, which the
//!   compiler never refuses, since the protocol makes that public.
//!
//! The model's messages are exempt: each is parsed into a record at the
//! boundary.
//!
//! Across the rewrite's crates ([`MINTING`]), only the reader's crew
//! ([`CREW`]) mints a worker's id, so that no worker is numbered twice in a
//! reader's life.
//!
//! Each of the two shells that share one door to Windows ([`DOOR`]) names only its own
//! list of it ([`other_list`]), which the tier check cannot tell, since it sees crates:
//! so speech's names no launch of a reader, no clipboard and no key sending.
//!
//! In Core's product code ([`JOBS`]), only a job's context ([`CONTEXT`])
//! makes a future: no other file implements `Future` or `IntoFuture` or
//! reaches into `std::future` or `core::future` by any path, so a
//! job awaits only the waits Core sees. Another crate's future stays
//! possible, which the runner's `StrayWait` log catches as the job stops.

mod kept;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::items::{Item, crate_sources, items, product_code, words};
use crate::tiers::{CORE_SHELL, SPEECH_SHELL};

use kept::lends_kept_facts;

/// The crates checked.
const SEALED: &[&str] = &["verbatim-core", CORE_SHELL, SPEECH_SHELL];

/// The folder of the reducer's own files.
const MACHINERY: &str = "/src/machinery/";

/// The folder of the modules of Core's shell (`shell.rs`), which is one
/// module in several files as the reducer is.
const SHELL: &str = "/src/shell/";

/// Core's folders outside the machinery, each with the file that declares
/// it, whose code takes what the machinery lends it.
const OUTSIDE: &[&str] = &["features", "control_behaviours"];

/// The structs whose fields are Core's records.
const ROOTS: &[&str] = &["Core", "Features"];

/// The structs a start is given, each its file and its name, made by their
/// fields' names and taken apart at once: none is a record, and only another
/// given struct has a field of one.
const GIVEN: &[(&str, &str)] = &[
    (
        "crates/deterministic/verbatim-core/src/machinery/reducer.rs",
        "ReducerStart",
    ),
    ("crates/verbatim-core-shell/src/shell/start.rs", "RunStart"),
    (
        "crates/verbatim-core-shell/src/shell/start.rs",
        "ShellStart",
    ),
    ("crates/verbatim-core-shell/src/shell/to_core.rs", "Inboxes"),
];

/// The record modules of the owners of kept facts, each its file and the folder
/// of its parts, and the one module that names its owner's `Seal`: privacy
/// stops a `Seal` being made elsewhere, not its module lending one.
const RECORDS: &[&str] = &["/src/machinery/focus/record"];

/// Whether `path` is the file of a record module or of one of its parts.
fn is_record(path: &str) -> bool {
    RECORDS.iter().any(|record| {
        path.ends_with(&format!("{record}.rs")) || path.contains(&format!("{record}/"))
    })
}

/// The file of the kept facts' types, which names every owner's `Seal` and
/// `Judging` in their signatures.
const AS_OF: &str = "/src/machinery/focus/still_current.rs";

/// The file whose `Judging` lets an owner judge a kept fact, so that only
/// `Cx::is` and `Cx::still` ask.
const JUDGES: &str = "/src/machinery/cx.rs";

/// The one file that reads the focus's control report, the commit's
/// number, in its own step, so that no job keeps the number.
const REPORTS: &str = "/src/machinery/reducer/reports.rs";

/// The door to Windows that Core's shell and speech's share, as code names it.
const DOOR: &str = "verbatim_core_live";

/// The module of [`DOOR`] that is speech's list; the rest is Core's shell's.
const SPEECHS_LIST: &str = "speech";

/// The crates whose product code may hold a worker's id.
const MINTING: &[&str] = &[
    "verbatim-model",
    "verbatim-reading",
    "verbatim-reader-process",
    "verbatim-reader-live",
    "verbatim-reader-shell",
    "verbatim-outpost-logic",
    "verbatim-listener-logic",
    "verbatim-core",
];

/// The one file that mints a worker's id.
const CREW: &str = "crates/deterministic/verbatim-reader-process/src/crew.rs";

/// The crate whose jobs await only their context's waits.
const JOBS: &str = "verbatim-core";

/// The one file of [`JOBS`] that makes the futures a job awaits.
const CONTEXT: &str = "crates/deterministic/verbatim-core/src/machinery/cx.rs";

/// Runs the check from the workspace root `root`, returning its findings as
/// the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut report = String::new();
    for krate in SEALED {
        for finding in findings(&crate_sources(root, krate)?) {
            let _ = writeln!(report, "sealing: {finding}");
        }
    }
    for (krate, speechs) in [(CORE_SHELL, false), (SPEECH_SHELL, true)] {
        for finding in other_list(&crate_sources(root, krate)?, speechs) {
            let _ = writeln!(report, "sealing: {finding}");
        }
    }
    for krate in MINTING {
        for finding in worker_mints(&crate_sources(root, krate)?) {
            let _ = writeln!(report, "sealing: {finding}");
        }
    }
    for finding in own_futures(&crate_sources(root, JOBS)?) {
        let _ = writeln!(report, "sealing: {finding}");
    }
    if report.is_empty() {
        Ok(())
    } else {
        Err(report)
    }
}

/// The lines of product code in `sources` that name [`DOOR`] and not, next, a module of
/// its crate's own list, which is speech's where `speechs`: the door renamed, or opened
/// by a list of several modules, is found too, since it hides which.
fn other_list(sources: &BTreeMap<String, String>, speechs: bool) -> Vec<String> {
    let mut found = Vec::new();
    for (path, source) in sources {
        for (index, text) in product_code(source).iter().enumerate() {
            let own = text.split(DOOR).skip(1).all(|after| {
                let module = after.strip_prefix("::").unwrap_or_default();
                let module = words(module).next().filter(|next| module.starts_with(next));
                module.is_some_and(|module| (module == SPEECHS_LIST) == speechs)
            });
            if !own {
                found.push(format!(
                    "{path}:{}: names more of {DOOR} than its crate's own list",
                    index + 1
                ));
            }
        }
    }
    found
}

/// The lines of product code in `sources` that mint a worker's id outside
/// the crew.
fn worker_mints(sources: &BTreeMap<String, String>) -> Vec<String> {
    let mut found = Vec::new();
    for (path, source) in sources {
        if path == CREW {
            continue;
        }
        for (index, text) in product_code(source).iter().enumerate() {
            if text.contains("WorkerId::mint(") {
                found.push(format!(
                    "{path}:{}: only the reader's crew mints a worker's id, in {CREW}",
                    index + 1
                ));
            }
        }
    }
    found
}

/// Whether `text` implements `Future` or `IntoFuture` by the prelude's
/// names; a path to either goes through `std::future` or `core::future`,
/// which [`own_futures`] refuses on its own.
fn implements_a_future(text: &str) -> bool {
    let in_word = |character: char| character.is_alphanumeric() || character == '_';
    text.match_indices("impl").any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let rest = &text[at + "impl".len()..];
        if before.is_some_and(in_word) || rest.starts_with(in_word) {
            return false;
        }
        let mut rest = rest.trim_start();
        // Its generic parameters.
        if rest.starts_with('<') {
            let mut depth = 0_usize;
            let close = rest.char_indices().find(|(_, character)| {
                match character {
                    '<' => depth += 1,
                    '>' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                depth == 0
            });
            let Some((close, _)) = close else {
                return false;
            };
            rest = rest[close + 1..].trim_start();
        }
        ["Future", "IntoFuture"].iter().any(|name| {
            rest.strip_prefix(name)
                .is_some_and(|after| !after.starts_with(in_word))
        })
    })
}

/// The words of `text` after its visibility.
fn after_visibility(text: &str) -> impl Iterator<Item = &str> {
    words(text).skip_while(|word| ["pub", "crate", "super", "in", "self"].contains(word))
}

/// Whether the `use` statement `statement`, its lines joined, reaches into
/// `std`'s or `core`'s `future` module, in a list, renamed or by a glob.
fn uses_std_future(statement: &str) -> bool {
    let mut named = after_visibility(statement);
    named.next() == Some("use")
        && named
            .next()
            .is_some_and(|root| ["std", "core"].contains(&root))
        && named.any(|word| word == "future")
}

/// The lines of Core's product code in `sources`, outside a job's context,
/// that make a future a job could await: a job awaits only its context's
/// waits, so that none is pending on what Core cannot see. Any path into
/// `std::future` or `core::future` is refused, whatever it names, so that a
/// glob, a renamed path or a wrapped list cannot hide `pending` or
/// `poll_fn`; the prelude's `Future` names the trait without one.
fn own_futures(sources: &BTreeMap<String, String>) -> Vec<String> {
    let mut found = Vec::new();
    for (path, source) in sources {
        if path == CONTEXT {
            continue;
        }
        let mut lines = std::collections::BTreeSet::new();
        // The `use` statement being read: its first line, and its text.
        let mut statement: Option<(usize, String)> = None;
        for (index, text) in product_code(source).iter().enumerate() {
            let line = index + 1;
            if statement.is_none() && after_visibility(text).next() == Some("use") {
                statement = Some((line, String::new()));
            }
            if let Some((first, joined)) = &mut statement {
                joined.push_str(text);
                joined.push(' ');
                if text.contains(';') {
                    if uses_std_future(joined) {
                        lines.insert(*first);
                    }
                    statement = None;
                }
            }
            let path_to = ["std::future", "core::future"]
                .iter()
                .any(|module| text.contains(module));
            if path_to || implements_a_future(text) {
                lines.insert(line);
            }
        }
        found.extend(lines.into_iter().map(|line| {
            format!(
                "{path}:{line}: a job awaits only its context's waits: make no future outside {CONTEXT}"
            )
        }));
    }
    found
}

/// Whether `visibility` names the reducer's module or a module in it, as a
/// part of one of its files writes what the file itself calls `pub(super)`.
fn within_machinery(visibility: &str) -> bool {
    visibility
        .strip_prefix("pub(in crate::machinery")
        .is_some_and(|rest| rest == ")" || rest.starts_with("::"))
}

/// A line's visibility and the rest of it.
fn visibility(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    let restricted = line.strip_prefix("pub(").and_then(|rest| rest.find(')'));
    let end = match restricted {
        Some(close) => "pub(".len() + close + 1,
        None if line.starts_with("pub ") => "pub".len(),
        None => 0,
    };
    let (visibility, rest) = line.split_at(end);
    (visibility, rest.trim_start())
}

/// The finding of a line outside the machinery that reads what an object's
/// identity is made of, makes a sealed subject, watches or commits the focus,
/// or makes a press.
fn reads_ids(path: &str, line: usize, text: &str) -> Option<String> {
    let outside = OUTSIDE.iter().any(|folder| {
        path.contains(&format!("/src/{folder}/")) || path.ends_with(&format!("/src/{folder}.rs"))
    });
    let ids = words(text).any(|word| ["RuntimeId", "runtime_id"].contains(&word));
    // A reference's `id`, called or given by its path.
    let mut paths = text.split("::id").skip(1);
    let id = text.contains(".id()")
        || paths
            .any(|after| !after.starts_with(|next: char| next.is_alphanumeric() || next == '_'));
    let instead = if ids || id {
        "compare objects with `Identity::is`"
    } else if text.contains("SubjectSeal::fixture") {
        "name the focus through `NodePlan::about`, and an event's element through `cx.read_event`"
    } else if text.contains("Identity::object") {
        "an event's object tells its own identity"
    } else if text.contains(".watch(") {
        "only Core watches: take the focus's items in `features::focus_told`"
    } else if text.contains("commit_focus_fixture") {
        "only Core commits the focus"
    } else if text.contains("Pressed::fixture") {
        "only the machinery binds a press to a command, in `commands::resolve`"
    } else {
        return None;
    };
    outside.then(|| format!("{path}:{line}: {instead}"))
}

/// The findings of single lines of `code`, the file `path`: a minted id, and
/// an id read.
fn line_findings(path: &str, code: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for (line, text) in code.iter().enumerate() {
        let line = line + 1;
        if text.contains("Id::mint(") {
            found.push(format!(
                "{path}:{line}: Core mints no id: it takes each from the message that brings it"
            ));
        }
        found.extend(reads_ids(path, line, text));
    }
    found
}

/// The fields of `item`, a struct or an enum of the file `path`, whose type
/// names a given struct.
fn keeps_given(path: &str, item: &Item) -> Vec<String> {
    let mut found = Vec::new();
    for field in &item.fields {
        for (_, given) in GIVEN {
            if words(&field.ty).any(|word| word == *given) {
                found.push(format!(
                    "{path}:{}: `{}` keeps a `{given}`, which is taken apart as it is given",
                    field.line,
                    field.key()
                ));
            }
        }
    }
    found
}

/// The findings in `sources`, a crate's files by path, each starting with
/// its file and line.
fn findings(sources: &BTreeMap<String, String>) -> Vec<String> {
    let mut found = Vec::new();
    let mut records = Vec::new();
    let mut marked = Vec::new();
    // Every struct and enum of the crate.
    let mut own = BTreeSet::new();
    for (path, source) in sources {
        let code = product_code(source);
        let machinery = path.contains(MACHINERY);
        let one_module = machinery || path.contains(SHELL);
        let sealed = |visibility: &str| {
            visibility.is_empty()
                || (one_module && visibility == "pub(super)")
                || (machinery && within_machinery(visibility))
        };
        for item in items(&code) {
            own.insert(item.name.clone());
            let given = GIVEN.contains(&(path.as_str(), item.name.as_str()));
            if !given {
                found.extend(keeps_given(path, &item));
            }
            let declared = code.iter().enumerate().find_map(|(line, text)| {
                let mut named = words(visibility(text).1);
                let is_struct = named.next() == Some("struct");
                (is_struct && named.next() == Some(item.name.as_str())).then_some(line)
            });
            let Some(line) = declared else {
                continue;
            };
            if item.fields.iter().any(|field| field.ty == "NotSend") {
                marked.push(item.name.clone());
            }
            if ROOTS.contains(&item.name.as_str()) {
                let fields = item.fields.iter().filter(|field| field.ty != "NotSend");
                records.extend(fields.map(|field| (path.clone(), field.clone())));
                continue;
            }
            if given {
                continue;
            }
            // A property set's macro seals the fields it declares.
            if code[line].contains(&format!("struct {},", item.name)) {
                continue;
            }
            for field in &item.fields {
                let text = &code[field.line - 1];
                let (visible, rest) = visibility(text);
                // A tuple struct's fields stand on its own line.
                let visible = match text.split_once('(') {
                    Some((_, fields)) if rest.starts_with("struct ") => visibility(fields).0,
                    _ => visible,
                };
                if !sealed(visible) {
                    found.push(format!(
                        "{path}:{}: `{}` is open: make it private and change it by a method of its own",
                        field.line,
                        field.key()
                    ));
                }
            }
        }
        found.extend(line_findings(path, &code));
        found.extend(lends_kept_facts(path, &code));
    }
    for (path, field) in records {
        // The reducer's own values beside the records are no type of Core's.
        let name = words(&field.ty).last().unwrap_or_default().to_owned();
        if own.contains(&name) && !ROOTS.contains(&name.as_str()) && !marked.contains(&name) {
            found.push(format!(
                "{path}:{}: the record `{name}` has no `NotSend` marker, so a job could keep it across a wait",
                field.line
            ));
        }
    }
    found
}

#[cfg(test)]
mod tests;
