//! Core's side: its thread, the I/O thread that reads a host's pipe for it at
//! the priority Verbatim gives it (`verbatim-core-shell/src/shell.rs`), and
//! the measured cases.

use std::collections::VecDeque;
use std::fs::File;
use std::hint::black_box;
use std::os::windows::io::{AsRawHandle as _, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_process::link::{Inbox, PipeWriter, RootPort, Woke, decode, encode};
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::scheduling::{ThreadPriority, prioritize_current_thread};
use verbatim_process::transport::{EVENT_PIPE_BUFFER, PortReader, Reading};
use wasmtime::component::Component;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

use crate::launch::{Container, Started, start};
use crate::report::Report;
use crate::{Event, FromHost, Res, ToHost, host, ms, ticks};

const WARM_UP: usize = 3;
const SAMPLES: usize = 20;
/// Launches of each kind of host.
const LAUNCHES: usize = 10;
/// How long Core waits for any one message.
const LIMIT: Duration = Duration::from_secs(10);

/// What the I/O thread hands to Core.
type Arrived = Result<FromHost, String>;

/// Reads a host's pipe till it ends, each message decoded and posted to Core.
fn relay(messages: OwnedHandle, core: &Inbox<Arrived>) -> Res<()> {
    prioritize_current_thread(ThreadPriority::Highest)?;
    let mut port = RootPort::<()>::new()?;
    let mut reader = PortReader::new(port.associate(messages)?);
    port.port().post(reader.key())?;
    loop {
        // Longer than any host is kept, whose end ends this pipe.
        let Woke::Io(completion) = port.wait(Some(Duration::from_secs(200)))? else {
            return Err("a host's pipe was silent for 200 seconds".into());
        };
        let reading = reader.take(&completion, port.port(), |parts| {
            let message = decode::<FromHost>(parts).map_err(|error| error.0);
            core.send(message).map_err(|_| std::io::Error::other("Core has gone"))
        });
        if let Reading::Ended(ended) = reading {
            return Ok(ended?);
        }
    }
}

/// Which host to start.
#[derive(Clone, Copy)]
pub struct Kind<'a> {
    pub name: &'static str,
    pub container: Option<&'a Container>,
    pub lane: host::Lane,
}

/// A running host, as Core's thread sees it. Its fields are dropped in order:
/// the pipe first, which ends the host by itself.
struct Host {
    writer: PipeWriter,
    port: RootPort<Arrived>,
    arrived: VecDeque<Arrived>,
    started: Started,
    /// Whether it was started in the AppContainer.
    contained: bool,
}

