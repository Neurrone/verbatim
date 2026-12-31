//! The typed subjects, read sets and matcher: each form a subject is made in
//! names what it was made with and travels as itself, and a form or a property
//! a type cannot take does not decode.

use super::super::batch::{Earlier, Malformed, Redirect, StepPlace};
use super::super::fixtures::{focus_subject, sent};
use super::super::matcher::{ApiMatcher, Is, IsAnyOf, MsaaMatcher, WrongKind};
use super::super::properties::{
    CommonProperty, Ia2Property, MsaaProperty, NodeApi, ReadSet, UiaProperty,
};
use super::super::{
    ActionNodeRef, CoreRef, Ia2Node, Matcher, MsaaNodeRef, Named, NodeRef, NonEmpty, PlainMsaaNode,
    PlainWindow, ReaderNodeRef, ReaderTextNodeRef, Subject, TextNodeRef, Token, UiaNode,
};
use super::identity::msaa;
use verbatim_model::property::{PropertyId, PropertyValue, props};
use verbatim_model::{Role, State, StateSet, WindowHandle};

/// A node's reads: each property's value in `values`, none for the rest.
fn reading(
    values: Vec<(PropertyId, PropertyValue)>,
) -> impl Fn(PropertyId) -> Result<Option<PropertyValue>, ()> {
    move |id| {
        let found = values.iter().find(|(each, _)| *each == id);
        Ok(found.map(|(_, value)| value.clone()))
    }
}

fn encoded<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

/// What `text` decodes to as a subject of type `R`, as the decode's error
/// text when it does not.
fn decoded<R: super::super::Slot>(text: &str) -> Result<String, String> {
    serde_json::from_str::<Subject<R>>(text)
        .map(|subject| format!("{:?}", subject.named()))
        .map_err(|error| error.to_string())
}

