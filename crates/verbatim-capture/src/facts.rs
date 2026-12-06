//! What is written of Windows' own facts: windows, processes, threads, the
//! foreground and the input desktop.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_world::format::{
    Desktop, Foreground, Gone, GuiThread, Helper, Hwnd, Line, Process, ProcessEvent, Subject,
    Thread, Window, WorldTime,
};
use windows::core::Result;

use crate::said::{Said, in_order};

/// The foreground, as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Front {
    /// The window.
    pub hwnd: Option<Hwnd>,
    /// Its thread.
    pub tid: Option<u32>,
    /// That thread's GUI state.
    pub gui_thread: GuiThread,
}

/// A window message's answer, with the bytes it wrote.
pub type Answer = (i64, Option<Vec<u8>>);

/// What Windows itself answers. Where a line is answered, its times are
/// the caller's.
pub trait Windows {
    /// The time.
    fn now(&self) -> WorldTime;
    /// The foreground.
    fn foreground(&mut self) -> Front;
    /// A thread's GUI state.
    fn thread(&mut self, tid: u32) -> GuiThread;
    /// A window's facts, none for one that is not there. `served` is whether
    /// it is known to have a server-side provider.
    fn window(&mut self, hwnd: Hwnd, served: bool) -> Option<Window>;
    /// A process's, none for one that this one may not ask about.
    fn process(&mut self, pid: u32) -> Option<Process>;
    /// Whether a process asked about has exited.
    fn exited(&mut self, pid: u32) -> bool;
    /// The input desktop's name, and whether the session is locked.
    ///
    /// # Errors
    ///
    /// When Windows does not say whether the session is locked.
    fn session(&mut self) -> Result<(String, bool)>;
    /// A window message's answer, none when its window does not answer.
    fn send(&mut self, hwnd: Hwnd, msg: u32, wparam: u64) -> Option<Answer>;
    /// The clipboard's sequence number, which opens nothing.
    fn clipboard_number(&mut self) -> u32;
    /// The clipboard's text, none when it holds none, with its sequence
    /// number then. It opens the clipboard.
    ///
    /// # Errors
    ///
    /// When another program holds the clipboard.
    fn clipboard(&mut self) -> Result<(Option<String>, u32)>;
}

/// What was written of Windows so far.
#[derive(Default)]
pub struct Facts {
    windows: Said<Hwnd, Option<Window>>,
    processes: Said<u32, Process>,
    threads: Said<u32, GuiThread>,
    foreground: Said<(), Front>,
    desktop: Said<(), (String, bool)>,
}

impl Facts {
    /// The foreground, as last written.
    #[must_use]
    pub fn front(&self) -> Option<Front> {
        self.foreground.last(&()).copied()
    }

    /// Whether the world answers for a window at `t`.
    #[must_use]
    pub fn has(&self, hwnd: Hwnd, t: WorldTime) -> bool {
        self.windows.at(&hwnd, t).is_some()
    }

    /// A window's class.
    #[must_use]
    pub fn class(&self, hwnd: Hwnd) -> Option<&str> {
        Some(&self.window(hwnd)?.class)
    }

    /// A window, as last read; none when it was never read or is gone.
    #[must_use]
    pub fn window(&self, hwnd: Hwnd) -> Option<&Window> {
        self.windows.last(&hwnd)?.as_ref()
    }

    /// A window and its ancestors, as last written.
    #[must_use]
    pub fn chain(&self, hwnd: Hwnd) -> BTreeSet<Hwnd> {
        let mut chain = BTreeSet::new();
        let mut next = Some(hwnd);
        while let Some(hwnd) = next
            && chain.insert(hwnd)
        {
            let window = self.windows.last(&hwnd).and_then(Option::as_ref);
            next = window.and_then(|window| window.parent);
        }
        chain
    }

    /// Reads the input desktop, for an event at `t`.
    ///
    /// # Errors
    ///
    /// When Windows does not say whether the session is locked.
    pub fn session(&mut self, api: &mut impl Windows, t: WorldTime) -> Result<Option<Line>> {
        let (input_desktop, locked) = api.session()?;
        let news = self.desktop.news((), t, (input_desktop.clone(), locked));
        Ok(news.then(|| {
            Line::Desktop(Desktop {
                t,
                ended: Some(api.now()),
                input_desktop,
                locked,
            })
        }))
    }

    /// Reads the foreground, for an event at `t`.
    pub fn look(&mut self, api: &mut impl Windows, t: WorldTime) -> Option<Line> {
        let front = api.foreground();
        self.foreground.news((), t, front).then(|| {
            Line::Foreground(Foreground {
                t,
                ended: Some(api.now()),
                hwnd: front.hwnd,
                tid: front.tid,
                gui_thread: front.gui_thread,
            })
        })
    }

    /// Reads each of these windows, its ancestors and its owner, with its
    /// thread and its process, for events at these times.
    pub fn read(&mut self, api: &mut impl Windows, named: BTreeMap<Hwnd, WorldTime>) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut waiting = in_order(named);
        waiting.reverse();
        let mut read = BTreeSet::new();
        while let Some((t, hwnd)) = waiting.pop() {
            if !read.insert(hwnd) {
                continue;
            }
            let last = self.windows.last(&hwnd).and_then(Option::as_ref);
            let found = api.window(hwnd, last.is_some_and(|last| last.uia_server_side));
            if let Some(window) = &found {
                let above = window.parent.iter().chain(&window.owner);
                waiting.extend(above.map(|above| (t, *above)));
                lines.extend(self.thread(api, t, window.tid));
                lines.extend(self.process(api, t, window.pid));
            }
            if self.windows.news(hwnd, t, found.clone()) {
                let ended = Some(api.now());
                let what = Subject::Window(hwnd);
                lines.push(match found {
                    Some(window) => Line::Window(Window { t, ended, ..window }),
                    None => Line::Gone(Gone { t, ended, what }),
                });
            }
        }
        lines
    }

    fn thread(&mut self, api: &mut impl Windows, t: WorldTime, tid: u32) -> Option<Line> {
        let gui_thread = api.thread(tid);
        self.threads.news(tid, t, gui_thread).then(|| {
            Line::Thread(Thread {
                t,
                ended: Some(api.now()),
                tid,
                gui_thread,
            })
        })
    }

    /// A process says the same until it exits, so it is asked once.
    fn process(&mut self, api: &mut impl Windows, t: WorldTime, pid: u32) -> Option<Line> {
        let known = self.processes.last(&pid).cloned();
        let process = known.or_else(|| api.process(pid))?;
        let news = self.processes.news(pid, t, process.clone());
        let ended = Some(api.now());
        news.then_some(Line::Process(Process {
            t,
            ended,
            ..process
        }))
    }

    /// The processes that exited since the last look.
    pub fn exits(&mut self, api: &mut impl Windows) -> Vec<Line> {
        let t = api.now();
        let exited = self.processes.end(|pid| api.exited(*pid));
        let lines = exited.into_iter().map(|process| {
            Line::Process(Process {
                t,
                event: ProcessEvent::Exit,
                ..process
            })
        });
        lines.collect()
    }

    /// The reader's in-process helper registered in a process.
    pub fn helped(&mut self, api: &mut impl Windows, pid: u32) -> Option<Line> {
        let t = api.now();
        let known = self.processes.last(&pid).cloned();
        let process = Process {
            helper: Helper::Registered,
            ..known.or_else(|| api.process(pid))?
        };
        self.processes.say(pid, t, process.clone());
        Some(Line::Process(Process { t, ..process }))
    }
}