impl Host {
    fn launch(folder: &Path, compiled: &Path, log: &File, kind: Kind<'_>) -> Res<Self> {
        let (to_host, commands) = pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
        let (from_host, messages) = pipe(Flow::Inbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
        let arguments = format!(
            "--host {} {} {} \"{}\"",
            commands.as_raw_handle() as usize,
            messages.as_raw_handle() as usize,
            kind.lane as u8,
            compiled.display(),
        );
        let mut port = RootPort::new()?;
        let writer = PipeWriter::new(port.associate(to_host)?);
        let inbox = port.inbox();
        let started = start(
            &folder.join("work-crossing.exe"),
            &arguments,
            &[&commands, &messages],
            log,
            kind.container,
        )?;
        // The host's ends, which it now has: closed here, so its end is seen.
        drop((commands, messages));
        std::thread::Builder::new().name("core-io".into()).spawn(move || {
            let why = relay(from_host, &inbox)
                .map_or_else(|error| error.to_string(), |()| "its pipe ended".into());
            let _ = inbox.send(Err(format!("the host has gone: {why}")));
        })?;
        Ok(Self { writer, port, arrived: VecDeque::new(), started, contained: kind.container.is_some() })
    }

    fn next(&mut self) -> Res<FromHost> {
        let end = Instant::now() + LIMIT;
        loop {
            if let Some(arrived) = self.arrived.pop_front() {
                return match arrived? {
                    FromHost::Failed(why) => Err(why.into()),
                    message => Ok(message),
                };
            }
            match self.port.wait(Some(end.saturating_duration_since(Instant::now())))? {
                Woke::Inbox(items) => self.arrived.extend(items),
                Woke::Io(completion) => self.writer.complete(&completion)?,
                Woke::Due => return Err("the host said nothing in 10 seconds".into()),
            }
        }
    }

    fn send(&mut self, message: &ToHost) -> Res<()> {
        Ok(self
            .writer
            .send(encode(message)?)
            .map_err(|error| format!("to the host: {error:?}"))?)
    }

    /// Asks once, answering any read at once: how long the whole took, and
    /// how much of it the guest's call did, both in ticks.
    fn ask(&mut self, case: Case) -> Res<(i64, i64)> {
        let ask = match case {
            Case::Pipe => ToHost::Empty,
            Case::Lane => ToHost::Lane,
            Case::Hook(reads) => ToHost::Hook { event: Event::sample(), reads },
        };
        let start = ticks();
        self.send(&ask)?;
        let mut read = 0;
        loop {
            match self.next()? {
                FromHost::Answer { name, inside } => {
                    let took = ticks() - start;
                    if matches!(case, Case::Hook(_)) != name.ends_with(", changed") {
                        return Err(format!("a wrong answer: {name}").into());
                    }
                    if read != if let Case::Hook(reads) = case { reads } else { 0 } {
                        return Err(format!("{read} reads").into());
                    }
                    return Ok((took, inside));
                }
                FromHost::Read { property, .. } if property == "name" => {
                    read += 1;
                    self.send(&ToHost::Read(Event::sample().name))?;
                }
                other => return Err(format!("an unexpected message: {other:?}").into()),
            }
        }
    }

    /// The host's stamps from its main function to its guest ready.
    fn ready(&mut self) -> Res<(i64, Vec<i64>)> {
        let FromHost::Started { began, contained } = self.next()? else {
            return Err("the host did not say it started".into());
        };
        if contained != self.contained {
            return Err(format!("contained is {contained}").into());
        }
        let FromHost::Ready { stamps } = self.next()? else {
            return Err("the host did not say it was ready".into());
        };
        Ok((began, stamps))
    }

    /// Ends the host by closing its pipe, as Core ends a reader.
    fn end(self) -> Res<()> {
        let Self { mut writer, port, started, .. } = self;
        writer.close();
        let ended = started.ended(Duration::from_secs(5));
        drop(port);
        if ended { Ok(()) } else { Err("a host did not end in 5 seconds".into()) }
    }
}

#[derive(Clone, Copy)]
enum Case {
    /// Answered by the host's root thread.
    Pipe,
    /// Answered by its lane, with no Wasm.
    Lane,
    /// Answered by the guest, after this many reads.
    Hook(u32),
}

const CASES: [(Case, &str); 5] = [
    (Case::Pipe, "round trip answered by the host's root thread"),
    (Case::Lane, "round trip answered by the host's lane thread, no Wasm"),
    (Case::Hook(0), "guest hook, no read"),
    (Case::Hook(1), "guest hook, one read"),
    (Case::Hook(3), "guest hook, three reads"),
];

#[derive(Clone, Copy, PartialEq)]
pub enum Pace {
    BackToBack,
    Keys,
    Busy,
}

const PACES: [(Pace, &str); 3] = [
    (Pace::BackToBack, "back to back, machine otherwise idle"),
    (Pace::Keys, "one every 100 ms, machine otherwise idle"),
    (Pace::Busy, "one every 100 ms, all processors busy"),
];

/// The first sample, and the timed ones after the warm-up it belongs to.
fn sampled<T>(pace: Pace, mut one: impl FnMut() -> Res<T>) -> Res<(T, Vec<T>)> {
    let mut took = Vec::new();
    for turn in 0..WARM_UP + SAMPLES {
        if pace != Pace::BackToBack {
            // A few milliseconds more each time, so the timer's own beat is
            // not always met at the same place.
            std::thread::sleep(Duration::from_millis(100 + (turn as u64 * 7) % 10));
        }
        took.push(one()?);
    }
    let timed = took.split_off(WARM_UP);
    Ok((took.swap_remove(0), timed))
}

/// The idle time and the whole time of every processor since the start.
fn processor_times() -> Res<(u64, u64)> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: three valid places. The kernel's time includes the idle time.
    unsafe { GetSystemTimes(Some(&raw mut idle), Some(&raw mut kernel), Some(&raw mut user)) }?;
    let whole = |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Ok((whole(idle), whole(kernel) + whole(user)))
}

