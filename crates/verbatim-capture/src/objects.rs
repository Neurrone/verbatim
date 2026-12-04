//! What is read of MSAA's objects at each `WinEvent`: the same policy as
//! [`crate::elements`], by the addresses `WinEvent`s give.

use std::collections::BTreeMap;

use verbatim_world::format::{Gone, Line, Link, Msaa, ObjectId, Subject, WorldTime};

use crate::elements::Failure;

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
pub struct Written(BTreeMap<ObjectId, Option<Msaa>>);

impl Written {
    /// Reads what the policy asks for after events at `t0` from `senders`.
    /// Answers the lines for what the world does not say yet.
    pub fn read(
        &mut self,
        objects: &mut impl Objects,
        t0: WorldTime,
        senders: &[ObjectId],
    ) -> Vec<Line> {
        let mut round = Round {
            written: &mut self.0,
            objects,
            t0,
            read: BTreeMap::new(),
            lines: Vec::new(),
        };
        for sender in senders {
            round.chain(*sender);
        }
        round.lines
    }
}

struct Round<'a, O> {
    written: &'a mut BTreeMap<ObjectId, Option<Msaa>>,
    objects: &'a mut O,
    t0: WorldTime,
    /// What this round read, so that each object is read once.
    read: BTreeMap<ObjectId, Option<Msaa>>,
    lines: Vec<Line>,
}

impl<O: Objects> Round<'_, O> {
    /// Reads an object, its focused object, its children, its siblings and
    /// its ancestors, the nearest first.
    fn chain(&mut self, id: ObjectId) {
        let mut next = id;
        for above in 0..DEEPEST {
            let Some(object) = self.read(next) else {
                return;
            };
            if above < 2 {
                if let Link::Is(focused) = object.focus {
                    self.read(focused);
                }
                for child in object.children.items {
                    self.read(child);
                }
            }
            let Link::Is(parent) = object.parent else {
                return;
            };
            next = parent;
        }
    }

    fn read(&mut self, id: ObjectId) -> Option<Msaa> {
        if let Some(read) = self.read.get(&id) {
            return read.clone();
        }
        let read = match self.objects.read(id) {
            Ok(mut object) => {
                object.t0 = self.t0;
                object.t1 = object.t1.max(self.t0);
                let last = self.written.get(&id).and_then(Option::as_ref);
                if last.is_none_or(|last| !says_same(&object, last)) {
                    self.written.insert(id, Some(object.clone()));
                    self.lines.push(Line::Msaa(Box::new(object.clone())));
                }
                Some(object)
            }
            Err(Failure::Gone(t)) => {
                if !matches!(self.written.insert(id, None), Some(None)) {
                    let what = Subject::Object(id);
                    self.lines.push(Line::Gone(Gone { t, what }));
                }
                None
            }
            Err(Failure::Failed) => None,
        };
        self.read.insert(id, read.clone());
        read
    }
}

fn says_same(new: &Msaa, last: &Msaa) -> bool {
    new.props == last.props
        && new.parent == last.parent
        && new.children == last.children
        && new.focus == last.focus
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

    #[test]
    fn a_button_is_written_with_its_siblings_and_ancestors_once() {
        let mut dialog = Dialog {
            second: true,
            reads: 0,
        };
        let mut written = Written::default();
        let first = [object(-4, 1), object(-4, 2)];
        let mut lines = written.read(&mut dialog, WorldTime(50), &first);
        assert_eq!((lines.len(), dialog.reads), (4, 4));
        dialog.second = false;
        let more = written.read(&mut dialog, WorldTime(80), &first);
        assert_eq!(more.len(), 1, "{more:?}");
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
}
