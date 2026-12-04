//! What Windows itself answers: windows, processes, the foreground, the
//! input desktop, the clipboard and the machine's facts. All but one of the
//! calls are local.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_world::format::{
    Desktop, Foreground, Gone, GuiThread, Helper, Hwnd, Line, Process, ProcessEvent, Subject,
    Thread, Window, WorldTime,
};
use verbatim_world::profile_owner;
use windows::Win32::Foundation::{FILETIME, HANDLE, HGLOBAL, HWND, RECT, WAIT_TIMEOUT};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
};
use windows::Win32::System::Threading::{
    GetProcessInformation, GetProcessTimes, OpenProcess, PROCESS_MACHINE_INFORMATION,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    ProcessMachineTypeInfo, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::Accessibility::UiaHasServerSideProvider;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_PARENT, GUITHREADINFO, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetDlgCtrlID, GetForegroundWindow, GetGUIThreadInfo, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, InternalGetWindowText, IsHungAppWindow, IsWindow, IsWindowVisible,
};
use windows::core::{Owned, PWSTR, Result};

mod machine;

pub use machine::machine;

/// A window's handle.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "Verbatim runs on 64-bit Windows alone"
)]
pub fn handle(hwnd: Hwnd) -> HWND {
    HWND(std::ptr::with_exposed_provenance_mut(hwnd.0 as usize))
}

/// A handle as the recording has it, none for a null one.
#[must_use]
pub fn window(hwnd: HWND) -> Option<Hwnd> {
    (!hwnd.0.is_null()).then(|| Hwnd(hwnd.0.expose_provenance() as u64))
}

/// What was written of Windows so far. Each fact is written again only when
/// it changed.
#[derive(Default)]
pub struct Facts {
    windows: BTreeMap<Hwnd, Window>,
    processes: BTreeMap<u32, (Owned<HANDLE>, Process)>,
    threads: BTreeMap<u32, GuiThread>,
    foreground: Option<(Option<Hwnd>, GuiThread)>,
    desktop: Option<(String, bool)>,
}

impl Facts {
    /// The foreground window.
    #[must_use]
    pub fn foreground(&self) -> Option<Hwnd> {
        self.foreground.and_then(|foreground| foreground.0)
    }

    /// The window with the keyboard focus.
    #[must_use]
    pub fn focus(&self) -> Option<Hwnd> {
        self.foreground.and_then(|foreground| foreground.1.focus)
    }

    /// The input desktop and the foreground, at `t`.
    ///
    /// # Errors
    ///
    /// When Windows does not say whether the session is locked.
    pub fn session(&mut self, t: WorldTime) -> Result<Vec<Line>> {
        let mut lines = Vec::new();
        let session = verbatim_process::session::current()?;
        // Only the secure desktop cannot be opened.
        let secure = || "Winlogon".to_owned();
        let desktop = session.input_desktop_name.unwrap_or_else(secure);
        let desktop = (desktop, locked()?);
        if self.desktop.as_ref() != Some(&desktop) {
            lines.push(Line::Desktop(Desktop {
                t,
                input_desktop: desktop.0.clone(),
                locked: desktop.1,
            }));
            self.desktop = Some(desktop);
        }
        Ok(lines)
    }

    /// The foreground, at `t`.
    pub fn look(&mut self, t: WorldTime) -> Option<Line> {
        // SAFETY: a local call with no arguments.
        let front = unsafe { GetForegroundWindow() };
        let (tid, _) = owner(front);
        // Thread 0 is the foreground's, whichever it is.
        let gui_thread = gui_thread(0);
        let front = (window(front), gui_thread);
        (self.foreground != Some(front)).then(|| {
            self.foreground = Some(front);
            Line::Foreground(Foreground {
                t,
                hwnd: front.0,
                tid: (tid != 0).then_some(tid),
                gui_thread,
            })
        })
    }

