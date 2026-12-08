//! An outpost served to a test, which is its Core.

#![allow(dead_code, reason = "each test file uses its part")]

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::batch::{BatchStep, Done, Op, Point, Read, ReadText, Subject};
use verbatim_model::peer::fixtures::{request, text};
use verbatim_model::peer::window::{TellWindow, WindowFacts};
use verbatim_model::peer::{
    Ask, Assignment, Follow, FromOutpost, IdRef, OutpostAsk, ProcessRun, Time, ToAssignedOutpost,
    ToUnassignedOutpost,
};
use verbatim_model::property::{PropertyValues, RuntimeId};
use verbatim_model::request::FollowGroup;
use verbatim_model::tell::Payload;
use verbatim_model::{Pid, TextDetails, TextUnit};
use verbatim_outpost_logic_rewrite::{Input, Outpost};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Given};
use verbatim_reader_rules_rewrite::event::{About, Heard, Object};
use verbatim_reader_rules_rewrite::platform::{Platform, UnopenedElement};
use verbatim_reader_rules_rewrite::world::{Element, WorldPlatform, stepping};
use verbatim_world::{Deed, SimTime};

pub const WORLD: &str =
    include_str!("../../../verbatim-reader-rules-rewrite/tests/worlds/readers.jsonl");

/// Each effect, an answer sent by its request's number, an event by its
/// follow's, and any other as its `Debug` text.
pub fn shape(did: &[Did<FromOutpost>]) -> Vec<String> {
    let did = did.iter().map(|did| match did {
        Did::Sent(FromOutpost::Answer(answer)) => format!("sent {} final", answer.number.0),
        Did::Sent(FromOutpost::Event { follow, .. }) => format!("sent {} item", follow.0),
        did @ (Did::Started(_)
        | Did::Gave(..)
        | Did::Ended(_)
        | Did::Abandoned(_)
        | Did::Awaits(_)
        | Did::RegistersDesktop
        | Did::Registers(_)
        | Did::Unregisters(_)
        | Did::ReleasesOnRegistration(_)
        | Did::Logged(_)
        | Did::Defect(_)) => format!("{did:?}"),
    });
    did.collect()
}

/// The request a message answers, or the follow whose event it tells.
pub fn number_of(sent: &FromOutpost) -> verbatim_model::peer::RequestNumber {
    match sent {
        FromOutpost::Answer(answer) => answer.number,
        FromOutpost::Event { follow, .. } => *follow,
    }
}

/// The program every served outpost is given: the world's.
pub const PROGRAM: ProcessRun = ProcessRun {
    pid: Pid(8120),
    created: 1,
};

/// Checks that the effects beside request `number`'s answer were the job of
/// its steps alone, given to whichever worker reads.
#[track_caller]
fn its_job(number: u64, rest: &[Did<FromOutpost>]) {
    let one_job = matches!(rest, [Did::Gave(_, Given::Steps(steps))] if *steps == number);
    assert!(
        one_job,
        "effects beside request {number}'s answer: {rest:?}"
    );
}

/// More jobs than any test gives at one time.
const MOST_JOBS: usize = 1_000;

/// Reads the line at a point.
pub fn read_text(subject: Subject, at: Point) -> Op {
    Op::ReadText(BatchStep::boxed(ReadText {
        subject,
        at,
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }))
}

/// Reads the focus for a reference to it alone.
pub fn focus() -> Op {
    Op::Read(BatchStep::boxed(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: Vec::new(),
    }))
}

pub struct Served {
    pub outpost: Outpost<Element>,
    pub bench: Bench<FromOutpost>,
    pub now: u64,
}

impl Drop for Served {
    /// The test's end: every effect was taken and asserted.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let untaken = self.bench.untaken();
        assert!(
            std::thread::panicking() || untaken.is_empty(),
            "effects never taken: {untaken:?}"
        );
    }
}

impl Served {
    pub fn new(now: u64) -> Self {
        Self::over("", now)
    }

    /// One whose world has these lines too.
    pub fn over(more: &str, now: u64) -> Self {
        let bench = Bench::new(&format!("{WORLD}{more}")).expect("the world loads");
        Self::on(bench, now)
    }

    /// One over a bench, given its program.
    pub fn on(bench: Bench<FromOutpost>, now: u64) -> Self {
        let mut served = Self {
            outpost: Outpost::default(),
            bench,
            now,
        };
        served.input(Input::Due);
        assert_eq!(shape(&served.bench.did()), ["Started(0)"]);
        let assign = ToUnassignedOutpost::Assign(Assignment { program: PROGRAM });
        let effects = served.outpost.unassigned(
            &assign,
            Time(now),
            verbatim_outpost_logic_rewrite::hold_nothing,
        );
        assert_eq!(text(&effects.expect("it takes its program")), "[]");
        served
    }

    /// Writes the outpost a message of Core's, which it takes.
    pub fn core(&mut self, message: ToAssignedOutpost) {
        let effects = stepping(|| self.outpost.assigned(message, Time(self.now)));
        self.bench
            .take(effects.expect("an assigned outpost takes it"));
    }

    pub fn input(&mut self, input: Input<Element>) {
        let effects = stepping(|| self.outpost.step(input, Time(self.now)));
        self.bench.take(effects);
    }

