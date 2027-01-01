//! The extension host: its root thread, which reads and writes Core's pipes as
//! a reader's main thread does, and one lane, the thread an instance runs on,
//! as a reader's worker is (`verbatim-reader-live/src/reader/shell.rs`).

use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use verbatim_process::link::{Inbox, PipeWriter, RootPort, Woke, decode, encode};
use verbatim_process::scheduling::{ThreadPriority, prioritize_current_thread};
use verbatim_process::transport::{PortReader, Reading};
use wasmtime::component::{Component, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store, StoreContextMut, StoreLimits, StoreLimitsBuilder};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenIsAppContainer};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, SetThreadPriorityBoost,
};

use crate::{Event, FromHost, Res, ToHost, ticks};

/// How many more instances the memory of one is averaged over.
pub const INSTANCES: usize = 20;

type Ancestors = Vec<(String, String, String)>;
type Arguments = (String, Vec<String>, String, String, Ancestors, u32);
type OnEvent = TypedFunc<Arguments, (String,)>;

/// How the lane's thread is scheduled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lane {
    /// As a reader's worker: normal priority, with the boost Windows gives a
    /// thread whose wait ends.
    Normal,
    /// At the priority of the threads that move messages.
    Raised,
    /// Normal without that boost, to see what the boost does.
    Unboosted,
}

/// The engine Core compiles with and the host loads with: a compiled component
/// loads only into the same settings. Epochs are what ends a guest that spins.
pub fn engine() -> Res<Engine> {
    let mut config = Config::new();
    config.epoch_interruption(true);
    Ok(Engine::new(&config)?)
}

/// What a store holds: the instance's memory limit and its way to Core.
struct State {
    limits: StoreLimits,
    root: Inbox<FromHost>,
    jobs: Rc<Receiver<ToHost>>,
}

/// The guest's one import: asks Core and waits, the lane held as it is.
fn read(cx: StoreContextMut<'_, State>, (node, property): (u32, String)) -> wasmtime::Result<(String,)> {
    let state = cx.data();
    state
        .root
        .send(FromHost::Read { node, property })
        .map_err(|_| wasmtime::Error::msg("the root thread has gone"))?;
    match state.jobs.recv() {
        Ok(ToHost::Read(answer)) => Ok((answer,)),
        _ => Err(wasmtime::Error::msg("Core did not answer the read")),
    }
}

fn instance(
    engine: &Engine,
    linker: &Linker<State>,
    component: &Component,
    root: &Inbox<FromHost>,
    jobs: &Rc<Receiver<ToHost>>,
) -> Res<(Store<State>, OnEvent)> {
    let state = State {
        limits: StoreLimitsBuilder::new().memory_size(64 << 20).build(),
        root: root.clone(),
        jobs: Rc::clone(jobs),
    };
    let mut store = Store::new(engine, state);
    store.limiter(|state| &mut state.limits);
    store.set_epoch_deadline(1);
    let made = linker.instantiate(&mut store, component)?;
    let on_event = made.get_typed_func::<Arguments, (String,)>(&mut store, "on-event")?;
    Ok((store, on_event))
}

fn call(store: &mut Store<State>, on_event: &OnEvent, event: Event, reads: u32) -> Res<String> {
    let given = (event.role, event.states, event.name, event.class, event.ancestors, reads);
    let (name,) = on_event.call(&mut *store, given)?;
    on_event.post_return(&mut *store)?;
    Ok(name)
}

/// This process's committed private memory and its working set, in bytes.
fn memory() -> Res<(u64, u64)> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    // SAFETY: the extended structure with its own size, which the call takes.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) }?;
    Ok((counters.PrivateUsage as u64, counters.WorkingSetSize as u64))
}

/// Whether this process's token is an AppContainer's.
fn contained() -> Res<bool> {
    let mut token = HANDLE::default();
    let mut answer = 0u32;
    let mut size = 0;
    // SAFETY: valid places for the token's handle and for the 4 bytes this
    // class answers; the handle is closed once.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token)?;
        let asked = GetTokenInformation(token, TokenIsAppContainer, Some((&raw mut answer).cast()), 4, &raw mut size);
        CloseHandle(token)?;
        asked?;
    }
    Ok(answer != 0)
}

