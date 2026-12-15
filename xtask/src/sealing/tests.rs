//! Each rule, failing on the line that breaks it.

use super::*;

const ROOT: &str = "pub struct Core {\n    pub(crate) focus: Focus,\n    now: Time,\n}\n";
pub(super) const FOCUS: &str = "pub struct Focus {\n    stage: Stage,\n    not_send: NotSend,\n}\nenum Stage {\n    Waiting(u8),\n}\n";

pub(super) fn found(focus: &str) -> Vec<String> {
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
