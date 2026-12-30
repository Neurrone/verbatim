//! A paused walk saved and restored.

use std::collections::BTreeSet;

use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_protocol::peer::batch::ReadSet;
use verbatim_protocol::peer::fixtures::{text, window};
use verbatim_protocol::peer::walk::{DepthAndPause, NodeReads, UiaWalker};

use super::{ChildPlaces, Children, Level, Listed, SubtreeWalk, Tree, Visited, WalkReads};
use crate::arena::Node;
use crate::platform::MsaaObject;
use crate::saved::{restore_part, saving};
use crate::scripted::{Apis, el};
use crate::values::Object;

/// A paused walk, kept in its worker's arena between two requests,
/// with a level of each kind of children, restores to a walk that saves
/// to the same bytes, its MSAA children still to walk in order.
#[test]
fn a_paused_walk_restores_to_the_same_bytes() {
    let level = |name, place, children| Level {
        node: Node::lent(el(name), window(3)),
        place,
        children,
    };
    let held = HeldIds {
        event: None,
        held_child: 0,
    };
    let listed = Listed {
        of: MsaaObject::held(el("list"), held, Vec::new()),
        answered: vec![Object::Uia(el("first")), Object::Uia(el("second"))].into_iter(),
        unasked: ChildPlaces::of(3),
    };
    let elements = vec![el("third"), el("fourth")].into_iter();
    let walk = SubtreeWalk::<Apis> {
        tree: Tree::Walker(UiaWalker::Raw),
        enter: None,
        levels: DepthAndPause::default(),
        reads: WalkReads::new(NodeReads::always(ReadSet::new()), []),
        open: vec![
            level("start", None, Children::After(el("after"))),
            level("listed", Some(1), Children::Listed(listed)),
            level("elements", Some(1), Children::Elements(elements)),
            level("unasked", Some(2), Children::Unasked),
            level("walked", Some(3), Children::Walked),
        ],
        seen: BTreeSet::from([
            Visited::Uia(vec![42, 1]),
            Visited::Msaa(MsaaIds {
                window: window(3).handle,
                object: objid::CLIENT,
                child: 0,
            }),
        ]),
        answered: 4,
    };
    let saved = saving(|serializer| serde::Serialize::serialize(&walk, serializer)).expect("saved");
    let restored: SubtreeWalk<Apis> = restore_part(&saved, |deserializer| {
        serde::Deserialize::deserialize(deserializer)
    })
    .expect("restored");
    let again = saving(|serializer| serde::Serialize::serialize(&restored, serializer))
        .expect("saved again");
    assert_eq!(again, saved);
    assert_eq!(text(&restored), text(&walk));
}
