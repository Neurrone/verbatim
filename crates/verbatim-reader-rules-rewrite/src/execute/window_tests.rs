//! A window subject read through MSAA, whose client object is fetched only
//! by a step that needs it, and a read of a node gone, over the readers'
//! world (`tests/worlds/readers.jsonl`, written by hand, not recorded) with
//! a platform that makes the faults no recording holds: the fetch refused
//! or gone, the window's handle given to another window, and a node's calls
//! failing as a node gone fails them.
#![cfg(feature = "world")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use verbatim_model::event_kind::{EVENT_KINDS, Source as KindSource};
use verbatim_model::peer::batch::{
    Ancestors, Batch, BatchStep, Candidates, Done, IsOneOf, Known, Missing, Op, Read, Redirect,
    Related, Relation, Sealed, StepOutcome, StepPlace, Subject, WalkEnd, WindowOf,
};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::{FromOutpost, IdRef, Node as NodeKind, Program, Time};
use verbatim_model::property::{MsaaRead, PROPERTIES, PropertyId, PropertyValue, RuntimeId};
use verbatim_model::request::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{Backend, Pid, WindowHandle};
use verbatim_world::{Range, Server, SimTime, World};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::event::{NotHeard, uia_cache, uia_heard};
use crate::platform::{
    Access, Ancestor, Call, CallError, Condition, End, Field, Platform, RangeUnit, TextLength,
    ThreadWindows, Value, Walk, WindowFacts,
};
use crate::run::Run;
use crate::worker::{Job, Outcome, Worker};
use crate::world::{Element, Object, WorldPlatform};

const READERS: &str = include_str!("../../tests/worlds/readers.jsonl");

/// A `SysTreeView32` window whose client object, "Folders", has the items
/// "Fruit" (child 5) and "Veg" (child 6).
const TREE: WindowHandle = WindowHandle(33);

const CLIENT: MsaaIds = MsaaIds {
    window: TREE,
    object: -4,
    child: 0,
};

/// What the test makes go wrong, shared with the worker's platform.
#[derive(Default)]
struct Faults {
    /// The error a fetch of the tree's client object meets.
    fetch: Cell<Option<CallError>>,
    /// Whether the tree's handle now names a window of another process.
    reused: Cell<bool>,
    /// The fetches of the tree's client object made.
    fetches: Cell<u32>,
    /// Whether every node read is gone: an element's cache cannot be
    /// filled, and an MSAA object's calls fail.
    gone: Cell<bool>,
    /// The error each call into the application about an element meets,
    /// beyond the reads of its cache: a live property, an element list, a
    /// walk and a text's ranges.
    calls: Cell<Option<CallError>>,
    /// The reads of a process's program made.
    program_reads: Cell<u32>,
}

impl Faults {
    /// Fails a call into the application about an element, when the test
    /// says so.
    fn call(&self) -> Call<()> {
        self.calls.get().map_or(Ok(()), Err)
    }
}

/// The world's platform with [`Faults`].
struct Faulty {
    world: WorldPlatform,
    faults: Rc<Faults>,
}

struct Reader {
    worker: Worker<Faulty>,
    faults: Rc<Faults>,
    asked: u64,
}

impl Reader {
    fn new() -> Self {
        let world = World::load(READERS).expect("the recording loads");
        let mut world = WorldPlatform::new(Rc::new(RefCell::new(Server::new(world))));
        world.now = SimTime(0);
        let faults = Rc::new(Faults::default());
        let platform = Faulty {
            world,
            faults: Rc::clone(&faults),
        };
        Self {
            worker: Worker::new(WorkerId::mint(1), platform, crate::world::WorldMayBlock),
            faults,
            asked: 0,
        }
    }

    fn ask(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        self.asked += 1;
        let batch = Batch::new(steps).expect("a well-formed batch");
        let run = Run::new(request(self.asked), None, batch);
        let job = Job::<_, FromOutpost>::Steps(run);
        let Outcome::Ran(run) = self.worker.run(job, Names::new()) else {
            panic!("the steps ran");
        };
        run.finish()
    }

    /// Keeps the tree's window, read with no property, and gives its name.
    fn keep_tree(&mut self) -> IdRef<NodeKind> {
        let outcomes = self.ask(vec![read(tree(), Vec::new())]);
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        read.node.clone()
    }
}

/// The tree's window read through MSAA.
const fn tree() -> Subject {
    Subject::Window {
        which: WindowOf::Handle(TREE),
        backend: Backend::Msaa,
        visible: false,
    }
}

