//! The typed subjects, read sets and matcher (`docs/design/typed-protocol.md`,
//! sections 3.2, 3.3 and 8): each of today's forms maps to one constructor
//! and travels as itself, and a form or a property a type cannot take does
//! not decode.

use super::super::batch::{Earlier, Malformed, Redirect, StepPlace, SubjectSeal};
use super::super::fixtures::{focus_subject, sent};
use super::super::matcher::{Is, WrongKind};
use super::super::properties::{CommonProperty, NodeApi, ReadSet, UiaProperty};
use super::super::{
    ActionNodeRef, Matcher, MsaaNodeRef, Named, NodeRef, NonEmpty, Subject, TextNodeRef,
    UiaNodeRef, WindowNodeRef,
};
use super::msaa;
use verbatim_model::property::{PropertyId, PropertyValue, props};
use verbatim_model::{Role, State, StateSet, WindowHandle};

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

/// Each of the old subject's forms is one constructor of the new, and
/// travels under its own tag and comes back the same: a node; an earlier
/// step's answer, all of it or one item; an event's token; an MSAA event's
/// object; a window's element or MSAA object, its backend now its type; a
/// plain window; and the focus.
#[test]
fn each_old_form_is_one_constructor_that_travels_as_itself() {
    let window = WindowHandle(5);
    let ids = msaa(3);
    let forms: Vec<(Subject<NodeRef>, &str)> = vec![
        (
            Subject::node(NodeRef::Uia(sent(7, 1))),
            r#"{"Node":{"Uia":"#,
        ),
        (
            Subject::earlier(Earlier::fixture(StepPlace(2), None)),
            r#"{"Earlier":{"place":2,"item":null}}"#,
        ),
        (
            Subject::earlier(Earlier::fixture(StepPlace(2), Some(4))),
            r#"{"Earlier":{"place":2,"item":4}}"#,
        ),
        (
            Subject::<UiaNodeRef>::token(sent(7, 1), SubjectSeal::fixture()).into(),
            r#"{"Token":"#,
        ),
        (
            Subject::<MsaaNodeRef>::event(ids, Redirect::ListChild).into(),
            r#"{"MsaaEvent":{"ids":"#,
        ),
        (
            Subject::<UiaNodeRef>::window(window).into(),
            r#"{"UiaWindow":5}"#,
        ),
        (
            Subject::<MsaaNodeRef>::window(window).into(),
            r#"{"MsaaWindow":5}"#,
        ),
        (
            Subject::<WindowNodeRef>::plain(window).into(),
            r#"{"Plain":5}"#,
        ),
        (focus_subject(), r#""Focus""#),
    ];
    for (subject, tag) in forms {
        let text = encoded(&subject);
        assert!(text.starts_with(tag), "{text}");
        let back: Subject<NodeRef> = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
        assert_eq!(
            format!("{:?}", back.named()),
            format!("{:?}", subject.named())
        );
    }
}

/// A sealed form a slot's type has no constructor for is refused as the
/// batch decodes, `Malformed::Subject`, and one it has is taken.
#[test]
fn a_sealed_form_its_slot_cannot_take_does_not_decode() {
    let refused = Err(Malformed::Subject.to_string());
    // The focus, which a reader reads through UI Automation alone.
    assert!(decoded::<NodeRef>(r#""Focus""#).is_ok());
    assert!(decoded::<UiaNodeRef>(r#""Focus""#).is_ok());
    assert!(decoded::<ActionNodeRef>(r#""Focus""#).is_ok());
    assert_eq!(decoded::<MsaaNodeRef>(r#""Focus""#), refused);
    assert_eq!(decoded::<WindowNodeRef>(r#""Focus""#), refused);
    // A plain window, which no text step or act takes.
    assert!(decoded::<WindowNodeRef>(r#"{"Plain":5}"#).is_ok());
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
    assert_eq!(decoded::<super::super::Ia2NodeRef>(&event), refused);
    assert_eq!(decoded::<UiaNodeRef>(&event), refused);
    // A node of another API is refused by its reference's own decode.
    let msaa_node = r#"{"Node":{"Plain":{"id":{"keeper":"Root","number":7},"window":null}}}"#;
    assert!(decoded::<MsaaNodeRef>(msaa_node).is_ok());
    assert!(decoded::<UiaNodeRef>(msaa_node).is_err());
}

/// What a reader resolves names the same thing the subject was made with.
#[test]
fn a_subject_names_what_it_was_made_with() {
    let window = WindowHandle(5);
    let named = |subject: Subject<NodeRef>| format!("{:?}", subject.named());
    assert_eq!(
        named(Subject::<UiaNodeRef>::window(window).into()),
        format!("{:?}", Named::UiaWindow(window))
    );
    assert_eq!(
        named(Subject::<MsaaNodeRef>::window(window).into()),
        format!("{:?}", Named::MsaaWindow(window))
    );
    let item = Subject::<UiaNodeRef>::earlier(Earlier::fixture(StepPlace(1), Some(3)));
    assert!(matches!(
        item.named(),
        Named::Earlier {
            place: StepPlace(1),
            item: Some(3)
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
    let mut common = 0;
    for entry in verbatim_model::property::PROPERTIES {
        let id = entry.id;
        common += usize::from(CommonProperty::of(id).is_some());
        let both = entry.uia.is_some() && entry.msaa.is_some();
        assert_eq!(CommonProperty::of(id).is_some(), both, "{id:?}");
        assert_eq!(UiaProperty::of(id).is_some(), entry.uia.is_some(), "{id:?}");
        assert!(entry.uia.is_some() || entry.msaa.is_some(), "{id:?}");
    }
    // The table's split: seventeen common, thirteen UI Automation's alone
    // and six MSAA's alone.
    assert_eq!(common, 17);
}

/// A list a set's type cannot read that is not empty does not decode, and
/// a property in a list of an API that has no read of it does not either.
#[test]
fn a_read_set_holding_what_its_type_cannot_read_does_not_decode() {
    let uia = r#"{"common":[],"uia":["AutomationId"],"msaa":[],"ia2":[]}"#;
    assert!(serde_json::from_str::<ReadSet<NodeRef>>(uia).is_ok());
    assert!(serde_json::from_str::<ReadSet<UiaNodeRef>>(uia).is_ok());
    assert!(serde_json::from_str::<ReadSet<MsaaNodeRef>>(uia).is_err());
    assert!(serde_json::from_str::<ReadSet<WindowNodeRef>>(uia).is_err());
    let msaa = r#"{"common":[],"uia":[],"msaa":["ChildCount"],"ia2":[]}"#;
    assert!(serde_json::from_str::<ReadSet<MsaaNodeRef>>(msaa).is_ok());
    assert!(serde_json::from_str::<ReadSet<UiaNodeRef>>(msaa).is_err());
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
