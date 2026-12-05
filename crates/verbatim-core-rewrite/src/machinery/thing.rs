//! What a question is about, which says which reader is asked, and in which
//! window (`docs/design/rewrite/design.md`, "Core").

use verbatim_model::Pid;
use verbatim_model::peer::{IdRef, Node, Object, PeerGeneration, Tell, Token, Told};
use verbatim_model::request::NodeWindow;
use verbatim_model::tell::TellWindow;

/// What a question is about: a node, an event or a window, each of a program.
#[derive(Clone, Copy, Debug)]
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
    /// The program's.
    Program(Pid),
    /// The focus listener.
    #[cfg(test)]
    Listener,
    /// None reads it.
    None,
}

/// The whole desktop, of which the listener refuses every question.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub struct Desktop;

#[cfg(test)]
impl From<Desktop> for Thing {
    fn from(_desktop: Desktop) -> Self {
        Self {
            reader: Reader::Listener,
            window: None,
        }
    }
}

impl From<&NodeWindow> for Thing {
    fn from(window: &NodeWindow) -> Self {
        Self {
            reader: window.process.map_or(Reader::None, Reader::Program),
            window: Some(*window),
        }
    }
}

impl From<&IdRef<Node>> for Thing {
    fn from(node: &IdRef<Node>) -> Self {
        Self::kept(node.object())
    }
}

/// Only a test or the simulator asks about an event's element by itself: a
/// feature reads it with `Cx::read_event`.
#[cfg(any(test, feature = "sim"))]
impl From<&IdRef<Token>> for Thing {
    fn from(token: &IdRef<Token>) -> Self {
        Self::element(token)
    }
}

impl Thing {
    /// An object that a reader keeps.
    fn kept(object: Option<&Object>) -> Self {
        Self {
            reader: object.map_or(Reader::None, |object| Reader::Run(object.of())),
            window: object.and_then(Object::window),
        }
    }

    /// An event's element, which the reader that told the event keeps: the
    /// listener, or an outpost for a caret event.
    pub(super) fn element(token: &IdRef<Token>) -> Self {
        Self::kept(token.object())
    }
}

/// An event is about its object in the program, never about the element that
/// the listener keeps of it.
impl From<&Tell> for Thing {
    fn from(tell: &Tell) -> Self {
        let program = Self {
            reader: Reader::Program(tell.process),
            window: None,
        };
        let mut thing = match &tell.object {
            Told::Element { token, .. } => {
                let window = token.object().and_then(Object::window);
                window.map_or(program, |window| Self::from(&window))
            }
            Told::Node(node) => Self::from(node),
            Told::Msaa(_) | Told::Followed { .. } => program,
        };
        thing.window = thing.window.or_else(|| window_of(&tell.window));
        thing
    }
}

/// An event's window.
fn window_of(window: &TellWindow) -> Option<NodeWindow> {
    match window {
        TellWindow::Found(facts) => Some(NodeWindow {
            handle: facts.window.handle,
            top_level: facts.root.handle,
            root_owner: facts.root_owner.handle,
            process: facts.window.process,
            thread: facts.window.thread,
            desktop: facts.desktop,
        }),
        TellWindow::NoWindow | TellWindow::Failed => None,
    }
}
