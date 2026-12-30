//! The facts of windows and processes, composed from Windows' raw answers:
//! [`WindowsApi`] and
//! [`ProcessApi`] make each call and decide nothing, and these functions
//! decide what the answers mean, for the readers' `Platform` and Core's
//! shell alike, live and in the replay. Each takes its API as
//! [`Witnessed`]. Whether a process has ended is
//! [`verbatim_windows_calls::ended`]'s to say.

use verbatim_log::{self as log, Category};
use verbatim_model::ThreadId;
use verbatim_model::class::Class;
use verbatim_model::objects::ProviderAnswer;
use verbatim_model::window::{RawWindow, ServingProcess};
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
use verbatim_windows_calls::api::{GuiThreadOf, ProcessApi, WindowOwner, WindowsApi, Witnessed};
use verbatim_windows_calls::ended::{ProcessState, process_state};
use verbatim_windows_calls::utf16::Utf16;

use verbatim_model::{Pid, WindowHandle};

use crate::platform::{
    Ancestor, CallError, GoneBy, PlainFacts, PlainRead, Style, ThreadWindows, WindowNow,
};

/// The class of a console window, whose provider is its console host.
pub const CONSOLE_WINDOW_CLASS: &str = "ConsoleWindowClass";

/// `WS_VISIBLE`.
const VISIBLE: isize = 0x1000_0000;
/// `WS_DISABLED`.
const DISABLED: isize = 0x0800_0000;
/// `ES_MULTILINE`.
const MULTILINE: isize = 0x0004;
/// `WS_EX_TOPMOST`.
const TOPMOST: u32 = 0x0000_0008;

/// An executable's file name, as a log line names a program: its `Display`
/// is the name, in quotes when it holds a space, so that a line's fields
/// stay apart. One that could not be read shows its failure's code in angle
/// brackets, which no file's name can hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExeName {
    /// The name.
    Read(String),
    /// Windows gave this code in place of the image's path.
    Unread(i32),
}

impl ExeName {
    /// The name it gives its program, `NotRead` for one that was not read.
    #[must_use]
    pub fn app_name(&self) -> AppName {
        match self {
            Self::Read(file) => app_name(file),
            Self::Unread(_) => AppName::NotRead,
        }
    }
}

impl std::fmt::Display for ExeName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(name) if name.contains(char::is_whitespace) => {
                write!(formatter, "\"{name}\"")
            }
            Self::Read(name) => formatter.write_str(name),
            Self::Unread(code) => write!(formatter, "<unread:{code}>"),
        }
    }
}

/// The name of the file `process` runs, read through `api`.
///
/// # Errors
///
/// A read's miss.
pub fn exe_name<A: ProcessApi + Witnessed>(
    api: &mut A,
    process: &A::Process,
) -> Result<ExeName, A::Miss> {
    Ok(match api.image(process)? {
        Ok(image) => ExeName::Read(file_name(&image.lossy()).to_owned()),
        Err(code) => ExeName::Unread(code),
    })
}

/// The file's name at the end of the path `image`.
fn file_name(image: &str) -> &str {
    image.rsplit('\\').next().unwrap_or(image)
}

/// Core's executable without its ending.
const CORE: &str = "verbatim-core";

/// The name the path `image` of an executable gives its program, as every
/// reader and Core's shell name it: the file's name without its last ending,
/// whatever that is, in lower case, and `verbatim` for Verbatim itself
/// (`appModuleHandler.py` 145 to 176, `getAppNameFromProcessID`).
// TODO(port): a program that hosts others is named by the one it hosts, as
// NVDA's `getAppNameFromHost` names it (`docs/roadmap/windows-builtins.md`).
fn app_name(image: &str) -> AppName {
    let file = file_name(image).to_lowercase();
    // Python's `splitext` takes no ending from the dots a name begins with.
    let ending = file.trim_start_matches('.').rsplit_once('.');
    let stem = ending
        .and_then(|(_, ending)| file.strip_suffix(ending)?.strip_suffix('.'))
        .unwrap_or(&file);
    AppName::of(if stem == CORE { "verbatim" } else { stem })
}