const fn item(child: i32) -> Subject {
    Subject::Msaa {
        ids: MsaaIds {
            window: TREE,
            object: -4,
            child,
        },
        redirect: Redirect::No,
    }
}

fn read(subject: Subject, set: Vec<PropertyId>) -> Op {
    Op::Read(BatchStep::boxed(Read { subject, set }))
}

fn is_one_of(subject: Subject, known: IdRef<NodeKind>) -> Op {
    Op::IsOneOf(BatchStep::boxed(IsOneOf {
        subject,
        candidates: Candidates::Equal(known, Vec::new()),
    }))
}

/// A walk up from "Fruit" until the kept node.
fn up_to(known: IdRef<NodeKind>) -> Op {
    Op::Ancestors(BatchStep::boxed(Ancestors {
        subject: item(5),
        set: Vec::new(),
        until: vec![Known::Node(known)],
        depth: 8,
        include_subject: false,
        verdicts: Vec::new(),
    }))
}

fn first_child(subject: Subject) -> Op {
    Op::Related(BatchStep::boxed(Related {
        subject,
        relation: Relation::FirstChild,
        set: Vec::new(),
    }))
}

fn walk_end(outcomes: &[StepOutcome]) -> &WalkEnd {
    let [StepOutcome::Done(Done::Ancestors(above))] = outcomes else {
        panic!("{outcomes:?}");
    };
    &above.end
}

/// An answer reads each process it names at most once, however many of its
/// windows it places (`docs/design/protocol.md`, change 19): here reads of
/// "Fruit" and of the tree's window, and a walk to the top, every window of
/// which is Notepad's.
#[test]
fn an_answer_reads_each_process_once() {
    let mut reader = Reader::new();
    let walk = Op::Ancestors(BatchStep::boxed(Ancestors {
        subject: item(5),
        set: Vec::new(),
        until: Vec::new(),
        depth: 8,
        include_subject: false,
        verdicts: Vec::new(),
    }));
    let outcomes = reader.ask(vec![
        read(item(5), Vec::new()),
        read(tree(), Vec::new()),
        walk,
    ]);
    let mut processes = std::collections::BTreeSet::new();
    for outcome in &outcomes {
        let StepOutcome::Done(done) = outcome else {
            panic!("{outcomes:?}");
        };
        let windows: Vec<_> = match done {
            Done::Read(read) => vec![read.window.clone()],
            Done::Ancestors(above) => above.ancestors.iter().map(|it| it.window.clone()).collect(),
            other @ (Done::Test(_)
            | Done::Related(_)
            | Done::Descendants(_)
            | Done::IsOneOf(_)
            | Done::Activate(_)
            | Done::TakeFocus(())
            | Done::Caret(_)
            | Done::ReadText(_)
            | Done::ReadRange(_)
            | Done::CompareSelection(_)
            | Done::Select(_)
            | Done::Locate(_)
            | Done::MoveBySentence(_)
            | Done::WaitForCaret(_)
            | Done::Visible(_)
            | Done::Move(_)
            | Done::FindText(_)
            | Done::ReadColours(_)
            | Done::ComparePoints(_)) => panic!("{other:?}"),
        };
        for window in windows {
            processes.extend(
                window
                    .process
                    .key()
                    .map(verbatim_model::peer::ProcessKey::pid),
            );
        }
    }
    assert_eq!(processes.len(), 1, "{processes:?}");
    assert_eq!(reader.faults.program_reads.get(), 1);
}

/// A read of any one property of a node that has gone is not there:
/// through UI Automation the read's one call, which fills the element's
/// cache, fails whatever property it names, and through MSAA each read
/// that calls the object fails (`MsaaRead::calls_the_object`). This is the
/// mapping of a node gone to the step's outcome that each read cell of the
/// real-API matrix would repeat, which the matrix leaves to `step_read`'s
/// `gone` (`verbatim_model::matrix::Row::gone_is_step_reads`).
#[test]
fn a_read_of_any_one_property_of_a_node_gone_is_not_there() {
    let mut reader = Reader::new();
    let kept = reader.ask(vec![
        read(Subject::Focus(Sealed::fixture()), Vec::new()),
        read(item(5), Vec::new()),
    ]);
    let [
        StepOutcome::Done(Done::Read(document)),
        StepOutcome::Done(Done::Read(fruit)),
    ] = kept.as_slice()
    else {
        panic!("{kept:?}");
    };
    let (document, fruit) = (document.node.clone(), fruit.node.clone());
    reader.faults.gone.set(true);
    let mut read_one = |node: &IdRef<NodeKind>, id| {
        let outcomes = reader.ask(vec![read(Subject::from(node), vec![id])]);
        matches!(
            outcomes.as_slice(),
            [StepOutcome::NotThere(Missing::Object)]
        )
    };
    let mut asked = 0;
    for entry in PROPERTIES {
        if entry.uia.is_some() {
            assert!(read_one(&document, entry.id), "{:?}", entry.id);
            asked += 1;
        }
        if entry.msaa.is_some_and(MsaaRead::calls_the_object) {
            assert!(read_one(&fruit, entry.id), "{:?}", entry.id);
            asked += 1;
        }
    }
    assert!(asked > 0);
}

