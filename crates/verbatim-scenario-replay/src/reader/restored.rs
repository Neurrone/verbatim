//! A reader restored in the replay (`books/dev/src/explanation/design/dumps.md`,
//! "Start points and the one rule"): from a whole checkpoint, its root from the
//! root part with its shell's pipe places, each worker from its part with its
//! call caches, and its registrations from the registration part. Each saved
//! registration's handler, and the listener's desktop hooks its root part holds,
//! are given their sinks through `Source::handled` and `Source::hooked`, the
//! entry points the replayed registration calls use. An abandoned worker holds
//! no post and has no part: its restored crew holds it among its abandoned, so
//! its late completion takes the path of an abandoned worker's answer. And the
//! checkpoint check, which at each quiet turn restores the root from its own
//! saved form and goes on with it.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_listener_logic::Listener;
use verbatim_listener_logic::root::ListenerRoot;
use verbatim_model::Origin;
use verbatim_outpost_logic::root::OutpostRoot;
use verbatim_protocol::peer::{FromListener, FromOutpost};
use verbatim_reader_process::bench::{Element, Handed};
use verbatim_reader_process::callbacks::Refusing;
use verbatim_reader_process::crew::WorkerId;
use verbatim_reader_process::heard::EventTraces;
use verbatim_reader_process::quiet::{NotQuiet, Quiets, Saves as _};
use verbatim_reader_process::reader::Dump;
use verbatim_reader_process::role::{Hears, Role};
use verbatim_reader_process::shell::{Item, Root, SentPlaces};
use verbatim_reading::platform::{CallbackApis, ReadsBy, Runs};
use verbatim_reading::saved::{self, Saved, Unrestorable};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Kind, PartName};
use verbatim_recording::start::Start;
use verbatim_windows_calls::api::{Replayed, Source as _};

use super::{Hooks, Reader, Reading, ToCore, hook_sink};
use crate::recording::Process;
use crate::starts::ReaderStart;
use crate::world::{Turns, World};

/// A reader's root restored from a saved form over a replay's world.
pub trait Restores: Quiets + Sized {
    /// The root `saved` holds, over `world`.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `saved` is not this root's.
    fn restore(saved: &Saved, world: &Rc<RefCell<World>>) -> Result<Self, Unrestorable>;

    /// Its state.
    fn dump(&self) -> Dump;

    /// The number of the next worker it starts.
    fn next_worker(&self) -> u64;

    /// The workers it holds abandoned, which wrote no part and are still to
    /// be sent their end.
    fn abandoned(&self) -> Vec<WorkerId>;
}

/// The replay's stray: an element dropped on its way, counted.
fn stray(element: Element) {
    <Replayed<Turns> as CallbackApis>::stray(element);
}

/// The item a recorded `send`'s content `content` holds, its elements on
/// their way straying to the replay's [`stray`].
pub(super) fn item<S: Hears<Element>>(content: String) -> Result<Item<Element, S>, String>
where
    Item<Element, S>: serde::de::DeserializeOwned,
{
    let text = Saved::from_text(content);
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
    let item = item::<S>(content.to_string())?;
    let written = serde_json::to_value(&item).map_err(|error| error.to_string());
    std::mem::forget(item);
    written
}

impl Restores for ListenerRoot<Element> {
    fn restore(saved: &Saved, _: &Rc<RefCell<World>>) -> Result<Self, Unrestorable> {
        Self::restore(saved, stray)
    }

    fn dump(&self) -> Dump {
        self.dump()
    }

    fn next_worker(&self) -> u64 {
        self.listener().map_or(0, Listener::next_worker)
    }

    fn abandoned(&self) -> Vec<WorkerId> {
        let abandoned = self.listener().map(Listener::abandoned_workers);
        abandoned.into_iter().flatten().collect()
    }
}

impl Restores for OutpostRoot<Element, Replayed<Turns>> {
    fn restore(saved: &Saved, world: &Rc<RefCell<World>>) -> Result<Self, Unrestorable> {
        Self::restore(saved, Replayed::new(Turns(Rc::clone(world))), stray)
    }

