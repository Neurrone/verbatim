//! Each rule, failing on the line that breaks it.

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

/// Each rule fails on the line that breaks it, in each folder outside the
/// machinery and in the file that declares it, and in the machinery but for
/// what a row says it may do.
#[test]
fn each_rule_fails_on_the_line_that_breaks_it() {
    for (from, to, line, says, machinery_may) in [
        (
            "    stage",
            "    pub stage",
            2,
            "`Focus.stage` is open",
            false,
        ),
        (
            "    stage",
            "    pub(super) stage",
            2,
            "`Focus.stage` is open",
            true,
        ),
        (
            "enum Stage",
            "pub struct Key(pub u8);\nenum Stage",
            5,
            "`Key.0` is open",
            false,
        ),
        (
            "enum Stage",
            "const ID: Id = Id::mint(1);\nenum Stage",
            5,
            "Core mints",
            false,
        ),
        (
            "enum Stage",
            "type Last = Option<RuntimeId>;\nenum Stage",
            5,
            "compare objects with `Identity::is`",
            true,
        ),
        (
            "enum Stage",
            "fn of(told: &Told) {\n    told.runtime_id;\n}\nenum Stage",
            6,
            "compare objects with `Identity::is`",
            true,
        ),
        (
            "enum Stage",
            "fn of(one: &NodeRef, other: &NodeRef) {\n    one.id() == other.id();\n}\nenum Stage",
            6,
            "compare objects with `Identity::is`",
            true,
        ),
        (
            "enum Stage",
            "fn of(token: &CoreRef<Token>) -> Subject<CoreRef<UiaNode>> {\n    Subject::token(token, SubjectSeal::fixture())\n}\nenum Stage",
            6,
            "name the focus through `NodePlan::about`",
            true,
        ),
        (
            "enum Stage",
            "fn of(cx: &mut Cx, node: &NodeRef) {\n    cx.watch(node, FollowGroup::Base, told);\n}\nenum Stage",
            6,
            "only Core watches",
            true,
        ),
        (
            "enum Stage",
            "fn of(core: &mut Core, window: NodeWindow) {\n    core.commit_focus_fixture(None, window);\n}\nenum Stage",
            6,
            "only Core commits the focus",
            true,
        ),
        (
            "enum Stage",
            "fn of(cx: &mut Cx) {
    let _ = cx.run_pending(&Pressed::fixture());
}
enum Stage",
            6,
            "only the machinery binds a press",
            true,
        ),
        (
            "enum Stage",
            "fn of(node: Option<&NodeRef>) -> Option<Id> {\n    node.map(NodeRef::id)\n}\nenum Stage",
            6,
            "compare objects with `Identity::is`",
            true,
        ),
        (
            "enum Stage",
            "fn of(ids: MsaaIds) -> Identity {\n    Identity::object(ids)\n}\nenum Stage",
            6,
            "an event's object tells its own identity",
            true,
        ),
        (
            "enum Stage",
            "fn of(ids: Option<MsaaIds>) -> Option<Identity> {\n    ids.map(Identity::object)\n}\nenum Stage",
            6,
            "an event's object tells its own identity",
            true,
        ),
    ] {
        let focus = FOCUS.replacen(from, to, 1);
        for (path, may) in [
            ("features.rs", false),
            ("features/focus.rs", false),
            ("control_behaviours.rs", false),
            ("control_behaviours/iaccessible/focus.rs", false),
            ("machinery/focus.rs", machinery_may),
        ] {
            let file = format!("crates/core/src/{path}");
            let found = found_in(&file, &focus);
            assert_eq!(found.len(), usize::from(!may), "{path}: {found:#?}");
            let says = format!("{file}:{line}: {says}");
            assert!(
                found.iter().all(|found| found.starts_with(&says)),
                "{found:#?}"
            );
        }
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
}

#[test]
fn a_name_like_a_references_passes() {
    let found = found(&FOCUS.replace(
        "enum Stage",
        "fn of(speech: &Speech) {
    speech.ids();
    Speech::idle(1);
    Speech::id_of(1);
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
    let feature = "crates/deterministic/verbatim-core/src/features/probe.rs";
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
        ("crates/verbatim-reader-shell/src/shell.rs".to_owned(), mint),
        (
            "crates/verbatim-reader-shell/src/worker.rs".to_owned(),
            test.to_owned(),
        ),
    ]);
    assert_eq!(
        super::worker_mints(&sources),
        [
            "crates/verbatim-reader-shell/src/shell.rs:2: only the reader's crew mints a worker's id, in crates/deterministic/verbatim-reader-process/src/crew.rs"
        ]
    );
}

/// A given struct's fields are open in its own file alone, and no record, a
/// struct or an enum's variant, keeps one.
#[test]
fn a_given_struct_is_open_in_its_file_alone_and_kept_by_nothing() {
    let (file, name) = GIVEN[0];
    let given = format!("{FOCUS}pub struct {name} {{\n    pub now: Time,\n}}\n");
    assert_eq!(found_in(file, &given), Vec::<String>::new());

    let elsewhere = found(&given);
    let open = format!("`{name}.now` is open");
    assert!(
        matches!(elsewhere.as_slice(), [one] if one.contains(&open)),
        "{elsewhere:?}"
    );

    for kept in [
        format!("struct Kept {{\n    start: Option<{name}>,\n}}\n"),
        format!("enum Kept {{\n    Started({name}),\n}}\n"),
    ] {
        let kept = found(&format!("{FOCUS}{kept}"));
        let keeps = format!("keeps a `{name}`");
        assert!(
            matches!(kept.as_slice(), [one] if one.contains(&keeps)),
            "{kept:?}"
        );
    }
}

/// Each shell names its own list of the door they share: neither the other's, nor the
/// door renamed, whole or by a list of several modules, which would hide it.
#[test]
fn a_shell_names_only_its_own_list_of_the_shared_door() {
    let lines = [
        "use verbatim_core_live::speech::{Poster, pipe};",
        "use verbatim_core_live::launch::launch_reader;",
        "use verbatim_core_live::speech_of::x;",
        "use verbatim_core_live as door;",
        "use verbatim_core_live::{held, speech};",
    ];
    let sources = BTreeMap::from([("a.rs".to_owned(), lines.join("\n"))]);
    let at = |lines: &[u32]| -> Vec<String> {
        let says = "names more of verbatim_core_live than its crate's own list";
        let lines = lines.iter();
        lines.map(|line| format!("a.rs:{line}: {says}")).collect()
    };
    assert_eq!(other_list(&sources, true), at(&[2, 3, 4, 5]));
    assert_eq!(other_list(&sources, false), at(&[1, 4, 5]));
}
