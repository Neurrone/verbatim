//! Which object a read or a tell is about: its program, its identity by each
//! API, and the properties its node may hold.

use verbatim_model::objects::{ElementKey, EventIds, HeldIds, MsaaIds, RuntimeId};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};

use super::{Named, NamedFields, answer_to, name, read};
use crate::peer::batch::{self, Done, Malformed, StepOutcome};
use crate::peer::fixtures::{focus_subject, msaa_node, node, node_read, request, result, sent};
use crate::peer::set::{PropertySet, property_set, props};
use crate::peer::*;

/// An event of the listener's says whose its elements are, however the window
/// it names is served. What a request is about says it for all it brings.
#[test]
fn an_object_is_of_the_program_it_was_read_from() {
    let run = |pid| ProcessRun {
        pid: Pid::try_from(pid).expect("a process"),
        created: 1,
    };
    let outpost = Some(ProcessKey::Run(run(50)));
    for (about, process, program) in [
        (None, 40, Some(ProcessKey::Run(run(40)))),
        (None, 60, Some(ProcessKey::Run(run(60)))),
        (outpost, 60, outpost),
    ] {
        let told = UiaTell {
            process: ProcessKey::Run(run(process)),
            ..fixtures::uia(UiaEvent::ElementSelected, 5)
        };
        let mut brought = Vec::new();
        let reader = PeerGeneration(request(2));
        // The listener's event says its own; what a follow is about says
        // it for an outpost's.
        let kept: Box<dyn std::fmt::Debug> = match about {
            None => Box::new(
                FromListener::Event(Box::new(ListenerTell::Uia {
                    tell: told,
                    checked: fixtures::checked(),
                }))
                .parse(reader, about, &mut brought),
            ),
            Some(_) => Box::new(
                FromOutpost::Event {
                    follow: request(3),
                    tell: Box::new(OutpostTell::Uia(told)),
                }
                .parse(reader, about, &mut brought),
            ),
        };
        let read = fixtures::outpost(result(request(3), read()));
        let read = read.parse(reader, about, &mut brought);
        let of: Vec<_> = brought
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .collect();
        let of: Vec<_> = of.iter().map(|object| object.program()).collect();
        assert_eq!(of, [program, about], "{kept:?} {read:?}");
    }
}

/// An MSAA object's event, by its child id.
pub(super) fn msaa(child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle::of::<1>(),
        object: -4,
        child,
    }
}

/// The identity of an MSAA event of `ids`.
const fn msaa_identity(ids: MsaaIds) -> Identity {
    Identity::object(ids)
}

/// The identity of a node a read answers with these two answers: an MSAA
/// object's when it is held by ids, which answers no runtime id, and an
/// element's otherwise.
/// The read of `node`, named "Save", with `identity` its answers of the
/// identity's properties.
fn read_of(node: NodeRef, identity: &[PropertyRead]) -> batch::NodeRead {
    let mut read = node_read(7, 1, name("Save"));
    read.node = node;
    read.values.0.retain(|answer| answer.id == PropertyId::Name);
    read.values.0.extend_from_slice(identity);
    read
}

/// A runtime id's answer.
fn runtime(id: Option<&[i32]>) -> PropertyRead {
    PropertyRead {
        id: PropertyId::RuntimeId,
        value: Ok(id.map(|id| PropertyValue::RuntimeId(RuntimeId(id.to_vec())))),
    }
}

/// An MSAA address's answer.
fn address(held: Option<HeldIds>) -> PropertyRead {
    PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(held.map(PropertyValue::MsaaAddress)),
    }
}

fn identity_read(runtime_id: &[i32], held: Option<HeldIds>) -> Option<Identity> {
    let node = match held {
        Some(held) => read_of(msaa_node(7, 1), &[address(Some(held))]),
        None => read_of(node(7, 1), &[runtime(Some(runtime_id))]),
    };
    let ask = step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let answer = result(request(3), StepOutcome::Done(Done::Read(node)));
    answer_to(ask, answer).unwrap().unwrap().identity
}

/// The identity of the last focus, read by the event's child id `child` and
/// held by `held_child`.
fn last_focus(child: i32, held_child: i32) -> Identity {
    let event = Some(msaa(child).event_ids());
    identity_read(&[], Some(HeldIds { event, held_child })).unwrap()
}

