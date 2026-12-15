//! The `cargo xtask ci` check that the rewrite's records are sealed
//! (`docs/design/rewrite/design.md`, "Checks from the first commit"), in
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
//! - Core mints no id and makes no reference.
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

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use crate::items::{crate_sources, items, product_code, words};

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
    ("links.rs", &["Peer", "Integrity"]),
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
            "LineNode",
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
    ("status.rs", &["OutpostState"]),
    ("record.rs", &["Committed"]),
    ("control.rs", &["Control", "Read"]),
    ("start.rs", &["Unstarted"]),
];

/// The record modules of the owners of kept facts, each its file and the
/// folder of its parts, and the one module that names its owner's `Seal`
/// (`docs/design/live-focus.md`, "Kept facts"): privacy stops a `Seal` being
/// made elsewhere, not its module lending one.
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
/// fixture, a minted id or reference, and an id read.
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
        // Every reference type's one constructor, `Sent::sent`, however it
        // is named.
        if text.contains("::sent(") {
            found.push(format!(
                "{path}:{line}: Core makes no reference: it takes each from the message that brings it"
            ));
        }
        found.extend(reads_ids(path, line, text));
    }
    found
}

/// The findings of `code`, the file `path`, that make a `KeptNode` other
/// than in `fn keep`: a literal of it outside that function, or a `Self`
/// literal inside `impl KeptNode`.
fn makes_kept_node(path: &str, code: &[String]) -> Vec<String> {
    /// Where a block began, and whether its body has been entered.
    struct Block {
        depth: usize,
        entered: bool,
    }
    let literal = |text: &str, name: &str| {
        text.match_indices(&format!("{name} {{")).any(|(at, _)| {
            let before = text[..at].trim_end();
            !["struct", "impl", "->"]
                .iter()
                .any(|word| before.ends_with(word))
        })
    };
    let mut found = Vec::new();
    let mut depth = 0_usize;
    let mut keep: Option<Block> = None;
    let mut kept_impl: Option<Block> = None;
    for (index, text) in code.iter().enumerate() {
        let line = index + 1;
        let mut named = words(text);
        if named.next() == Some("impl") && named.next() == Some("KeptNode") {
            kept_impl = Some(Block {
                depth,
                entered: false,
            });
        }
        if text.contains("fn keep(self) -> KeptNode") {
            keep = Some(Block {
                depth,
                entered: false,
            });
        }
        if keep.is_none() && literal(text, "KeptNode") {
            found.push(format!(
                "{path}:{line}: only `FocusNode::keep` makes a `KeptNode`, from a committed focus"
            ));
        }
        if kept_impl.is_some() && literal(text, "Self") {
            found.push(format!(
                "{path}:{line}: a `KeptNode` is made only by `FocusNode::keep`, not by its own methods"
            ));
        }
        depth = (depth + text.matches('{').count()).saturating_sub(text.matches('}').count());
        for block in [&mut keep, &mut kept_impl] {
            if let Some(open) = block {
                open.entered |= depth > open.depth;
                if open.entered && depth <= open.depth {
                    *block = None;
                }
            }
        }
    }
    found
}

/// The findings of `code`, the file `path`, that lend a kept fact's means
/// past its owner: a `Seal` named outside its record module, a `Judging`
/// outside the job's context and the record modules, and the focus's
/// control report read outside the reducer.
fn lends_kept_facts(path: &str, code: &[String]) -> Vec<String> {
    let record = is_record(path);
    let rules = [
        (
            "Seal",
            record || path.ends_with(AS_OF),
            "only a record module names its `Seal`: stamp, open and judge its kept facts there",
        ),
        (
            "SEAL",
            record,
            "only a record module names its `SEAL`: stamp, open and judge its kept facts there",
        ),
        (
            "Judging",
            record || path.ends_with(AS_OF) || path.ends_with(JUDGES),
            "only `Cx::is` and `Cx::still` judge a kept fact: name no `Judging` outside `cx.rs`",
        ),
        (
            "control_report",
            record || path.ends_with(REPORTS),
            "only the reducer reads the focus's control report, in its own step",
        ),
    ];
    let mut found = Vec::new();
    for (index, text) in code.iter().enumerate() {
        for (name, allowed, says) in rules {
            if !allowed && words(text).any(|word| word == name) {
                found.push(format!("{path}:{}: {says}", index + 1));
            }
        }
        if record && lends_seal(text) {
            found.push(format!(
                "{path}:{}: a record module's visible item lends no `Seal`: keep it private to the module",
                index + 1
            ));
        }
    }
    found
}

