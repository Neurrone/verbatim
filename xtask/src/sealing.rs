//! The `cargo xtask ci` check that the rewrite's records are sealed
//! (`books/dev/src/reference/adr/0007-the-rewrite.md`, "Verification"), in
//! the sources of each crate [`SEALED`] names, tests left out:
//!
//! - A struct's fields are private. The fields of Core's two roots are
//!   their records, which features name ([`ROOTS`]), and the reducer is one
//!   module in several files, as Core's shell is, so a field may be
//!   `pub(super)` in [`MACHINERY`] and [`SHELL`]. So no struct literal of a
//!   record compiles outside its module, and no flag is set from outside. A
//!   property set's macro seals the fields it declares.
//! - An enum that carries data is private to its module, or in
//!   those folders to the reducer or the shell, unless it is one [`OPEN`] lists.
//! - Each record of the roots carries the `NotSend` marker.
//! - A module has at most one `fixture`.
//! - Core mints no id.
//! - Core's code outside its machinery ([`OUTSIDE`]) reads no runtime id and
//!   no reference's id: it compares objects with `Identity::is`, since an
//!   MSAA object has no runtime id.
//! - Nor does it make a sealed subject, open a watch, commit a focus or make
//!   a press.
//! - Only `FocusNode::keep` makes a `KeptNode`: no struct literal of one
//!   stands outside it, and no `Self` literal inside `impl KeptNode`, so
//!   say-all's node is always a committed focus's.
//!   The compiler refuses each where the `fixtures` and `sim` features are
//!   off, but a workspace build turns them on, so these name them instead.
//!
//! The model's messages are exempt: each is parsed into a record at the
//! boundary.
//!
//! Across the rewrite's crates ([`MINTING`]), only the reader's crew
//! ([`CREW`]) mints a worker's id, so that no worker is numbered twice in a
//! reader's life (`docs/design/protocol.md`, change 16).
//!
//! In Core's product code ([`JOBS`]), only a job's context ([`CONTEXT`])
//! makes a future: no other file implements `Future` or `IntoFuture` or
//! reaches into `std::future` or `core::future` by any path, so a
//! job awaits only the waits Core sees. Another crate's future stays
//! possible, which the runner's `StrayWait` log catches as the job stops.

mod kept;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use crate::items::{crate_sources, items, product_code, words};

use kept::{lends_kept_facts, makes_kept_node};

/// The crates checked.
const SEALED: &[&str] = &["verbatim-core-rewrite", "verbatim-core-shell"];

/// The folder of the reducer's own files.
const MACHINERY: &str = "/src/machinery/";

/// The folder of the modules of Core's shell (`shell.rs`), which is one
/// module in several files as the reducer is.
const SHELL: &str = "/src/shell/";

/// Core's folders outside the machinery, each with the file that declares
/// it, whose code takes what the machinery lends it.
const OUTSIDE: &[&str] = &["features", "objects", "handlers"];

/// The structs whose fields are Core's records.
const ROOTS: &[&str] = &["Core", "Features"];