    /// The facts of each of these windows, its ancestors and its owner, with
    /// its thread's and its process's, at `t`.
    pub fn read(&mut self, t: WorldTime, named: BTreeSet<Hwnd>) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut waiting: Vec<Hwnd> = named.into_iter().collect();
        let mut read = BTreeSet::new();
        while let Some(hwnd) = waiting.pop() {
            if !read.insert(hwnd) {
                continue;
            }
            let server = self.windows.get(&hwnd).map(|last| last.uia_server_side);
            let Some(now) = facts(hwnd, t, server == Some(true)) else {
                if self.windows.remove(&hwnd).is_some() {
                    let what = Subject::Window(hwnd);
                    lines.push(Line::Gone(Gone { t, what }));
                }
                continue;
            };
            waiting.extend(now.parent.iter().chain(&now.owner));
            self.thread(t, now.tid, &mut lines);
            if !self.processes.contains_key(&now.pid)
                && let Some((held, process)) = process(t, now.pid)
            {
                lines.push(Line::Process(process.clone()));
                self.processes.insert(now.pid, (held, process));
            }
            let last = self.windows.get(&hwnd);
            if last.is_none_or(|last| Window { t, ..last.clone() } != now) {
                self.windows.insert(hwnd, now.clone());
                lines.push(Line::Window(now));
            }
        }
        lines
    }

    fn thread(&mut self, t: WorldTime, tid: u32, lines: &mut Vec<Line>) {
        let gui_thread = gui_thread(tid);
        if self.threads.insert(tid, gui_thread) != Some(gui_thread) {
            lines.push(Line::Thread(Thread { t, tid, gui_thread }));
        }
    }

    /// The processes that exited since the last look, at `t`.
    pub fn exits(&mut self, t: WorldTime) -> Vec<Line> {
        let exited = self.processes.extract_if(.., |_, (held, _)| {
            // SAFETY: the live handle held here; a wait of 0 only asks.
            let waited = unsafe { WaitForSingleObject(**held, 0) };
            waited != WAIT_TIMEOUT
        });
        let lines = exited.map(|(_, (_, process))| {
            Line::Process(Process {
                t,
                event: ProcessEvent::Exit,
                ..process
            })
        });
        lines.collect()
    }

    /// The reader's in-process helper registered in a process, at `t`.
    pub fn helped(&mut self, t: WorldTime, pid: u32) -> Option<Line> {
        let (held, process) = match self.processes.remove(&pid) {
            Some(known) => known,
            None => process(t, pid)?,
        };
        let helper = Helper::Registered;
        let process = Process {
            t,
            helper,
            ..process
        };
        self.processes.insert(pid, (held, process.clone()));
        Some(Line::Process(process))
    }
}

/// A window's thread and process, 0 for one that went.
fn owner(hwnd: HWND) -> (u32, u32) {
    let mut pid = 0;
    // SAFETY: a local out-parameter; any handle is tolerated.
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    (tid, pid)
}

/// A window's facts, none for one that went. `server` is whether it is known
/// to have a server-side provider, which is asked of the window, by a
/// message, only until it says so: Windows can wrongly answer no.
fn facts(hwnd: Hwnd, t: WorldTime, server: bool) -> Option<Window> {
    let window = handle(hwnd);
    // SAFETY: any handle is tolerated, as it is by every call below.
    if !unsafe { IsWindow(Some(window)) }.as_bool() {
        return None;
    }
    let (mut class, mut text) = ([0; 256], [0; 512]);
    // SAFETY: the buffer outlives the call.
    let class_length = unsafe { GetClassNameW(window, &mut class) };
    // SAFETY: as above.
    let text_length = unsafe { InternalGetWindowText(window, &mut text) };
    let string = |buffer: &[u16], length: i32| {
        let length = usize::try_from(length).unwrap_or(0);
        String::from_utf16_lossy(&buffer[..length])
    };
    // SAFETY: a local read.
    let style = unsafe { GetWindowLongW(window, GWL_STYLE) }.cast_unsigned();
    // SAFETY: as above.
    let exstyle = unsafe { GetWindowLongW(window, GWL_EXSTYLE) }.cast_unsigned();
    let mut rect = RECT::default();
    // SAFETY: a local out-parameter. It fails only once the window went.
    unsafe { GetWindowRect(window, &raw mut rect) }.ok()?;
    // SAFETY: a local call.
    let hung = unsafe { IsHungAppWindow(window) }.as_bool();
    let (tid, pid) = owner(window);
    Some(Window {
        t,
        hwnd,
        class: string(&class, class_length),
        text: string(&text, text_length),
        style,
        exstyle,
        // SAFETY: a local call.
        control_id: unsafe { GetDlgCtrlID(window) },
        // SAFETY: as above.
        parent: self::window(unsafe { GetAncestor(window, GA_PARENT) }),
        // SAFETY: as above.
        owner: unsafe { GetWindow(window, GW_OWNER) }
            .ok()
            .and_then(self::window),
        pid,
        tid,
        // SAFETY: as above.
        visible: unsafe { IsWindowVisible(window) }.as_bool(),
        // SAFETY: as above.
        enabled: unsafe { IsWindowEnabled(window) }.as_bool(),
        rect: [rect.left, rect.top, rect.right, rect.bottom],
        hung,
        // SAFETY: a message to a window that answers.
        uia_server_side: server || (!hung && unsafe { UiaHasServerSideProvider(window) }.as_bool()),
        ghost: verbatim_win32::window::ghost_of(window.0.addr().cast_signed())
            .map(|ghost| Hwnd(ghost.cast_unsigned() as u64)),
    })
}