    /// Runs the jobs given, and has the registration thread make the
    /// registrations asked, until neither is left. One that always gives
    /// another, as a watch that never ends does, fails its test.
    pub fn work(&mut self) {
        for _ in 0..MOST_JOBS {
            if let Some((worker, outcome)) = self.bench.run(self.now) {
                self.input(Input::Completed(worker, outcome));
            } else if let Some(registered) = self.bench.register(self.now) {
                self.input(Input::Registered(registered));
            } else {
                return;
            }
        }
        panic!("still working after {MOST_JOBS} jobs");
    }

    pub fn due(&mut self) {
        self.input(Input::Due);
        self.work();
    }

    pub fn send(&mut self, number: u64, steps: Vec<Op>) {
        let batch = self.bench.batch(number, steps);
        self.core(batch);
    }

    /// Sends a batch, runs it, and takes its answer: its effects were the
    /// job of its steps and the answer.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn ask(&mut self, number: u64, steps: Vec<Op>) -> Vec<Done> {
        let (done, rest) = self.ask_and(number, steps);
        its_job(number, &rest);
        done
    }

    /// Takes the one answer to `number`, whatever its outcome: its effects
    /// were the job of its steps and the answer.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn answer(&mut self, number: u64) -> FromOutpost {
        let (mut sent, rest) = self.bench.sent_and();
        its_job(number, &rest);
        assert_eq!(sent.len(), 1, "{sent:?}");
        let answer = sent.remove(0);
        assert!(
            matches!(&answer, FromOutpost::Answer(answer) if answer.number == request(number)),
            "{answer:?}"
        );
        answer
    }

    /// Sends a batch, runs it, and takes its answer and every other effect,
    /// the job of its steps among them, for the test to assert.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn ask_and(&mut self, number: u64, steps: Vec<Op>) -> (Vec<Done>, Vec<Did<FromOutpost>>) {
        self.send(number, steps);
        self.work();
        self.bench.result_and(number)
    }

    /// Reads the focus, for a reference to it: its effects were the job of
    /// its steps and the answer.
    ///
    /// # Panics
    ///
    /// When it is not read.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn focus(&mut self, number: u64) -> IdRef {
        let (node, rest) = self.focus_and(number);
        its_job(number, &rest);
        node
    }

    /// Reads the focus, for a reference to it, and takes every other
    /// effect, for the test to assert.
    ///
    /// # Panics
    ///
    /// When it is not read.
    #[must_use = "a test asserts every effect"]
    #[track_caller]
    pub fn focus_and(&mut self, number: u64) -> (IdRef, Vec<Did<FromOutpost>>) {
        let (mut done, rest) = self.ask_and(number, vec![focus()]);
        match done.pop() {
            Some(Done::Read(read)) if done.is_empty() => (read.node, rest),
            read => panic!("{read:?} after {done:?}"),
        }
    }

    /// Asks `ask` as request `number`.
    pub fn ask_for(&mut self, number: u64, ask: OutpostAsk) {
        self.core(ToAssignedOutpost::Ask(Ask {
            number: request(number),
            deadline: None,
            held: self.bench.held.clone(),
            ask,
        }));
    }

    /// Opens the follow `number` of `node`.
    pub fn follow(&mut self, number: u64, node: &IdRef) {
        self.follow_unworked(number, node);
        self.work();
    }

    /// Asks for the follow `number` of `node`, and runs no job.
    pub fn follow_unworked(&mut self, number: u64, node: &IdRef) {
        let follow = Follow::of(node, FollowGroup::Base);
        self.ask_for(number, OutpostAsk::Follow(follow));
    }

    /// An event of a follow, on the element focused in the world.
    pub fn heard(&mut self, follow: u64, kind: EventKind) {
        let mut platform = self.bench.platform(self.now);
        let element = platform.focused(&[]).expect("a focus");
        self.heard_of(follow, kind, element, None);
    }

    /// An event of a follow on `element`, whose window may be hung.
    pub fn heard_of(
        &mut self,
        follow: u64,
        kind: EventKind,
        element: Element,
        hung: Option<Box<WindowFacts>>,
    ) {
        let mut platform = self.bench.platform(self.now);
        let runtime_id = platform.runtime_id(&element).expect("an id");
        let program = platform.program(Pid(8120));
        self.input(Input::Heard(
            request(follow),
            TellWindow::NoWindow,
            Heard {
                about: About {
                    kind,
                    process: Pid(8120),
                    program,
                    at: Time(self.now),
                    hung,
                    cached: PropertyValues::default(),
                    payload: Payload::None,
                },
                object: Object::Uia {
                    element: UnopenedElement::of::<WorldPlatform>(element),
                    runtime_id: RuntimeId(runtime_id.0),
                },
            },
        ));
    }

    /// Passes the world's recorded Down Arrow to the application.
    pub fn pass_down(&mut self) {
        for released in [false, true] {
            let deed = Deed::Pass {
                vk: 40,
                extended: true,
                released,
            };
            let done = self.bench.server.borrow_mut().did(SimTime(self.now), deed);
            done.expect("the recording has the key");
        }
    }
}