/// The lane: loads the guest, then runs one job at a time.
fn lane(compiled: &Path, jobs: Receiver<ToHost>, root: &Inbox<FromHost>) -> Res<()> {
    let send = |message| root.send(message).map_err(|error| format!("the root: {error:?}"));
    let jobs = Rc::new(jobs);
    let mut stamps = vec![ticks()];
    let engine = engine()?;
    stamps.push(ticks());
    // SAFETY: the file this program's own Core just wrote with the same engine.
    let component = unsafe { Component::deserialize_file(&engine, compiled) }?;
    stamps.push(ticks());
    let mut linker = Linker::<State>::new(&engine);
    linker.root().func_wrap("read", read)?;
    let (mut store, on_event) = instance(&engine, &linker, &component, root, &jobs)?;
    stamps.push(ticks());
    send(FromHost::Ready { stamps })?;
    while let Ok(job) = jobs.recv() {
        match job {
            ToHost::Lane => send(FromHost::Answer { name: String::new(), inside: 0 })?,
            ToHost::Hook { event, reads } => {
                let start = ticks();
                let name = call(&mut store, &on_event, event, reads)?;
                send(FromHost::Answer { name, inside: ticks() - start })?;
            }
            ToHost::Costs => {
                let one = memory()?;
                let mut held = Vec::new();
                let mut took = Vec::new();
                for _ in 0..INSTANCES {
                    let start = ticks();
                    let mut more = instance(&engine, &linker, &component, root, &jobs)?;
                    took.push(ticks() - start);
                    // Called once, so that the pages a call touches count.
                    call(&mut more.0, &more.1, Event::sample(), 0)?;
                    held.push(more);
                }
                send(FromHost::Costs { one, all: memory()?, took })?;
            }
            ToHost::Empty | ToHost::Read(_) => return Err("a job that is not the lane's".into()),
        }
    }
    Ok(())
}

/// The host's root thread, till Core closes its pipe or says nothing for a minute.
pub fn host(commands: OwnedHandle, messages: OwnedHandle, compiled: &Path, lane_runs: Lane) -> Res<()> {
    let began = ticks();
    prioritize_current_thread(ThreadPriority::Highest)?;
    let mut port = RootPort::<FromHost>::new()?;
    let mut reader = PortReader::new(port.associate(commands)?);
    let mut writer = PipeWriter::new(port.associate(messages)?);
    port.port().post(reader.key())?;
    let send = |writer: &mut PipeWriter, message: &FromHost| -> Res<()> {
        Ok(writer.send(encode(message)?).map_err(|error| format!("to Core: {error:?}"))?)
    };
    send(&mut writer, &FromHost::Started { began, contained: contained()? })?;
    let (jobs, taken) = mpsc::channel();
    let inbox = port.inbox();
    let compiled = compiled.to_owned();
    std::thread::Builder::new().name("lane".into()).spawn(move || {
        // A reader's workers run at normal priority: they compute, and only
        // the threads that move messages are raised.
        let raised = match lane_runs {
            Lane::Normal => Ok(()),
            Lane::Raised => prioritize_current_thread(ThreadPriority::Highest),
            // SAFETY: the calling thread's pseudo-handle.
            Lane::Unboosted => unsafe { SetThreadPriorityBoost(GetCurrentThread(), true) }.map_err(Into::into),
        };
        let ran = raised.map_err(|error: std::io::Error| error.into()).and_then(|()| lane(&compiled, taken, &inbox));
        if let Err(error) = ran {
            let _ = inbox.send(FromHost::Failed(format!("the lane: {error}")));
        }
    })?;
    loop {
        match port.wait(Some(Duration::from_secs(60)))? {
            Woke::Due => return Err("Core said nothing for a minute".into()),
            Woke::Inbox(items) => {
                for item in &items {
                    send(&mut writer, item)?;
                }
            }
            Woke::Io(completion) if writer.owns(&completion) => writer.complete(&completion)?,
            Woke::Io(completion) => {
                let mut asked = Vec::new();
                let reading = reader.take(&completion, port.port(), |parts| {
                    asked.push(decode::<ToHost>(parts).map_err(|error| std::io::Error::other(error.0))?);
                    Ok(())
                });
                for ask in asked {
                    match ask {
                        ToHost::Empty => {
                            send(&mut writer, &FromHost::Answer { name: String::new(), inside: 0 })?;
                        }
                        job => jobs.send(job).map_err(|_| "the lane has gone")?,
                    }
                }
                if let Reading::Ended(ended) = reading {
                    return Ok(ended?);
                }
            }
        }
    }
}
