//! The cells of the `ia2` column: reads of mockapp's objects that have
//! `IAccessible2` (`fixtures/ia2.json`), each reached and read through MSAA, as
//! the reader does. No read here has a `gone`, which `msaa::step_read` covers:
//! an object gone is not reached. How a read fails when `IAccessible2` alone
//! does is the reader's unit tests'
//! (`crates/verbatim-reader-rules-rewrite/src/values/tests/ia2_values.rs`).
//!
//! The interface crosses processes through marshalling code that Windows
//! registers, and an edition of Windows may register none. The same object then
//! reads as a plain MSAA one, which each case checks there instead; `facts` says
//! in a run's output which of the two it was.

mod facts;
mod read_ia2_attributes;
mod read_ia2_unique_id;
mod read_level;
mod read_position_in_set;
mod read_role;
mod read_set_size;
mod read_states;

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::NodeApi;
use verbatim_protocol::peer::batch::{Done as StepDone, StepOutcome};
use windows::Win32::System::Com::CoGetPSClsid;
use windows::core::GUID;

use crate::common::{MockApp, Reached, answer_alone, on_platform, read};

/// The heading "Orders", of level 2, by the object id mockapp answers a node by,
/// one more than its place in the fixture.
const HEADING: i32 = 2;
/// The edit field "Email", whose `IAccessible2` names no role and gives no
/// place and no attributes.
const ENTRY: i32 = 3;
/// The list item "Small", the second of three, whose level only its attributes
/// give.
const ITEM: i32 = 4;

/// `IID_IAccessible2`.
const IACCESSIBLE2: GUID = GUID::from_u128(0xE89F_726E_C4F4_4C19_BB19_B647_D7FA_8478);

/// Whether Windows has marshalling code registered for `IAccessible2`, which it
/// also prints.
#[expect(unsafe_code, reason = "CoGetPSClsid takes a raw identifier")]
fn marshalled() -> bool {
    let found = on_platform(|_| {
        let interface = IACCESSIBLE2;
        // SAFETY: an identifier that outlives the call, on a thread in an
        // apartment.
        unsafe { CoGetPSClsid(&raw const interface) }
    });
    match &found {
        Ok(class) => println!(
            "RESULT the ia2 cells read through IAccessible2, marshalled by class {class:?}"
        ),
        Err(error) => println!(
            "RESULT the ia2 cells read as plain MSAA, since Windows has no marshalling code for IAccessible2: {error}"
        ),
    }
    found.is_ok()
}

/// What the read of one property gives.
#[derive(Debug, PartialEq)]
enum Told {
    /// The object is not asked for the property.
    NotAsked,
    /// This, none for a property the object does not have.
    Gives(Option<PropertyValue>),
}

/// Checks that `object`'s read of `id` gives `ia2`, or where the interface has no
/// marshalling code what a plain MSAA object does.
fn reads(object: i32, id: PropertyId, ia2: Option<PropertyValue>, plain: Told) {
    let app = MockApp::start_ia2();
    // The object itself, as a browser's is, not a child id of its parent's, of
    // which `IAccessible2` is not asked.
    let ids = MsaaIds {
        window: app.window(),
        object,
        child: 0,
    };
    let outcome = answer_alone(read(Reached::Object(ids), &[id]));
    let StepOutcome::Done(StepDone::Read(node)) = outcome else {
        panic!("not a read's answer: {outcome:?}");
    };
    let told = node.values.answer(id).map_or(Told::NotAsked, |answer| {
        Told::Gives(answer.value.clone().expect("a read that did not fail"))
    });
    let expected = if marshalled() {
        (NodeApi::Ia2, Told::Gives(ia2))
    } else {
        (NodeApi::Msaa, plain)
    };
    assert_eq!((NodeApi::of(&node.node), told), expected);
}
