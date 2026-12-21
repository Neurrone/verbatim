//! A reader restored in the replay (`docs/design/trace.md`, "Start points
//! and the one rule"): from a whole checkpoint, its root from the root
//! part with its shell's pipe places, each worker from its part with its
//! call caches, and its registrations from the registration part, each
//! part's objects named by the reference each was first received as
//! (`World::part_by_origin`), as every call and hand-off is compared. Each
//! saved registration's handler, and the listener's desktop hooks its root
//! part holds, are given their sinks through `Source::handled` and
//! `Source::hooked`, the entry points the replayed registration calls use.
//! An abandoned worker holds no post and has no part: its restored crew
//! holds it among its abandoned, so its late completion takes the path of
//! an abandoned worker's answer. And the checkpoint check, which at each
//! quiet turn restores the root from its own saved form and goes on with
//! it.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_model::Origin;
use verbatim_outpost_logic_rewrite::root::OutpostRoot;
use verbatim_protocol::peer::{FromListener, FromOutpost, PeerGeneration};
use verbatim_reader_rules_rewrite::bench::Element;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::EventTraces;
use verbatim_reader_rules_rewrite::platform::{CallbackApis, ReadsBy, Runs};
use verbatim_reader_rules_rewrite::role::{Hears, Role};
use verbatim_reader_rules_rewrite::saved::{self, NotQuiet, Saved, Saves, Unrestorable};
use verbatim_reader_rules_rewrite::shell::{Item, Root};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Kind, PartName};
use verbatim_recording::start::Start;
use verbatim_windows_calls::api::{Replayed, Source as _};

use super::{Hooks, Reader, Reading, RecordedEnd, ToCore, hook_sink};
use crate::recording::Process;
use crate::starts::ReaderStart;
use crate::world::{Turns, World};

/// A reader's root restored from a saved form over a replay's world.
pub trait Restores: Saves + Sized {
    /// The root `saved` holds, over `world`.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `saved` is not this root's.
    fn restore(saved: &Saved, world: &Rc<RefCell<World>>) -> Result<Self, Unrestorable>;
}

/// The replay's stray: an element dropped on its way, counted.
fn stray(element: Element) {
    <Replayed<Turns> as CallbackApis>::stray(element);
}

/// The item a recorded `send`'s content `content` holds, its elements on
/// their way straying to the replay's [`stray`].
pub(super) fn item<S: Hears<Element>>(
    content: &serde_json::Value,
) -> Result<Item<Element, S>, String>
where
    Item<Element, S>: serde::de::DeserializeOwned,
{
    let text = Saved::from_text(content.to_string());
    saved::restore(&text, stray, |deserializer| {
        serde::Deserialize::deserialize(deserializer)
    })
    .map_err(|error| error.to_string())
}

/// Reads back what a thread of `log`'s reader handed its root, as its
/// `send` holds it, `content`: it must write as it was read. The item is
/// forgotten, so that no element of it strays.
///
/// # Errors
///
/// It does not read, or writes otherwise.
pub(crate) fn reads_back(log: LogId, content: &serde_json::Value) -> Result<(), String> {
    let written = match log {
        LogId::Reader {
            role: ReaderRole::Listener,
            ..
        } => written_back::<FromListener>(content),
        LogId::Reader {
            role: ReaderRole::Outpost,
            ..
        } => written_back::<FromOutpost>(content),
        LogId::Core { .. } | LogId::Guardian => Err("no reader's".to_owned()),
    }?;
    if written == *content {
        Ok(())
    } else {
        Err(format!("{content} reads back as {written}"))
    }
}

/// `content` read as an item of an `S` reader's and written again.
fn written_back<S: Hears<Element>>(content: &serde_json::Value) -> Result<serde_json::Value, String>
where
    Item<Element, S>: serde::Serialize + serde::de::DeserializeOwned,
{
    let item = item::<S>(content)?;
    let written = serde_json::to_value(&item).map_err(|error| error.to_string());
    std::mem::forget(item);
    written
}

impl Restores for ListenerRoot<Element> {
    fn restore(saved: &Saved, _: &Rc<RefCell<World>>) -> Result<Self, Unrestorable> {
        Self::restore(saved, stray)
    }
}

impl Restores for OutpostRoot<Element, Replayed<Turns>> {
    fn restore(saved: &Saved, world: &Rc<RefCell<World>>) -> Result<Self, Unrestorable> {
        Self::restore(saved, Replayed::new(Turns(Rc::clone(world))), stray)
    }
}

