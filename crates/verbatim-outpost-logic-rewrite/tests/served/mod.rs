//! An outpost served to a test, which is its Core.

#![allow(dead_code, reason = "each test file uses its part")]

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Sealed;
use verbatim_model::peer::batch::{
    BatchStep, Done, Follow, Followed, Op, Point, Read, ReadText, Subject,
};
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::{IdRef, Part, Time};
use verbatim_model::property::{PropertyValues, RuntimeId};
use verbatim_model::request::FollowGroup;
use verbatim_model::tell::{AcceptanceFacts, Payload, TellWindow};
use verbatim_model::{Pid, TextDetails, TextUnit};
use verbatim_outpost_logic_rewrite::{Input, Outpost};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, step};
use verbatim_reader_rules_rewrite::event::{About, Heard, Object};
use verbatim_reader_rules_rewrite::platform::{Platform, Transit};
use verbatim_reader_rules_rewrite::world::{Element, stepping};
use verbatim_world::{Deed, SimTime};

pub const WORLD: &str =
    include_str!("../../../verbatim-reader-rules-rewrite/tests/worlds/readers.jsonl");

/// Each effect, an answer sent by its request's number and whether it is an
/// item or the request's ending, and any other as its `Debug` text.
pub fn shape(did: &[Did]) -> Vec<String> {
    let did = did.iter().map(|did| match did {
        Did::Sent(answer) => {
            let part = match answer.part {
                Part::Item { .. } => "item",
                Part::Final(_) => "final",
            };
            format!("sent {} {part}", answer.number.0)
        }
        did => format!("{did:?}"),
    });
    did.collect()
}

/// More jobs than any test gives at one time.
const MOST_JOBS: usize = 1_000;

/// Reads the line at a point.
pub fn read_text(subject: Subject, at: Point) -> Op {
    Op::ReadText(Box::new(ReadText {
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
    Op::Read(Box::new(Read {
        subject: Subject::Focus(Sealed::fixture()),
        set: Vec::new(),
    }))
}

pub fn follow(node: &IdRef) -> Op {
    Op::Follow(Box::new(Follow {
        of: Followed::Object {
            node: node.clone(),
            group: FollowGroup::Base,
            extra: None,
        },
    }))
}

pub struct Served {
    pub outpost: Outpost<Element>,
    pub bench: Bench,
    pub now: u64,
}

impl Drop for Served {
    /// The test's end: every effect was taken and asserted.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let unasserted = self.bench.unasserted();
        assert!(
            std::thread::panicking() || unasserted.is_empty(),
            "effects no assertion read: {unasserted:#?}"
        );
    }
}

impl Served {
    pub fn new(now: u64) -> Self {
        Self::over("", now)
    }

    /// One whose world has these lines too.
    pub fn over(more: &str, now: u64) -> Self {
        let mut served = Self {
            outpost: Outpost::default(),
            bench: Bench::new(&format!("{WORLD}{more}")).expect("the world loads"),
            now,
        };
        served.input(Input::Due);
        assert_eq!(
            shape(&served.bench.effects().take()),
            ["Started(0)", "Started(1)"]
        );
        served
    }

    pub fn input(&mut self, input: Input<Element>) {
        let effects = stepping(|| self.outpost.step(input, Time(self.now)));
        self.bench.take(effects);
    }

    /// Runs the jobs given until none is. One that always gives another, as
    /// a watch that never ends does, fails its test.
    pub fn work(&mut self) {
        for _ in 0..MOST_JOBS {
            let Some((worker, outcome)) = self.bench.run(self.now) else {
                return;
            };
            self.input(Input::Completed(worker, outcome));
        }
        panic!("still working after {MOST_JOBS} jobs");
    }

    pub fn due(&mut self) {
        self.input(Input::Due);
        self.work();
    }

    pub fn send(&mut self, number: u64, steps: Vec<BatchStep>) {
        let batch = self.bench.batch(number, steps);
        self.input(Input::Core(batch));
    }

    /// Sends a batch, runs it, and takes its answer.
    pub fn ask(&mut self, number: u64, steps: Vec<BatchStep>) -> Vec<Done> {
        self.send(number, steps);
        self.work();
        self.bench.result(number)
    }

    /// Reads the focus, for a reference to it.
    ///
    /// # Panics
    ///
    /// When it is not read.
    pub fn focus(&mut self, number: u64) -> IdRef {
        match self.ask(number, vec![step(focus())]).pop() {
            Some(Done::Read(read)) => read.node,
            done => panic!("{done:?}"),
        }
    }

    /// Opens the follow `number` of `node`.
    pub fn follow(&mut self, number: u64, node: &IdRef) {
        self.send(number, vec![step(follow(node))]);
        self.work();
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
        hung: Option<Box<AcceptanceFacts>>,
    ) {
        let mut platform = self.bench.platform(self.now);
        let runtime_id = platform.runtime_id(&element).expect("an id");
        self.input(Input::Heard(
            request(follow),
            TellWindow::NoWindow,
            Heard {
                about: About {
                    kind,
                    process: Pid(8120),
                    running: None,
                    thread: std::num::NonZeroU32::new(8124),
                    at: Time(self.now),
                    hung,
                    cached: PropertyValues::default(),
                    payload: Payload::None,
                },
                object: Object::Uia {
                    element: Transit::of(element),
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