#[test]
fn msaa_objects_are_the_same_only_by_equal_ids() {
    let of = |child| msaa_identity(msaa(child));
    assert!(!of(1).is(&of(2)));
    assert!(of(1).is(&of(1)));
}

/// Two objects whose identities name window 0 are the same by equal object
/// and child ids, as NVDA compares 0 with 0 (`isDuplicateIAccessibleEvent`,
/// `NVDAObjects/IAccessible/__init__.py` 863 to 872), and neither is one in
/// a window. The window crosses the pipe as 0.
#[test]
fn msaa_objects_at_window_0_are_compared_by_their_other_ids() {
    let at = |child| EventIds {
        window: None,
        object: -4,
        child,
    };
    let identity = |child| {
        let event = Some(at(child));
        identity_read(
            &[],
            Some(HeldIds {
                event,
                held_child: 0,
            }),
        )
        .unwrap()
    };
    assert!(identity(3).is(&identity(3)));
    assert!(identity(3).repeats(&identity(3)));
    assert!(!identity(3).is(&identity(4)));
    assert!(!identity(3).is(&last_focus(3, 0)));
    assert!(at(3).msaa_ids().is_none());
    let json = r#"{"window":0,"object":-4,"child":3}"#;
    assert_eq!(serde_json::to_string(&at(3)).unwrap(), json);
    assert_eq!(serde_json::from_str::<EventIds>(json).unwrap(), at(3));
    assert_eq!(
        serde_json::to_string(&msaa(3).event_ids()).unwrap(),
        serde_json::to_string(&msaa(3)).unwrap(),
        "an object in a window crosses as its event's ids do"
    );
}

/// A list gives a deleted item's child id to the next item.
#[test]
fn an_msaa_focus_repeats_only_one_held_by_no_child() {
    let event = msaa_identity(msaa(3));
    assert!(event.repeats(&last_focus(3, 0)));
    assert!(!event.repeats(&last_focus(3, 3)));
    assert!(!event.repeats(&last_focus(2, 0)));
    assert!(!event.repeats(&event), "a last focus that was never read");
}

#[test]
fn an_element_with_no_runtime_id_has_no_identity() {
    assert!(ElementKey::of(RuntimeId(Vec::new())).is_none());
    assert!(identity_read(&[], None).is_none());
}