/// The enums that carry data and are open, by file name and name: the
/// features' closed lists, each feature's own job, and the values
/// that pass between Core, its shell and its features.
const OPEN: &[(&str, &[&str])] = &[
    ("features.rs", &["Job", "CommandName"]),
    ("probe.rs", &["Woke", "Focused"]),
    // What speech reached is an input the shell steps (Claude, 2026-12-08).
    ("inputs.rs", &["Input", "Effect", "SpeechProgress"]),
    (
        "decisions.rs",
        &[
            "Decision",
            "Defect",
            "WatchEnd",
            "NotKept",
            // The trace a logged decision is about, which the shell writes
            // (Claude, 2026-12-10).
            "Traced",
            // Why an event was refused or no object had the focus, in the
            // decisions the shell logs (Claude, 2026-12-10).
            "Refusal",
            "NoObject",
            // Why a dialog is said without its text, in the decisions the
            // shell logs (Claude, 2026-12-11).
            "NoDialogText",
        ],
    ),
    ("event.rs", &["EventObject"]),
    // How a job drains and why a caret key's wait said nothing pass between
    // the machinery and the features' jobs (Claude, 2026-12-10).
    ("drain.rs", &["Drain"]),
    // NVDA's deferral of the MSAA events passes between its handler, the
    // queue that holds it and the drain (Claude, 2026-12-15).
    (
        "internal_win_event_handler.rs",
        &["Defer", "InFront", "Deferral"],
    ),
    ("caret.rs", &["Silent"]),
    // A tree dump's nodes and how its walk ended, and the request the
    // queue's front awaits, pass from the reducer to the shell, which
    // writes each to the control protocol field for field (Claude,
    // 2026-12-18).
    ("dump.rs", &["DumpEnd", "DumpedNode", "Location"]),
    ("reports.rs", &["AskedRequest"]),
    // The shell's reads of a window and Core's next wake pass between Core
    // and its shell (Claude, 2026-12-10).
    ("work.rs", &["WindowRead", "FocusWindowRead"]),
    ("tickets.rs", &["Wake"]),
    // What the rules read of an ancestor beyond what it presents passes
    // from the focus's record to the announcement's presentation rules
    // (Claude, 2026-12-10).
    ("presentation.rs", &["Shape"]),
    // The review position passes between the focus's record and the review
    // keys, which make and read it (Claude, 2026-12-06).
    ("record.rs", &["Review"]),
    // An entry's verdict and the control an event is about pass between the
    // runner and the features' handlers (Claude, 2026-12-05).
    ("events.rs", &["Verdict", "Because", "Ended", "Outcome"]),
    ("what.rs", &["On", "What"]),
    ("announcement.rs", &["Change"]),
    ("failure.rs", &["KeyEffect"]),
    // The messages Core's shell's threads, the launch threads, the I/O
    // thread and the exit waits' callbacks, post to Core's thread
    // (Claude, 2026-12-08).
    ("to_core.rs", &["FromChild", "Item", "ToCore"]),
    // What a wait of Core's shell brings, and why Core's loop stopped, pass
    // from the loop to the shell and to Core's end, which ends the process
    // by it (Claude, 2026-12-09); what thread of Core's was lost passes
    // from the panic hook and the GUI's thread through them (Claude,
    // 2026-12-10).
    // A lost thread's name passes with it (Claude, 2026-12-10).
    ("lib.rs", &["Taken", "Ended", "Lost", "ThreadName"]),
    // A program's integrity level is an input the shell steps as it opens
    // the program (Claude, 2026-12-08).
    // What Core sends a child passes to the shell in `Effect::Send`
    // (Claude, 2026-12-08).
    // A request's address passes to the shell in the queue report
    // (Claude, 2026-12-18).
    ("links.rs", &["Peer", "Integrity", "Address"]),
    ("pair.rs", &["ToChild"]),
    // Who told an event passes to the shell in `Decision::Replaced`
    // (Claude, 2026-12-08).
    ("kinds.rs", &["Teller"]),
    ("peers.rs", &["Job"]),
    // A blocking work, as the shell takes it with its answer's token,
    // passes from Core to its shell (Claude, 2026-12-10).
    ("work.rs", &["ShellWork", "WorkDone", "Asked"]),
    // A command's scope, the line control it binds to, a user's map entry
    // and what a press comes to pass between the machinery, the features'
    // command tables and the shell (Claude, 2026-12-05).
    (
        "commands.rs",
        &[
            "Scope",
            "AncestryNode",
            "AfterSayAll",
            "SayAllAtPress",
            "Resolved",
            "Job",
        ],
    ),
    ("binding.rs", &["Layer", "RemapTo"]),
    // The control plane's requests and answers pass between the reducer,
    // Core's shell and the plane's thread: an idle wait and its answer, a
    // quit, a tree dump's failure, a reader's state and the committed focus
    // as reported, and the shell's own reading of its harness environment
    // and failed start (Claude, 2026-12-09).
    (
        "harness.rs",
        &["Answered", "Idleness", "ControlInput", "ReadyEvent"],
    ),
    ("dump.rs", &["DumpFailed"]),
    // What a started entry is about passes from Core to its shell, which puts
    // it in the control plane's event frame (Claude, 2026-12-18).
    ("started.rs", &["StartedPlace"]),
    ("status.rs", &["OutpostState"]),
    ("record.rs", &["Committed"]),
    ("control.rs", &["Control", "Read"]),
    ("start.rs", &["Unstarted"]),
];