/// Each form a subject is made in names what it was made with, and travels under
/// its own tag and comes back the same: a node; an earlier step's answer, all of
/// it or one item; an event's token; an MSAA event's object; a window's element
/// or MSAA object; a plain window; and the focus.
#[test]
fn each_form_names_what_it_was_made_with_and_travels_as_itself() {
    let window = WindowHandle::of::<5>();
    let ids = msaa(3);
    let node = ReaderNodeRef::Uia(sent(7, 1));
    let token = sent::<Token>(7, 1);
    let earlier = |item| Named::Earlier {
        place: StepPlace(2),
        item,
    };
    let forms: Vec<(Subject<NodeRef>, Named<'_>, &str)> = vec![
        (
            Subject::from(&node),
            Named::Node(node.clone()),
            r#"{"Node":{"Uia":"#,
        ),
        (
            Subject::earlier(Earlier::fixture(StepPlace(2), None)),
            earlier(None),
            r#"{"Earlier":{"place":2,"item":null}}"#,
        ),
        (
            Subject::earlier(Earlier::fixture(StepPlace(2), Some(4))),
            earlier(Some(4)),
            r#"{"Earlier":{"place":2,"item":4}}"#,
        ),
        (
            Subject::<CoreRef<UiaNode>>::from(token.clone()).into(),
            Named::Token(&token),
            r#"{"Token":"#,
        ),
        (
            Subject::<MsaaNodeRef>::event(ids, Redirect::ListChild).into(),
            Named::MsaaEvent {
                ids,
                redirect: Redirect::ListChild,
            },
            r#"{"MsaaEvent":{"ids":"#,
        ),
        (
            Subject::<CoreRef<UiaNode>>::window(window).into(),
            Named::UiaWindow(window),
            r#"{"UiaWindow":5}"#,
        ),
        (
            Subject::<MsaaNodeRef>::window(window).into(),
            Named::MsaaWindow(window),
            r#"{"MsaaWindow":5}"#,
        ),
        (
            Subject::<CoreRef<PlainWindow>>::plain(window).into(),
            Named::Plain(window),
            r#"{"Plain":5}"#,
        ),
        (focus_subject(), Named::Focus, r#""Focus""#),
    ];
    for (subject, named, tag) in forms {
        let text = encoded(&subject);
        assert!(text.starts_with(tag), "{text}");
        let back: Subject<NodeRef> = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
        let named = format!("{named:?}");
        assert_eq!(format!("{:?}", subject.named()), named);
        assert_eq!(format!("{:?}", back.named()), named);
    }
}

/// A sealed form a slot's type has no constructor for is refused as the
/// batch decodes, `Malformed::Subject`, and one it has is taken.
#[test]
fn a_sealed_form_its_slot_cannot_take_does_not_decode() {
    let refused = Err(Malformed::Subject.to_string());
    // The focus, which a reader reads through UI Automation alone.
    assert!(decoded::<NodeRef>(r#""Focus""#).is_ok());
    assert!(decoded::<TextNodeRef>(r#""Focus""#).is_ok());
    assert!(decoded::<ActionNodeRef>(r#""Focus""#).is_ok());
    assert_eq!(decoded::<MsaaNodeRef>(r#""Focus""#), refused);
    assert_eq!(decoded::<CoreRef<PlainWindow>>(r#""Focus""#), refused);
    // A plain window, which no text step or act takes.
    assert!(decoded::<CoreRef<PlainWindow>>(r#"{"Plain":5}"#).is_ok());
    assert_eq!(decoded::<TextNodeRef>(r#"{"Plain":5}"#), refused);
    assert_eq!(decoded::<ActionNodeRef>(r#"{"Plain":5}"#), refused);
    // A window read through the other API.
    assert!(decoded::<TextNodeRef>(r#"{"UiaWindow":5}"#).is_ok());
    assert_eq!(decoded::<TextNodeRef>(r#"{"MsaaWindow":5}"#), refused);
    assert_eq!(decoded::<MsaaNodeRef>(r#"{"UiaWindow":5}"#), refused);
    assert!(decoded::<ActionNodeRef>(r#"{"MsaaWindow":5}"#).is_ok());
    // An MSAA event's object, which no IAccessible2 slot has a constructor
    // for: a window's own object is plain until it is read.
    let event = encoded(&Subject::<MsaaNodeRef>::event(msaa(3), Redirect::No));
    assert!(decoded::<MsaaNodeRef>(&event).is_ok());
    assert_eq!(decoded::<CoreRef<Ia2Node>>(&event), refused);
    assert_eq!(decoded::<TextNodeRef>(&event), refused);
    // A node of another API is refused by its reference's own decode.
    let msaa_node = r#"{"Node":{"Plain":{"id":{"keeper":"Root","number":7},"window":null}}}"#;
    assert!(decoded::<MsaaNodeRef>(msaa_node).is_ok());
    assert!(decoded::<TextNodeRef>(msaa_node).is_err());
}

/// A text's node travels under its API's tag, a plain MSAA object as
/// `Msaa`, and comes back the same; an `IAccessible2` object, which no text
/// step takes yet, does not decode as one.
#[test]
fn a_text_node_travels_under_its_apis_tag() {
    let id = r#"{"id":{"keeper":"Root","number":7},"window":{"handle":1,"#;
    let forms = [
        (ReaderTextNodeRef::Uia(sent::<UiaNode>(7, 1)), "Uia"),
        (ReaderTextNodeRef::Msaa(sent::<PlainMsaaNode>(7, 1)), "Msaa"),
    ];
    for (node, tag) in forms {
        let subject = Subject::<TextNodeRef>::from(&node);
        let text = encoded(&subject);
        assert!(
            text.starts_with(&format!(r#"{{"Node":{{"{tag}":{id}"#)),
            "{text}"
        );
        let back: Subject<TextNodeRef> = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
        let widened = format!("{:?}", back.named());
        assert_eq!(widened, format!("{:?}", Named::Node(node.into())));
    }
    let ia2 = r#"{"Node":{"Ia2":{"id":{"keeper":"Root","number":7},"window":null}}}"#;
    assert!(decoded::<MsaaNodeRef>(ia2).is_ok());
    assert!(decoded::<TextNodeRef>(ia2).is_err());
}

/// What a reader resolves names the same thing the subject was made with.
#[test]
fn a_subject_names_what_it_was_made_with() {
    let window = WindowHandle::of::<5>();
    let named = |subject: Subject<NodeRef>| format!("{:?}", subject.named());
    assert_eq!(
        named(Subject::<CoreRef<UiaNode>>::window(window).into()),
        format!("{:?}", Named::UiaWindow(window))
    );
    assert_eq!(
        named(Subject::<MsaaNodeRef>::window(window).into()),
        format!("{:?}", Named::MsaaWindow(window))
    );
    let item = Subject::<TextNodeRef>::earlier(Earlier::fixture(StepPlace(1), Some(3)));
    assert!(matches!(
        item.named(),
        Named::Earlier {
            place: StepPlace(1),
            item: Some(3)
        }
    ));
}

/// An earlier step's answer keeps its step and item as it widens into a
/// type that takes it, alone or as a subject.
#[test]
fn an_earlier_answer_keeps_its_place_as_it_widens() {
    let item = Earlier::<CoreRef<UiaNode>>::fixture(StepPlace(2), Some(5));
    let copy = item;
    assert_eq!((copy.place(), copy.item()), (StepPlace(2), Some(5)));
    let action: Earlier<ActionNodeRef> = item.into();
    let node: Earlier<NodeRef> = action.into();
    assert_eq!((node.place(), node.item()), (StepPlace(2), Some(5)));
    let subject: Subject<ActionNodeRef> = Subject::<CoreRef<UiaNode>>::earlier(item).into();
    let subject: Subject<NodeRef> = subject.into();
    assert!(matches!(
        subject.named(),
        Named::Earlier {
            place: StepPlace(2),
            item: Some(5)
        }
    ));
}

/// A set asks each API only what it reads: a plain window the common
/// properties, a UI Automation element those and UI Automation's, and an
/// MSAA object those and MSAA's.
#[test]
fn a_read_set_asks_each_api_only_what_it_reads() {
    let ids = [
        PropertyId::Name,
        PropertyId::AutomationId,
        PropertyId::ChildCount,
        PropertyId::States,
    ];
    let set = ReadSet::<NodeRef>::of(&ids);
    assert_eq!(
        set.asked_of(NodeApi::Window),
        [PropertyId::Name, PropertyId::States]
    );
    assert_eq!(
        set.asked_of(NodeApi::Uia),
        [
            PropertyId::Name,
            PropertyId::States,
            PropertyId::AutomationId
        ]
    );
    assert_eq!(
        set.asked_of(NodeApi::Msaa),
        [PropertyId::Name, PropertyId::States, PropertyId::ChildCount]
    );
    assert_eq!(set.asked_of(NodeApi::Ia2), set.asked_of(NodeApi::Msaa));
    assert_eq!(set.ids().len(), ids.len());
    // Joined with itself it is the same.
    assert_eq!(set.clone().with(&set), set);
}

/// Every property of the table is in one API's list at least, and a common
/// one is read by both UI Automation and MSAA.
#[test]
fn each_property_is_of_the_apis_that_read_it() {
    for entry in verbatim_model::property::PROPERTIES {
        let id = entry.id;
        let both = entry.apis.uia.is_some() && entry.apis.msaa;
        assert_eq!(CommonProperty::of(id).is_some(), both, "{id:?}");
        assert_eq!(
            UiaProperty::of(id).is_some(),
            entry.apis.uia.is_some(),
            "{id:?}"
        );
        assert_eq!(Ia2Property::of(id).is_some(), entry.apis.ia2, "{id:?}");
        assert!(
            entry.apis.uia.is_some() || entry.apis.msaa || entry.apis.ia2,
            "{id:?}"
        );
    }
}

/// A list a set's type cannot read that is not empty does not decode, and
/// a property in a list of an API that has no read of it does not either.
#[test]
fn a_read_set_holding_what_its_type_cannot_read_does_not_decode() {
    let uia = r#"{"common":[],"uia":["AutomationId"],"msaa":[],"ia2":[]}"#;
    assert!(serde_json::from_str::<ReadSet<NodeRef>>(uia).is_ok());
    assert!(serde_json::from_str::<ReadSet<CoreRef<UiaNode>>>(uia).is_ok());
    assert!(serde_json::from_str::<ReadSet<MsaaNodeRef>>(uia).is_err());
    assert!(serde_json::from_str::<ReadSet<CoreRef<PlainWindow>>>(uia).is_err());
    let msaa = r#"{"common":[],"uia":[],"msaa":["ChildCount"],"ia2":[]}"#;
    assert!(serde_json::from_str::<ReadSet<MsaaNodeRef>>(msaa).is_ok());
    assert!(serde_json::from_str::<ReadSet<CoreRef<UiaNode>>>(msaa).is_err());
    let common = r#"{"common":["AutomationId"],"uia":[],"msaa":[],"ia2":[]}"#;
    assert!(serde_json::from_str::<ReadSet<NodeRef>>(common).is_err());
    let wrong_list = r#"{"common":[],"uia":["ChildCount"],"msaa":[],"ia2":[]}"#;
    assert!(serde_json::from_str::<ReadSet<NodeRef>>(wrong_list).is_err());
}

/// A test of a value of another kind than its property's is never made,
/// by the constructor or by the decode.
#[test]
fn a_test_of_a_value_of_another_kind_is_never_made() {
    let name = CommonProperty::of(PropertyId::Name).unwrap();
    let role = PropertyValue::Role(Role::Button);
    assert_eq!(
        Is::new(name, role.clone()).err(),
        Some(WrongKind {
            id: PropertyId::Name,
            found: role.kind()
        })
    );
    let made = Matcher::is::<props::Role>(Role::Button);
    let text = encoded(&made);
    assert!(serde_json::from_str::<Matcher>(&text).is_ok());
    let wrong = text.replace("\"Role\",", "\"Name\",");
    assert_ne!(wrong, text, "{text}");
    assert!(serde_json::from_str::<Matcher>(&wrong).is_err());
}

/// A list of no matcher cannot be written or decoded.
#[test]
fn an_empty_list_of_matchers_does_not_decode() {
    let any = Matcher::any(NonEmpty::one(Matcher::is::<props::Role>(Role::Button)));
    let text = encoded(&any);
    assert!(serde_json::from_str::<Matcher>(&text).is_ok());
    assert!(serde_json::from_str::<Matcher>(r#"{"Any":[]}"#).is_err());
    assert!(serde_json::from_str::<Matcher>(r#"{"IsAnyOf":["Role",[]]}"#).is_err());
}

/// A branch of one API holds of a node of that API alone, and what it reads
/// goes in its API's list.
#[test]
fn a_branch_holds_of_its_own_api_alone() {
    let id = UiaProperty::of(PropertyId::AutomationId).unwrap();
    let text = PropertyValue::Text("Close".to_owned());
    let branch = super::super::matcher::ApiMatcher::Is(Is::new(id, text.clone()).unwrap());
    let matcher = Matcher::Uia(Box::new(branch));
    let reads = matcher.reads();
    assert_eq!(reads.asked_of(NodeApi::Uia), [PropertyId::AutomationId]);
    assert_eq!(reads.asked_of(NodeApi::Msaa), []);
    let mut asked = Vec::new();
    let mut read = |id| {
        asked.push(id);
        Ok::<_, ()>(Some(text.clone()))
    };
    assert_eq!(matcher.evaluate(NodeApi::Uia, &mut read), Ok(true));
    for api in [NodeApi::Msaa, NodeApi::Ia2, NodeApi::Window] {
        assert_eq!(matcher.evaluate(api, &mut read), Ok(false), "{api:?}");
    }
    // Not of another API's branch holds there.
    assert_eq!(
        (!matcher.clone()).evaluate(NodeApi::Msaa, &mut read),
        Ok(true)
    );
    assert_eq!(
        asked,
        [PropertyId::AutomationId],
        "read of its own API alone"
    );
}

/// The evaluator reads each property once, in the matcher's order, and
/// stops at the first value that decides.
#[test]
fn a_matcher_reads_each_property_once_and_stops_when_decided() {
    let visible = !Matcher::HasState(State::Invisible);
    let matcher = Matcher::all(NonEmpty::of(
        Matcher::is_any_of::<props::Role>(NonEmpty::of(Role::Pane, [Role::Group])),
        [visible.clone(), visible, Matcher::absent::<props::Name>()],
    ));
    assert_eq!(
        matcher.reads().asked_of(NodeApi::Window),
        [PropertyId::Role, PropertyId::States, PropertyId::Name]
    );
    let mut asked = Vec::new();
    let mut read = |id| {
        asked.push(id);
        let values = [
            (PropertyId::Role, PropertyValue::Role(Role::Group)),
            (PropertyId::States, PropertyValue::States(StateSet::new())),
        ];
        let value = values.into_iter().find(|(each, _)| *each == id);
        Ok::<_, ()>(value.map(|(_, value)| value))
    };
    assert_eq!(matcher.evaluate(NodeApi::Msaa, &mut read), Ok(true));
    assert_eq!(
        asked,
        [PropertyId::Role, PropertyId::States, PropertyId::Name]
    );
    asked.clear();
    let mut read = |id| {
        asked.push(id);
        Ok::<_, ()>(Some(PropertyValue::Role(Role::Button)))
    };
    assert_eq!(matcher.evaluate(NodeApi::Uia, &mut read), Ok(false));
    assert_eq!(asked, [PropertyId::Role], "stopped at the first false");
}

/// A test of one of some values of another kind than its property's is
/// never made either, by the constructor or by the decode, and a test made
/// gives back its property and value.
#[test]
fn a_test_of_any_of_some_values_of_another_kind_is_never_made() {
    let name = CommonProperty::of(PropertyId::Name).unwrap();
    let text = PropertyValue::Text("Save".to_owned());
    let role = PropertyValue::Role(Role::Button);
    assert_eq!(
        IsAnyOf::new(name, NonEmpty::of(text.clone(), [role.clone()])).err(),
        Some(WrongKind {
            id: PropertyId::Name,
            found: role.kind()
        })
    );
    let made = IsAnyOf::new(name, NonEmpty::one(text.clone())).unwrap();
    let wire = encoded(&made);
    assert_eq!(
        serde_json::from_str::<IsAnyOf<CommonProperty>>(&wire).unwrap(),
        made
    );
    let wrong = encoded(&(name, NonEmpty::one(role)));
    assert!(serde_json::from_str::<IsAnyOf<CommonProperty>>(&wrong).is_err());
    let is = Is::new(name, text.clone()).unwrap();
    assert_eq!((is.property(), is.value()), (name, &text));
}

/// An MSAA branch holds of an MSAA object, `IAccessible2` or not, and of
/// no other node; an `IAccessible2` branch of an `IAccessible2` object
/// alone. Each reads in its own API's list, a state's test the states.
#[test]
fn an_msaa_branch_holds_of_msaa_and_ia2_objects_and_an_ia2_branch_of_ia2_alone() {
    let count = MsaaProperty::of(PropertyId::ChildCount).unwrap();
    let three = PropertyValue::Count(3);
    let msaa = Matcher::Msaa(Box::new(ApiMatcher::Is(
        Is::new(count, three.clone()).unwrap(),
    )));
    let ia2 = Matcher::Ia2(Box::new(ApiMatcher::HasState(State::Busy)));
    let reads = Matcher::all(NonEmpty::of(msaa.clone(), [ia2.clone()])).reads();
    assert_eq!(
        reads.asked_of(NodeApi::Msaa),
        [PropertyId::States, PropertyId::ChildCount]
    );
    assert_eq!(reads.asked_of(NodeApi::Uia), [PropertyId::States]);
    let busy: StateSet = [State::Busy].into_iter().collect();
    let mut read = reading(vec![
        (PropertyId::ChildCount, three),
        (PropertyId::States, PropertyValue::States(busy)),
    ]);
    for (api, holds) in [
        (NodeApi::Msaa, true),
        (NodeApi::Ia2, true),
        (NodeApi::Uia, false),
        (NodeApi::Window, false),
    ] {
        assert_eq!(msaa.evaluate(api, &mut read), Ok(holds), "MSAA of {api:?}");
    }
    for (api, holds) in [
        (NodeApi::Ia2, true),
        (NodeApi::Msaa, false),
        (NodeApi::Uia, false),
        (NodeApi::Window, false),
    ] {
        assert_eq!(ia2.evaluate(api, &mut read), Ok(holds), "IA2 of {api:?}");
    }
}

/// Inside a branch, every form tests as the matcher's own do: a value, a
/// missing value, one of some values and a state, joined by all, any and
/// not, reading each property once and stopping when decided; and the
/// first read's error ends the evaluation.
#[test]
fn a_branchs_forms_test_and_read_as_the_matchers_own() {
    let count = MsaaProperty::of(PropertyId::ChildCount).unwrap();
    let name = MsaaProperty::of(PropertyId::Name).unwrap();
    let one_or_two = IsAnyOf::new(
        count,
        NonEmpty::of(PropertyValue::Count(1), [PropertyValue::Count(2)]),
    )
    .unwrap();
    let branch: MsaaMatcher = ApiMatcher::All(Box::new(NonEmpty::of(
        ApiMatcher::IsAnyOf(one_or_two),
        [
            ApiMatcher::Not(Box::new(ApiMatcher::HasState(State::Invisible))),
            ApiMatcher::Any(Box::new(NonEmpty::of(
                ApiMatcher::Absent(name),
                [ApiMatcher::Is(
                    Is::new(count, PropertyValue::Count(2)).unwrap(),
                )],
            ))),
        ],
    )));
    assert_eq!(
        branch.read_in(ReadSet::new()).asked_of(NodeApi::Msaa),
        [PropertyId::States, PropertyId::ChildCount, PropertyId::Name]
    );
    let matcher = Matcher::Msaa(Box::new(branch));
    let values = |count: u32, named: bool| {
        let name = named.then(|| (PropertyId::Name, PropertyValue::Text("Tree".to_owned())));
        let known = [
            (PropertyId::ChildCount, PropertyValue::Count(count)),
            (PropertyId::States, PropertyValue::States(StateSet::new())),
        ];
        reading(known.into_iter().chain(name).collect())
    };
    let mut asked = Vec::new();
    let value = values(1, false);
    let mut logged = |id| {
        asked.push(id);
        value(id)
    };
    assert_eq!(matcher.evaluate(NodeApi::Msaa, &mut logged), Ok(true));
    assert_eq!(
        asked,
        [PropertyId::ChildCount, PropertyId::States, PropertyId::Name],
        "each read once, any stopped at its first true"
    );
    assert_eq!(
        matcher.evaluate(NodeApi::Msaa, &mut values(2, true)),
        Ok(true)
    );
    assert_eq!(
        matcher.evaluate(NodeApi::Msaa, &mut values(1, true)),
        Ok(false)
    );
    assert_eq!(
        matcher.evaluate(NodeApi::Msaa, &mut values(3, false)),
        Ok(false)
    );
    let mut failing = |_| Err::<Option<PropertyValue>, _>("gone");
    assert_eq!(matcher.evaluate(NodeApi::Ia2, &mut failing), Err("gone"));
}

/// The matcher's own forms nest under any and not as under all: each
/// list's matchers are read in order and the first that decides ends it.
#[test]
fn the_matchers_own_forms_nest_under_any_and_not() {
    let matcher = Matcher::any(NonEmpty::of(
        Matcher::is::<props::Role>(Role::Button),
        [!Matcher::any(NonEmpty::one(Matcher::HasState(
            State::Invisible,
        )))],
    ));
    assert_eq!(
        matcher.reads().asked_of(NodeApi::Window),
        [PropertyId::Role, PropertyId::States]
    );
    let states = |states: &[State]| PropertyValue::States(states.iter().copied().collect());
    let mut asked = Vec::new();
    let button = reading(vec![(PropertyId::Role, PropertyValue::Role(Role::Button))]);
    let mut read = |id| {
        asked.push(id);
        button(id)
    };
    assert_eq!(matcher.evaluate(NodeApi::Uia, &mut read), Ok(true));
    assert_eq!(asked, [PropertyId::Role], "stopped at the first true");
    let mut read = reading(vec![(PropertyId::States, states(&[State::Invisible]))]);
    assert_eq!(matcher.evaluate(NodeApi::Uia, &mut read), Ok(false));
    let mut read = reading(vec![(PropertyId::States, states(&[]))]);
    assert_eq!(matcher.evaluate(NodeApi::Uia, &mut read), Ok(true));
}

/// A set is empty until it reads a property, and a common property is one
/// whose entry both UI Automation and MSAA read, as a constant is evaluated
/// too.
#[test]
fn a_read_set_is_empty_until_it_reads_and_a_common_property_is_read_by_both() {
    assert!(ReadSet::<NodeRef>::new().is_empty());
    assert!(!ReadSet::<NodeRef>::of(&[PropertyId::Name]).is_empty());
    assert_eq!(ReadSet::<NodeRef>::of(&[PropertyId::Name]).of_ia2(), []);
    for entry in verbatim_model::property::PROPERTIES {
        assert_eq!(
            CommonProperty::of_const(entry.id),
            CommonProperty::of(entry.id),
            "{:?}",
            entry.id
        );
    }
    let name = CommonProperty::of(PropertyId::Name).unwrap();
    assert_eq!(PropertyId::from(name), PropertyId::Name);
    assert_eq!(PropertyId::from(UiaProperty::from(name)), PropertyId::Name);
}