/// A structure's size, as Windows takes it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "each structure is a few bytes"
)]
fn size_of_it<T>() -> u32 {
    size_of::<T>() as u32
}

fn gui_thread(tid: u32) -> GuiThread {
    let mut info = GUITHREADINFO {
        cbSize: size_of_it::<GUITHREADINFO>(),
        ..GUITHREADINFO::default()
    };
    // SAFETY: a local out-parameter with its size set. A thread without
    // windows fails, with nothing in it.
    let _ = unsafe { GetGUIThreadInfo(tid, &raw mut info) };
    GuiThread {
        active: window(info.hwndActive),
        focus: window(info.hwndFocus),
        capture: window(info.hwndCapture),
        caret: window(info.hwndCaret),
        menu_owner: window(info.hwndMenuOwner),
        flags: info.flags.0,
    }
}

/// A process as it is now, with a handle that keeps its id its own; none for
/// one that this one may not ask about.
fn process(t: WorldTime, pid: u32) -> Option<(Owned<HANDLE>, Process)> {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
    // SAFETY: no pointer is passed.
    let opened = unsafe { OpenProcess(access, false, pid) }.ok()?;
    // SAFETY: the handle just opened, closed once by this owner.
    let held = unsafe { Owned::new(opened) };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: a live handle and four local out-parameters.
    unsafe { GetProcessTimes(*held, created, exited, kernel, user) }.ok()?;
    let mut image = [0; 1024];
    let mut length = u32::try_from(image.len()).ok()?;
    let buffer = PWSTR(image.as_mut_ptr());
    // SAFETY: a live handle, and a buffer of the length given.
    unsafe { QueryFullProcessImageNameW(*held, PROCESS_NAME_WIN32, buffer, &raw mut length) }
        .ok()?;
    let image = String::from_utf16_lossy(&image[..length as usize]);
    let mut machine = PROCESS_MACHINE_INFORMATION::default();
    let size = size_of_it::<PROCESS_MACHINE_INFORMATION>();
    // SAFETY: a live handle, and a local out-parameter of the size given.
    unsafe {
        GetProcessInformation(
            *held,
            ProcessMachineTypeInfo,
            (&raw mut machine).cast(),
            size,
        )
    }
    .ok()?;
    let architecture = match machine.ProcessMachine {
        IMAGE_FILE_MACHINE_AMD64 => "x64".to_owned(),
        IMAGE_FILE_MACHINE_ARM64 => "arm64".to_owned(),
        IMAGE_FILE_MACHINE_I386 => "x86".to_owned(),
        other => format!("{:#x}", other.0),
    };
    let file = image.rsplit('\\').next().unwrap_or(&image);
    let identity = file.strip_suffix(".exe").unwrap_or(file).to_lowercase();
    let version = machine::FileVersion::of(&image);
    let string = |name| version.as_ref().and_then(|version| version.string(name));
    let created = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
    let process = Process {
        t,
        pid,
        created,
        identity,
        event: ProcessEvent::Start,
        helper: Helper::Absent,
        product: string("ProductName"),
        version: string("ProductVersion"),
        architecture,
        image: nobodys(image),
    };
    Some((held, process))
}