/// The program process `pid` runs, as Core and the readers name it: its
/// run and name; one Windows will not let this process open, or whose read
/// failed, is told as one whose facts are not read, never as ended
/// (Claude, 2026-12-07). `None` for a process that has ended.
///
/// # Errors
///
/// A read's miss.
pub fn program<A: ProcessApi + Witnessed>(
    api: &mut A,
    pid: Pid,
) -> Result<Option<Program>, A::Miss> {
    let unopenable = Program {
        key: ProcessKey::Unopenable(pid),
        name: AppName::NotRead,
    };
    Ok(match process_state(api, pid)? {
        ProcessState::Running { created, image } => Some(Program {
            key: ProcessKey::Run(ProcessRun { pid, created }),
            name: app_name(&image),
        }),
        ProcessState::Refused => Some(unopenable),
        ProcessState::Failed(code) => {
            log::handled!(
                Category::Processes,
                pid = pid.get(),
                code,
                "a process could not be read"
            );
            Some(unopenable)
        }
        ProcessState::Ended => None,
    })
}

pub use verbatim_windows_calls::api::uia::Probe as ProbeRaw;
use verbatim_windows_calls::api::uia::{Probed, probed};

/// What a window answered when it was asked for its provider: a [`ProviderAnswer`]
/// that no rule gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskedProvider {
    /// [`ProviderAnswer::Provider`].
    Provider,
    /// [`ProviderAnswer::NoProvider`].
    NoProvider,
    /// [`ProviderAnswer::TimedOut`].
    TimedOut,
    /// [`ProviderAnswer::Failed`].
    Failed,
}

impl From<AskedProvider> for ProviderAnswer {
    fn from(asked: AskedProvider) -> Self {
        match asked {
            AskedProvider::Provider => Self::Provider,
            AskedProvider::NoProvider => Self::NoProvider,
            AskedProvider::TimedOut => Self::TimedOut,
            AskedProvider::Failed => Self::Failed,
        }
    }
}

/// What a probe of `window` says of its provider.
///
/// # Errors
///
/// [`CallError::Gone`] for a window gone.
pub fn provider(window: WindowHandle, raw: ProbeRaw) -> Result<AskedProvider, CallError> {
    Ok(match probed(raw) {
        Probed::Provider => AskedProvider::Provider,
        Probed::Answered(_) => AskedProvider::NoProvider,
        Probed::TimedOut => {
            log::handled!(
                Category::Uia,
                window = window.get(),
                "the provider probe timed out; it answers timed out"
            );
            AskedProvider::TimedOut
        }
        Probed::Failed(code) => {
            log::handled!(
                Category::Uia,
                window = window.get(),
                code,
                "the provider probe failed; it answers failed"
            );
            AskedProvider::Failed
        }
        Probed::Gone => return Err(CallError::Gone(GoneBy::Check)),
    })
}

/// The process serving a window of class `class` owned by `process`: the
/// owner, but a console window's, whose owner is its client and whose
/// provider its console host, read from the client; a console window whose
/// host cannot be read is [`ServingProcess::UnreadConsole`], never the
/// client.
fn serving<A: WindowsApi + Witnessed>(
    api: &mut A,
    class: &str,
    process: Pid,
) -> Result<ServingProcess, A::Miss> {
    if class != CONSOLE_WINDOW_CLASS {
        return Ok(ServingProcess::Process(process));
    }
    Ok(api
        .console_host(&process)?
        .map_or(ServingProcess::UnreadConsole, ServingProcess::Process))
}

/// The thread that owns `window`, `None` for no window.
///
/// # Errors
///
/// A read's miss.
pub fn window_thread<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Option<ThreadId>, A::Miss> {
    Ok(api.owner(&window)?.map(|owner| owner.thread))
}