#[test]
fn a_tell_of_an_element_with_an_empty_runtime_id_is_malformed() {
    let told = Told::Followed {
        runtime_id: ElementKey::of(RuntimeId(vec![42, 1])).unwrap(),
    };
    let text = serde_json::to_string(&told).unwrap();
    assert_eq!(text, r#"{"Followed":{"runtime_id":[42,1]}}"#);
    let empty = text.replace("[42,1]", "[]");
    let read = serde_json::from_str::<Told>(&empty).unwrap_err();
    assert!(
        read.to_string()
            .starts_with("an empty runtime id is no element's key"),
        "{read}"
    );
}

#[test]
fn a_node_read_has_the_identity_of_its_objects_events() {
    let event = msaa_identity(msaa(3));
    assert!(last_focus(3, 3).is(&event));
    let element = Told::Followed {
        runtime_id: ElementKey::of(RuntimeId(vec![42, 1])).unwrap(),
    }
    .identity();
    let read = identity_read(&[42, 1], None).unwrap();
    assert!(read.is(&element));
    assert!(!read.is(&event));
}

/// A node's identity is read from the property of its reference's API
/// alone: an element's runtime id, an MSAA object's address, and neither of
/// a plain window's. The other's is not asked, so an answer of it, or a
/// missing answer of its own, is malformed.
#[test]
fn a_node_reads_its_identity_by_its_references_api() {
    let ask = || step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let parsed = |node: NodeRef, identity: &[PropertyRead]| {
        let answer = result(
            request(3),
            StepOutcome::Done(Done::Read(read_of(node, identity))),
        );
        answer_to(ask(), answer).map(|found| found.unwrap().identity)
    };
    let held = Some(HeldIds {
        event: Some(msaa(3).event_ids()),
        held_child: 0,
    });
    let plain = || NodeRef::Window(sent(7, 1));
    let ia2 = || NodeRef::Msaa(MsaaNodeRef::Ia2(sent(7, 1)));
    let element = parsed(node(7, 1), &[runtime(Some(&[42, 1]))]);
    assert!(element.unwrap().unwrap().event_ids().is_none());
    let object = parsed(msaa_node(7, 1), &[address(held)]).unwrap().unwrap();
    assert_eq!(object.event_ids(), Some(msaa(3).event_ids()));
    let object = parsed(ia2(), &[address(held)]).unwrap().unwrap();
    assert_eq!(object.event_ids(), Some(msaa(3).event_ids()));
    assert!(parsed(plain(), &[]).unwrap().is_none());
    for (node, identity) in [
        (node(7, 1), vec![runtime(Some(&[42, 1])), address(held)]),
        (node(7, 1), vec![runtime(None), address(None)]),
        (node(7, 1), vec![address(held)]),
        (node(7, 1), vec![]),
        (msaa_node(7, 1), vec![runtime(None)]),
        (msaa_node(7, 1), vec![address(None), runtime(None)]),
        (msaa_node(7, 1), vec![]),
        (plain(), vec![runtime(None)]),
        (plain(), vec![address(None)]),
    ] {
        let malformed = parsed(node.clone(), &identity).err();
        assert_eq!(
            malformed,
            Some(Malformed::Properties),
            "{node:?} {identity:?}"
        );
    }
}

/// A property of another API is never asked, and so is none to the set:
/// a plain window's read of a set that asks a UI Automation property alone
/// parses with that property none, from an answer that has no read of it.
#[test]
fn a_property_not_of_a_nodes_api_is_none_to_its_set() {
    property_set! {
        /// A set of a UI Automation property and a common one.
        struct Mixed, MixedFields { name: props::Name, id: props::AutomationId }
    }
    let ask = step::Read::<Mixed>::of(focus_subject::<NodeRef>()).with_node();
    let read = read_of(NodeRef::Window(sent(7, 1)), &[]);
    let answer = result(request(3), StepOutcome::Done(Done::Read(read)));
    let found = answer_to(ask, answer).unwrap().unwrap();
    assert_eq!(found.read.name(), Ok(Some(&"Save".to_owned())));
    assert_eq!(found.read.id(), Ok(None));
    // An answer of it from a node that was not asked is malformed.
    let ask = step::Read::<Mixed>::of(focus_subject::<NodeRef>()).with_node();
    let mut read = read_of(NodeRef::Window(sent(7, 1)), &[]);
    read.values.0.push(PropertyRead {
        id: PropertyId::AutomationId,
        value: Ok(None),
    });
    let answer = result(request(3), StepOutcome::Done(Done::Read(read)));
    assert_eq!(answer_to(ask, answer).err(), Some(Malformed::Properties));
}

/// On the wire a node is its id and window under its API's tag, so the
/// reference itself says its API, and an `IAccessible2` object is an MSAA
/// one.
#[test]
fn a_node_travels_under_its_apis_tag() {
    let wire = |node: &NodeRef| serde_json::to_string(node).unwrap();
    let id = |text: &str| {
        let at = text.find("{\"id\"").unwrap();
        text[..at].to_owned()
    };
    let ia2 = NodeRef::Msaa(MsaaNodeRef::Ia2(sent(7, 1)));
    let nodes = [
        node(7, 1),
        msaa_node(7, 1),
        ia2,
        NodeRef::Window(sent(7, 1)),
    ];
    let tags: Vec<String> = nodes.iter().map(|node| id(&wire(node))).collect();
    assert_eq!(
        tags,
        [
            r#"{"Uia":"#,
            r#"{"Msaa":{"Plain":"#,
            r#"{"Msaa":{"Ia2":"#,
            r#"{"Window":"#
        ]
    );
    for node in nodes {
        let back: NodeRef = serde_json::from_str(&wire(&node)).unwrap();
        assert_eq!(wire(&back), wire(&node));
    }
}

/// A narrower reference widens to a `NodeRef` of the same API and object:
/// an action's node is a UI Automation or MSAA one, and an MSAA node keeps
/// whether it is `IAccessible2`.
#[test]
fn a_narrower_reference_widens_to_its_own_api() {
    let wire = |node: NodeRef| serde_json::to_string(&node).unwrap();
    let ia2 = MsaaNodeRef::from(sent::<Ia2NodeRef>(7, 1));
    let plain = MsaaNodeRef::from(sent::<PlainMsaaNodeRef>(8, 1));
    assert_eq!(
        (ia2.id(), plain.id()),
        (sent::<Ia2NodeRef>(7, 1).id(), sent::<Ia2NodeRef>(8, 1).id())
    );
    let uia = || sent::<UiaNodeRef>(9, 1);
    let widened = [
        (
            NodeRef::from(ActionNodeRef::from(uia())),
            NodeRef::from(uia()),
        ),
        (
            NodeRef::from(ActionNodeRef::from(ia2.clone())),
            NodeRef::from(ia2),
        ),
        (
            NodeRef::from(ActionNodeRef::from(plain.clone())),
            NodeRef::from(plain),
        ),
        (
            NodeRef::from(sent::<WindowNodeRef>(6, 1)),
            NodeRef::Window(sent(6, 1)),
        ),
    ];
    for (from, is) in widened {
        assert_eq!(wire(from), wire(is));
    }
}

/// A reader answers its node's identity property, with an identity's
/// value or none.
#[test]
fn a_node_read_without_its_identity_is_malformed() {
    let ask = || step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let malformed = |node| {
        let answer = result(request(3), StepOutcome::Done(Done::Read(node)));
        answer_to(ask(), answer).unwrap_err()
    };
    let wrong = |id| PropertyRead {
        id,
        value: Ok(Some(PropertyValue::Flag(true))),
    };
    for (node, id) in [
        (node(7, 1), PropertyId::RuntimeId),
        (msaa_node(7, 1), PropertyId::MsaaAddress),
    ] {
        assert_eq!(malformed(read_of(node.clone(), &[])), Malformed::Properties);
        assert_eq!(
            malformed(read_of(node, &[wrong(id)])),
            Malformed::Properties
        );
    }
}

#[test]
fn a_set_answered_twice_for_one_property_is_refused() {
    let mut values = name("Save");
    values.0.extend(name("Open").0);
    assert_eq!(
        Named::parse(values).err(),
        Some(crate::peer::set::SetMismatch::Repeated(PropertyId::Name))
    );
    let built = Named::new(NamedFields { name: Ok(None) });
    assert_eq!(built.name(), Ok(None));
}

/// A property whose read failed keeps its failure through the set's parse,
/// so Core can tell it from none; a node whose identity reads failed has
/// no identity, as one with none.
#[test]
fn a_failed_property_read_is_kept_as_it_came() {
    let failed = PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Err(AppFailure::TimedOut),
    }]);
    let parsed = Named::parse(failed).unwrap();
    assert_eq!(parsed.name(), Err(AppFailure::TimedOut));
    let mut node = node_read(7, 1, name("Save"));
    for answer in node
        .values
        .0
        .iter_mut()
        .filter(|answer| answer.id != PropertyId::Name)
    {
        answer.value = Err(AppFailure::Unreadable);
    }
    let ask = step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let answer = result(request(3), StepOutcome::Done(Done::Read(node)));
    let found = answer_to(ask, answer).unwrap().unwrap();
    assert!(found.identity.is_none());
}

/// An unread console host is never the same process as another, not even
/// as another unread one: the one rule both the model and win32 use.
#[test]
fn an_unread_console_host_is_no_process_the_same_as_another() {
    use verbatim_model::window::{Same, ServingProcess};
    let process =
        |pid| ServingProcess::Process(verbatim_model::Pid::try_from(pid).expect("a process"));
    assert_eq!(process(4).same_process(process(4)), Same::Yes);
    assert_eq!(process(4).same_process(process(8)), Same::No);
    for (one, other) in [
        (ServingProcess::UnreadConsole, ServingProcess::UnreadConsole),
        (ServingProcess::UnreadConsole, process(4)),
        (process(4), ServingProcess::UnreadConsole),
    ] {
        assert_eq!(one.same_process(other), Same::Unknown);
    }
}
