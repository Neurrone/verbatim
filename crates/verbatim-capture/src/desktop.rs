//! What Windows itself answers ([`Windows`]), by `verbatim-win32`'s reads
//! where it has them, and the machine's facts.

use std::collections::BTreeMap;

use verbatim_process::session;
use verbatim_win32::window as win32;
use verbatim_world::format::{GuiThread, Helper, Hwnd, Process, ProcessEvent, Window, WorldTime};
use windows::Win32::Foundation::{FILETIME, HANDLE, HGLOBAL, HWND, LPARAM, WAIT_TIMEOUT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard,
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
use windows::Win32::UI::Controls::EM_GETSEL;
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetDlgCtrlID, GetGUIThreadInfo,
    GetWindowLongW, GetWindowThreadProcessId, InternalGetWindowText, IsHungAppWindow,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETTEXT,
};
use windows::core::{Owned, PWSTR, Result};

use crate::clock::Clock;
use crate::facts::{Answer, Front, Windows};

mod machine;

pub use machine::{header, people};

/// How long a message waits for its answer, in milliseconds.
const TIMEOUT: u32 = 2000;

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

/// A handle as `verbatim-win32` takes it.
fn raw(hwnd: Hwnd) -> isize {
    handle(hwnd).0.addr().cast_signed()
}

/// A handle as `verbatim-win32` answers it, none for 0.
fn answered(handle: isize) -> Option<Hwnd> {
    (handle != 0).then_some(Hwnd(handle.cast_unsigned() as u64))
}

/// This machine's Windows.
pub struct Machine {
    clock: Clock,
    /// The processes asked about, held so that none's id is another's.
    processes: BTreeMap<u32, Owned<HANDLE>>,
}

impl Machine {
    /// This machine's Windows, its times on this clock.
    #[must_use]
    pub fn new(clock: Clock) -> Self {
        Self {
            clock,
            processes: BTreeMap::new(),
        }
    }
}

impl Windows for Machine {
    fn now(&self) -> WorldTime {
        self.clock.now()
    }

    fn foreground(&mut self) -> Front {
        let hwnd = answered(win32::foreground_window_handle());
        let tid = hwnd.map(|hwnd| owner(handle(hwnd)).0);
        Front {
            hwnd,
            tid: tid.filter(|tid| *tid != 0),
            // Thread 0 is the foreground's, whichever it is.
            gui_thread: gui_thread(0),
        }
    }

    fn thread(&mut self, tid: u32) -> GuiThread {
        gui_thread(tid)
    }

    fn window(&mut self, hwnd: Hwnd, served: bool) -> Option<Window> {
        facts(hwnd, served)
    }

    fn process(&mut self, pid: u32) -> Option<Process> {
        let (held, process) = process(pid)?;
        self.processes.insert(pid, held);
        Some(process)
    }

    fn exited(&mut self, pid: u32) -> bool {
        let Some(held) = self.processes.get(&pid) else {
            return false;
        };
        // SAFETY: the live handle held here; a wait of 0 only asks.
        let exited = unsafe { WaitForSingleObject(**held, 0) } != WAIT_TIMEOUT;
        if exited {
            self.processes.remove(&pid);
        }
        exited
    }

    fn session(&mut self) -> Result<(String, bool)> {
        // Only the secure desktop cannot be opened.
        let secure = || "Winlogon".to_owned();
        let desktop = session::current()?.input_desktop_name;
        Ok((desktop.unwrap_or_else(secure), locked()?))
    }

    fn send(&mut self, hwnd: Hwnd, msg: u32, wparam: u64) -> Option<Answer> {
        let window = handle(hwnd);
        let wparam = usize::try_from(wparam).ok()?;
        match msg {
            WM_GETTEXT => {
                let mut text = vec![0_u16; wparam];
                let to = text.as_mut_ptr().expose_provenance().cast_signed();
                let copied = ask(window, msg, wparam, to)?;
                text.truncate(usize::try_from(copied).ok()? + 1);
                let bytes = text.iter().flat_map(|unit| unit.to_le_bytes());
                Some((copied as i64, Some(bytes.collect())))
            }
            EM_GETSEL => {
                let (mut start, mut end) = (0_u32, 0_u32);
                let from = (&raw mut start).expose_provenance();
                let to = (&raw mut end).expose_provenance().cast_signed();
                let packed = ask(window, msg, from, to)?;
                let selection = [start.to_le_bytes(), end.to_le_bytes()].concat();
                Some((packed as i64, Some(selection)))
            }
            _ => Some((ask(window, msg, wparam, 0)? as i64, None)),
        }
    }

