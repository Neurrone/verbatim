//! Tests of the fact's reads.

use crate::platform::{Call, CallError};
use crate::scripted::{el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{document, values};
use std::collections::BTreeMap;
use verbatim_model::property::{Attribute, Attributes, PropertyId, PropertyValue};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::Ia2Call;

/// The attributes, one call, and the unique id, none, since the object holds
/// it from when it was made; an attribute call that failed is told from an
/// object with none.
#[test]
fn the_attributes_and_the_unique_id_are_read() {
    const OWN: [PropertyId; 2] = [PropertyId::Ia2Attributes, PropertyId::Ia2UniqueId];
    let read = |attributes: Call<String>| {
        let mut script = document();
        script
            .world()
            .ia2_answers(Ia2Call::Attributes { object: el("i") }, attributes)
            .ia2_answers(Ia2Call::UniqueId { object: el("i") }, Ok(-77));
        values(&mut script, &OWN)
    };
    let id = || Ok(Some(PropertyValue::Integer(-77)));
    let of = |given: &[(&str, &str)]| {
        let given = given.iter().map(|(name, text)| {
            let text = Attribute::Text((*text).to_owned());
            ((*name).to_owned(), text)
        });
        let attributes = Attributes(given.collect::<BTreeMap<_, _>>());
        Ok(Some(PropertyValue::Attributes(attributes)))
    };
    let tagged = read(Ok("tag:h2;level:2;".to_owned()));
    assert_eq!(
        tagged,
        (vec![of(&[("tag", "h2"), ("level", "2")]), id()], 1)
    );
    assert_eq!(read(Ok(String::new())), (vec![of(&[]), id()], 1));
    let failure = AppFailure::TimedOut;
    let failed = read(Err(CallError::Failed(failure)));
    assert_eq!(failed, (vec![Err(failure), id()], 1));
}

/// An object without `IAccessible2` is asked nothing for its own properties,
/// and answers none of them.
#[test]
fn a_plain_object_is_not_read_for_ia2s_own() {
    let mut script = scripted();
    let own = [PropertyId::Ia2Attributes, PropertyId::Ia2UniqueId];
    assert_eq!(msaa(&mut script, &own), []);
    assert_eq!(script.take_counts().msaa, 0);
}
