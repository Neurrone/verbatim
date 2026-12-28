//! The cells of the `ia2` column: reads of mockapp's objects that have
//! `IAccessible2` (`fixtures/ia2.json`), each reached and read through MSAA, as
//! the reader does. No read here has a `gone`, which `msaa::step_read` covers:
//! an object gone is not reached. How a read fails when `IAccessible2` alone
//! does is the reader's unit tests'
//! (`crates/verbatim-reader-rules-rewrite/src/values/tests/ia2_values.rs`).
//!
//! The interface crosses processes through marshalling code that Windows 11
//! registers. A machine without it reads the same object as a plain MSAA one, so
//! there every case fails and says that the code is missing.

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

/// Fails unless Windows has marshalling code registered for `IAccessible2`.
#[expect(unsafe_code, reason = "CoGetPSClsid takes a raw identifier")]
fn require_marshalling() {
    let found = on_platform(|_| {
        let interface = IACCESSIBLE2;
        // SAFETY: an identifier that outlives the call, on a thread in an
        // apartment.
        unsafe { CoGetPSClsid(&raw const interface) }
    });
    if let Err(error) = found {
        panic!("this Windows has no marshalling code registered for IAccessible2: {error}");
    }
}

/// Checks that `object` is read through `IAccessible2` and that its read of `id`
/// gives `expected`, none for a property the object does not have.
fn reads(object: i32, id: PropertyId, expected: Option<PropertyValue>) {
    require_marshalling();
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
    assert_eq!(NodeApi::of(&node.node), NodeApi::Ia2);
    let answer = node.values.answer(id).expect("the object is asked for it");
    assert_eq!(answer.value, Ok(expected));
}