/// An empty read keeps the window's object unfetched; a later step that
/// compares it fetches it once.
#[test]
fn a_kept_window_is_fetched_only_by_a_step_that_needs_its_object() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    assert_eq!(reader.faults.fetches.get(), 0);
    let outcomes = reader.ask(vec![is_one_of(item(5), tree.clone())]);
    assert!(matches!(
        outcomes.as_slice(),
        [StepOutcome::Done(Done::IsOneOf(None))]
    ));
    assert_eq!(reader.faults.fetches.get(), 1);
    // A walk compares each node it visits with the object fetched once.
    let outcomes = reader.ask(vec![up_to(tree)]);
    assert_eq!(walk_end(&outcomes), &WalkEnd::Met(0));
    assert_eq!(reader.faults.fetches.get(), 2);
}

/// A walk that meets an earlier stop before it compares the kept window
/// fetches no object for the window.
#[test]
fn a_walk_that_ends_before_comparing_a_kept_window_fetches_none() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    let outcomes = reader.ask(vec![read(item(0), Vec::new())]);
    let [StepOutcome::Done(Done::Read(client))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let client = client.node.clone();
    let before = reader.faults.fetches.get();
    let walk = Ancestors {
        subject: item(5),
        set: Vec::new(),
        until: vec![Known::Node(client), Known::Node(tree)],
        depth: 8,
        include_subject: false,
        verdicts: Vec::new(),
    };
    let outcomes = reader.ask(vec![Op::Ancestors(BatchStep::boxed(walk))]);
    assert_eq!(walk_end(&outcomes), &WalkEnd::Met(0));
    assert_eq!(reader.faults.fetches.get(), before);
}

/// Core's provider ask, with the identity every node read carries, fetches
/// no object: the window's object is addressed by the ids it is named at,
/// the address its fetched object answers.
#[test]
fn a_windows_provider_and_identity_are_read_with_no_object() {
    let mut reader = Reader::new();
    let set = vec![
        PropertyId::UiaProvider,
        PropertyId::RuntimeId,
        PropertyId::MsaaAddress,
    ];
    let address = |outcomes: &[StepOutcome]| {
        let [StepOutcome::Done(Done::Read(read))] = outcomes else {
            panic!("{outcomes:?}");
        };
        let answer = read.values.answer(PropertyId::MsaaAddress);
        answer.expect("the address is answered").value.clone()
    };
    let unfetched = address(&reader.ask(vec![read(tree(), set)]));
    assert_eq!(reader.faults.fetches.get(), 0);
    let set = vec![PropertyId::Name, PropertyId::MsaaAddress];
    let fetched = address(&reader.ask(vec![read(tree(), set)]));
    assert_eq!(reader.faults.fetches.get(), 1);
    let held = HeldIds {
        event: Some(CLIENT),
        held_child: 0,
    };
    assert_eq!(unfetched, Some(PropertyValue::MsaaAddress(held)));
    assert_eq!(fetched, unfetched);
}

/// A kept window is not the subject, and a walk up from it meets nothing
/// to the top, when Windows gave its handle to another window, though the
/// client object at its handle compares equal, or when its object has gone.
#[test]
fn a_kept_window_reused_or_gone_is_not_the_subject_and_meets_no_walk() {
    for (reused, fetch, of) in [(true, None, 0), (false, Some(CallError::Gone), 5)] {
        let mut reader = Reader::new();
        let tree = reader.keep_tree();
        reader.faults.reused.set(reused);
        reader.faults.fetch.set(fetch);
        let outcomes = reader.ask(vec![is_one_of(item(of), tree.clone())]);
        assert_eq!(
            format!("{outcomes:?}"),
            format!("{:?}", [StepOutcome::Done(Done::IsOneOf(None))]),
            "{reused}"
        );
        let outcomes = reader.ask(vec![up_to(tree)]);
        assert_eq!(walk_end(&outcomes), &WalkEnd::Top, "{reused}");
    }
}

