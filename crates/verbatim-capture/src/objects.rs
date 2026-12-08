//! What is read of MSAA's objects at each `WinEvent` NVDA hooks, by the
//! addresses `WinEvent`s give: the object alone, or with its focused object,
//! its children, its siblings and its ancestors ([`Reach`]).

use std::collections::BTreeMap;

use verbatim_world::format::{Gone, Line, Link, Msaa, ObjectId, Subject, WorldTime};

use crate::elements::Failure;
use crate::said::{Said, in_order};

/// The most ancestors read of an object.
const DEEPEST: usize = 200;

/// MSAA's objects.
pub trait Objects {
    /// Everything of one object.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    fn read(&mut self, id: ObjectId) -> Result<Msaa, Failure>;
}

/// What was written of the objects so far, `None` for one gone.
#[derive(Debug, Default)]
pub struct Written(Said<ObjectId, Option<Msaa>>);

impl Written {
    /// Whether the world answers for an object at `t`.
    #[must_use]
    pub fn has(&self, id: ObjectId, t: WorldTime) -> bool {
        self.0.at(&id, t).is_some()
    }

    /// Reads what the policy asks for after events from `senders` at these
    /// times, each as far as its window allows. Answers the lines for what
    /// the world does not say yet.
    pub fn read(
        &mut self,
        objects: &mut impl Objects,
        senders: BTreeMap<ObjectId, (WorldTime, Reach)>,
    ) -> Vec<Line> {
        // Each id is listed once, so they come in the order of their times
        // and ids alone.
        let senders = senders.into_iter();
        let times = senders.map(|(id, (t, reach))| ((id, reach), t)).collect();
        let mut round = Round {
            written: &mut self.0,
            objects,
            read: BTreeMap::new(),
            lines: Vec::new(),
        };
        for (t, (sender, reach)) in in_order(times) {
            match reach {
                Reach::Alone => {
                    round.read(sender, t);
                }
                Reach::Whole => round.chain(sender, t),
            }
        }
        round.lines
    }
}

/// How much is read of an object an event names, by its window's provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// The object alone: its window has a UI Automation provider of its
    /// own, where NVDA's walks stay in UI Automation.
    Alone,
    /// The object with its focused object, its children, its siblings on
    /// two levels and its ancestors: its window has no provider, and NVDA's
    /// MSAA walks can land anywhere near it.
    Whole,
}

struct Round<'a, O> {
    written: &'a mut Said<ObjectId, Option<Msaa>>,
    objects: &'a mut O,
    /// What this round read, so that each object is read once.
    read: BTreeMap<ObjectId, Option<Msaa>>,
    lines: Vec<Line>,
}

impl<O: Objects> Round<'_, O> {
    /// Reads an object, its focused object, its children, its siblings and
    /// its ancestors, the nearest first.
    fn chain(&mut self, id: ObjectId, t: WorldTime) {
        let mut next = id;
        for above in 0..DEEPEST {
            let Some(object) = self.read(next, t) else {
                return;
            };
            if above < 2 {
                if let Link::Is(focused) = object.focus {
                    self.read(focused, t);
                }
                for child in object.children.items {
                    self.read(child, t);
                }
            }
            let Link::Is(parent) = object.parent else {
                return;
            };
            next = parent;
        }
    }

    fn read(&mut self, id: ObjectId, t: WorldTime) -> Option<Msaa> {
        if let Some(read) = self.read.get(&id) {
            return read.clone();
        }
        let (read, ended) = match self.objects.read(id) {
            Ok(object) => (Some(object), None),
            Err(Failure::Gone(ended)) => (None, Some(ended)),
            Err(Failure::None | Failure::Failed) => {
                self.read.insert(id, None);
                return None;
            }
        };
        // Its own times are no news.
        let fact = read.clone().map(|object| Msaa {
            t0: WorldTime(0),
            began: None,
            t1: WorldTime(0),
            ..object
        });
        if self.written.news(id, t, fact) {
            let what = Subject::Object(id);
            self.lines.push(match read.clone() {
                Some(object) => Line::Msaa(Box::new(Msaa { t0: t, ..object })),
                None => Line::Gone(Gone { t, ended, what }),
            });
        }
        self.read.insert(id, read.clone());
        read
    }
}

#[cfg(test)]
mod tests {
    use verbatim_world::format::{Hwnd, List, MsaaProps, Value};
    use verbatim_world::{Refusal, Server, SimTime};

    use super::*;
    use crate::testing::world;

    /// A dialog's window, its client area and that one's two buttons.
    struct Dialog {
        second: bool,
        reads: usize,
    }

    fn object(object: i32, child: i32) -> ObjectId {
        ObjectId {
            hwnd: Hwnd(32),
            object,
            child,
        }
    }

