//! `read Ia2UniqueId` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::property::PropertyId;

use super::{ENTRY, HEADING, Told, reads};
use crate::common::integer;

/// Each object's own number. A plain MSAA object is not asked.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    reads(
        HEADING,
        PropertyId::Ia2UniqueId,
        integer(-5),
        Told::NotAsked,
    );
    reads(ENTRY, PropertyId::Ia2UniqueId, integer(-6), Told::NotAsked);
}
