//! The jobs a run queues, in place of the features'.

use std::sync::mpsc::{TryRecvError, channel};
use std::time::Duration;
use verbatim_core_rewrite::commands::Pressed;

use verbatim_core_rewrite::features::FocusSlot;
use verbatim_core_rewrite::probe::{self, Job, Nothing};
use verbatim_core_rewrite::{Clipboard, Core, Cx, KeyState, Peer, Speech, WorkFailed};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Sealed, Subject};
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{
    IdRef, Node, NodeWindow, Plan, ProcessKey, ProcessRun, ProgramOf, ServedBy, Unanswered,
    fixtures, step,
};
use verbatim_model::request::FollowGroup;
use verbatim_model::{KeySeq, Pid};

use crate::check::{Report, Reports, Rule};

/// What a job does with the node it read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Then {
    /// Moves it into the record, and follows it there.
    Keep,
    /// Lets it go.
    LetGo,
    /// Acts on it.
    Activate,
}

/// A request of a job's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Read {
    pub(crate) peer: Peer,
    pub(crate) window: u64,
    pub(crate) then: Then,
}

/// A kind of event that no application of the simulator's raises.
const UNRAISED: EventKind = EventKind::Alert;

/// The run of the simulator's process `pid`. The simulator names its
/// processes by their ids alone, so an id it reuses names the same run: a
/// limit of the simulator, which gains no rules.
pub(crate) const fn run(pid: Pid) -> ProcessRun {
    ProcessRun { pid, created: 1 }
}

/// Has the outpost of application `pid` run.
pub(crate) fn outpost(pid: Pid) -> Job {
    Job::new("serve", move |mut cx: Cx| async move {
        cx.serve(Peer::Outpost(run(pid)));
        Ok(())
    })
}

/// Has events of a kind that no application raises told, or no longer.
pub(crate) fn updates() -> Job {
    Job::new("update", move |mut cx: Cx| async move {
        cx.change(|core| {
            let mut filters = core.features.probe.filters().clone();
            if !filters.kinds.remove(&UNRAISED) {
                filters.kinds.insert(UNRAISED);
            }
            core.features.probe.set_filters(filters);
        });
        Ok(())
    })
}

/// Says `text`.
pub(crate) fn says(text: &'static str) -> Job {
    Job::new(text, move |mut cx: Cx| async move {
        cx.say(text);
        Ok(())
    })
}

/// Speaks for the record, with one mark of this number.
pub(crate) fn says_for_record(mark: u64) -> Job {
    Job::new("say for", move |mut cx: Cx| async move {
        let speech = Speech::at_mark(probe::spoken(mark)).then("awaited");
        cx.say_marked(speech)
            .keep(move |core, speech| core.features.probe.keep_speech(mark, speech));
        Ok(())
    })
}

/// Window `window`, which `peer` reads.
pub(crate) fn at(peer: Peer, window: u64) -> NodeWindow {
    let (process, program) = match peer {
        Peer::Outpost(run) => (
            ServedBy::Process(ProcessKey::Run(run)),
            ProgramOf::Owner(fixtures::program(run)),
        ),
        Peer::Listener | Peer::UnassignedOutpost => (ServedBy::Unreadable, ProgramOf::NotRead),
    };
    NodeWindow {
        process,
        program,
        ..fixtures::window(window)
    }
}

/// A plan of one step.
pub(crate) fn plan<S: step::Step>(step: S) -> (Plan, verbatim_model::peer::Handle<S>) {
    let mut plan = Plan::new();
    let handle = plan.add(step);
    (plan, handle)
}

/// Reports a wait given up.
fn judge(window: u64, why: Unanswered, found: &Reports) {
    if why == Unanswered::Left {
        found.tell(Report::Left(window));
    }
    if why == Unanswered::NotResponding {
        found.tell(Report::Silent(window));
    }
}

/// Reads a node, as `read` says.
pub(crate) async fn node(cx: &mut Cx, read: Read, found: &Reports) -> Option<Found<Nothing>> {
    let step = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture())).with_node();
    let (asked, handle) = plan(step);
    match cx.ask(&at(read.peer, read.window), asked).await {
        Ok(mut got) => got.get(handle).ok(),
        Err(why) => {
            judge(read.window, why, found);
            None
        }
    }
}

/// Has `read`'s peer act on `node`; whether it knows the node.
pub(crate) async fn activate(cx: &mut Cx, read: Read, node: IdRef<Node>, found: &Reports) -> bool {
    let subject = (&node).into();
    let (asked, _) = plan(step::Activate { subject });
    let got = cx.ask(&at(read.peer, read.window), asked).await;
    if let Err(why) = &got {
        judge(read.window, *why, found);
    }
    let knows = !matches!(got, Err(Unanswered::NotThere));
    cx.say(format!("{got:?}"));
    knows
}

/// Reads a node, and does with it as `read` says.
pub(crate) fn reads(read: Read, found: Reports) -> Job {
    Job::new("read", move |mut cx: Cx| async move {
        match (node(&mut cx, read, &found).await, read.then) {
            (Some(Found { node, window, .. }), Then::Keep) => {
                cx.watch(&node, FollowGroup::Base, probe::watched)
                    .keep(move |core, watch| {
                        core.commit_focus_fixture(Some((node, watch)), window);
                    });
            }
            (Some(Found { node, .. }), Then::Activate) => {
                if !activate(&mut cx, read, node, &found).await {
                    found.tell(Report::Unknown(read.window));
                }
            }
            (Some(_), Then::LetGo) | (None, _) => {}
        }
        Ok(())
    })
}

