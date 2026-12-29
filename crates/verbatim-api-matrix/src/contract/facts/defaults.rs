//! What a program's answer says of a property that an element does not have,
//! beside a call's, for every property that a read asks, by the readers' own list
//! ([`PROPERTIES`]), and every other that UI Automation knows: its cache holds the
//! property's default there, which only `verbatim_live::elements` tells from an
//! answer of the application.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_live::elements::{Elements, answered};
use verbatim_reader_rules::values::uia::PROPERTIES;
use verbatim_recording::raw::Raw;
use verbatim_uia::{ById, Held, LackTold, Uia, lack_told, raw_variant};
use verbatim_uia_rops::{Builder, Error};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, TreeScope_Subtree, UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_ProcessIdPropertyId, UIA_ProviderDescriptionPropertyId,
};

use crate::common::{Api, MockApp};

/// Every element of `app`'s window, in the raw view.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on live elements"
)]
fn all(client: &Uia, app: &MockApp) -> Vec<IUIAutomationElement> {
    let window = client.window_live(isize::from(app.window()));
    let window = window.expect("mockapp's window");
    let raw = client.raw_condition().expect("a condition");
    // SAFETY: live elements and a live condition.
    unsafe {
        let found = window.FindAll(TreeScope_Subtree, &raw).expect("elements");
        let count = found.Length().expect("a count");
        (0..count)
            .map(|at| found.GetElement(at).expect("an element"))
            .collect()
    }
}

/// `element` as a program answers it, with `ids` cached; none for a part of the
/// window that UI Automation adds in this process, which no program can take.
fn by_program(element: &IUIAutomationElement, ids: &[UiaPropertyId]) -> Option<ById> {
    let mut b = Builder::new();
    let imported = b.import_element(element);
    let elements = Elements::new(&mut b, ids);
    elements.fill(&mut b, imported);
    let [found, lacks, read_only] = [(); 3].map(|()| {
        let list = b.new_array();
        b.add_to_results(list)
    });
    b.array_append(found, imported);
    elements.read_again(&mut b, found, lacks, read_only);
    let ran = match b.finish().execute() {
        Ok(ran) => ran,
        Err(Error::Import(_)) => return None,
        Err(error) => panic!("the program failed: {error:?}"),
    };
    let lacks = ran.get(lacks).expect("a list");
    let found = answered(ran.get(found).expect("a list"), &lacks, ids);
    found.expect("the lists the program makes").remove(0)
}

/// Whether a value is what an application that says nothing has: an empty text
/// or list, no element, zero or false.
fn says_nothing(value: &Raw) -> bool {
    if let Raw::Variant(answer) = value {
        return says_nothing(&answer.v);
    }
    if let Raw::Str(text) = value {
        return text.units().is_empty();
    }
    if let Raw::List(items) = value {
        return items.is_empty();
    }
    matches!(value, Raw::Null | Raw::Int(0) | Raw::Bool(false))
}

/// Every property of every element, over controls that have few patterns: a
/// program says "not supported" where a call does, but for those properties whose
/// default the reads take as none. That they do, each read of the property table
/// shows (`step_read_text_with_formatting`,
/// `what_a_control_lacks_is_read_as_by_calls`).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_property_that_is_lacking_is_told_as_by_a_call() {
    let client = Uia::new().expect("a client");
    let known = |id: &i32| client.id_request(&[*id]).is_ok();
    let read = PROPERTIES.iter().map(|property| property.0);
    let ids: BTreeSet<i32> = (30_000..30_300).filter(known).chain(read).collect();
    let ids: Vec<i32> = ids.into_iter().collect();
    let request = client.id_request(&ids).expect("a request");
    let asked: Vec<_> = ids.iter().copied().map(UiaPropertyId).collect();
    let read = |of: &ById, id| match of.cached(id) {
        Ok(Held::Value(value)) => Some(raw_variant(&value)),
        Ok(Held::NotSupported) => None,
        Err(error) => panic!("{id}: {error:?}"),
    };
    let apps: [fn() -> MockApp; 3] = [
        || MockApp::start_details(Api::Uia),
        MockApp::start_page,
        MockApp::start_lacking,
    ];
    let mut wrong = BTreeMap::new();
    let (mut lacking, mut had) = (BTreeSet::new(), BTreeSet::new());
    for app in apps {
        let app = app();
        let mut compared = 0;
        for element in all(&client, &app) {
            let Some(found) = by_program(&element, &asked) else {
                continue;
            };
            compared += 1;
            let called = request.fill(&element).expect("the call");
            for id in &ids {
                let (call, program) = (read(&called, *id), read(&found, *id));
                let lacks = call.is_none();
                if lacks { &mut lacking } else { &mut had }.insert(*id);
                // Whether the program is told apart, or its default need not be.
                let told = if lacks && lack_told(*id) == LackTold::AsNone {
                    // Content and control unless it says not.
                    let shown = [30016, 30017].contains(id);
                    program.as_ref().is_none_or(says_nothing) || shown
                } else {
                    call == program
                };
                // Whose text names the process the element was read from.
                if !told && *id != UIA_ProviderDescriptionPropertyId.0 {
                    wrong.insert(*id, format!("{call:?} by a call, {program:?}"));
                }
            }
        }
        assert_ne!(compared, 0, "no element was read by a program");
    }
    println!("RESULT {} lacking, {} there", lacking.len(), had.len());
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Those whose default is taken as none were each lacked by some control, but for
    // what UI Automation has of every one.
    let every_control_has = [
        UIA_HasKeyboardFocusPropertyId,
        UIA_IsKeyboardFocusablePropertyId,
        UIA_IsPasswordPropertyId,
        UIA_IsOffscreenPropertyId,
        UIA_ProcessIdPropertyId,
        UIA_NativeWindowHandlePropertyId,
        UIA_ProviderDescriptionPropertyId,
    ];
    let mut as_none = ids.clone();
    as_none.retain(|id| lack_told(*id) == LackTold::AsNone);
    as_none.retain(|id| !lacking.contains(id) && !every_control_has.map(|it| it.0).contains(id));
    assert_eq!(as_none, [0; 0], "no control was seen to lack these");
    // Asked of a control that lacks it, every one but what each control has.
    let always: Vec<_> = ids.iter().filter(|id| !lacking.contains(id)).collect();
    println!("RESULT never lacking: {always:?}");
}
