//! Tests of the fact's reads.

use crate::platform::{CallError, GoneBy, WindowNow};
use crate::scripted::{el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{WINDOW, facts};
use crate::values::{Object, Source, read};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::ReadSet;
use verbatim_windows_calls::api::msaa::IntegerMessage;

#[test]
fn a_tree_view_items_child_count_walks_its_children_by_message() {
    let ids = HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object: objid::CLIENT,
                child: 7,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    // A tree view before comctl 6 maps nothing: the child id is its item.
    for (mapped, item) in [(100_i64, 100), (0, 7)] {
        let mut script = scripted();
        script
            .world()
            .window(
                WindowHandle::of::<256>(),
                Some(facts("SysTreeView32", true)),
            )
            .object_ids(el("o"), ids)
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewItemOfChild,
                7,
                0,
                Ok::<_, CallError>(mapped),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                4,
                item,
                Ok::<_, CallError>(101_i64),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                1,
                101,
                Ok::<_, CallError>(102_i64),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                1,
                102,
                Ok::<_, CallError>(0_i64),
            );
        assert_eq!(
            msaa(&mut script, &[PropertyId::ChildCount]),
            [Ok(Some(PropertyValue::Count(2)))]
        );
    }
    let mut script = scripted();
    script
        .world()
        .window(
            WindowHandle::of::<256>(),
            Some(facts("SysListView32", true)),
        )
        .object_ids(el("o"), ids);
    assert_eq!(msaa(&mut script, &[PropertyId::ChildCount]), [Ok(None)]);
    // A class that only holds the tree view's name is not one, as NVDA
    // judges the class its map gives.
    let mut script = scripted();
    script
        .world()
        .window(
            WindowHandle::of::<256>(),
            Some(facts("SysTreeView32Ex", true)),
        )
        .object_ids(el("o"), ids);
    assert_eq!(msaa(&mut script, &[PropertyId::ChildCount]), [Ok(None)]);
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle::of::<256>(), None::<WindowNow>);
    let object = Object::Msaa(script.world().object_of(el("o")));
    assert_eq!(
        read(
            &mut script,
            WINDOW,
            Source::Object(&object, &ReadSet::of(&[PropertyId::ChildCount]))
        ),
        Err(CallError::Gone(GoneBy::Check))
    );
}
