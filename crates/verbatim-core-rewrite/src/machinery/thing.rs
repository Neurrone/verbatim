//! What a question is about, which says which reader is asked, and in which
//! window (`docs/design/rewrite/design.md`, "Core").

use verbatim_model::Pid;
use verbatim_model::peer::{IdRef, Object, PeerGeneration, Tell, Told};
use verbatim_model::request::NodeWindow;
use verbatim_model::tell::TellWindow;

/// What a question is about: a reference, an event, a window or the
/// [`Desktop`].
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub(super) reader: Reader,
    /// The window a question that names no object is judged by.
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
    Listener,
    /// None reads it.
    None,
}

/// The whole desktop.
#[derive(Clone, Copy, Debug)]
pub struct Desktop;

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

impl<K> From<&IdRef<K>> for Thing {
    fn from(reference: &IdRef<K>) -> Self {
        let object = reference.object();
        Self {
            reader: object.map_or(Reader::None, |object| Reader::Run(object.of())),
            window: object.and_then(Object::window),
        }
    }
}

impl From<&Tell> for Thing {
    fn from(tell: &Tell) -> Self {
        let mut thing = match &tell.object {
            Told::Element { token, .. } => Self::from(token),
            Told::Node(node) => Self::from(node),
            Told::Msaa(_) | Told::Followed { .. } => Self {
                reader: Reader::Program(tell.process),
                window: None,
            },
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
