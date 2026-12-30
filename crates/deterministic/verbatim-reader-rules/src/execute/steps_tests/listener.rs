//! What the focus listener's steps do at a window that they hold no object of: it is
//! read through UI Automation, and its element comes only from a new connection to its
//! application, which the listener never makes (`crate::platform::Connecting`).

use super::super::calls_tests::{DESKTOP, NOTEPAD, REUSER, facts, notepad};
use super::windows::path_from;
use super::{FORM, focus_subject, up_from};
use crate::arena::{Lent, Names};
use crate::crew::WorkerId;
use crate::platform::{Ancestor, CallError, Condition, UnopenedElement};
use crate::run::Run;
use crate::scripted::{Apis, MayBlock, Script, el, rules::rules, scripted_listener};
use crate::worker::{Job, Outcome, Worker};
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::batch::{Batch, Done, Op, StepOutcome, StepRefusal, Subject, Verdict};
use verbatim_protocol::peer::fixtures::{self, head};
use verbatim_protocol::peer::walk::{Relation, StepMove, WalkStop};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    AppFailure, AppName, CoreRef, Failure, FromListener, Id, Keeper, NodeRef, NodeWindow,
    ProcessKey, ProcessRun, Program, ProgramOf, ReaderRef, ServedBy, UiaNode,
};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::object::ObjectId;

/// The window of the element the listener holds.
const INNER: WindowHandle = WindowHandle::of::<35>();

/// Window `handle`, of Notepad, whose program the listener has read.
pub(super) fn of_notepad(handle: u64) -> NodeWindow {
    let program = notepad().expect("a program");
    NodeWindow {
        process: ServedBy::Process(program.key),
        program: ProgramOf::Owner(program),
        ..fixtures::window(handle)
    }
}

/// The element `name` in `window`, held by the listener since its event: what a run is
/// lent for it, and the subject that names it.
pub(super) fn held(name: &'static str, window: NodeWindow) -> (Names<ObjectId>, Subject<NodeRef>) {
    let id = Id::mint(Keeper::Root, 1);
    let element = UnopenedElement::of::<Apis>(el(name));
    let names = Names::from([(id, Lent::new(element, window.clone()))]);
    let subject = Subject::from(&ReaderRef::<UiaNode>::sent(id, Some(window)));
    (names, subject)
}

/// What the listener answers a batch of `step`, made of the element it holds, in
/// [`INNER`], a window inside [`FORM`], which is read through UI Automation.
fn answered(
    step: impl FnOnce(Subject<NodeRef>) -> Op,
    world: impl FnOnce(&mut Script),
) -> Vec<StepOutcome> {
    let mut worker = Worker::new(WorkerId::mint(1), scripted_listener(), MayBlock);
    let window = NodeWindow {
        top_level: FORM.0,
        ..of_notepad(35)
    };
    let (names, start) = held("item", window);
    world(worker.platform.world());
    let verdict = Verdict {
        window: FORM.0,
        backend: Backend::Uia,
    };
    let batch = Batch::new(vec![step(start)], vec![verdict]).expect("a batch");
    let run = Run::reading_owners(head(1), batch, rules());
    let Outcome::Ran(run) = worker.run(Job::<_, FromListener>::Steps(run), names) else {
        panic!("the steps ran");
    };
    assert!(worker.platform.world().done(), "{:?}", worker.platform);
    run.finish()
}

/// Scripts an element that has gone, whose application gives it no parent, so that a
/// step up from it goes on by window to [`FORM`].
fn gone(script: &mut Script) {
    let cache = crate::values::cache_for(&super::ReadSet::of(&[]).of_uia());
    let none = Ok::<_, CallError>(None);
    script.walk(el("item"), TreeStep::Parent, &Condition::Raw, &cache, none);
    script.ancestor(INNER, Ancestor::Parent, Some(FORM.0));
    script.desktop(Some(DESKTOP));
    script.hung(FORM.0, false);
    script.window(FORM.0, facts("Fruit", NOTEPAD));
    script.ancestor(FORM.0, Ancestor::Root, Some(FORM.0));
}

/// The walk up from an element that has gone ends at the window above and names it,
/// for the program's outpost to go on from; where another program serves that window,
/// at the program's edge.
#[test]
fn a_walk_up_from_an_element_gone_names_the_window_above() {
    let other = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: REUSER,
            created: 1,
        }),
        name: AppName::of("other"),
    };
    let ends = [
        (NOTEPAD, ReaderCrossingWalkEnd::Uia(FORM.0)),
        (REUSER, ReaderCrossingWalkEnd::ProcessBoundary),
    ];
    for (server, end) in ends {
        let outcomes = answered(
            |start| up_from(start, WalkStop::default(), &[]),
            |script| {
                gone(script);
                script.window(FORM.0, facts("Fruit", server));
                if server == REUSER {
                    script.program(REUSER, Some(other.clone()));
                }
            },
        );
        let [StepOutcome::Done(Done::Ancestors(walked))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert_eq!((walked.nodes.len(), walked.end), (0, end));
    }
}

/// A path through that window fails: an object stands there, so the relation is not
/// answered as one that gives none.
#[test]
fn a_path_to_the_window_above_an_element_gone_fails() {
    let outcomes = answered(
        |start| path_from(start, &[Relation::Move(StepMove::Parent)]),
        gone,
    );
    let [StepOutcome::Failed(why)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(*why, Failure::Call(AppFailure::Unreadable));
}

/// A step on a window's own element, or on the focused one, is refused.
#[test]
fn a_step_that_needs_a_connection_is_refused() {
    let window = Subject::<CoreRef<UiaNode>>::window(FORM.0);
    let focus = focus_subject();
    for subject in [window.into(), focus] {
        let outcomes = answered(|_| up_from(subject, WalkStop::default(), &[]), |_| {});
        let [StepOutcome::Refused(why)] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        assert_eq!(*why, StepRefusal::Unsupported);
    }
}
