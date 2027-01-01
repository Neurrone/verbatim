//! The answers a test scripts for calls on windows and processes.

use serde::Serialize;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, ProgramVersion, ThreadId, WindowHandle};
use verbatim_protocol::peer::fixtures::raw_window;
use verbatim_protocol::peer::{AppFailure, AppName, ProcessKey, ProcessRun, Program};
use verbatim_window_facts::answers::AskedProvider;
use verbatim_windows_calls::api::msaa::{IntegerMessage, MsaaCall};
use verbatim_windows_calls::api::program::{Header, ProgramAnswer, ProgramFailure, Shapes};
use verbatim_windows_calls::api::uia::{
    ERROR_INVALID_WINDOW_HANDLE, ERROR_TIMEOUT, PROVIDER_ANSWER, Probe, UiaCall, UiaPropertyId,
};
use verbatim_windows_calls::api::{
    Call, GuiThreadOf, ProcessCall, ProgramCall, WindowOwner, WindowsCall,
};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::{
    ACCESS_DENIED, CONSOLE, DISABLED, ERROR_ACCESS_DENIED, ERROR_INVALID_WINDOW_HANDLE_CODE,
    INVALID_PARAMETER, MULTILINE, Script, TOPMOST, VISIBLE, id_of,
};
use crate::platform::{Ancestor, Call as Answer, CallError};
use verbatim_window_facts::{PlainRead, Style, WindowNow};
use verbatim_windows_calls::api::ThreadWindows;

/// A visible window of an application, which a test changes what it is about
/// in with `..window_now()`.
pub(crate) fn window_now() -> WindowNow {
    let pid = Pid::of::<8120>();
    WindowNow {
        raw: raw_window("Fruit"),
        process: ServingProcess::Process(pid),
        program: pid,
        thread: ThreadId::new(8124).expect("a thread"),
        visible: true,
        topmost: false,
        style: Style(0),
    }
}