/// A fetch of a kept window's object that was refused or failed compared
/// nothing, so it fails the step rather than answering "not that one".
#[test]
fn a_kept_windows_object_not_fetched_fails_the_step() {
    for error in [CallError::Refused, CallError::Failed] {
        let mut reader = Reader::new();
        let tree = reader.keep_tree();
        reader.faults.fetch.set(Some(error));
        let outcomes = reader.ask(vec![is_one_of(item(5), tree.clone())]);
        assert!(
            matches!(outcomes.as_slice(), [StepOutcome::Failed]),
            "{error:?}: {outcomes:?}"
        );
        let outcomes = reader.ask(vec![up_to(tree)]);
        assert!(
            matches!(outcomes.as_slice(), [StepOutcome::Failed]),
            "{error:?}: {outcomes:?}"
        );
    }
}

/// A kept window named again whose handle now names another window is gone
/// by its id, as a kept MSAA object's is, with no fetch.
#[test]
fn a_kept_window_named_after_its_handle_was_reused_is_gone() {
    let mut reader = Reader::new();
    let tree = reader.keep_tree();
    reader.faults.reused.set(true);
    let outcomes = reader.ask(vec![read(Subject::Node(tree), Vec::new())]);
    assert!(
        matches!(outcomes.as_slice(), [StepOutcome::NotThere(Missing::Id)]),
        "{outcomes:?}"
    );
    assert_eq!(reader.faults.fetches.get(), 0);
}

/// A step on a window kept in its own batch fetches the object, and the
/// fetch's error is the step's.
#[test]
fn a_fetch_for_a_step_on_a_kept_window_answers_its_error() {
    let cases = [
        (CallError::Gone, "NotThere(Object)"),
        (CallError::Refused, "Failed"),
        (CallError::Failed, "Failed"),
    ];
    for (error, answer) in cases {
        let mut reader = Reader::new();
        reader.faults.fetch.set(Some(error));
        let steps = vec![
            read(tree(), Vec::new()),
            first_child(Subject::Result(StepPlace(0))),
        ];
        let outcomes = reader.ask(steps);
        let [StepOutcome::Done(Done::Read(_)), child] = outcomes.as_slice() else {
            panic!("{error:?}: {outcomes:?}");
        };
        assert_eq!(format!("{child:?}"), answer, "{error:?}");
    }
}

/// Every UI Automation event kind's sender is read from its cache alone,
/// with no call into the application, so its read is never gone nor
/// refused: with every call failing, each kind's event is still heard.
#[test]
fn no_event_kind_reads_its_sender_by_a_call() {
    let uia = EVENT_KINDS
        .iter()
        .filter(|entry| matches!(entry.source, KindSource::Uia(_)));
    for kind in uia.map(|entry| entry.kind) {
        for error in [CallError::Gone, CallError::Refused] {
            let mut reader = Reader::new();
            let platform = &mut reader.worker.platform;
            let cache = uia_cache(kind, None);
            let sender = platform.focused(&cache).expect("the world has a focus");
            reader.faults.calls.set(Some(error));
            let heard = uia_heard(platform, kind, (sender, None), None);
            assert_eq!(heard.err(), None::<NotHeard>, "{kind:?} with {error:?}");
        }
    }
}

impl Platform for Faulty {
    type Element = Element;
    type Range = Range;
    type Object = Object;
    type MayBlock = crate::world::WorldMayBlock;

    fn stray(element: Element) {
        WorldPlatform::stray(element);
    }