/// The window with the keyboard focus on `thread`'s thread, the
/// foreground thread's for `None`, `None` when it has none or the thread
/// cannot be read.
///
/// # Errors
///
/// A read's miss.
pub fn thread_focus<A: WindowsApi + Witnessed>(
    api: &mut A,
    thread: Option<ThreadId>,
) -> Result<Option<WindowHandle>, A::Miss> {
    let of = thread.map_or(GuiThreadOf::Foreground, GuiThreadOf::Of);
    Ok(api.gui_thread(&of)?.and_then(|windows| windows.focus))
}

/// The window that `thread`'s caret is in while it blinks, `None` when it is in
/// none or hidden, or the thread cannot be read. A local call.
///
/// # Errors
///
/// A read's miss.
pub fn blinking_caret<A: WindowsApi + Witnessed>(
    api: &mut A,
    thread: ThreadId,
) -> Result<Option<WindowHandle>, A::Miss> {
    let windows = api.gui_thread(&GuiThreadOf::Of(thread))?;
    Ok(windows.and_then(|windows| windows.blinking_caret))
}

/// The hung window a ghost window stands for, `None` for a window that is
/// no ghost.
///
/// # Errors
///
/// A read's miss.
pub fn hung_of_ghost<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Option<WindowHandle>, A::Miss> {
    api.hung_of_ghost(&window)
}

/// Whether a window can be read, by the system's judgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readability {
    /// No window has the handle.
    Gone,
    /// A ghost window stands in for it.
    Ghosted,
    /// The system reports its application hung.
    Hung,
    /// It can be read.
    Readable,
}

impl Readability {
    /// Whether the window counts as hung: hung or ghosted.
    #[must_use]
    pub const fn is_hung(self) -> bool {
        match self {
            Self::Ghosted | Self::Hung => true,
            Self::Gone | Self::Readable => false,
        }
    }
}

/// Whether `window` can be read: no window, or no longer one; a ghost
/// window stands in for it; or the system reports its application hung,
/// tested in that order.
///
/// # Errors
///
/// A read's miss.
pub fn readability<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Readability, A::Miss> {
    if !api.is_window(&window)? {
        return Ok(Readability::Gone);
    }
    hang_state(api, window)
}

/// [`readability`] of a window just found to exist.
///
/// # Errors
///
/// A read's miss.
pub fn hang_state<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Readability, A::Miss> {
    if api.ghost_of(&window)?.is_some() {
        return Ok(Readability::Ghosted);
    }
    if api.hung_app(&window)? {
        return Ok(Readability::Hung);
    }
    Ok(Readability::Readable)
}

/// A window's facts, `None` for one that does not exist.
///
/// # Errors
///
/// A read's miss.
pub fn window_facts<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Option<WindowNow>, A::Miss> {
    if !api.is_window(&window)? {
        return Ok(None);
    }
    // A read that failed as gone, like no owner thread, is the window's
    // end between the reads.
    let Some(class) = after_found(api.class_name(&window)?, Utf16::default, "class") else {
        return Ok(None);
    };
    let class = class.lossy();
    let Some(WindowOwner { thread, process }) = api.owner(&window)? else {
        return Ok(None);
    };
    let serving = serving(api, &class, process)?;
    let visible = api.visible(&window)?;
    let ex_style = after_found(api.ex_style(&window)?, || 0, "extended style");
    let style = after_found(api.style(&window)?, || 0, "style");
    let (Some(ex_style), Some(style)) = (ex_style, style) else {
        return Ok(None);
    };
    Ok(Some(WindowNow {
        raw: RawWindow {
            class: Class::of(class),
            control_id: api.control_id(&window)?,
        },
        process: serving,
        program: process,
        thread,
        visible,
        topmost: ex_style & TOPMOST != 0,
        style: Style::of(style),
    }))
}

/// Whether `window` may be a group box, by calls that send it no message:
/// its class is `Button`, its style passes NVDA's test
/// ([`Style::may_be_group_box`]) and it is visible
/// (`nvda/source/IAccessibleHandler/__init__.py` 1145 to 1148). Each is read
/// only when the ones before it hold, so a window of another class costs one
/// read.
///
/// # Errors
///
/// A read's miss.
pub fn may_be_group_box<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<bool, A::Miss> {
    let class = after_found(api.class_name(&window)?, Utf16::default, "class");
    if class.is_none_or(|class| class.lossy() != "Button") {
        return Ok(false);
    }
    let style = after_found(api.style(&window)?, || 0, "style");
    if !style.is_some_and(|style| Style::of(style).may_be_group_box()) {
        return Ok(false);
    }
    api.visible(&window)
}

