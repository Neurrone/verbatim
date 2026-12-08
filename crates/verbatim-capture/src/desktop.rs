//! What Windows itself answers ([`Windows`]), and the machine's facts. Each
//! is Windows' own call: a mistake in Verbatim's reads is found when a world
//! is replayed, so none may be in the world.

use std::collections::BTreeMap;

use verbatim_world::format::{GuiThread, Helper, Hwnd, Process, ProcessEvent, Window, WorldTime};
use windows::Win32::Foundation::{
    E_ACCESSDENIED, E_UNEXPECTED, FILETIME, HANDLE, HGLOBAL, HWND, LPARAM, RECT, WAIT_TIMEOUT,
    WPARAM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::StationsAndDesktops::{
    DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop,
    UOI_NAME,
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
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_PARENT, GUITHREADINFO, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetDlgCtrlID, GetForegroundWindow, GetGUIThreadInfo, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, InternalGetWindowText, IsHungAppWindow, IsWindow, IsWindowVisible,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETTEXT,
};
use windows::core::{Error, HRESULT, Owned, PWSTR, Result, s, w};

use crate::clock::Clock;
use crate::facts::{Answer, Front, Windows};
use crate::widths::{count, narrow, wide, wide_signed};

mod machine;

pub use machine::header;

/// How long a message waits for its answer, in milliseconds.
const TIMEOUT: u32 = 2000;

/// A window's handle.
#[must_use]
pub fn handle(hwnd: Hwnd) -> HWND {
    HWND(std::ptr::with_exposed_provenance_mut(narrow(hwnd.0)))
}

/// A handle as the recording has it, none for a null one.
#[must_use]
pub fn window(hwnd: HWND) -> Option<Hwnd> {
    (!hwnd.0.is_null()).then(|| Hwnd(wide(hwnd.0.expose_provenance())))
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
        // SAFETY: a local call with no arguments.
        let hwnd = window(unsafe { GetForegroundWindow() });
        let tid = hwnd.map(|hwnd| owner(handle(hwnd)).0);
        let tid = tid.filter(|tid| *tid != 0);
        Front {
            hwnd,
            tid,
            // That window's, since another may be in front by now. With none
            // in front, thread 0 is the foreground's, whichever it is.
            gui_thread: gui_thread(tid.unwrap_or(0)),
        }
    }

    fn thread(&mut self, tid: u32) -> GuiThread {
        gui_thread(tid)
    }

    fn window(&mut self, hwnd: Hwnd, served: bool) -> Option<Window> {
        facts(hwnd, served)
    }

    fn process(&mut self, pid: u32) -> Option<Process> {
        match process(pid) {
            Ok((held, process)) => {
                self.processes.insert(pid, held);
                Some(process)
            }
            // Nothing tells when it exits: it is the system's own.
            Err(error) => match error.code() {
                E_ACCESSDENIED => refused(pid, E_ACCESSDENIED),
                // Any other failure records no process.
                _ => None,
            },
        }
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
        Ok((input_desktop()?, locked()?))
    }

    fn send(&mut self, hwnd: Hwnd, msg: u32, wparam: u64) -> Option<Answer> {
        let window = handle(hwnd);
        let wparam = usize::try_from(wparam).ok()?;
        match msg {
            WM_GETTEXT => {
                let mut text = vec![0_u16; wparam];
                let to = text.as_mut_ptr().expose_provenance().cast_signed();
                let copied = ask(window, msg, wparam, to)?;
                text.truncate(usize::try_from(copied).ok()?.checked_add(1)?);
                let bytes = text.iter().flat_map(|unit| unit.to_le_bytes());
                Some((wide_signed(copied), Some(bytes.collect())))
            }
            EM_GETSEL => {
                let (mut start, mut end) = (0_u32, 0_u32);
                let from = (&raw mut start).expose_provenance();
                let to = (&raw mut end).expose_provenance().cast_signed();
                let packed = ask(window, msg, from, to)?;
                let selection = [start.to_le_bytes(), end.to_le_bytes()].concat();
                Some((wide_signed(packed), Some(selection)))
            }
            _ => Some((wide_signed(ask(window, msg, wparam, 0)?), None)),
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
pub(crate) fn owner(hwnd: HWND) -> (u32, u32) {
    let mut pid = 0;
    // SAFETY: a local out-parameter; any handle is tolerated.
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    (tid, pid)
}

/// A window's facts, none for one that went. `served` is whether it is known
/// to have a server-side provider, which is asked of the window, by a
/// message, only until it says so: Windows can wrongly answer no.
fn facts(hwnd: Hwnd, served: bool) -> Option<Window> {
    let it = handle(hwnd);
    // SAFETY: a local call, as are those below; any handle is tolerated.
    if !unsafe { IsWindow(Some(it)) }.as_bool() {
        return None;
    }
    let (mut text, mut class) = ([0; 512], [0; 256]);
    // SAFETY: as above; the buffer outlives the call.
    let length = unsafe { InternalGetWindowText(it, &mut text) };
    let length = usize::try_from(length).unwrap_or(0);
    let mut rect = RECT::default();
    // It and the class fail only once the window went.
    // SAFETY: as above, with a local out-parameter.
    unsafe { GetWindowRect(it, &raw mut rect) }.ok()?;
    // SAFETY: as above; the buffer outlives the call.
    let named = usize::try_from(unsafe { GetClassNameW(it, &mut class) }).ok()?;
    // SAFETY: as above.
    let hung = unsafe { IsHungAppWindow(it) }.as_bool();
    let (tid, pid) = owner(it);
    Some(Window {
        t: WorldTime(0),
        ended: None,
        hwnd,
        class: String::from_utf16_lossy(class.get(..named)?),
        text: String::from_utf16_lossy(text.get(..length)?),
        // SAFETY: as above.
        style: unsafe { GetWindowLongW(it, GWL_STYLE) }.cast_unsigned(),
        // SAFETY: as above.
        exstyle: unsafe { GetWindowLongW(it, GWL_EXSTYLE) }.cast_unsigned(),
        // SAFETY: as above.
        control_id: unsafe { GetDlgCtrlID(it) },
        // SAFETY: as above.
        parent: window(unsafe { GetAncestor(it, GA_PARENT) }),
        // It fails when there is none.
        // SAFETY: as above.
        owner: unsafe { GetWindow(it, GW_OWNER) }.ok().and_then(window),
        pid,
        tid,
        // SAFETY: as above.
        visible: unsafe { IsWindowVisible(it) }.as_bool(),
        // SAFETY: as above.
        enabled: unsafe { IsWindowEnabled(it) }.as_bool(),
        rect: [rect.left, rect.top, rect.right, rect.bottom],
        hung,
        // SAFETY: a message to a window that answers.
        uia_server_side: served || (!hung && unsafe { UiaHasServerSideProvider(it) }.as_bool()),
        ghost: ghost(it),
    })
}

/// The window Windows shows in place of one that does not answer, by a
/// function of user32 that has no declaration.
fn ghost(hung: HWND) -> Option<Hwnd> {
    type Function = unsafe extern "system" fn(HWND) -> HWND;
    // SAFETY: user32 is loaded for good in a process that has windows.
    let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
    // SAFETY: a lookup by name in a loaded module.
    let function = unsafe { GetProcAddress(user32, s!("GhostWindowFromHungWindow")) }?;
    // SAFETY: it takes a window's handle and answers one.
    let function =
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Function>(function) };
    // SAFETY: any handle is tolerated.
    window(unsafe { function(hung) })
}

/// The name of the desktop that has the input.
fn input_desktop() -> Result<String> {
    // SAFETY: no pointer is passed.
    let opened = unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) };
    let Ok(opened) = opened else {
        // Only the secure desktop cannot be opened.
        return Ok("Winlogon".to_owned());
    };
    // SAFETY: the handle just opened, closed once by this owner.
    let desktop = unsafe { Owned::new(opened) };
    let mut name = [0_u16; 256];
    let size = u32::try_from(size_of_val(&name)).unwrap_or(0);
    // SAFETY: a live handle, and a buffer of the size given.
    unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size,
            None,
        )
    }?;
    Ok(String::from_utf16_lossy(until_null(&name)))
}