    fn now(&mut self) -> Time {
        self.world.now()
    }
    fn focused(&mut self, cache: &[i32]) -> Call<Element> {
        self.world.focused(cache)
    }
    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Element> {
        self.world.window_element(window, cache)
    }
    fn refresh(&mut self, element: &Element, cache: &[i32]) -> Call<Element> {
        if self.faults.gone.get() {
            return Err(CallError::Gone);
        }
        self.world.refresh(element, cache)
    }
    fn cached(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        self.world.cached(element, property, access)
    }
    fn current(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        self.faults.call()?;
        self.world.current(element, property, access)
    }
    fn elements(&mut self, element: &Element, property: i32) -> Call<Vec<Element>> {
        self.faults.call()?;
        self.world.elements(element, property)
    }
    fn runtime_id(&mut self, element: &Element) -> Call<RuntimeId> {
        self.world.runtime_id(element)
    }
    fn same(&mut self, one: &Element, other: &Element) -> Call<bool> {
        self.world.same(one, other)
    }
    fn walk(
        &mut self,
        from: &Element,
        to: Walk,
        view: &Condition,
        cache: &[i32],
    ) -> Call<Option<Element>> {
        self.faults.call()?;
        self.world.walk(from, to, view, cache)
    }
    fn document(&mut self, element: &Element) -> Call<Range> {
        self.faults.call()?;
        self.world.document(element)
    }
    fn selection(&mut self, element: &Element) -> Call<Vec<Range>> {
        self.faults.call()?;
        self.world.selection(element)
    }
    fn visible(&mut self, element: &Element) -> Call<Vec<Range>> {
        self.faults.call()?;
        self.world.visible(element)
    }
    fn text(&mut self, range: &Range, length: TextLength) -> Call<Vec<u16>> {
        self.world.text(range, length)
    }
    fn compare(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<i64> {
        self.world.compare(range, end, other, other_end)
    }
    fn expand(&mut self, range: &Range, unit: RangeUnit) -> Call<Range> {
        self.world.expand(range, unit)
    }
    fn move_by(&mut self, range: &Range, unit: RangeUnit, count: i32) -> Call<(Range, i32)> {
        self.world.move_by(range, unit, count)
    }
    fn extend(&mut self, range: &Range, characters: i32) -> Call<Range> {
        self.world.extend(range, characters)
    }
    fn set_end(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<Range> {
        self.world.set_end(range, end, other, other_end)
    }
    fn attribute(&mut self, range: &Range, attribute: i32) -> Call<Value> {
        self.world.attribute(range, attribute)
    }
    fn locale(&mut self, id: i32) -> Option<String> {
        self.world.locale(id)
    }
    fn select(&mut self, range: &Range) -> Call<()> {
        self.world.select(range)
    }
    fn set_focus(&mut self, element: &Element) -> Call<()> {
        self.world.set_focus(element)
    }
    fn take_focus(&mut self, object: &Object) -> Call<()> {
        self.world.take_focus(object)
    }
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        let mut facts = self.world.window(window)?;
        if window == TREE && self.faults.reused.get() {
            let Pid(was) = facts.process.expect("a recorded window has a process");
            facts.process = Some(Pid(was + 1));
            facts.program = facts.process;
        }
        Some(facts)
    }
    fn program(&mut self, process: Pid) -> Option<Program> {
        self.faults
            .program_reads
            .set(self.faults.program_reads.get() + 1);
        self.world.program(process)
    }
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        self.world.ancestor(window, which)
    }
    fn desktop(&mut self) -> Option<WindowHandle> {
        self.world.desktop()
    }
    fn foreground(&mut self) -> Option<WindowHandle> {
        self.world.foreground()
    }
    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        self.world.foreground_thread()
    }
    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        self.world.provider(window)
    }
    fn hung(&mut self, window: WindowHandle) -> bool {
        self.world.hung(window)
    }
    fn message(&mut self, window: WindowHandle, message: u32, w: u64, l: i64) -> Call<i64> {
        self.world.message(window, message, w, l)
    }
    fn object(&mut self, ids: MsaaIds) -> Call<Object> {
        if ids == CLIENT {
            self.faults.fetches.set(self.faults.fetches.get() + 1);
            if let Some(error) = self.faults.fetch.get() {
                return Err(error);
            }
        }
        self.world.object(ids)
    }
    fn object_window(&mut self, object: &Object) -> Call<WindowHandle> {
        self.world.object_window(object)
    }
    fn object_ids(&mut self, object: &Object) -> HeldIds {
        self.world.object_ids(object)
    }
    fn object_identity(&mut self, object: &Object) -> Option<Vec<u8>> {
        self.world.object_identity(object)
    }
    fn object_address(&mut self, object: &Object) -> Option<MsaaIds> {
        self.world.object_address(object)
    }
    fn same_object(&mut self, one: &Object, other: &Object) -> bool {
        self.world.same_object(one, other)
    }
    fn field(&mut self, object: &Object, field: Field) -> Call<Value> {
        if self.faults.gone.get() {
            return Err(CallError::Gone);
        }
        self.world.field(object, field)
    }
    fn object_parent(&mut self, object: &Object) -> Call<Option<Object>> {
        self.world.object_parent(object)
    }
    fn object_children(&mut self, object: &Object) -> Call<Vec<Object>> {
        self.world.object_children(object)
    }
    fn object_focus(&mut self, object: &Object) -> Call<Option<Object>> {
        self.world.object_focus(object)
    }
    fn object_child(&mut self, object: &Object, child: i32) -> Object {
        self.world.object_child(object, child)
    }
}