/// Asks about the elements of the last two events in one question, and
/// compares each answer with its own event.
pub(crate) fn compares(found: Reports) -> Job {
    Job::new("compare", move |mut cx: Cx| async move {
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let Some((first, _)) = elements.first().cloned() else {
            return Ok(());
        };
        let mut plan = Plan::new();
        let asked: Vec<_> = elements
            .into_iter()
            .map(|element| {
                let subject = Subject::Token(element.0.clone(), Sealed::fixture());
                let read = plan.add(step::Read::<Nothing>::of(subject).with_node());
                (read, element.1)
            })
            .collect();
        // Another reader's, or one that has ended, is not there.
        if let Ok(mut got) = cx.ask(&first, plan).await {
            for (read, identity) in asked {
                if let Ok(read) = got.get(read)
                    && !read.identity.as_ref().is_some_and(|it| it.is(&identity))
                {
                    let how = format!("{read:?} answers for {identity:?}");
                    found.broke(Rule::Named, how);
                }
            }
        }
        Ok(())
    })
}

/// What the record does about a request.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Awaits {
    /// Awaits the answer.
    Answer,
    /// Awaits a node.
    Node,
    /// Lets the request go at once.
    Nothing,
}

/// Has the record ask `peer` about window `window`.
pub(crate) fn calls(peer: Peer, window: u64, awaits: Awaits) -> Job {
    Job::new("call", move |mut cx: Cx| async move {
        if matches!(awaits, Awaits::Node) {
            let step = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture())).with_node();
            cx.call(&at(peer, window), step, probe::found)
                .keep(|core, read| core.features.probe.keep_read(read));
            return Ok(());
        }
        if let Some(focus) = cx.read(|core| core.focus().node()) {
            let mut asked = focus.plan();
            asked.about(|subject| step::Activate { subject });
            let call = cx.call_focus(asked, probe::answered);
            if matches!(awaits, Awaits::Answer) {
                call.keep_for(FocusSlot::Probe);
            }
            return Ok(());
        }
        let subject = Subject::Focus(Sealed::fixture());
        let (asked, _) = plan(step::Activate { subject });
        cx.call(&at(peer, window), asked, probe::answered)
            .keep(move |core, call| {
                let kept = matches!(awaits, Awaits::Answer).then_some(call);
                core.features.probe.keep_call(kept);
            });
        Ok(())
    })
}

/// Has the record woken in `delay`.
pub(crate) fn waits(delay: Duration) -> Job {
    Job::new("due", move |mut cx: Cx| async move {
        cx.due_in(delay, probe::fired)
            .keep(|core, due| core.features.probe.keep_due(Some(due)));
        Ok(())
    })
}

/// Reads a node, runs what is pending, as NVDA's alert does, and then acts
/// on the node. What waits includes a job that itself pumps, if `nested`.
pub(crate) fn pumps(read: Read, nested: bool, found: Reports) -> Job {
    Job::new("pump", move |mut cx: Cx| async move {
        let node = node(&mut cx, read, &found).await;
        let (ran, waited) = channel();
        let waits = Job::new("waits", move |mut cx: Cx| async move {
            if nested {
                cx.run_pending(&Pressed::fixture()).await;
            }
            // The pumping job may have ended.
            let _ = ran.send(());
            Ok(())
        });
        cx.queue(waits);
        cx.run_pending(&Pressed::fixture()).await;
        if waited.try_recv() == Err(TryRecvError::Empty) {
            found.broke(Rule::Pumped, "a job that waited has yet to run");
        }
        if let Some(node) = node {
            // Its reader may have ended meanwhile.
            let _ = activate(&mut cx, read, node.node, &found).await;
        }
        Ok(())
    })
}

/// Reads the clipboard.
pub(crate) fn copies(found: Reports) -> Job {
    Job::new("copy", move |mut cx: Cx| async move {
        let read = cx.blocking(Clipboard::read()).await;
        match &read {
            Ok(text) => found.tell(Report::Worked(text.clone())),
            Err(WorkFailed::Left) => found.tell(Report::Left(0)),
            Err(WorkFailed::NotStarted) => found.tell(Report::Silent(0)),
            Err(WorkFailed::Failed | WorkFailed::Malformed) => {}
        }
        cx.say(format!("{read:?}"));
        Ok(())
    })
}

/// Held by the job of this key for as long as it lasts.
struct Lasts(KeySeq, Reports);

impl Drop for Lasts {
    fn drop(&mut self) {
        self.1.tell(Report::Ended(self.0));
    }
}

/// The job of the held key `key`, which reads and then never passes it, passes
/// it and reads again, or first runs what is pending, as NVDA's pass-through
/// script does.
pub(crate) fn caret(key: KeySeq, read: Read, found: Reports) -> Job {
    let lasts = Lasts(key, found.clone());
    let script = move |mut cx: Cx| async move {
        let _lasts = lasts;
        let asked = || {
            let subject = Subject::Focus(Sealed::fixture());
            plan(step::Activate { subject }).0
        };
        let window = at(read.peer, read.window);
        if let Err(why) = cx.ask(&window, asked()).await {
            judge(read.window, why, &found);
        }
        match read.then {
            Then::Keep => return Ok(()),
            Then::LetGo => {}
            Then::Activate => cx.run_pending(&Pressed::fixture()).await,
        }
        if cx.read(Core::key_state) == Some(KeyState::Held) {
            let _ = cx.send_key();
            found.tell(Report::Passes(key));
        }
        if let Err(why) = cx.ask(&window, asked()).await {
            judge(read.window, why, &found);
        }
        Ok(())
    };
    Job::new("caret key", script)
}

/// Queues `count` jobs.
pub(crate) fn burst(count: u32) -> Job {
    Job::new("burst", move |mut cx: Cx| async move {
        for _ in 0..count {
            cx.queue(says("newest"));
        }
        Ok(())
    })
}