impl<R> Reading<R>
where
    R: Root<Element, Sent: ToCore> + Restores,
    <R::Sent as Role<Element>>::Job: serde::Serialize,
    Item<Element, R::Sent>: serde::Serialize + serde::de::DeserializeOwned,
{
    /// The reader restored at `start` over `world`: its root, its shell's
    /// place of its last message to Core, each worker and its
    /// registrations.
    ///
    /// # Errors
    ///
    /// Why a part does not restore.
    fn restored(
        ids: (PeerGeneration, Rc<EventTraces>),
        (world, start): (&Rc<RefCell<World>>, &ReaderStart),
        how: (Runs, RecordedEnd, bool),
    ) -> Result<Self, String> {
        // The world's borrow ends before a part is restored, which gives the
        // world its handlers' sinks.
        let by_origin = |saved: &Saved| {
            let named = world.borrow().part_by_origin(saved);
            named.map_err(|error| format!("a part that does not read: {error}"))
        };
        let root = by_origin(&start.saved)?;
        let root = R::restore(&root, world).map_err(|error| format!("its root part: {error}"))?;
        let sent = start.shell.sent.get().saturating_sub(1);
        let mut reading = Self::new(root, ids, (world, sent), how);
        for (name, _, saved) in &start.parts {
            let saved = &by_origin(saved)?;
            match name {
                PartName::Worker { worker } => reading
                    .bench
                    .restore_worker(WorkerId::mint(*worker), saved)?,
                PartName::Registrations => reading.bench.restore_registrations(saved)?,
            }
        }
        Ok(reading)
    }

    /// The checkpoint check: at a quiet turn, the root is restored from
    /// its own saved form and goes on with it. The replaced root is
    /// forgotten, a test's leak, so that no element it held on its way
    /// strays. Each restore is counted, so that a check shows it restored
    /// at all.
    pub(super) fn restore_quiet(&mut self) {
        let Some(count) = self.restores else {
            return;
        };
        if self.ended {
            return;
        }
        let saved = match self.root.saved() {
            Err(NotQuiet::Job | NotQuiet::Effects) => return,
            Ok(Ok(saved)) => saved,
            Ok(Err(unsaved)) => {
                self.world.borrow().miss(unsaved);
                return;
            }
        };
        match R::restore(&saved, &self.world) {
            Ok(restored) => {
                std::mem::forget(std::mem::replace(&mut self.root, restored));
                self.restores = Some(count.saturating_add(1));
            }
            Err(error) => self.world.borrow().miss(error),
        }
    }
}

impl Reader {
    /// The reader of `process`, whose log's `Start` is `started`, restored
    /// at `start` over `world`, with the checkpoint check when `restores`.
    /// Its events' traces are `origin`'s.
    ///
    /// # Errors
    ///
    /// Why it does not restore, which the replay lists as a miss.
    pub(crate) fn restore(
        (process, started): (&Process, &Start),
        (generation, origin): (PeerGeneration, Origin),
        (world, end, restores): (&Rc<RefCell<World>>, RecordedEnd, bool),
        start: &ReaderStart,
    ) -> Result<Self, String> {
        next_read(process, start)?;
        let traces = Rc::new(EventTraces::new(origin));
        let ids = (generation, Rc::clone(&traces));
        match started {
            Start::Listener { .. } => {
                let how = (Runs::Listener, end, restores);
                let reading: Reading<ListenerRoot<Element>> =
                    Reading::restored(ids, (world, start), how)?;
                let hooks = seed_hooks(&reading, &traces);
                Ok(Self::Listener(Box::new(reading), hooks))
            }
            Start::Outpost { remote_operations } => {
                let runs = Runs::Outpost(ReadsBy::chosen(*remote_operations));
                let reading = Reading::restored(ids, (world, start), (runs, end, restores))?;
                Ok(Self::Outpost(Box::new(reading)))
            }
            Start::Core(_) | Start::Unreplayed => {
                Err(format!("its log starts as no reader's: {started:?}"))
            }
        }
    }
}

/// Gives each of the listener's desktop hooks, as its restored root holds
/// them, its sink, as the live event thread set them at its start.
fn seed_hooks(reading: &Reading<ListenerRoot<Element>>, traces: &Rc<EventTraces>) -> Hooks {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let mut source = Turns(Rc::clone(&reading.world));
    for hook in reading.root.hooks() {
        match hook.hook {
            Some(id) => source.hooked(id, hook_sink(&reading.world, traces, &heard)),
            None => reading.world.borrow().miss(format_args!(
                "the desktop hook for event {:#x} has no recorded id",
                hook.event
            )),
        }
    }
    Hooks::Set { heard }
}

/// Checks the root part's place of Core's next message against the log:
/// the first message from Core the reader reads after the root part is at
/// it.
///
/// # Errors
///
/// It is at another place.
fn next_read(process: &Process, start: &ReaderStart) -> Result<(), String> {
    let first = process.lines.iter().skip(start.root).find_map(|line| {
        if let Kind::Receive(receive) = &line.kind {
            Some(receive.at.place)
        } else {
            None
        }
    });
    match first {
        Some(place) if place != start.shell.received => Err(format!(
            "its root part says Core's next message is at place {}; the log's first after it is at {place}",
            start.shell.received
        )),
        Some(_) | None => Ok(()),
    }
}
