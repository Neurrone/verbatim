//! `read Ia2Attributes` through `IAccessible2`: one read of the property per outcome of its
//! own, over mockapp's fixture.

use verbatim_model::property::{Attribute, Attributes, PropertyId, PropertyValue};

use super::{ENTRY, HEADING, Told, reads};

/// Each attribute by its name, and an empty set of an object that gives none. A
/// plain MSAA object is not asked.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let written = [("level", "2"), ("tag", "h2"), ("xml-roles", "heading")];
    let attributes =
        written.map(|(name, value)| (name.to_owned(), Attribute::Text(value.to_owned())));
    let told = |attributes| Some(PropertyValue::Attributes(attributes));
    let id = PropertyId::Ia2Attributes;
    reads(
        HEADING,
        id,
        told(Attributes(attributes.into())),
        Told::NotAsked,
    );
    reads(ENTRY, id, told(Attributes::default()), Told::NotAsked);
}
