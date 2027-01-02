//! What a question is about, which says which reader is asked, and in which
//! window (ADR 0007, "The rewrite", "Where state lives").

use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{CoreRef, NodeRef, Object, PeerGeneration, Token};
use verbatim_protocol::peer::{NodeWindow, ProcessKey, ProgramOf, ServedBy};
use verbatim_rule_types::ProgramName;

use super::links::{Links, Peer};
use crate::machinery::commands_and_events::event::EventMsaa;
use crate::machinery::commands_and_events::uia_events::UiaFocus;
use crate::machinery::requests::Gone;

/// What a question is about: a node, an event or a window, each of a program.
#[derive(Clone, Debug)]
pub struct Thing {
    pub(in crate::machinery) reader: Reader,
    /// The window a question about it is judged by.
    pub(in crate::machinery) window: Option<NodeWindow>,
}

/// Which reader is asked about a thing.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) enum Reader {
    /// This run of one, which keeps the thing.
    Run(PeerGeneration),
    /// The program's, by the key the job's input carried.
    Program(ProcessKey),
    /// The focus listener's plain worker, which reads a window as NVDA's plain
    /// `Window`.
    Plain,
    /// None reads it.
    None,
}

impl Links {
    /// The peer that `reader` names to be asked, whether or not its child runs
    /// yet; else why none is there.
    pub(in crate::machinery) fn asked(&mut self, reader: Reader) -> Result<Peer, Gone> {
        match reader {
            // No outpost can be opened in a process no one can open.
            Reader::None | Reader::Program(ProcessKey::Unopenable(_)) => Err(Gone::Program),
            // A generation whose pipe is closed keeps nothing, whether or
            // not its child has exited yet.
            Reader::Run(run) => {
                let open = self.child(run).filter(|(_, child)| !child.ending());
                open.map(|(peer, _)| peer).ok_or(Gone::Program)
            }
            Reader::Program(ProcessKey::Run(run)) => Ok(Peer::Outpost(run)),
            Reader::Plain => Ok(Peer::Listener),
        }
    }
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

impl From<&NodeRef> for Thing {
    fn from(node: &NodeRef) -> Self {
        Self::kept(node.object())
    }
}

/// An event's MSAA object, asked of the event's program.
impl From<&EventMsaa> for Thing {
    fn from(object: &EventMsaa) -> Self {
        Self {
            reader: Reader::Program(object.program()),
            window: Some(object.window().clone()),
        }
    }
}

/// Only a test or a replay asks about an event's element by itself: a
/// feature reads it with `Cx::read_event`.
#[cfg(any(test, feature = "sim"))]
impl From<&CoreRef<Token>> for Thing {
    fn from(token: &CoreRef<Token>) -> Self {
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
    fn kept(object: &Object) -> Self {
        Self {
            reader: Reader::Run(object.of()),
            window: object.window().cloned(),
        }
    }

    /// An event's element, which the reader that told the event keeps: the
    /// listener, or an outpost for a caret event.
    pub(in crate::machinery) fn element(token: &CoreRef<Token>) -> Self {
        Self::kept(token.object())
    }
}

/// A UI Automation focus is asked about by its object in the program, never by the element
/// that the listener keeps of it. A watch's item, which is about the focus, is asked about
/// through its handle's question.
impl From<&UiaFocus> for Thing {
    fn from(focus: &UiaFocus) -> Self {
        match focus.element().token().object().window() {
            Some(window) => Self::from(window),
            None => Self::in_window(focus.window(), focus.process(), ProgramOf::NotRead),
        }
    }
}

impl Thing {
    /// The window whose facts are `facts`, which is of the program `owner`,
    /// asked of the program that serves it.
    pub(crate) fn in_window(facts: &WindowFacts, serving: ProcessKey, owner: ProgramOf) -> Self {
        Self {
            reader: Reader::Program(serving),
            window: Some(served(facts, serving, owner)),
        }
    }

    /// The name of the program its window is of, by which the rules on the
    /// window are chosen.
    pub(crate) const fn program_name(&self) -> Option<&ProgramName> {
        match &self.window {
            Some(window) => window.program.name(),
            None => None,
        }
    }
}

/// The desktop window's class.
pub(crate) const DESKTOP_CLASS: &str = "#32769";

/// The window whose facts are `facts`, of the program `owner`, served by the event's
/// process `serving`.
pub(crate) fn served(facts: &WindowFacts, serving: ProcessKey, owner: ProgramOf) -> NodeWindow {
    NodeWindow {
        handle: facts.window.handle,
        top_level: facts.root.handle,
        root_owner: facts.root_owner.handle,
        // The desktop window is always NVDA's plain `Window`
        // (`NVDAObjects/window/__init__.py` 409 to 413), as a reader's
        // place of it gives.
        process: if facts.window.raw.class.is(DESKTOP_CLASS) {
            ServedBy::Plain
        } else {
            ServedBy::Process(serving)
        },
        program: owner,
        thread: facts.window.thread,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::{ProcessKey, ProgramOf, ServedBy, fixtures};

    use super::served;

    /// A tell's window that is the desktop's is served by no program, as a
    /// reader's place of it says; any other is the tell's program's.
    #[test]
    fn a_tells_desktop_window_is_plain() {
        let program = ProcessKey::Run(fixtures::RUN);
        let served = |class| {
            let facts = fixtures::window_of_class(9, class);
            served(&facts, program, ProgramOf::NotRead).process
        };
        assert!(matches!(served("#32769"), ServedBy::Plain));
        assert!(served("Notepad").is(program));
    }
}
