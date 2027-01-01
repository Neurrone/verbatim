//! A worker's saved form's round trip: each object it keeps saves as its recording id.

use serde::{Deserialize, Serialize};
use verbatim_model::EditSelection;
use verbatim_model::objects::HeldIds;
use verbatim_protocol::peer::fixtures::{text, window};
use verbatim_windows_calls::object::ObjectId;

use super::{restore_part, saving};
use crate::arena::{Arena, Held, HeldObject, Node, WindowNode};
use crate::platform::{MsaaObject, ReplayMayBlock};
use crate::scripted::Apis;
use crate::values::Object;
use verbatim_protocol::peer::WorkerId;

fn id(n: u32) -> ObjectId {
    format!("o2.{n}").parse().expect("an object id")
}

/// A worker's arena, with an object of each kind it keeps, saves each as
/// its recording id and restores to an arena that saves to the same bytes;
/// another worker's part is refused.
#[test]
fn a_workers_arena_restores_to_the_same_bytes() {
    let worker = WorkerId::mint(4);
    let mut arena = Arena::<Apis>::new(worker, ReplayMayBlock);
    let held = HeldIds {
        event: None,
        held_child: 3,
    };
    let msaa = MsaaObject::held(id(2), held, b"identity".to_vec());
    let real = |class: &str| verbatim_model::window::RawWindow {
        control_id: 7,
        ..verbatim_protocol::peer::fixtures::raw_window(class)
    };
    let kept = [
        Held::Object(HeldObject::Node(Node::lent(id(1), window(3)))),
        Held::Object(HeldObject::Node(Node::read(
            Object::Msaa(msaa),
            window(4),
            real("Button"),
        ))),
        Held::Object(HeldObject::Window(WindowNode {
            window: window(5),
            class: real("Edit"),
        })),
        Held::Object(HeldObject::Plain(window(6))),
        Held::Point {
            at: id(3),
            text: "text".to_owned(),
        },
        Held::Selection {
            range: id(6),
            start: id(4),
            end: id(5),
        },
        Held::EditPoint {
            at: 2,
            text: "edit".to_owned(),
        },
        Held::EditSelection(EditSelection { start: 1, end: 4 }),
    ];
    for each in kept {
        arena.keep(each);
    }
    let saved = saving(|serializer| arena.form().serialize(serializer)).expect("saved");
    let restored = restore_part(&saved, |deserializer| {
        Arena::<Apis>::restore(
            worker,
            ReplayMayBlock,
            Deserialize::deserialize(deserializer)?,
        )
    })
    .expect("restored");
    let again = saving(|serializer| restored.form().serialize(serializer)).expect("saved again");
    assert_eq!(again, saved);
    assert_eq!(text(&restored), text(&arena));
    let other = restore_part(&saved, |deserializer| {
        Arena::<Apis>::restore(
            WorkerId::mint(5),
            ReplayMayBlock,
            Deserialize::deserialize(deserializer)?,
        )
    });
    assert!(other.is_err(), "another worker's part");
}