/// The record modules of the owners of kept facts, each its file and the folder
/// of its parts, and the one module that names its owner's `Seal`
/// (`books/dev/src/explanation/design/focus-in-core.md`, "Kept facts"): privacy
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
const AS_OF: &str = "/src/machinery/as_of.rs";

/// The file whose `Judging` lets an owner judge a kept fact, so that only
/// `Cx::is` and `Cx::still` ask.
const JUDGES: &str = "/src/machinery/cx.rs";

/// The one file that reads the focus's control report, the commit's
/// number, in its own step, so that no job keeps the number.
const REPORTS: &str = "/src/machinery/reducer/reports.rs";

/// The crates whose product code may hold a worker's id.
const MINTING: &[&str] = &[
    "verbatim-model",
    "verbatim-reader-rules-rewrite",
    "verbatim-live",
    "verbatim-outpost-logic-rewrite",
    "verbatim-listener-logic-rewrite",
    "verbatim-core-rewrite",
];

/// The one file that mints a worker's id.
const CREW: &str = "crates/verbatim-reader-rules-rewrite/src/crew.rs";

/// The crate whose jobs await only their context's waits.
const JOBS: &str = "verbatim-core-rewrite";

/// The one file of [`JOBS`] that makes the futures a job awaits.
const CONTEXT: &str = "crates/verbatim-core-rewrite/src/machinery/cx.rs";

/// Runs the check from the workspace root `root`, returning its findings as
/// the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut report = String::new();
    for krate in SEALED {
        for finding in findings(&crate_sources(root, krate)?) {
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
    let instead = if ids || text.contains(".id()") {
        "compare objects with `Identity::is`"
    } else if text.contains("SubjectSeal::fixture") {
        "name the focus through `FocusPlan::about`, and an event's element through `cx.read_event`"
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

/// The findings of single lines of `code`, the file `path`: a second
/// fixture, a minted id, and an id read.
fn line_findings(path: &str, code: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut fixtures = 0;
    for (line, text) in code.iter().enumerate() {
        let line = line + 1;
        if text.contains("fn fixture") {
            fixtures += 1;
            if fixtures > 1 {
                found.push(format!(
                    "{path}:{line}: a second `fixture`: a module's record has one"
                ));
            }
        }
        if text.contains("Id::mint(") {
            found.push(format!(
                "{path}:{line}: Core mints no id: it takes each from the message that brings it"
            ));
        }
        found.extend(reads_ids(path, line, text));
    }
    found
}

/// The findings in `sources`, a crate's files by path, each starting with
/// its file and line.
fn findings(sources: &BTreeMap<String, String>) -> Vec<String> {
    let mut found = Vec::new();
    let mut records = Vec::new();
    let mut marked = Vec::new();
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
            let declared = code.iter().enumerate().find_map(|(line, text)| {
                let (visibility, rest) = visibility(text);
                let mut named = words(rest);
                let kind = named
                    .next()
                    .filter(|kind| ["struct", "enum"].contains(kind))?;
                (named.next() == Some(item.name.as_str())).then_some((line, visibility, kind))
            });
            let Some((line, visible, kind)) = declared else {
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
            if kind == "enum" {
                let open = OPEN.iter().any(|(file, names)| {
                    path.ends_with(&format!("/{file}")) && names.contains(&item.name.as_str())
                });
                let carries = !item.fields.is_empty();
                let private = sealed(visible) || (machinery && visible == "pub(crate)");
                if carries && !private && !open {
                    found.push(format!(
                        "{path}:{}: `{}` carries data and is open: make it private and wrap it in a sealed struct",
                        line + 1,
                        item.name
                    ));
                }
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
        found.extend(makes_kept_node(path, &code));
        found.extend(lends_kept_facts(path, &code));
    }
    for (path, field) in records {
        // The reducer's own values beside the records are no type of Core's.
        let name = words(&field.ty).last().unwrap_or_default().to_owned();
        let own = sources.values().any(|source| {
            let items = items(&product_code(source));
            items.iter().any(|item| item.name == name)
        });
        if own && !ROOTS.contains(&name.as_str()) && !marked.contains(&name) {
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