/// Whether `text`, a line of a record module, is a visible item that names
/// the seal, and so could hand it out by value or by reference: any but the
/// seal's own declaration.
fn lends_seal(text: &str) -> bool {
    let item = text.trim_start();
    item.starts_with("pub")
        && !item.starts_with("pub struct Seal(())")
        && words(text).any(|word| word == "Seal" || word == "SEAL")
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
mod tests {
    use super::*;

    const ROOT: &str = "pub struct Core {\n    pub(crate) focus: Focus,\n    now: Time,\n}\n";
    const FOCUS: &str = "pub struct Focus {\n    stage: Stage,\n    not_send: NotSend,\n}\nenum Stage {\n    Waiting(u8),\n}\n";

    fn found(focus: &str) -> Vec<String> {
        found_in("crates/core/src/features/focus.rs", focus)
    }

    /// The findings of a tree whose file `path` is `focus`.
    fn found_in(path: &str, focus: &str) -> Vec<String> {
        let sources = [("crates/core/src/core.rs", ROOT), (path, focus)];
        findings(
            &sources
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .into(),
        )
    }

    #[test]
    fn a_sealed_record_passes() {
        assert_eq!(found(FOCUS), Vec::<String>::new());
    }

    #[test]
    fn each_rule_fails_on_the_line_that_breaks_it() {
        let file = "crates/core/src/features/focus.rs";
        for (from, to, line, says) in [
            ("    stage", "    pub stage", 2, "`Focus.stage` is open"),
            (
                "    stage",
                "    pub(super) stage",
                2,
                "`Focus.stage` is open",
            ),
            (
                "enum Stage",
                "pub(crate) enum Stage",
                5,
                "`Stage` carries data",
            ),
            (
                "enum Stage",
                "pub struct Key(pub u8);\nenum Stage",
                5,
                "`Key.0` is open",
            ),
            (
                "enum Stage",
                "fn fixture() {}\nfn fixture_of() {}\nenum Stage",
                6,
                "a second",
            ),
            (
                "enum Stage",
                "const ID: Id = Id::mint(1);\nenum Stage",
                5,
                "Core mints",
            ),
            (
                "enum Stage",
                "fn of(id: Id) -> UiaNodeRef {\n    UiaNodeRef::sent(id, None)\n}\nenum Stage",
                6,
                "Core makes",
            ),
            (
                "enum Stage",
                "fn of<R: Sent>(id: Id) {\n    <R as Sent>::sent(id, None);\n}\nenum Stage",
                6,
                "Core makes",
            ),
            (
                "enum Stage",
                "fn of(id: Id) {\n    TokenRef::sent(id, None);\n}\nenum Stage",
                6,
                "Core makes",
            ),
            (
                "enum Stage",
                "type Last = Option<RuntimeId>;\nenum Stage",
                5,
                "compare objects with `Identity::is`",
            ),
            (
                "enum Stage",
                "fn of(told: &Told) {\n    told.runtime_id;\n}\nenum Stage",
                6,
                "compare objects with `Identity::is`",
            ),
            (
                "enum Stage",
                "fn of(one: &NodeRef, other: &NodeRef) {\n    one.id() == other.id();\n}\nenum Stage",
                6,
                "compare objects with `Identity::is`",
            ),
            (
                "enum Stage",
                "fn of(token: TokenRef) -> Subject<UiaNodeRef> {\n    Subject::token(token, SubjectSeal::fixture())\n}\nenum Stage",
                6,
                "name the focus through `FocusPlan::about`",
            ),
            (
                "enum Stage",
                "fn of(cx: &mut Cx, node: &NodeRef) {\n    cx.watch(node, FollowGroup::Base, told);\n}\nenum Stage",
                6,
                "only Core watches",
            ),
            (
                "enum Stage",
                "fn of(core: &mut Core, window: NodeWindow) {\n    core.commit_focus_fixture(None, window);\n}\nenum Stage",
                6,
                "only Core commits the focus",
            ),
            (
                "enum Stage",
                "fn of(cx: &mut Cx) {
    let _ = cx.run_pending(&Pressed::fixture());
}
enum Stage",
                6,
                "only the machinery binds a press",
            ),
        ] {
            let found = found(&FOCUS.replacen(from, to, 1));
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(
                found[0].starts_with(&format!("{file}:{line}: {says}")),
                "{found:#?}"
            );
        }
    }

    /// A part of a file of the machinery or of Core's shell keeps what the
    /// file itself may hold open, and opens no more.
    #[test]
    fn a_part_of_a_file_opens_no_more_than_the_file() {
        let field = |visibility: &str| format!("    {visibility} stage");
        for (path, visibility, open) in [
            ("machinery/reducer/calls.rs", "pub(super)", false),
            (
                "machinery/reducer/calls.rs",
                "pub(in crate::machinery)",
                false,
            ),
            (
                "machinery/focus/record/line.rs",
                "pub(in crate::machinery::focus)",
                false,
            ),
            ("machinery/reducer/calls.rs", "pub(crate)", true),
            (
                "machinery/reducer/calls.rs",
                "pub(in crate::machinery_of)",
                true,
            ),
            (
                "machinery/reducer/calls.rs",
                "pub(in crate::features)",
                true,
            ),
            ("features/focus.rs", "pub(in crate::machinery)", true),
            ("shell/devices.rs", "pub(super)", false),
            ("shell/devices.rs", "pub(crate)", true),
            ("menu.rs", "pub(super)", true),
        ] {
            let file = format!("crates/core/src/{path}");
            let found = found_in(&file, &FOCUS.replacen("    stage", &field(visibility), 1));
            let says = format!("{file}:2: `Focus.stage` is open");
            assert_eq!(
                found.len(),
                usize::from(open),
                "{path} {visibility}: {found:?}"
            );
            assert!(
                found.iter().all(|line| line.starts_with(&says)),
                "{found:?}"
            );
        }
        for (path, open) in [
            ("machinery/reducer/decisions.rs", true),
            ("machinery/reducer.rs", false),
            ("machinery/reducer/arrivals.rs", false),
        ] {
            let decision = format!("{FOCUS}pub enum Decision {{\n    Dropped(u8),\n}}\n");
            let found = found_in(&format!("crates/core/src/{path}"), &decision);
            assert_eq!(found.is_empty(), open, "{path}: {found:?}");
        }
    }

    /// The rules that let the machinery do what no other folder does hold in
    /// each of the others, in its files and in the one that declares it.
    #[test]
    fn each_folder_outside_the_machinery_keeps_its_rules() {
        let broken = [
            ("    stage", "    pub(super) stage", "`Focus.stage` is open"),
            (
                "enum Stage",
                "pub(crate) enum Stage",
                "`Stage` carries data",
            ),
            (
                "enum Stage",
                "type Last = Option<RuntimeId>;\nenum Stage",
                "compare objects with `Identity::is`",
            ),
            (
                "enum Stage",
                "const S: SubjectSeal = SubjectSeal::fixture();\nenum Stage",
                "name the focus through `FocusPlan::about`",
            ),
            (
                "enum Stage",
                "fn of(cx: &mut Cx) { cx.watch(told); }\nenum Stage",
                "only Core watches",
            ),
            (
                "enum Stage",
                "fn of(core: &mut Core) { core.commit_focus_fixture(None); }\nenum Stage",
                "only Core commits the focus",
            ),
            (
                "enum Stage",
                "fn of() { let _ = Pressed::fixture(); }\nenum Stage",
                "only the machinery binds a press",
            ),
        ];
        for (from, to, says) in broken {
            let focus = FOCUS.replacen(from, to, 1);
            for path in [
                "features.rs",
                "features/focus.rs",
                "objects.rs",
                "objects/iaccessible/focus.rs",
                "handlers.rs",
                "handlers/iaccessible_handler/focus.rs",
            ] {
                let found = found_in(&format!("crates/core/src/{path}"), &focus);
                assert_eq!(found.len(), 1, "{path}: {found:#?}");
                assert!(found[0].contains(says), "{path}: {found:#?}");
            }
            let machinery = found_in("crates/core/src/machinery/focus.rs", &focus);
            assert_eq!(machinery, Vec::<String>::new(), "{says}");
        }
    }

    #[test]
    fn a_kept_node_made_outside_focus_nodes_keep_fails() {
        let file = "crates/core/src/features/focus.rs";
        for (to, line, says) in [
            (
                "fn of(node: NodeRef) -> KeptNode {
    KeptNode { node }
}
enum Stage",
                6,
                "only `FocusNode::keep` makes a `KeptNode`",
            ),
            (
                "impl KeptNode {
    fn again(&self) -> Self {
        Self { node: self.node.clone() }
    }
}
enum Stage",
                7,
                "a `KeptNode` is made only by `FocusNode::keep`",
            ),
        ] {
            let found = found(&FOCUS.replace("enum Stage", to));
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(
                found[0].starts_with(&format!("{file}:{line}: {says}")),
                "{found:?}"
            );
        }
    }

    #[test]
    fn another_keep_makes_no_kept_node() {
        let found = found(&FOCUS.replace(
            "enum Stage",
            "impl Focus {
    fn keep(&mut self, of: FocusGeneration) {
        let _ = KeptNode { node: self.node.clone() };
    }
}
enum Stage",
        ));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("only `FocusNode::keep` makes a `KeptNode`"));
    }

    #[test]
    fn focus_nodes_keep_makes_a_kept_node() {
        let found = found(&FOCUS.replace(
            "enum Stage",
            "pub struct KeptNode {
    node: NodeRef,
}
impl FocusNode {
    pub fn keep(self) -> KeptNode {
        KeptNode { node: self.node }
    }
}
impl KeptNode {
    pub fn plan(&self) -> KeptPlan {
        KeptPlan { node: self.node.clone() }
    }
}
fn after() {
    let plan = KeptPlan { node };
}
enum Stage",
        ));
        assert_eq!(found, Vec::<String>::new());
    }

    /// The findings of a tree whose machinery has the files of kept facts,
    /// with `file` as `text`.
    fn kept_found(file: &str, text: &str) -> Vec<String> {
        let machinery = "crates/core/src/machinery";
        let sources = [
            (
                "as_of.rs",
                "pub trait JudgesIs<T>: FactOwner {\n    fn is(&self, kept: &AsOf<Self, T>, _: &Judging) -> bool;\n}\npub fn first(_: &O::Seal) {}\n",
            ),
            (
                "focus/record.rs",
                "pub struct Seal(());\nconst SEAL: Seal = Seal(());\nfn control_report() {}\nfn is(_: &Judging) {}\n",
            ),
            ("cx.rs", "pub struct Judging(());\n"),
            (
                "focus/record/kept_facts.rs",
                "fn open(_: &super::Seal, _: &Judging) {\n    let _ = super::SEAL;\n}\n",
            ),
            (
                "reducer/reports.rs",
                "fn report(core: &Core) {\n    core.focus.control_report();\n}\n",
            ),
            ("focus.rs", ""),
        ];
        let mut sources: BTreeMap<String, String> = sources
            .map(|(name, text)| (format!("{machinery}/{name}"), text.to_owned()))
            .into();
        sources.insert(format!("{machinery}/{file}"), text.to_owned());
        findings(&sources)
    }

    #[test]
    fn the_kept_facts_files_pass() {
        assert_eq!(kept_found("focus.rs", ""), Vec::<String>::new());
    }

    #[test]
    fn a_kept_facts_means_named_outside_its_files_fails() {
        for (file, text, line, says) in [
            (
                "focus.rs",
                "fn open(seal: &record::Seal) {}\n",
                1,
                "only a record module names its `Seal`",
            ),
            (
                "focus.rs",
                "fn open(seal: &<Focus as FactOwner>::Seal) {}\n",
                1,
                "only a record module names its `Seal`",
            ),
            (
                "what.rs",
                "fn judge(by: &Judging) {}\n",
                1,
                "only `Cx::is` and `Cx::still` judge a kept fact",
            ),
            (
                "focus.rs",
                "fn lent() {\n    let _ = record::SEAL;\n}\n",
                2,
                "only a record module names its `SEAL`",
            ),
            (
                "focus/record.rs",
                "pub struct Seal(());\nconst SEAL: Seal = Seal(());\npub(crate) const LENT: &Seal = &SEAL;\n",
                3,
                "a record module's visible item lends no `Seal`",
            ),
            (
                "focus/record.rs",
                "pub struct Seal(());\nconst SEAL: Seal = Seal(());\npub(super) fn seal() -> &'static Seal {\n    &SEAL\n}\n",
                3,
                "a record module's visible item lends no `Seal`",
            ),
            (
                "focus/record/kept_facts.rs",
                "pub(in crate::machinery::focus) fn seal() -> &'static Seal {\n    &SEAL\n}\n",
                1,
                "a record module's visible item lends no `Seal`",
            ),
            (
                "reducer.rs",
                "fn number(core: &Core) {\n    let _ = core.focus.control_report();\n}\n",
                2,
                "only the reducer reads the focus's control report",
            ),
            (
                "focus.rs",
                "fn number(core: &Core) {\n    let _ = core.focus.control_report();\n}\n",
                2,
                "only the reducer reads the focus's control report",
            ),
        ] {
            let found = kept_found(file, text);
            assert_eq!(found.len(), 1, "{found:?}");
            let at = format!("crates/core/src/machinery/{file}:{line}: {says}");
            assert!(found[0].starts_with(&at), "{found:?}");
        }
    }

    #[test]
    fn a_name_like_a_references_passes() {
        let found = found(&FOCUS.replace(
            "enum Stage",
            "fn of(speech: &Speech) {
    speech.sent_as(NodeRef::id);
    Speech::at_mark(1);
}
enum Stage",
        ));
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn a_property_sets_fields_are_its_macros() {
        let set = "property_set! {
    pub struct Read, ReadFields { name: props::Name }
}
";
        let found = found(&FOCUS.replace("enum Stage", &format!("{set}enum Stage")));
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn a_record_without_the_marker_fails() {
        let found = found(&FOCUS.replace("    not_send: NotSend,\n", ""));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].starts_with("crates/core/src/core.rs:2: the record `Focus` has no"));
    }

    /// Each way of making a future a job could await is refused outside a
    /// job's context, and a job's own `async` code passes.
    #[test]
    fn only_a_jobs_context_makes_a_future() {
        let feature = "crates/verbatim-core-rewrite/src/features/probe.rs";
        let found = |text: &str| {
            let sources = BTreeMap::from([
                (feature.to_owned(), text.to_owned()),
                (super::CONTEXT.to_owned(), text.to_owned()),
            ]);
            super::own_futures(&sources)
        };
        for made in [
            "    std::future::pending::<()>().await;",
            "    core::future::pending::<()>().await;",
            "use std::future::pending;",
            "use core::future::{self, poll_fn};",
            "    std::future::poll_fn(|_| Poll::Pending).await;",
            "impl Future for Stuck {",
            "impl std::future::Future for Stuck {",
            "impl<T: Send> core::future::Future for Stuck<T> {",
            "impl IntoFuture for Stuck {",
            "fn stuck() -> impl Future<Output = ()> {",
            // A glob, whose `pending` stands on a later line.
            "use std::future::*;\n    let _ = pending::<()>();",
            // A renamed path.
            "use std::future as later;\n    later::pending::<()>().await;",
            // A list rustfmt wraps onto several lines.
            "use std::future::{\n    self as later,\n    pending as stuck,\n};",
            "use core::{\n    future as later,\n    mem,\n};",
        ] {
            let source = format!("fn job() {{\n{made}\n}}\n");
            let expected = format!(
                "{feature}:2: a job awaits only its context's waits: make no future outside {}",
                super::CONTEXT
            );
            assert_eq!(found(&source), [expected], "{made}");
        }
        for passes in [
            "async fn job(mut cx: Cx) {\n    cx.ask(about, plan).await;\n}\n",
            "pub type Running = Pin<Box<dyn Future<Output = ()>>>;\n",
            "fn implement() {}\nfn pending() {}\nfn simple() -> Impl {}\n",
            "pub use core::{Core, NotSend};\nuse std::{\n    sync::mpsc::Sender,\n    time::Duration,\n};\n",
            "#[cfg(test)]\nmod tests {\n    fn stuck() {\n        std::future::pending::<()>();\n    }\n}\n",
        ] {
            assert_eq!(found(passes), Vec::<String>::new(), "{passes}");
        }
    }

    #[test]
    fn only_the_crew_mints_a_workers_id() {
        let mint = "fn start() -> WorkerId {\n    WorkerId::mint(1)\n}\n".to_owned();
        let test = "#[cfg(test)]\nmod tests {\n    const W: WorkerId = WorkerId::mint(1);\n}\n";
        let sources = BTreeMap::from([
            (super::CREW.to_owned(), mint.clone()),
            ("crates/verbatim-live/src/reader/shell.rs".to_owned(), mint),
            (
                "crates/verbatim-live/src/reader/worker.rs".to_owned(),
                test.to_owned(),
            ),
        ]);
        assert_eq!(
            super::worker_mints(&sources),
            [
                "crates/verbatim-live/src/reader/shell.rs:2: only the reader's crew mints a worker's id, in crates/verbatim-reader-rules-rewrite/src/crew.rs"
            ]
        );
    }
}