/// A window read's answer once `IsWindow` found the window: `None` when it
/// failed as gone, the window having ended between the reads, and NVDA's
/// answer, `failed`, when it failed otherwise, as NVDA's class, style and
/// text reads ignore the error and keep the empty buffer or zero they got
/// (`nvda/source/winUser.py`, `getClassName`, `getWindowStyle`,
/// `getExtendedWindowStyle` and `getWindowText`).
fn after_found<T>(
    read: Result<T, i32>,
    failed: impl FnOnce() -> T,
    what: &'static str,
) -> Option<T> {
    match read {
        Ok(value) => Some(value),
        Err(INVALID_WINDOW_HANDLE) => None,
        Err(code) => {
            log::handled!(
                Category::General,
                code,
                what,
                "a window read failed, taken as NVDA takes it"
            );
            Some(failed())
        }
    }
}

/// `ERROR_INVALID_WINDOW_HANDLE` as the HRESULT a failed window read gives.
const INVALID_WINDOW_HANDLE: i32 = 0x8007_0578_u32.cast_signed();

/// A window's plain facts.
///
/// # Errors
///
/// A read's miss.
pub fn plain<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
) -> Result<PlainRead, A::Miss> {
    if !api.is_window(&window)? {
        return Ok(PlainRead::Gone);
    }
    let style = after_found(api.style(&window)?, || 0, "style");
    let text = after_found(api.text(&window)?, Utf16::default, "text");
    let (Some(style), Some(text)) = (style, text) else {
        return Ok(PlainRead::Gone);
    };
    let text = text.lossy();
    Ok(PlainRead::Found(PlainFacts {
        text: if text.trim().is_empty() {
            String::new()
        } else {
            text
        },
        visible: style & VISIBLE != 0,
        disabled: style & DISABLED != 0,
        multiline: style & MULTILINE != 0,
    }))
}

/// A window's ancestor, `None` for none.
///
/// # Errors
///
/// A read's miss.
pub fn ancestor<A: WindowsApi + Witnessed>(
    api: &mut A,
    window: WindowHandle,
    which: Ancestor,
) -> Result<Option<WindowHandle>, A::Miss> {
    api.ancestor(&window, &which)
}

/// The foreground thread's active and focus windows, `None` when they
/// cannot be read.
///
/// # Errors
///
/// A read's miss.
pub fn foreground_thread<A: WindowsApi + Witnessed>(
    api: &mut A,
) -> Result<Option<ThreadWindows>, A::Miss> {
    api.gui_thread(&GuiThreadOf::Foreground)
}

#[cfg(test)]
mod tests {
    use verbatim_windows_calls::api::uia::{
        ERROR_INVALID_WINDOW_HANDLE, ERROR_TIMEOUT, PROVIDER_ANSWER,
    };

    use std::sync::Arc;

    use verbatim_windows_calls::api::{
        Call, Replayed, ReplayedSink, Source, WinEventSink, WindowsCall,
    };
    use verbatim_windows_calls::json::Json;
    use verbatim_windows_calls::object::ObjectId;

    use super::*;
    use verbatim_test_log::{kinds, logged};

    #[test]
    fn a_program_is_named_by_its_file_without_its_last_ending() {
        let named =
            |image: &str, name: &str| assert_eq!(app_name(image), AppName::of(name), "{image}");
        named("C:\\Windows\\Notepad.EXE", "notepad");
        named(r"C:\Office\WINWORD.EXE", "winword");
        named(r"C:\LibreOffice\program\soffice.bin", "soffice");
        named(r"C:\Temp\Setup.tmp", "setup");
        named(r"C:\Tools\My.Tool.exe", "my.tool");
        named(r"C:\Tools\plain", "plain");
        named(&format!(r"C:\Verbatim\{CORE}.exe"), "verbatim");
        // What an author may not write is a name all the same.
        named(r"C:\Tools\tool.bin.exe", "tool.bin");
        named(r"C:\Temp\setup.exe.tmp", "setup.exe");
        named(r"C:\Tools\.exe", ".exe");
        named(r"C:\Tools\any.exe", "any");
        assert_eq!(app_name(""), AppName::NotRead);
    }

