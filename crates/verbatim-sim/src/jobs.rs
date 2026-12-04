//! The jobs a run queues, in place of the features'.

use std::sync::mpsc::{TryRecvError, channel};
use std::time::Duration;

use verbatim_core_rewrite::features::RecordKey;
use verbatim_core_rewrite::probe::{Job, Nothing, Stage};
use verbatim_core_rewrite::{Clipboard, Core, Cx, Ended, KeyState, Peer, Tag};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Filters, Subject};
use verbatim_model::peer::set::{property_set, props};
use verbatim_model::peer::{EndReason, IdRef, Node, Plan, Unanswered, fixtures, step};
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
    pub(crate) stage: Stage,
    pub(crate) then: Then,
}

fn serves(peer: Peer) -> Job {
    Job::new("serve", move |mut cx: Cx| async move {
        cx.apply(move |core| core.serve(peer)).await;
        Ended::Done
    })
}

/// Has the listener run.
pub(crate) fn listener() -> Job {
    serves(Peer::Listener)
}

/// Has the outpost of application `pid` run.
pub(crate) fn outpost(pid: Pid) -> Job {
    serves(Peer::Outpost(pid))
}

fn desktop() -> step::Follow {
    step::Follow::desktop(Filters {
        kinds: vec![EventKind::UiaFocus],
        ignored: Vec::new(),
        known: Vec::new(),
    })
}

/// Follows the desktop.
pub(crate) fn follow() -> Job {
    Job::new("follow", |mut cx: Cx| async move {
        cx.apply(|core| {
            let call = core.call(Peer::Listener, desktop(), RecordKey::Probe);
            core.features.probe.keep_follow(Some(call));
        })
        .await;
        Ended::Done
    })
}

/// Changes what the desktop is followed for, while it is followed.
pub(crate) fn updates(stage: Stage) -> Job {
    Job::new("update", move |mut cx: Cx| async move {
        if cx.read(|core| core.features.probe.follows()).await {
            let _ = cx.ask(stage, Peer::Listener, desktop().update()).await;
        }
        Ended::Done
    })
}

/// Says `text`.
pub(crate) fn says(text: &'static str) -> Job {
    Job::new(text, move |mut cx: Cx| async move {
        cx.apply(move |core| core.say(text)).await;
        Ended::Done
    })
}

/// Speaks for the record.
pub(crate) fn says_for_record(found: Reports) -> Job {
    Job::new("say for", |mut cx: Cx| async move {
        cx.apply(move |core| {
            let utterance = core.say_for(RecordKey::Probe, "awaited");
            found.tell(Report::Awaits(utterance));
        })
        .await;
        Ended::Done
    })
}

/// A plan of one step about window `window`.
pub(crate) fn plan<S: step::Step>(window: u64, step: S) -> (Plan, verbatim_model::peer::Handle<S>) {
    let mut plan = Plan::new();
    plan.in_window(fixtures::window(window));
    let handle = plan.add(step);
    (plan, handle)
}

/// Reports a wait given up, or a read aborted by what its stage does not
/// declare.
fn judge(stage: Stage, window: u64, why: Unanswered, found: &Reports) {
    if why == Unanswered::Left {
        found.tell(Report::Left(window));
    }
    if why == Unanswered::NotResponding {
        found.tell(Report::Silent(window));
    }
    if let Unanswered::Ended(EndReason::Aborted(by)) = why
        && !stage.aborted_by().contains(&by)
    {
        let how = format!("{stage:?} was aborted by {by:?}");
        found.broke(Rule::Aborts, how);
    }
}

/// Reads a node, as `read` says.
pub(crate) async fn node(cx: &mut Cx, read: Read, found: &Reports) -> Option<IdRef<Node>> {
    let step = step::Read::<Nothing>::of(Subject::Focus).with_node();
    let (asked, handle) = plan(read.window, step);
    match cx.ask(read.stage, read.peer, asked).await {
        Ok(mut got) => Some(got.get(handle).ok()?.node),
        Err(why) => {
            judge(read.stage, read.window, why, found);
            None
        }
    }
}

/// Has `read`'s peer act on `node`; whether it knows the node.
pub(crate) async fn activate(cx: &mut Cx, read: Read, node: IdRef<Node>, found: &Reports) -> bool {
    let subject = (&node).into();
    let (asked, _) = plan(read.window, step::Activate { subject });
    let got = cx.ask(read.stage, read.peer, asked).await;
    if let Err(why) = &got {
        judge(read.stage, read.window, *why, found);
    }
    let knows = !matches!(got, Err(Unanswered::NotThere));
    cx.apply(move |core| core.say(format!("{got:?}"))).await;
    knows
}