/// A process that keeps every processor busy at normal priority till dropped.
fn busy(folder: &Path, log: &File) -> Res<Started> {
    let spinning = start(&folder.join("work-crossing.exe"), "--spin", &[], log, None)?;
    std::thread::sleep(Duration::from_millis(500));
    Ok(spinning)
}

/// A rule as data: every part it names must match.
struct Rule {
    role: &'static str,
    class: String,
    state: Option<&'static str>,
    parent_role: Option<&'static str>,
    name: &'static str,
}

/// `count` rules for one application, half of them of the event's role, only
/// the last of which matches the whole of it: the worst case of a plain walk.
fn rules(count: usize) -> Vec<Rule> {
    let mut rules: Vec<Rule> = (1..count)
        .map(|at| Rule {
            role: if at % 2 == 0 { "tab" } else { "button" },
            class: format!("Microsoft.UI.Xaml.Controls.TabViewItem{at}"),
            state: Some("selected"),
            parent_role: None,
            name: "wrong",
        })
        .collect();
    rules.push(Rule {
        role: "tab",
        class: Event::sample().class,
        state: Some("selected"),
        parent_role: Some("tab control"),
        name: "changed",
    });
    rules
}

fn matched<'a>(rules: &'a [Rule], event: &Event) -> Option<&'a Rule> {
    rules.iter().find(|rule| {
        rule.role == event.role
            && rule.class == event.class
            && rule.state.is_none_or(|state| event.states.iter().any(|has| has == state))
            && rule.parent_role.is_none_or(|role| {
                event.ancestors.first().is_some_and(|(parent, ..)| parent == role)
            })
    })
}

fn measure_rules(report: &mut Report, folder: &Path, log: &File) -> Res<()> {
    let event = Event::sample();
    for count in [100, 1000] {
        let rules = rules(count);
        for (pace, paced) in PACES {
            let _busy = (pace == Pace::Busy).then(|| busy(folder, log)).transpose()?;
            let (first, timed) = sampled(pace, || {
                let start = ticks();
                let rule = matched(black_box(&rules), black_box(&event)).ok_or("no rule matched")?;
                let name = format!("{}, {}", event.name, rule.name);
                black_box(&name);
                let took = ticks() - start;
                if !name.ends_with(", changed") {
                    return Err("the wrong rule matched".into());
                }
                Ok(took)
            })?;
            report.line("Core alone", &format!("{count} rules matched one by one"), paced, Some(first), timed);
        }
    }
    Ok(())
}

fn measure_calls(report: &mut Report, host: &mut Host, kind: Kind<'_>, folder: &Path, log: &File) -> Res<()> {
    for (pace, paced) in PACES {
        let _busy = (pace == Pace::Busy).then(|| busy(folder, log)).transpose()?;
        let before = processor_times()?;
        for (case, name) in CASES {
            let (first, timed) = sampled(pace, || host.ask(case))?;
            // Only the first pace's first call is the first of its kind.
            let first = (pace == Pace::BackToBack).then_some(first);
            let (whole, inside): (Vec<i64>, Vec<i64>) = timed.into_iter().unzip();
            report.line(kind.name, name, paced, first.map(|first| first.0), whole);
            if matches!(case, Case::Hook(0)) {
                let name = "guest call alone, inside the host";
                report.line(kind.name, name, paced, first.map(|first| first.1), inside);
            }
        }
        let after = processor_times()?;
        report.note(&format!(
            "{}; {paced}: the processors were {:.0} percent busy.",
            kind.name,
            100.0 - 100.0 * (after.0 - before.0) as f64 / (after.1 - before.1) as f64,
        ));
    }
    Ok(())
}