impl Script {
    /// A remote program of `shapes` run on `element`'s text with `ranges`
    /// imported, answered as `answer`: its registers, or its failure's
    /// kind.
    #[track_caller]
    pub(crate) fn ran(
        &mut self,
        (element, ranges): (ObjectId, Vec<ObjectId>),
        shapes: &Shapes,
        answer: &Result<ProgramAnswer<ObjectId>, ProgramFailure>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "run({element:?}, {ranges:?}, {shapes:?}): {answer:?}"
        ));
        let call = Call::Uia(UiaCall::Run {
            element,
            ranges,
            shapes: shapes.clone(),
        });
        self.put(fact, &call, answer);
        self
    }

    /// The program that reads `elements` as headers, answered as `answer`.
    #[track_caller]
    pub(crate) fn headers(
        &mut self,
        elements: Vec<ObjectId>,
        properties: Vec<UiaPropertyId>,
        answer: &Result<Vec<Header<ObjectId>>, ProgramFailure>,
    ) -> &mut Self {
        let fact = self.fact(format!("headers({elements:?}): {answer:?}"));
        let call = Call::Uia(UiaCall::Headers {
            elements,
            properties,
        });
        self.put(fact, &call, answer);
        self
    }

    /// The program process `pid` runs, `None` for one that has ended.
    #[track_caller]
    pub(crate) fn program(&mut self, pid: Pid, answer: Option<Program>) -> &mut Self {
        let fact = self.fact(format!("program({}): {answer:?}", pid.get()));
        let open = Call::Process(ProcessCall::Open { pid });
        let Some(Program { key, name }) = answer else {
            self.put(fact, &open, &Err::<ObjectId, i32>(INVALID_PARAMETER));
            return self;
        };
        let run = match key {
            ProcessKey::Run(run) => run,
            ProcessKey::Unopenable(_) => {
                self.put(fact, &open, &Err::<ObjectId, i32>(ACCESS_DENIED));
                return self;
            }
        };
        let process = id_of(4, usize::try_from(pid.get()).unwrap_or(usize::MAX));
        self.put(fact, &open, &Ok::<_, i32>(process));
        let image = match name {
            AppName::Read(name) => format!("C:\\{}.exe", name.as_str()),
            AppName::NotRead => String::new(),
        };
        let exited = Call::Process(ProcessCall::HasExited { process });
        self.put(fact, &exited, &Ok::<bool, i32>(false));
        let created = Call::Process(ProcessCall::Created { process });
        self.put(fact, &created, &Ok::<_, i32>(run.created));
        let read = Call::Process(ProcessCall::Image { process });
        self.put(fact, &read, &Ok::<_, i32>(Utf16::from(image.as_str())));
        self
    }

    /// The opening of process `pid` fails with `code`.
    #[track_caller]
    pub(crate) fn unopened(&mut self, pid: Pid, code: i32) -> &mut Self {
        let fact = self.fact(format!("unopened({}): {code}", pid.get()));
        let open = Call::Process(ProcessCall::Open { pid });
        self.put(fact, &open, &Err::<ObjectId, i32>(code));
        self
    }

    /// The version of the program that `run` is of, or the failure to read it,
    /// its process opened for it.
    #[track_caller]
    pub(crate) fn version(
        &mut self,
        run: ProcessRun,
        version: &Result<Option<ProgramVersion>, i32>,
    ) -> &mut Self {
        let fact = self.fact(format!("version({}): {version:?}", run.pid.get()));
        let process = id_of(4, usize::try_from(run.pid.get()).unwrap_or(usize::MAX));
        let open = Call::Process(ProcessCall::Open { pid: run.pid });
        self.put(fact, &open, &Ok::<_, i32>(process));
        let created = Call::Process(ProcessCall::Created { process });
        self.put(fact, &created, &Ok::<_, i32>(run.created));
        let exited = Call::Process(ProcessCall::HasExited { process });
        self.put(fact, &exited, &Ok::<bool, i32>(false));
        let call = Call::Program(ProgramCall::Version { process });
        self.put(fact, &call, version);
        self
    }

    /// What `window`'s provider is.
    #[track_caller]
    pub(crate) fn provider(
        &mut self,
        window: WindowHandle,
        answer: Answer<AskedProvider>,
    ) -> &mut Self {
        let fact = self.fact(format!("provider({}): {answer:?}", window.get()));
        let probe = match answer {
            Ok(AskedProvider::Provider) => Probe::Answered(PROVIDER_ANSWER),
            Ok(AskedProvider::NoProvider) => Probe::Answered(0),
            Ok(AskedProvider::TimedOut) => Probe::Failed(ERROR_TIMEOUT),
            Ok(AskedProvider::Failed) => Probe::Failed(ERROR_ACCESS_DENIED),
            Err(CallError::Gone(_)) => Probe::Failed(ERROR_INVALID_WINDOW_HANDLE),
            Err(
                error @ (CallError::Refused
                | CallError::Failed(_)
                | CallError::Defect
                | CallError::Missed(_)),
            ) => {
                panic!(
                    "no probe answers {error:?}: a refused call is never made, so script the gate with refuse_from"
                )
            }
        };
        let call = Call::Uia(UiaCall::ProviderProbe { window });
        self.put(fact, &call, &probe);
        self
    }

    /// Whether `window` is hung.
    #[track_caller]
    pub(crate) fn hung(&mut self, window: WindowHandle, hung: bool) -> &mut Self {
        let fact = self.fact(format!("hung({}): {hung}", window.get()));
        self.put(
            fact,
            &Call::Windows(WindowsCall::GhostOf { window }),
            &None::<WindowHandle>,
        );
        self.put(fact, &Call::Windows(WindowsCall::HungApp { window }), &hung);
        self
    }

    /// A window message's answer.
    #[track_caller]
    pub(crate) fn message(
        &mut self,
        window: WindowHandle,
        message: IntegerMessage,
        w: u64,
        l: i64,
        answer: Answer<i64>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "message({}, {message:?}, {w}, {l}): {answer:?}",
            window.get()
        ));
        let answer = answer.map(|answer| {
            isize::try_from(answer).unwrap_or_else(|_| panic!("an answer of {answer}"))
        });
        let call = Call::Msaa(MsaaCall::SendMessage {
            window,
            message,
            w: usize::try_from(w).unwrap_or_else(|_| panic!("a parameter of {w}")),
            l: isize::try_from(l).unwrap_or_else(|_| panic!("a parameter of {l}")),
        });
        self.sent(fact, window, &call, answer);
        self
    }

    /// Answers the send `call` to `window` with `answer`, by fact `fact`: a
    /// failed send is followed by `IsWindow`, which tells a gone window
    /// from a failure.
    #[track_caller]
    pub(super) fn sent<T: Serialize>(
        &mut self,
        fact: usize,
        window: WindowHandle,
        call: &Call,
        answer: Answer<T>,
    ) {
        let (sent, exists) = match answer {
            Ok(answer) => (Ok(answer), None),
            Err(CallError::Gone(_)) => (Err(ERROR_INVALID_WINDOW_HANDLE_CODE), Some(false)),
            Err(CallError::Failed(AppFailure::Code(code))) => (Err(code.get()), Some(true)),
            Err(
                error @ (CallError::Refused
                | CallError::Failed(_)
                | CallError::Defect
                | CallError::Missed(_)),
            ) => {
                panic!("no message answers {error:?}")
            }
        };
        let sent: Result<T, i32> = sent;
        self.put(fact, call, &sent);
        if let Some(exists) = exists {
            let call = Call::Windows(WindowsCall::IsWindow { window });
            self.put(fact, &call, &exists);
        }
    }

    /// How often the code read `window` whole, which is a read of its class among others.
    pub(crate) fn whole_reads(&self, window: WindowHandle) -> usize {
        let class = format!("class_name\",{}]", window.get());
        let made = self.made().iter();
        made.filter(|call| call.ends_with(&class)).count()
    }

    /// `window`'s facts, none for a window that does not exist.
    #[track_caller]
    pub(crate) fn window(&mut self, window: WindowHandle, facts: Option<WindowNow>) -> &mut Self {
        let fact = self.fact(format!("window({}): {facts:?}", window.get()));
        let w = window;
        let Some(facts) = facts else {
            self.put(
                fact,
                &Call::Windows(WindowsCall::IsWindow { window: w }),
                &false,
            );
            return self;
        };
        self.put(
            fact,
            &Call::Windows(WindowsCall::IsWindow { window: w }),
            &true,
        );
        let class = Utf16::from(facts.raw.class.name().unwrap_or_default());
        self.put(
            fact,
            &Call::Windows(WindowsCall::ClassName { window: w }),
            &Ok::<_, i32>(class),
        );
        let owner = Some(WindowOwner {
            thread: facts.thread,
            process: facts.program,
        });
        self.put(
            fact,
            &Call::Windows(WindowsCall::Owner { window: w }),
            &owner,
        );
        if facts.raw.class.is(CONSOLE) {
            let host = match facts.process {
                ServingProcess::Process(host) => Some(host),
                ServingProcess::UnreadConsole => None,
            };
            let client = facts.program;
            self.put(
                fact,
                &Call::Windows(WindowsCall::ConsoleHost { client }),
                &host,
            );
        }
        let visible = facts.visible;
        self.put(
            fact,
            &Call::Windows(WindowsCall::Visible { window: w }),
            &visible,
        );
        let ex_style = if facts.topmost { TOPMOST } else { 0 };
        self.put(
            fact,
            &Call::Windows(WindowsCall::ExStyle { window: w }),
            &Ok::<_, i32>(ex_style),
        );
        let style = isize::try_from(facts.style.0).unwrap_or_else(|_| panic!("a style word"));
        self.put_style(fact, w, style);
        self.put(
            fact,
            &Call::Windows(WindowsCall::ControlId { window: w }),
            &facts.raw.control_id,
        );
        self
    }

    /// `window`'s plain facts.
    #[track_caller]
    pub(crate) fn plain(&mut self, window: WindowHandle, read: PlainRead) -> &mut Self {
        let fact = self.fact(format!("plain({}): {read:?}", window.get()));
        let w = window;
        let PlainRead::Found(facts) = read else {
            self.put(
                fact,
                &Call::Windows(WindowsCall::IsWindow { window: w }),
                &false,
            );
            return self;
        };
        self.put(
            fact,
            &Call::Windows(WindowsCall::IsWindow { window: w }),
            &true,
        );
        let visible = if facts.visible { VISIBLE } else { 0 };
        let disabled = if facts.disabled { DISABLED } else { 0 };
        let multiline = if facts.multiline { MULTILINE } else { 0 };
        self.put_style(fact, w, visible | disabled | multiline);
        let text = Utf16::from(facts.text.as_str());
        self.put(
            fact,
            &Call::Windows(WindowsCall::Text { window: w }),
            &Ok::<_, i32>(text),
        );
        self
    }

    /// `window`'s ancestor `which`.
    #[track_caller]
    pub(crate) fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
        answer: Option<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("ancestor({}, {which:?}): {answer:?}", window.get()));
        let call = Call::Windows(WindowsCall::Ancestor { window, which });
        self.put(fact, &call, &answer);
        self
    }

    /// The window before `window` among its siblings.
    #[track_caller]
    pub(crate) fn previous(
        &mut self,
        window: WindowHandle,
        answer: Option<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("previous({}): {answer:?}", window.get()));
        let call = Call::Windows(WindowsCall::PreviousWindow { window });
        self.put(fact, &call, &answer);
        self
    }

    /// The window after `window` among its siblings.
    #[track_caller]
    pub(crate) fn next(&mut self, window: WindowHandle, answer: Option<WindowHandle>) -> &mut Self {
        let fact = self.fact(format!("next({}): {answer:?}", window.get()));
        let call = Call::Windows(WindowsCall::NextWindow { window });
        self.put(fact, &call, &answer);
        self
    }

    /// The first of `window`'s child windows.
    #[track_caller]
    pub(crate) fn top_child(
        &mut self,
        window: WindowHandle,
        answer: Option<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("top_child({}): {answer:?}", window.get()));
        let call = Call::Windows(WindowsCall::TopChild { window });
        self.put(fact, &call, &answer);
        self
    }

    /// `window`'s class alone, as a search of siblings reads it.
    #[track_caller]
    pub(crate) fn class(&mut self, window: WindowHandle, class: &str) -> &mut Self {
        let fact = self.fact(format!("class({}): {class}", window.get()));
        let call = Call::Windows(WindowsCall::ClassName { window });
        self.put(fact, &call, &Ok::<_, i32>(Utf16::from(class)));
        self
    }

    /// `window`'s style word alone.
    #[track_caller]
    pub(crate) fn style(&mut self, window: WindowHandle, style: isize) -> &mut Self {
        let fact = self.fact(format!("style({}): {style}", window.get()));
        let call = Call::Windows(WindowsCall::Style { window });
        self.put(fact, &call, &Ok::<_, i32>(style));
        self
    }

    /// Whether `window` is visible, alone.
    #[track_caller]
    pub(crate) fn window_visible(&mut self, window: WindowHandle, visible: bool) -> &mut Self {
        let fact = self.fact(format!("visible({}): {visible}", window.get()));
        let call = Call::Windows(WindowsCall::Visible { window });
        self.put(fact, &call, &visible);
        self
    }

    /// The desktop window.
    #[track_caller]
    pub(crate) fn desktop(&mut self, answer: Option<WindowHandle>) -> &mut Self {
        let fact = self.fact(format!("desktop(): {answer:?}"));
        self.put(fact, &Call::Windows(WindowsCall::Desktop {}), &answer);
        self
    }

    /// The foreground window.
    #[track_caller]
    pub(crate) fn foreground(&mut self, answer: Option<WindowHandle>) -> &mut Self {
        let fact = self.fact(format!("foreground(): {answer:?}"));
        self.put(fact, &Call::Windows(WindowsCall::Foreground {}), &answer);
        self
    }

    /// The window with the keyboard focus on `thread`.
    #[track_caller]
    pub(crate) fn thread_focus(
        &mut self,
        thread: ThreadId,
        answer: Option<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("thread_focus({thread:?}): {answer:?}"));
        let call = Call::Windows(WindowsCall::GuiThread {
            thread: GuiThreadOf::Of(thread),
        });
        let windows = Some(ThreadWindows {
            active: None,
            focus: answer,
            blinking_caret: None,
        });
        self.put(fact, &call, &windows);
        self
    }

    /// The window `thread`'s caret blinks in.
    #[track_caller]
    pub(crate) fn blinking_caret(
        &mut self,
        thread: ThreadId,
        answer: Option<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("blinking_caret({thread:?}): {answer:?}"));
        let call = Call::Windows(WindowsCall::GuiThread {
            thread: GuiThreadOf::Of(thread),
        });
        let windows = Some(ThreadWindows {
            active: None,
            focus: None,
            blinking_caret: answer,
        });
        self.put(fact, &call, &windows);
        self
    }

    /// The foreground thread's windows.
    #[track_caller]
    pub(crate) fn foreground_thread(&mut self, answer: Option<ThreadWindows>) -> &mut Self {
        let fact = self.fact(format!("foreground_thread(): {answer:?}"));
        let call = Call::Windows(WindowsCall::GuiThread {
            thread: GuiThreadOf::Foreground,
        });
        self.put(fact, &call, &answer);
        self
    }
}