/// A path with the account whose profile folder it is in written as `user`:
/// an application installed for one account has no other place, and no
/// reader speaks the path (Claude, 2026-12-04).
fn nobodys(path: String) -> String {
    match profile_owner(&path) {
        Some(owner) => path.replacen(&format!("\\{owner}\\"), "\\user\\", 1),
        None => path,
    }
}

/// Whether the session is locked.
fn locked() -> Result<bool> {
    let (mut buffer, mut length) = (PWSTR::null(), 0);
    let session = WTS_CURRENT_SESSION;
    // SAFETY: two local out-parameters.
    unsafe {
        WTSQuerySessionInformationW(
            None,
            session,
            WTSSessionInfoEx,
            &raw mut buffer,
            &raw mut length,
        )
    }?;
    // SAFETY: the call answered this structure, allocated for it.
    let info = unsafe { buffer.0.cast::<WTSINFOEXW>().read_unaligned() };
    // SAFETY: the structure's one level, 1.
    let flags = unsafe { info.Data.WTSInfoExLevel1.SessionFlags };
    // SAFETY: what the call allocated, freed once.
    unsafe { WTSFreeMemory(buffer.0.cast()) };
    Ok(flags.cast_unsigned() == WTS_SESSIONSTATE_LOCK)
}

/// The clipboard's text, none when it holds none.
///
/// # Errors
///
/// When another program holds the clipboard.
pub fn clipboard() -> Result<Option<String>> {
    // SAFETY: no window is named; it is closed below.
    unsafe { OpenClipboard(None) }?;
    let text = clipboard_text();
    // SAFETY: opened above.
    unsafe { CloseClipboard() }?;
    text
}

fn clipboard_text() -> Result<Option<String>> {
    let format = u32::from(CF_UNICODETEXT.0);
    // SAFETY: a local call.
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    // SAFETY: the clipboard is open; the memory stays its own.
    let memory = HGLOBAL(unsafe { GetClipboardData(format) }?.0);
    // SAFETY: the clipboard's memory, unlocked below.
    let text = unsafe { GlobalLock(memory) }.cast::<u16>();
    if text.is_null() {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: as above.
    let length = unsafe { GlobalSize(memory) } / size_of::<u16>();
    // SAFETY: the memory is locked and this long.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    let end = text.iter().position(|unit| *unit == 0).unwrap_or(length);
    let text = String::from_utf16_lossy(&text[..end]);
    // SAFETY: locked above. It answers an error for the last unlock.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

    use super::*;
    use crate::testing::control;

    #[test]
    fn a_windows_facts_are_written_when_they_change() {
        let control = control();
        let hwnd = window(control).expect("a handle");
        let mut facts = Facts::default();
        let named = BTreeSet::from([hwnd]);
        let lines = facts.read(WorldTime(10), named.clone());
        let process = lines.iter().find_map(|line| match line {
            Line::Process(process) if process.pid == std::process::id() => Some(process),
            _ => None,
        });
        let process = process.expect("this process");
        assert_eq!(profile_owner(&process.image), None);
        let edit = lines.iter().find_map(|line| match line {
            Line::Window(window) if window.hwnd == hwnd => Some(window),
            _ => None,
        });
        let edit = edit.expect("the control");
        assert_eq!((edit.class.as_str(), edit.pid), ("Edit", process.pid));
        assert!(facts.read(WorldTime(20), named.clone()).is_empty());
        // SAFETY: the window made above, on its own thread.
        unsafe { DestroyWindow(control) }.expect("it goes");
        let lines = facts.read(WorldTime(30), named);
        let [Line::Gone(gone)] = lines.as_slice() else {
            panic!("{lines:?}");
        };
        assert_eq!(gone.what, Subject::Window(hwnd));
    }

    #[test]
    fn a_path_names_no_account() {
        let path = r"C:@Users@someone@AppData@Local@app.exe".replace('@', "\\");
        assert_eq!(nobodys(path.clone()), path.replace("someone", "user"));
    }
}