/// Reads a node, and does with it as `read` says.
pub(crate) fn reads(read: Read, found: Reports) -> Job {
    Job::new("read", move |mut cx: Cx| async move {
        match (node(&mut cx, read, &found).await, read.then) {
            (Some(node), Then::Keep) => {
                cx.apply(move |core| {
                    let follow = step::Follow::of(&node, FollowGroup::Base, None);
                    let call = core.call(read.peer, follow, RecordKey::Probe);
                    core.features.probe.commit(Some(node), call);
                })
                .await;
            }
            (Some(node), Then::Activate) => {
                if !activate(&mut cx, read, node, &found).await {
                    found.broke(Rule::Named, "a node just read is not there");
                }
            }
            (Some(_), Then::LetGo) | (None, _) => {}
        }
        Ended::Done
    })
}

property_set! {
    /// What tells one element from another.
    struct Which, WhichFields { runtime_id: props::RuntimeId }
}

/// Asks about the elements of the last two events in one question, and
/// compares each answer with its own event.
pub(crate) fn compares(found: Reports) -> Job {
    Job::new("compare", move |mut cx: Cx| async move {
        let elements = cx
            .read(|core| core.features.probe.elements().to_vec())
            .await;
        let mut plan = Plan::new();
        let asked: Vec<_> = elements
            .into_iter()
            .map(|element| {
                let read = plan.add(step::Read::<Which>::of(&element.0));
                (read, element.1)
            })
            .collect();
        if asked.is_empty() {
            return Ended::Done;
        }
        // Another reader's, or one that has ended, is not there.
        if let Ok(mut got) = cx.ask(Stage::Read, Peer::Listener, plan).await {
            for (read, runtime_id) in asked {
                if let Ok(read) = got.get(read)
                    && read.runtime_id() != Some(&runtime_id)
                {
                    let how = format!("{read:?} answers for {runtime_id:?}");
                    found.broke(Rule::Named, how);
                }
            }
        }
        Ended::Done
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
        cx.apply(move |core| {
            if matches!(awaits, Awaits::Node) {
                let step = step::Read::<Nothing>::of(Subject::Focus).with_node();
                let read = core.call(peer, step, RecordKey::Probe);
                core.features.probe.keep_read(read);
                return;
            }
            let node = core.features.probe.node();
            let subject = node.map_or(Subject::Focus, Subject::from);
            let (asked, _) = plan(window, step::Activate { subject });
            let call = core.call(peer, asked, RecordKey::Probe);
            let kept = matches!(awaits, Awaits::Answer).then_some(call);
            core.features.probe.keep_call(kept);
        })
        .await;
        Ended::Done
    })
}

/// Has the record woken in `delay`.
pub(crate) fn waits(delay: Duration) -> Job {
    Job::new("due", move |mut cx: Cx| async move {
        cx.apply(move |core| {
            let due = core.due_in(delay, RecordKey::Probe);
            core.features.probe.keep_due(Some(due));
        })
        .await;
        Ended::Done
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
                cx.run_pending(Stage::Read).await;
            }
            // The pumping job may have ended.
            let _ = ran.send(());
            Ended::Done
        });
        cx.apply(|core| core.push(waits)).await;
        cx.run_pending(Stage::Read).await;
        if waited.try_recv() == Err(TryRecvError::Empty) {
            found.broke(Rule::Pumped, "a job that waited has yet to run");
        }
        if let Some(node) = node {
            // Its reader may have ended meanwhile.
            let _ = activate(&mut cx, read, node, &found).await;
        }
        Ended::Done
    })
}

/// Reads the clipboard, waiting at `stage`.
pub(crate) fn copies(stage: Stage, found: Reports) -> Job {
    Job::new("copy", move |mut cx: Cx| async move {
        let read = cx.blocking(stage, Clipboard::read()).await;
        match &read {
            Ok(Ok(text)) => found.tell(Report::Worked(text.clone())),
            Ok(Err(_)) => {}
            Err(why) => judge(stage, 0, *why, &found),
        }
        cx.apply(move |core| core.say(format!("{read:?}"))).await;
        Ended::Done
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
        let (_lasts, passing) = (lasts, found.clone());
        let asked = || {
            let subject = Subject::Focus;
            plan(read.window, step::Activate { subject }).0
        };
        if let Err(why) = cx.ask(read.stage, read.peer, asked()).await {
            judge(read.stage, read.window, why, &found);
        }
        match read.then {
            Then::Keep => return Ended::Done,
            Then::LetGo => {}
            Then::Activate => cx.run_pending(read.stage).await,
        }
        if cx.read(Core::key_state).await == Some(KeyState::Held) {
            cx.apply(move |core| {
                core.pass();
                passing.tell(Report::Passes(key));
            })
            .await;
        }
        if let Err(why) = cx.ask(read.stage, read.peer, asked()).await {
            judge(read.stage, read.window, why, &found);
        }
        Ended::Done
    };
    let job = Job::new("caret key", script);
    job.tagged(Tag::Command)
}

/// Queues `count` jobs with one tag, each replacing those before it.
pub(crate) fn supersedes(tag: Tag, count: u32) -> Job {
    Job::new("burst", move |mut cx: Cx| async move {
        cx.apply(move |core| {
            for _ in 0..count {
                core.push(says("newest").tagged(tag).superseding());
            }
        })
        .await;
        Ended::Done
    })
}