    fn clipboard_number(&mut self) -> u32 {
        // SAFETY: a local call with no arguments.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn clipboard(&mut self) -> Result<(Option<String>, u32)> {
        // SAFETY: no window is named; it is closed below.
        unsafe { OpenClipboard(None) }?;
        let text = clipboard_text();
        // After the text, which an application may have made only now.
        let number = self.clipboard_number();
        // SAFETY: opened above.
        unsafe { CloseClipboard() }?;
        Ok((text?, number))
    }
}

/// A message's answer, none when its window does not answer.
fn ask(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let mut answer = 0;
    // SAFETY: the messages sent here write at most to the buffers their
    // parameters name, which outlive the call; the system carries these to
    // another process and back.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            TIMEOUT,
            Some(&raw mut answer),
        )
    };
    (sent.0 != 0).then_some(answer.cast_signed())
}

/// A window's thread and process, 0 for one that went.
fn owner(hwnd: HWND) -> (u32, u32) {
    let mut pid = 0;
    // SAFETY: a local out-parameter; any handle is tolerated.
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    (tid, pid)
}

/// A window's facts, none for one that went. `served` is whether it is known
/// to have a server-side provider, which is asked of the window, by a
/// message, only until it says so: Windows can wrongly answer no.
fn facts(hwnd: Hwnd, served: bool) -> Option<Window> {
    let (window, number) = (handle(hwnd), raw(hwnd));
    if !win32::window_exists(number) {
        return None;
    }
    // `verbatim-win32`'s own answers none for a text of spaces.
    let mut text = [0; 512];
    // SAFETY: the buffer outlives the call; any handle is tolerated.
    let length = unsafe { InternalGetWindowText(window, &mut text) };
    let length = usize::try_from(length).unwrap_or(0);
    // It fails only once the window went.
    let rect = win32::rect(number)?;
    // SAFETY: a local call, as are those below; any handle is tolerated.
    let hung = unsafe { IsHungAppWindow(window) }.as_bool();
    let (tid, pid) = owner(window);
    Some(Window {
        t: WorldTime(0),
        ended: None,
        hwnd,
        class: win32::window_class_name(number),
        text: String::from_utf16_lossy(&text[..length]),
        // SAFETY: as above.
        style: unsafe { GetWindowLongW(window, GWL_STYLE) }.cast_unsigned(),
        // SAFETY: as above.
        exstyle: unsafe { GetWindowLongW(window, GWL_EXSTYLE) }.cast_unsigned(),
        // SAFETY: as above.
        control_id: unsafe { GetDlgCtrlID(window) },
        parent: answered(win32::parent(number)),
        owner: answered(win32::related(number, GW_OWNER)),
        pid,
        tid,
        visible: win32::window_is_visible(number),
        enabled: win32::is_enabled(number),
        rect: [rect.left, rect.top, rect.right, rect.bottom],
        hung,
        // SAFETY: a message to a window that answers.
        uia_server_side: served || (!hung && unsafe { UiaHasServerSideProvider(window) }.as_bool()),
        ghost: win32::ghost_of(number).and_then(answered),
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
fn process(pid: u32) -> Option<(Owned<HANDLE>, Process)> {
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
        t: WorldTime(0),
        ended: None,
        pid,
        created,
        identity,
        event: ProcessEvent::Start,
        helper: Helper::Absent,
        product: string("ProductName"),
        version: string("ProductVersion"),
        architecture,
        image,
    };
    Some((held, process))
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

/// The open clipboard's text, none when it holds none.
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
    use verbatim_world::format::{Line, Subject};
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

    use super::*;
    use crate::facts::Facts;
    use crate::testing::control;

    #[test]
    fn a_windows_facts_are_written_when_they_change() {
        let control = control();
        let hwnd = window(control).expect("a handle");
        let mut machine = Machine::new(Clock::start());
        let mut facts = Facts::default();
        let mut read = || {
            let t = machine.now();
            facts.read(&mut machine, BTreeMap::from([(hwnd, t)]))
        };
        let lines = read();
        let process = lines.iter().find_map(|line| match line {
            Line::Process(process) if process.pid == std::process::id() => Some(process),
            _ => None,
        });
        let process = process.expect("this process");
        let own = std::env::current_exe().expect("this program");
        assert_eq!(process.image, own.to_string_lossy());
        let edit = lines.iter().find_map(|line| match line {
            Line::Window(window) if window.hwnd == hwnd => Some(window),
            _ => None,
        });
        let edit = edit.expect("the control");
        assert_eq!((edit.class.as_str(), edit.pid), ("Edit", process.pid));
        assert!(read().is_empty());
        // SAFETY: the window made above, on its own thread.
        unsafe { DestroyWindow(control) }.expect("it goes");
        let lines = read();
        let [Line::Gone(gone)] = lines.as_slice() else {
            panic!("{lines:?}");
        };
        assert_eq!(gone.what, Subject::Window(hwnd));
    }
}