    fn dump(&self) -> Dump {
        self.outpost().dump()
    }

    fn next_worker(&self) -> u64 {
        self.outpost().next_worker()
    }

    fn abandoned(&self) -> Vec<WorkerId> {
        self.outpost().abandoned_workers().collect()
    }
}

impl<R> Reading<R>
where
    R: Root<Element, Sent: ToCore> + Restores,
    <R::Sent as Role<Element>>::Job: serde::Serialize,
    <R::Sent as Role<Element>>::Done: serde::Serialize,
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
        traces: Rc<EventTraces>,
        (world, start): (&Rc<RefCell<World>>, &ReaderStart),
        how: (Runs, bool),
    ) -> Result<Self, String> {
        let root =
            R::restore(&start.saved, world).map_err(|error| format!("its root part: {error}"))?;
        let sent = SentPlaces::from_next(start.shell.sent);
        world.borrow_mut().start_workers(root.next_worker());
        let abandoned = root.abandoned();
        let mut reading = Self::new(root, (traces, Handed::default()), (world, sent), how);
        for worker in abandoned {
            reading.bench.restore_abandoned(worker);
        }
        for (name, _, saved) in &start.parts {
            match name {
                PartName::Worker { worker } => reading
                    .bench
                    .restore_worker(WorkerId::mint(*worker), saved)?,
                PartName::Registrations => reading.bench.restore_registrations(saved)?,
                PartName::Speech => return Err("a reader's checkpoint holds speech's part".into()),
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
        if self.life != super::Life::Runs {
            return;
        }
        let saved = match self.root.saved() {
            Err(NotQuiet::Job | NotQuiet::Effects | NotQuiet::Starting | NotQuiet::Refusals) => {
                return;
            }
            Ok(Ok(saved)) => saved,
            Ok(Err(unsaved)) => {
                self.world.borrow().wrong(unsaved);
                return;
            }
        };
        match R::restore(&saved, &self.world) {
            Ok(restored) => {
                std::mem::forget(std::mem::replace(&mut self.root, restored));
                self.restores = Some(count.saturating_add(1));
            }
            Err(error) => self.world.borrow().wrong(error),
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
        origin: Origin,
        (world, restores): (&Rc<RefCell<World>>, bool),
        start: &ReaderStart,
    ) -> Result<Self, String> {
        next_read(process, start)?;
        let traces = Rc::new(EventTraces::new(origin));
        let given = Rc::clone(&traces);
        match started {
            Start::Listener { .. } => {
                let how = (Runs::Listener, restores);
                let reading: Reading<ListenerRoot<Element>> =
                    Reading::restored(given, (world, start), how)?;
                let hooks = seed_hooks(&reading, &traces);
                Ok(Self::Listener(Box::new(reading), hooks))
            }
            Start::Outpost {
                remote_operations, ..
            } => {
                let runs = Runs::Outpost(ReadsBy::chosen(*remote_operations));
                let reading = Reading::restored(given, (world, start), (runs, restores))?;
                Ok(Self::Outpost(Box::new(reading)))
            }
            Start::Core(_) | Start::Unreplayed => {
                Err(format!("its log starts as no reader's: {started:?}"))
            }
        }
    }
}

/// Gives each of the listener's desktop hooks, as its restored root holds
/// them, its sink, as the live event thread set them at its start, which judges by the
/// refusals of its root's rules: a saved root's hook thread holds the newest.
fn seed_hooks(reading: &Reading<ListenerRoot<Element>>, traces: &Rc<EventTraces>) -> Hooks {
    let mut source = Turns(Rc::clone(&reading.world));
    let Some(listener) = reading.root.listener() else {
        return Hooks::Unasked;
    };
    let refusing = Rc::new(Refusing::new(listener.hook_refusals()));
    for hook in reading.root.hooks() {
        match hook.hook {
            Some(id) => source.hooked(
                id,
                hook_sink(&reading.world, traces, reading.bench.handed(), &refusing),
            ),
            None => reading.world.borrow().wrong(format_args!(
                "the desktop hook for event {:#x} has no recorded id",
                hook.event
            )),
        }
    }
    Hooks::Set(refusing)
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