/// A buffer up to its first null, the whole of it with none.
pub(crate) fn until_null(buffer: &[u16]) -> &[u16] {
    let end = buffer.iter().position(|unit| *unit == 0);
    buffer.split_at(end.unwrap_or(buffer.len())).0
}

/// A structure's size, as Windows takes it. A structure of 4 GB or more
/// fails to build.
const fn size_of_it<T>() -> u32 {
    const {
        let [a, b, c, d, rest @ ..] = size_of::<T>().to_le_bytes();
        assert!(
            matches!(rest, [0, 0, 0, 0]),
            "a structure Windows takes is smaller than 4 GB"
        );
        u32::from_le_bytes([a, b, c, d])
    }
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

/// A process that Windows does not open for this one, by what its list of
/// every process says.
fn refused(pid: u32, error: HRESULT) -> Option<Process> {
    // SAFETY: no pointer is passed.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    // SAFETY: the handle just opened, closed once by this owner.
    let list = unsafe { Owned::new(list) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of_it::<PROCESSENTRY32W>(),
        ..PROCESSENTRY32W::default()
    };
    // SAFETY: a live list, and a structure with its size set.
    unsafe { Process32FirstW(*list, &raw mut entry) }.ok()?;
    while entry.th32ProcessID != pid {
        // SAFETY: as above.
        unsafe { Process32NextW(*list, &raw mut entry) }.ok()?;
    }
    let name = entry.szExeFile.iter().take_while(|unit| **unit != 0);
    let image = String::from_utf16_lossy(&name.copied().collect::<Vec<_>>());
    Some(Process {
        t: WorldTime(0),
        ended: None,
        pid,
        refused: Some(error.0),
        created: None,
        identity: verbatim_win32::process::identity(&image),
        event: ProcessEvent::Start,
        helper: Helper::Absent,
        product: None,
        version: None,
        architecture: None,
        image,
    })
}

/// A process as it is now, with a handle that keeps its id its own.
fn process(pid: u32) -> Result<(Owned<HANDLE>, Process)> {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
    // SAFETY: no pointer is passed.
    let opened = unsafe { OpenProcess(access, false, pid) }?;
    // SAFETY: the handle just opened, closed once by this owner.
    let held = unsafe { Owned::new(opened) };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: a live handle and four local out-parameters.
    unsafe { GetProcessTimes(*held, created, exited, kernel, user) }?;
    let mut image = [0; 1024];
    let mut length = 1024;
    let buffer = PWSTR(image.as_mut_ptr());
    // SAFETY: a live handle, and a buffer of the length given.
    unsafe { QueryFullProcessImageNameW(*held, PROCESS_NAME_WIN32, buffer, &raw mut length) }?;
    let image = image
        .get(..count(length))
        .ok_or_else(|| Error::from(E_UNEXPECTED))?;
    let image = String::from_utf16_lossy(image);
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
    }?;
    let architecture = match machine.ProcessMachine {
        IMAGE_FILE_MACHINE_AMD64 => "x64".to_owned(),
        IMAGE_FILE_MACHINE_ARM64 => "arm64".to_owned(),
        IMAGE_FILE_MACHINE_I386 => "x86".to_owned(),
        other => format!("{:#x}", other.0),
    };
    let version = machine::FileVersion::of(&image);
    let string = |name| version.as_ref().and_then(|version| version.string(name));
    let created = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
    let process = Process {
        t: WorldTime(0),
        ended: None,
        pid,
        refused: None,
        created: Some(created),
        identity: verbatim_win32::process::identity(&image),
        event: ProcessEvent::Start,
        helper: Helper::Absent,
        product: string("ProductName"),
        version: string("ProductVersion"),
        architecture: Some(architecture),
        image,
    };
    Ok((held, process))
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
    let length = unsafe { GlobalSize(memory) } / 2;
    // SAFETY: the memory is locked and this long.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    let text = String::from_utf16_lossy(until_null(text));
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
        let mut machine = Machine::new(Clock::start().expect("a clock"));
        let mut facts = Facts::default();
        let mut read = || {
            let t = machine.now();
            facts.read(&mut machine, BTreeMap::from([(hwnd, t)]))
        };
        let lines = read();
        let process = lines.iter().find_map(|line| match line {
            Line::Process(process) if process.pid == std::process::id() => Some(process),
            Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Element(_)
            | Line::Focus(_)
            | Line::Gone(_)
            | Line::Msaa(_)
            | Line::Text(_)
            | Line::Message(_)
            | Line::Event(_)
            | Line::Key(_)
            | Line::Act(_)
            | Line::Step(_)
            | Line::End(_)
            | Line::Resumed(_)
            | Line::Reader(_)
            | Line::Say(_)
            | Line::Speech(_)
            | Line::Clipboard(_) => None,
        });
        let process = process.expect("this process");
        let own = std::env::current_exe().expect("this program");
        assert_eq!(process.image, own.to_string_lossy());
        let edit = lines.iter().find_map(|line| match line {
            Line::Window(window) if window.hwnd == hwnd => Some(window),
            Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Element(_)
            | Line::Focus(_)
            | Line::Gone(_)
            | Line::Msaa(_)
            | Line::Text(_)
            | Line::Message(_)
            | Line::Event(_)
            | Line::Key(_)
            | Line::Act(_)
            | Line::Step(_)
            | Line::End(_)
            | Line::Resumed(_)
            | Line::Reader(_)
            | Line::Say(_)
            | Line::Speech(_)
            | Line::Clipboard(_) => None,
        });
        let edit = edit.expect("the control");
        assert_eq!((edit.class.as_str(), edit.pid), ("Edit", process.pid));
        // Its parent is the system's, which refuses to open unless this
        // process is an administrator's.
        let mut processes = lines.iter().filter_map(|line| match line {
            Line::Process(process) if process.pid != edit.pid => Some(process),
            Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Element(_)
            | Line::Focus(_)
            | Line::Gone(_)
            | Line::Msaa(_)
            | Line::Text(_)
            | Line::Message(_)
            | Line::Event(_)
            | Line::Key(_)
            | Line::Act(_)
            | Line::Step(_)
            | Line::End(_)
            | Line::Resumed(_)
            | Line::Reader(_)
            | Line::Say(_)
            | Line::Speech(_)
            | Line::Clipboard(_) => None,
        });
        let system = processes.next().expect("the system's process");
        let name = system.image.rsplit('\\').next();
        assert_eq!(name, Some("csrss.exe"), "{system:?}");
        assert_eq!(system.identity, "csrss");
        assert_eq!(system.refused.is_some(), system.created.is_none());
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