    #[test]
    fn a_probe_is_a_provider_only_by_its_answer_and_gone_tells_nothing() {
        let provider = |raw| provider(WindowHandle::of::<30>(), raw);
        assert_eq!(
            provider(ProbeRaw::Answered(PROVIDER_ANSWER)),
            Ok(AskedProvider::Provider)
        );
        assert_eq!(
            provider(ProbeRaw::Answered(0)),
            Ok(AskedProvider::NoProvider)
        );
        // A File Explorer child window's answer, 0xffffffff80040201.
        assert_eq!(
            provider(ProbeRaw::Answered(-0x7ffb_fdff)),
            Ok(AskedProvider::NoProvider)
        );
        assert_eq!(
            provider(ProbeRaw::Failed(ERROR_TIMEOUT)),
            Ok(AskedProvider::TimedOut)
        );
        assert_eq!(provider(ProbeRaw::Failed(5)), Ok(AskedProvider::Failed));
        assert_eq!(provider(ProbeRaw::Failed(0)), Ok(AskedProvider::Failed));
        assert_eq!(
            provider(ProbeRaw::Failed(ERROR_INVALID_WINDOW_HANDLE)),
            Err(CallError::Gone(GoneBy::Check))
        );
    }

    /// A probe that timed out or failed is logged with its window's handle,
    /// and a failure with its code.
    #[test]
    fn a_probe_that_failed_is_logged_with_its_window() {
        for (code, fields) in [
            (ERROR_TIMEOUT, vec![("window", "30")]),
            (5, vec![("window", "30"), ("code", "5")]),
        ] {
            let (_, lines) = logged(|| provider(WindowHandle::of::<30>(), ProbeRaw::Failed(code)));
            assert_eq!(kinds(&lines), [log::LineKind::DebugWarning]);
            let written: Vec<_> = lines
                .iter()
                .flat_map(|line| &line.fields)
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            assert_eq!(written, fields);
        }
    }

    /// Answers scripted by call, each once; a call with none is a miss.
    #[derive(Debug, Default)]
    struct Script(Vec<(Call, Json)>);

    impl Script {
        fn answers(mut self, call: WindowsCall, answer: &impl serde::Serialize) -> Self {
            self.0
                .push((Call::Windows(call), Json::of(answer).unwrap()));
            self
        }
    }

    impl Source for Script {
        fn answer(&mut self, call: &Call) -> Option<Json> {
            let at = self.0.iter().position(|(each, _)| each == call)?;
            Some(self.0.remove(at).1)
        }

        fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
            panic!("{call:?}: {error}");
        }

        fn now(&mut self) -> Option<u64> {
            panic!("no clock read");
        }

        fn began(&mut self) -> Option<u64> {
            panic!("no turn");
        }

        fn timer(&mut self, due: u64) -> bool {
            panic!("no timer, due at {due}");
        }

        fn due(&mut self, _: Option<u64>) -> bool {
            false
        }

        fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
            None
        }

        fn hooked(&mut self, _: ObjectId, _: WinEventSink) {
            panic!("no hook");
        }

        fn handled(&mut self, _: ObjectId, _: ReplayedSink) {
            panic!("no handler");
        }

        fn registering(&mut self, asked: &verbatim_windows_calls::api::Asked) -> Option<ObjectId> {
            panic!("no registration is asked for: {asked:?}");
        }

        fn handed(
            &self,
            _: verbatim_windows_calls::api::route::Route,
            _: &str,
        ) -> Option<std::num::NonZeroU64> {
            None
        }

        fn refused(&mut self) -> bool {
            panic!("no counted call");
        }

        fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
            panic!("no write to Core");
        }

        fn blob(
            &mut self,
            call: &Call,
            _: verbatim_windows_calls::blob::Hash,
        ) -> Option<Arc<[u8]>> {
            panic!("{call:?}: no blob");
        }
    }

    /// A window whose class, style or text read fails as an invalid handle
    /// after `IsWindow` ended between the reads: it is none, or gone, and
    /// never a window of an empty class, a style of 0 or an empty text.
    #[test]
    fn a_window_whose_read_fails_after_it_exists_is_gone() {
        let window = WindowHandle::of::<0x20>();
        let exists = || Script::default().answers(WindowsCall::IsWindow { window }, &true);
        let failed = Err::<(), i32>(INVALID_WINDOW_HANDLE);
        let mut api = Replayed::new(exists().answers(WindowsCall::ClassName { window }, &failed));
        let facts = window_facts(&mut api, window).unwrap();
        assert!(facts.is_none(), "{facts:?}");
        let owner = WindowOwner {
            thread: ThreadId::new(5).unwrap(),
            process: Pid::of::<7>(),
        };
        let script = exists()
            .answers(
                WindowsCall::ClassName { window },
                &Ok::<_, i32>(Utf16::from("Edit")),
            )
            .answers(WindowsCall::Owner { window }, &Some(owner))
            .answers(WindowsCall::Visible { window }, &true)
            .answers(WindowsCall::ExStyle { window }, &Ok::<u32, i32>(0))
            .answers(WindowsCall::Style { window }, &failed);
        let facts = window_facts(&mut Replayed::new(script), window).unwrap();
        assert!(facts.is_none(), "{facts:?}");
        let script = exists()
            .answers(
                WindowsCall::Style { window },
                &Ok::<isize, i32>(0x1000_0000),
            )
            .answers(WindowsCall::Text { window }, &failed);
        assert!(matches!(
            plain(&mut Replayed::new(script), window).unwrap(),
            PlainRead::Gone
        ));
    }

    #[test]
    fn a_window_read_that_fails_otherwise_answers_as_nvdas() {
        let window = WindowHandle::of::<0x20>();
        let denied = Err::<(), i32>(0x8007_0005_u32.cast_signed());
        let owner = WindowOwner {
            thread: ThreadId::new(5).unwrap(),
            process: Pid::of::<7>(),
        };
        let script = Script::default()
            .answers(WindowsCall::IsWindow { window }, &true)
            .answers(WindowsCall::ClassName { window }, &denied)
            .answers(WindowsCall::Owner { window }, &Some(owner))
            .answers(WindowsCall::Visible { window }, &true)
            .answers(WindowsCall::ExStyle { window }, &denied)
            .answers(WindowsCall::Style { window }, &denied)
            .answers(WindowsCall::ControlId { window }, &0);
        let facts = window_facts(&mut Replayed::new(script), window)
            .unwrap()
            .unwrap();
        assert_eq!(
            (facts.raw.class, facts.topmost, facts.style),
            (Class::Unnamed, false, Style::of(0))
        );
        let script = Script::default()
            .answers(WindowsCall::IsWindow { window }, &true)
            .answers(WindowsCall::Style { window }, &denied)
            .answers(WindowsCall::Text { window }, &denied);
        let PlainRead::Found(plain) = plain(&mut Replayed::new(script), window).unwrap() else {
            panic!("a window whose reads were refused is not gone");
        };
        assert_eq!(
            (plain.text.as_str(), plain.visible, plain.disabled),
            ("", false, false)
        );
    }

    /// A program is named by its file alone, as it is written, quoted when
    /// its spaces would part it, and one not read by its code.
    #[test]
    fn a_program_s_file_is_named_as_one_field() {
        let path = r"C:\Program Files\App\My App.exe";
        let name = |name: &str| super::ExeName::Read(name.to_owned()).to_string();
        assert_eq!(name(super::file_name(path)), "\"My App.exe\"");
        assert_eq!(
            name(super::file_name(r"C:\Windows\Notepad.exe")),
            "Notepad.exe"
        );
        assert_eq!(super::ExeName::Unread(-5).to_string(), "<unread:-5>");
    }
}