    impl Objects for Dialog {
        fn read(&mut self, id: ObjectId) -> Result<Msaa, Failure> {
            self.reads += 1;
            let (parent, children) = match (id.object, id.child) {
                (0, 0) => (Link::None, vec![object(-4, 0)]),
                (-4, 0) => (Link::Is(object(0, 0)), vec![object(-4, 1), object(-4, 2)]),
                (-4, 2) if !self.second => return Err(Failure::Gone(WorldTime(90))),
                (-4, _) => (Link::Is(object(-4, 0)), vec![]),
                other => panic!("{other:?} was asked for"),
            };
            let name = Value::Text(format!("{}, {}", id.object, id.child));
            Ok(Msaa {
                t0: WorldTime(0),
                began: None,
                t1: WorldTime(70),
                id,
                props: MsaaProps {
                    role: Value::I4(43),
                    states: Value::I4(0),
                    name,
                    value: Value::Empty,
                    description: Value::Empty,
                    help: Value::Empty,
                    shortcut: Value::Empty,
                    default_action: Value::Empty,
                    location: Value::Empty,
                },
                parent,
                children: List {
                    complete: true,
                    items: children,
                },
                focus: Link::Is(object(-4, 1)),
            })
        }
    }

    /// Each line written, as the object it reads or the subject gone and
    /// when.
    fn named(lines: &[Line]) -> Vec<String> {
        let name = |line: &Line| match line {
            Line::Msaa(msaa) => {
                let ObjectId { object, child, .. } = msaa.id;
                format!("msaa {object} {child} at {}", msaa.t0.0)
            }
            Line::Gone(gone) => format!("gone {:?} at {}", gone.what, gone.t.0),
            other @ (Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Element(_)
            | Line::Focus(_)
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
            | Line::Clipboard(_)) => format!("{other:?}"),
        };
        lines.iter().map(name).collect()
    }

    #[test]
    fn a_button_is_written_with_its_siblings_and_ancestors_once() {
        let mut dialog = Dialog {
            second: true,
            reads: 0,
        };
        let mut written = Written::default();
        let first = [object(-4, 1), object(-4, 2)];
        let at = |t| BTreeMap::from(first.map(|id| (id, (WorldTime(t), Reach::Whole))));
        let mut lines = written.read(&mut dialog, at(50));
        let read = [
            "msaa -4 1 at 50",
            "msaa -4 0 at 50",
            "msaa -4 2 at 50",
            "msaa 0 0 at 50",
        ];
        assert_eq!(
            (named(&lines), dialog.reads),
            (read.map(String::from).to_vec(), 4)
        );
        dialog.second = false;
        let more = written.read(&mut dialog, at(80));
        // Read again, only the second button is new: it has gone.
        let gone = "gone Object(ObjectId { hwnd: Hwnd(32), object: -4, child: 2 }) at 80";
        assert_eq!((named(&more), dialog.reads), (vec![gone.to_owned()], 8));
        lines.extend(more);
        let mut server = Server::new(world(&BTreeMap::new(), &lines));
        let now = SimTime(50);
        assert_eq!(
            server.object_parent(now, object(-4, 2)),
            Ok(Some(object(-4, 0)))
        );
        assert_eq!(
            server.object_children(now, object(-4, 0)),
            Ok(first.to_vec())
        );
        assert_eq!(server.object_parent(now, object(0, 0)), Ok(None));
        assert_eq!(
            server.object_focus(now, object(-4, 0)),
            Ok(Some(object(-4, 1)))
        );
        assert_eq!(server.misses(), []);
        let gone = server.object(SimTime(90), object(-4, 2));
        assert_eq!(gone, Err(Refusal::Gone));
    }

    /// An object in a window with a provider is read alone; in one with
    /// none it is read whole: the client, its two buttons, the focused one
    /// among them, and the window above it, each once.
    #[test]
    fn an_object_is_read_alone_in_a_window_with_a_provider_and_whole_in_one_without() {
        let whole = [
            "msaa -4 0 at 50",
            "msaa -4 1 at 50",
            "msaa -4 2 at 50",
            "msaa 0 0 at 50",
        ];
        for (reach, read) in [(Reach::Alone, &whole[..1]), (Reach::Whole, &whole[..])] {
            let mut dialog = Dialog {
                second: true,
                reads: 0,
            };
            let mut written = Written::default();
            let asked = BTreeMap::from([(object(-4, 0), (WorldTime(50), reach))]);
            let lines = written.read(&mut dialog, asked);
            assert_eq!(named(&lines), read, "{reach:?}");
            assert_eq!(dialog.reads, read.len(), "{reach:?}");
        }
    }
}
