//! What a question is about, which says which reader is asked, and in which
//! window (`docs/design/rewrite/design.md`, "Core").

use verbatim_model::peer::NoAnswer;
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{IdRef, Node, Object, PeerGeneration, Token};
use verbatim_model::peer::{NodeWindow, ProcessKey, ProgramOf, ServedBy, ThreadId};

use super::event::{Event, EventElement, EventObject};

/// An event's object as a question about it sees it: the element the reader
/// that told the event keeps, if it names one.
pub(super) trait KeptElement {
    /// The element, `None` for an object the reader keeps nothing for.
    fn kept_element(&self) -> Option<&EventElement>;
}

impl KeptElement for EventObject {
    fn kept_element(&self) -> Option<&EventElement> {
        match self {
            Self::Element(element) => Some(element),
            Self::Msaa(_) | Self::Followed(_) => None,
        }
    }
}

/// What a question is about: a node, an event or a window, each of a program.
#[derive(Clone, Debug)]
pub struct Thing {
    pub(super) reader: Reader,
    /// The window a question about it is judged by.
    pub(super) window: Option<NodeWindow>,
}

/// Which reader is asked about a thing.
#[derive(Clone, Copy, Debug)]
pub(super) enum Reader {
    /// This run of one, which keeps the thing.
    Run(PeerGeneration),
    /// The program's, by the key the job's input carried
    /// (`docs/design/protocol.md`, change 19).
    Program(ProcessKey),
    /// The focus listener's plain worker, which reads a window as NVDA's
    /// plain `Window` (`docs/design/live-focus.md`, section 8.5).
    Plain,
    /// None reads it.
    None,
}

impl From<&NodeWindow> for Thing {
    fn from(window: &NodeWindow) -> Self {
        let reader = match window.process {
            ServedBy::Process(key) => Reader::Program(key),
            ServedBy::Plain => Reader::Plain,
            ServedBy::Unreadable => Reader::None,
        };
        Self {
            reader,
            window: Some(window.clone()),
        }
    }
}

impl From<&IdRef<Node>> for Thing {
    fn from(node: &IdRef<Node>) -> Self {
        Self::kept(node.object())
    }
}

/// Only a test or a replay asks about an event's element by itself: a
/// feature reads it with `Cx::read_event`.
#[cfg(any(test, feature = "sim"))]
impl From<&IdRef<Token>> for Thing {
    fn from(token: &IdRef<Token>) -> Self {
        Self::element(token)
    }
}

impl Thing {
    /// A window read as NVDA's plain `Window`, by the focus listener's plain
    /// worker; no window judges the question, since a plain read calls into
    /// no application.
    pub(crate) const fn plain() -> Self {
        Self {
            reader: Reader::Plain,
            window: None,
        }
    }

    /// An object that a reader keeps.
    fn kept(object: Option<&Object>) -> Self {
        Self {
            reader: object.map_or(Reader::None, |object| Reader::Run(object.of())),
            window: object.and_then(Object::window).cloned(),
        }
    }

    /// An event's element, which the reader that told the event keeps: the
    /// listener, or an outpost for a caret event.
    pub(super) fn element(token: &IdRef<Token>) -> Self {
        Self::kept(token.object())
    }
}

/// An event is about its object in the program, never about the element that
/// the reader keeps of it. A watch's item, which is about the focus, is asked
/// about through its handle's question.
impl<O: KeptElement> From<&Event<O>> for Thing {
    fn from(event: &Event<O>) -> Self {
        let program = Self {
            reader: Reader::Program(event.program()),
            window: None,
        };
        let mut thing = match event.object().kept_element() {
            Some(element) => {
                let window = element.token().object().and_then(Object::window);
                window.map_or(program, Self::from)
            }
            None => program,
        };
        thing.window = thing
            .window
            .or_else(|| window_of(event.window(), event.program()));
        thing
    }
}

impl Thing {
    /// An MSAA object a tell names, which no reader keeps: asked of its
    /// program in its tell's window.
    pub(super) fn told(tell: &verbatim_model::peer::Tell) -> Self {
        Self {
            reader: Reader::Program(tell.program()),
            window: window_of(&tell.window, tell.program()),
        }
    }
}

impl Thing {
    /// A program's window whose facts are `window`, asked of the program.
    pub(super) fn in_window(window: &TellWindow, program: ProcessKey) -> Self {
        Self {
            reader: Reader::Program(program),
            window: window_of(window, program),
        }
    }
}

/// An event's window, served by the event's process: the tell names the
/// process that serves its object. The reducer refuses a tell whose found
/// window names thread 0 as it arrives (`Event::well_formed`), so the
/// thread's parse here, of facts shared with the old crates as a bare
/// number, always holds.
/// The desktop window's class.
pub(crate) const DESKTOP_CLASS: &str = "#32769";

fn window_of(window: &TellWindow, program: ProcessKey) -> Option<NodeWindow> {
    match window {
        Ok(Some(facts)) => Some(NodeWindow {
            handle: facts.window.handle,
            top_level: facts.root.handle,
            root_owner: facts.root_owner.handle,
            // The desktop window is always NVDA's plain `Window`
            // (`NVDAObjects/window/__init__.py` 409 to 413), as a reader's
            // place of it gives.
            process: if facts.window.class.is(DESKTOP_CLASS) {
                ServedBy::Plain
            } else {
                ServedBy::Process(program)
            },
            // A tell's window facts name no program; this window only
            // routes a request, by its serving process.
            program: ProgramOf::NotRead,
            thread: ThreadId::new(facts.window.thread)?,
        }),
        Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => None,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::peer::{ProcessKey, ServedBy, fixtures};

    use super::window_of;

    /// A tell's window that is the desktop's is served by no program, as a
    /// reader's place of it says; any other is the tell's program's.
    #[test]
    fn a_tells_desktop_window_is_plain() {
        let program = ProcessKey::Run(fixtures::RUN);
        let served = |class| {
            let facts = Ok(Some(fixtures::window_of_class(9, class)));
            window_of(&facts, program).map(|window| window.process)
        };
        assert!(matches!(served("#32769"), Some(ServedBy::Plain)));
        assert!(served("Notepad").is_some_and(|served| served.is(program)));
    }
}
