//! The focus of a contained case: a window of the child's own, whose element
//! the child gives the listener's registered handler inside
//! `AddFocusChangedEventHandler`, as UI Automation gives it the desktop's
//! focus there. Microsoft's page of that call promises no such delivery, and
//! none comes when no window has the focus
//! (`books/dev/src/explanation/windows/uia.md`, "Events into the client"). The
//! real registration is made too, so a case may hear the desktop's focus as
//! well.

use std::num::NonZeroU64;
use std::sync::OnceLock;

use verbatim_process::guardian::window::GuardianWindow;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_recording::line::Kind;
use verbatim_scenario_replay::recording::Process;
use verbatim_windows_calls::api::{Asked, Call, Callback, Registration, UiaCallback};

use super::Recorded;

/// The window a child's focus is on, none in any other process.
static FOCUSED: OnceLock<isize> = OnceLock::new();

/// Makes the child's window, hidden, on a thread of its own that serves it
/// until the process ends.
pub(super) fn make_own_window() {
    let (made, window) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let window = GuardianWindow::create(|| std::process::exit(1)).expect("a window");
        let _ = made.send(window.handle_value().cast_signed());
        loop {
            window.wait(&[], None).expect("a message");
            let _ = window.messages();
        }
    });
    let window = window.recv().expect("the child's window");
    FOCUSED.set(window).expect("a child has one window");
}

/// In a child, gives the focus handler `focus`, just registered on `uia`, the
/// focus of the child's window, on this thread, inside the recorded call that
/// registers it. It gives it twice, so that one follows a focus whose
/// invocation panics.
pub(crate) fn focus_own_window(
    uia: &verbatim_uia::Uia,
    request: &verbatim_uia::IdRequest,
    focus: &verbatim_uia::FocusHandle,
) {
    let Some(window) = FOCUSED.get() else {
        return;
    };
    let element = uia
        .window_element_by(*window, request)
        .expect("the child's window has an element");
    for _ in 0..2 {
        focus.call(&element).expect("the handler answers");
    }
}

/// The focuses a log holds, and what tells apart, when none came inside the
/// registration, one that failed or had not returned, a focus that never came
/// and one delivered outside the call.
pub(super) struct Heard {
    /// Each focus's event number, and the line of the call it came inside.
    focuses: Vec<(NonZeroU64, Option<NonZeroU64>)>,
    /// The line of the call that registers the focus handler.
    registers: Option<NonZeroU64>,
    /// What that call answered, the child's end, what Core read and the
    /// child's error output.
    beside: String,
}

impl Heard {
    pub(super) fn of(process: &Process, recorded: &Recorded) -> Self {
        let mut focuses = Vec::new();
        let mut registers = None;
        let mut answer = None;
        for (line, number) in process.lines.iter().zip(&process.numbers) {
            if let Kind::Typed(typed) = &line.kind
                && registers_focus(&typed.0)
            {
                registers = NonZeroU64::new(*number);
            } else if let Kind::Returned(returned) = &line.kind
                && Some(returned.call) == registers
            {
                answer = Some(returned.answer.text());
            } else if let Kind::Delivered(delivered) = &line.kind
                && is_focus(&delivered.callback)
            {
                focuses.push((delivered.trace, delivered.inside));
            }
        }
        let beside = format!(
            "its registration answered {answer:?}, the child ended {:?}, Core read {:?}\n{}",
            recorded.code.map(ReaderEnd::of_code),
            recorded.read,
            recorded.stderr
        );
        Self {
            focuses,
            registers,
            beside,
        }
    }

    /// The event number of the first focus, which came inside the call that
    /// registers its handler.
    pub(super) fn inside(&self) -> NonZeroU64 {
        let first = self.focuses.first();
        let Some((number, _)) =
            first.filter(|(_, inside)| inside.is_some() && *inside == self.registers)
        else {
            panic!(
                "the focus was not delivered inside its registration, line {:?}: \
                 {:?} delivered, {}",
                self.registers, self.focuses, self.beside
            );
        };
        *number
    }
}

/// Whether `call` registers a focus handler.
const fn registers_focus(call: &Call) -> bool {
    matches!(
        call,
        Call::Registration(Registration::Sink {
            asked: Asked::UiaFocus { .. },
            ..
        })
    )
}

/// Whether `callback` is a focus handler's.
const fn is_focus(callback: &Callback) -> bool {
    matches!(callback, Callback::Uia(UiaCallback::Focus { .. }))
}

/// The event number of each focus Core read, its trace's last part.
pub(super) fn told(read: &[serde_json::Value]) -> Vec<NonZeroU64> {
    let focuses = read
        .iter()
        .filter_map(|message| message.get("Event")?.get("UiaFocus"));
    focuses
        .map(|focus| {
            let trace = focus.get("trace").and_then(|trace| trace.as_str());
            let number = trace.and_then(|trace| trace.rsplit(':').next()?.parse().ok());
            number.unwrap_or_else(|| panic!("a focus with no event number: {focus}"))
        })
        .collect()
}

/// Whether Core read a focus's event.
pub(super) fn told_focus(read: &[serde_json::Value]) -> bool {
    !told(read).is_empty()
}