fn measure_starts(report: &mut Report, folder: &Path, compiled: &Path, log: &File, kind: Kind<'_>) -> Res<()> {
    let mut parts: [Vec<i64>; 6] = Default::default();
    for _ in 0..LAUNCHES {
        let start = ticks();
        let mut host = Host::launch(folder, compiled, log, kind)?;
        let (began, stamps) = host.ready()?;
        let ready = ticks();
        let [lane, engine, loaded, made] = stamps[..] else {
            return Err("the host's stamps are not four".into());
        };
        host.ask(Case::Hook(0))?;
        let called = ticks();
        let took = [began - start, engine - lane, loaded - engine, made - loaded, ready - start, called - start];
        for (part, took) in parts.iter_mut().zip(took) {
            part.push(took);
        }
        host.end()?;
    }
    let names = [
        "start: from the launch to the host's own code",
        "start: making the Wasmtime engine",
        "start: loading the compiled component",
        "start: linking and making the instance",
        "start: from the launch to Core told the guest is ready",
        "start: from the launch to the first hook's answer",
    ];
    for (name, took) in names.into_iter().zip(parts) {
        report.line(kind.name, name, "machine otherwise idle", None, took);
    }
    Ok(())
}

/// The guest's text, with `padding` more functions that nothing calls.
fn guest(padding: usize) -> Res<Vec<u8>> {
    let more: String = (0..padding)
        .map(|at| {
            let steps: String = (1..12)
                .map(|step| {
                    format!(
                        "(local.set $x (i32.add (i32.mul (local.get $x) (i32.const {})) (i32.load offset={} (i32.and (local.get $x) (i32.const 65532)))))",
                        at * 31 + step, step * 4,
                    )
                })
                .collect();
            format!("(func (param $x i32) (result i32) {steps} (local.get $x))\n")
        })
        .collect();
    Ok(wat::parse_str(include_str!("guest.wat").replace(";;PADDING;;", &more))?)
}

fn measure_compiling(report: &mut Report, compiled: &Path) -> Res<()> {
    let engine = host::engine()?;
    for (name, padding) in [("small", 0), ("padded", 1000)] {
        let bytes = guest(padding)?;
        let mut took = Vec::new();
        for _ in 0..5 {
            let start = ticks();
            black_box(Component::new(&engine, &bytes)?);
            took.push(ticks() - start);
        }
        let code = engine.precompile_component(&bytes)?;
        // The last written, the padded one, is what the hosts load.
        std::fs::write(compiled, &code)?;
        report.note(&format!(
            "The {name} guest is {} KB of Wasm and {} KB compiled.",
            bytes.len() / 1024,
            code.len() / 1024,
        ));
        let first = took.remove(0);
        report.line("Core alone", &format!("compiling the {name} guest"), "machine otherwise idle", Some(first), took);
    }
    Ok(())
}

pub fn measure(report: &mut Report, container: &Container, log: &File) -> Res<()> {
    prioritize_current_thread(ThreadPriority::Highest)?;
    let folder = &container.folder;
    let compiled = &folder.join("guest.cwasm");
    std::fs::copy(std::env::current_exe()?, folder.join("work-crossing.exe"))?;
    measure_compiling(report, compiled)?;
    measure_rules(report, folder, log)?;
    let normal = Kind { name: "Ordinary process", container: None, lane: host::Lane::Normal };
    let contained = Kind { name: "AppContainer", container: Some(container), lane: host::Lane::Normal };
    let raised = Kind { name: "AppContainer, lane raised", container: Some(container), lane: host::Lane::Raised };
    let unboosted = Kind { name: "AppContainer, lane without the boost", container: Some(container), lane: host::Lane::Unboosted };
    for kind in [normal, contained] {
        measure_starts(report, folder, compiled, log, kind)?;
    }
    for kind in [normal, contained, raised, unboosted] {
        let mut host = Host::launch(folder, compiled, log, kind)?;
        host.ready()?;
        measure_calls(report, &mut host, kind, folder, log)?;
        host.send(&ToHost::Costs)?;
        let FromHost::Costs { one, all, took } = host.next()? else {
            return Err("the host did not give its costs".into());
        };
        let each = |all: u64, one: u64| all.saturating_sub(one) as f64 / 1024.0 / host::INSTANCES as f64;
        report.note(&format!(
            "{}: with one instance the host holds {} KB private and {} KB working set; each more instance adds {:.0} KB private and {:.0} KB working set.",
            kind.name, one.0 / 1024, one.1 / 1024, each(all.0, one.0), each(all.1, one.1),
        ));
        report.line(kind.name, "making one more instance", "back to back, machine otherwise idle", None, took);
        host.end()?;
    }
    report.note(&format!("One tick of the clock is {:.4} ms.", ms(1)));
    Ok(())
}
