//! The jobs a run queues, in place of the features'.

use std::sync::mpsc::{TryRecvError, channel};
use std::time::Duration;

use verbatim_core_rewrite::features::RecordKey;
use verbatim_core_rewrite::probe::{Job, Nothing};
use verbatim_core_rewrite::{Clipboard, Core, Cx, Desktop, KeyState, Peer};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Filters, Subject};
use verbatim_model::peer::set::{property_set, props};
use verbatim_model::peer::{IdRef, NoAnswer, Node, Plan, fixtures, step};
use verbatim_model::request::{FollowGroup, NodeWindow};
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

/// Has the outpost of application `pid` run.
pub(crate) fn outpost(pid: Pid) -> Job {
    Job::new("serve", move |mut cx: Cx| async move {
        cx.serve(Peer::Outpost(pid));
        Ok(())
    })
}

fn filters() -> Filters {
    Filters {
        kinds: vec![EventKind::UiaFocus],
        ignored: Vec::new(),
        known: Vec::new(),
    }
}

/// Follows the desktop.
pub(crate) fn follow() -> Job {
    Job::new("follow", |mut cx: Cx| async move {
        let follow = step::Follow::desktop(filters());
        let call = cx.call(Desktop, follow, RecordKey::Probe);
        cx.change(|core| core.features.probe.keep_follow(Some(call)));
        Ok(())
    })
}

/// Changes what the desktop is followed for, while it is followed.
pub(crate) fn updates() -> Job {
    Job::new("update", move |mut cx: Cx| async move {
        if cx.read(|core| core.features.probe.follows()) {
            let change = step::ChangeFilters::new(filters());
            let _ = cx.ask(Desktop, change).await;
        }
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

/// Speaks for the record.
pub(crate) fn says_for_record(found: Reports) -> Job {
    Job::new("say for", |mut cx: Cx| async move {
        let utterance = cx.say_for(RecordKey::Probe, "awaited");
        found.tell(Report::Awaits(utterance));
        Ok(())
    })
}

/// Window `window`, which `peer` reads.
pub(crate) fn at(peer: Peer, window: u64) -> NodeWindow {
    let process = match peer {
        Peer::Outpost(pid) => Some(pid),
        _ => None,
    };
    NodeWindow {
        process,
        ..fixtures::window(window)
    }
}

/// A plan of one step.
pub(crate) fn plan<S: step::Step>(step: S) -> (Plan, verbatim_model::peer::Handle<S>) {
    let mut plan = Plan::new();
    let handle = plan.add(step);
    (plan, handle)
}

/// Reports a wait given up, or a read that was aborted, since no job here
/// watches the caret.
fn judge(window: u64, why: NoAnswer, found: &Reports) {
    if why == NoAnswer::Left {
        found.tell(Report::Left(window));
    }
    if why == NoAnswer::NotResponding {
        found.tell(Report::Silent(window));
    }
    if let NoAnswer::CommandWaiting | NoAnswer::FocusWaiting = why {
        found.broke(Rule::Aborts, format!("a read was aborted: {why:?}"));
    }
}

/// Reads a node, as `read` says.
pub(crate) async fn node(cx: &mut Cx, read: Read, found: &Reports) -> Option<IdRef<Node>> {
    let step = step::Read::<Nothing>::of(Subject::Focus).with_node();
    let (asked, handle) = plan(step);
    match cx.ask(&at(read.peer, read.window), asked).await {
        Ok(mut got) => Some(got.get(handle).ok()?.node),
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
    let knows = !matches!(got, Err(NoAnswer::NotThere));
    cx.say(format!("{got:?}"));
    knows
}

/// Reads a node, and does with it as `read` says.
pub(crate) fn reads(read: Read, found: Reports) -> Job {
    Job::new("read", move |mut cx: Cx| async move {
        match (node(&mut cx, read, &found).await, read.then) {
            (Some(node), Then::Keep) => {
                let follow = step::Follow::of(&node, FollowGroup::Base, None);
                let call = cx.call(&node, follow, RecordKey::Probe);
                cx.change(|core| core.features.probe.commit(Some(node), call));
            }
            (Some(node), Then::Activate) => {
                if !activate(&mut cx, read, node, &found).await {
                    found.broke(Rule::Named, "a node just read is not there");
                }
            }
            (Some(_), Then::LetGo) | (None, _) => {}
        }
        Ok(())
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
        let elements = cx.read(|core| core.features.probe.elements().to_vec());
        let Some((first, _)) = elements.first().cloned() else {
            return Ok(());
        };
        let mut plan = Plan::new();
        let asked: Vec<_> = elements
            .into_iter()
            .map(|element| {
                let read = plan.add(step::Read::<Which>::of(&element.0));
                (read, element.1)
            })
            .collect();
        // Another reader's, or one that has ended, is not there.
        if let Ok(mut got) = cx.ask(&first, plan).await {
            for (read, runtime_id) in asked {
                if let Ok(read) = got.get(read)
                    && read.runtime_id() != Some(&runtime_id)
                {
                    let how = format!("{read:?} answers for {runtime_id:?}");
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
            let step = step::Read::<Nothing>::of(Subject::Focus).with_node();
            let read = cx.call(&at(peer, window), step, RecordKey::Probe);
            cx.change(|core| core.features.probe.keep_read(read));
            return Ok(());
        }
        let node = cx.read(|core| core.features.probe.node().cloned());
        let subject = node.as_ref().map_or(Subject::Focus, Subject::from);
        let (asked, _) = plan(step::Activate { subject });
        let call = cx.call(&at(peer, window), asked, RecordKey::Probe);
        let kept = matches!(awaits, Awaits::Answer).then_some(call);
        cx.change(|core| core.features.probe.keep_call(kept));
        Ok(())
    })
}

/// Has the record woken in `delay`.
pub(crate) fn waits(delay: Duration) -> Job {
    Job::new("due", move |mut cx: Cx| async move {
        let due = cx.due_in(delay, RecordKey::Probe);
        cx.change(|core| core.features.probe.keep_due(Some(due)));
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
                cx.run_pending().await;
            }
            // The pumping job may have ended.
            let _ = ran.send(());
            Ok(())
        });
        cx.queue(waits);
        cx.run_pending().await;
        if waited.try_recv() == Err(TryRecvError::Empty) {
            found.broke(Rule::Pumped, "a job that waited has yet to run");
        }
        if let Some(node) = node {
            // Its reader may have ended meanwhile.
            let _ = activate(&mut cx, read, node, &found).await;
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
            Err(NoAnswer::Failed) => {}
            Err(why) => judge(0, *why, &found),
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
            let subject = Subject::Focus;
            plan(step::Activate { subject }).0
        };
        let window = at(read.peer, read.window);
        if let Err(why) = cx.ask(&window, asked()).await {
            judge(read.window, why, &found);
        }
        match read.then {
            Then::Keep => return Ok(()),
            Then::LetGo => {}
            Then::Activate => cx.run_pending().await,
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
