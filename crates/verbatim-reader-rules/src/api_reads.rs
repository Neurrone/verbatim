//! How each API reads each property: the readers' half of the property
//! table (`verbatim_model::property`), whose rows say what UI Automation's cache
//! and MSAA answer plainly; here are a match over `IAccessible2`'s plain reads, and the
//! rule of each property whose read is not plain ([`crate::facts`]). They are held by a
//! check made as the crate
//! compiles to agree with each entry's `apis`: a new property that an API reads
//! names its read here or does not compile, and one it does not read is not listed.
//! One with a rule for an API has no row for it.
//!
//! A typed property ([`UiaProperty`], [`MsaaProperty`]) is made only from
//! an id whose entry names its API, so its read here is always there; the
//! lookup by one ([`uia_read`], [`msaa_read`]) is still an `Option`, and its
//! `None`, which the compile-time check rules out, is the one defect arm of
//! each API.

use verbatim_log::{self as log, Category};
use verbatim_model::property::{
    MsaaRow, PROPERTIES, PropertyId, UiaBy, UiaConversion, UiaPropertyId, UiaRow, ValueKind,
    WindowRead,
};
use verbatim_protocol::peer::{CachedId, Ia2Property, MsaaProperty, UiaProperty};

use crate::facts::{CacheRule, ElementRule, Ia2Rule, ObjectRule};

/// How UI Automation reads a property: from the element's cache and the
/// windows' own facts alone, or by a read of its own that calls into the
/// application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiaRead {
    /// From the cache, as [`cached`] says.
    Cached(CachedId, CachedRead),
    /// By a rule of its own ([`crate::facts`]).
    Rule(ElementRule),
}

impl UiaRead {
    /// The UI Automation property ids its entry caches: none for the
    /// runtime id, which is a call of its own.
    #[must_use]
    pub const fn ids(self) -> &'static [UiaPropertyId] {
        match self {
            Self::Cached(_, read) => read.ids(),
            Self::Rule(rule) => rule.about().ids,
        }
    }

    /// What its rule asks of the cache beyond them, so that no property's cache can
    /// miss what its rule asks.
    #[must_use]
    pub const fn also(self) -> &'static [UiaPropertyId] {
        match self {
            Self::Cached(_, CachedRead::Rule(rule)) => rule.about().also,
            Self::Cached(_, CachedRead::Row { .. }) => &[],
            Self::Rule(rule) => rule.about().also,
        }
    }

    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Cached(_, read) => read.gives(),
            Self::Rule(rule) => rule.id().entry().kind,
        }
    }

    /// Whether an element that is there can have none, which a text but the
    /// value answers as an empty one:
    /// false for a read of the nearest window's facts from Windows, absent
    /// only when that window is gone, but for its parent's class; for whether
    /// it is content, which it is unless it says not; for whether it is off
    /// screen, which it is not unless it says so; and for the description of
    /// its provider, its process and its legacy state, which UI Automation makes
    /// for every element.
    #[must_use]
    pub const fn can_miss(self) -> bool {
        !matches!(
            self,
            Self::Cached(id, _) if matches!(
                id.id(),
                PropertyId::WindowClass
                    | PropertyId::WindowShown
                    | PropertyId::WindowControlId
                    | PropertyId::TopLevelWindowClass
                    | PropertyId::IsContent
                    | PropertyId::ProviderDescription
                    | PropertyId::Process
                    | PropertyId::LegacyState
                    | PropertyId::Offscreen
            )
        )
    }
}

/// How a property is read from the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CachedRead {
    /// By the UI Automation property ids cached for it, and how their values become
    /// the property's.
    Row {
        /// The ids, in the order the conversion reads them.
        ids: &'static [UiaPropertyId],
        /// How their values become the property's value.
        conversion: UiaConversion,
    },
    /// By a rule of its own ([`crate::facts`]).
    Rule(CacheRule),
}

impl CachedRead {
    /// The ids its property is read from.
    const fn ids(self) -> &'static [UiaPropertyId] {
        match self {
            Self::Row { ids, .. } => ids,
            Self::Rule(rule) => rule.about().ids,
        }
    }

    /// The kind of value it gives.
    const fn gives(self) -> ValueKind {
        match self {
            Self::Row { conversion, .. } => conversion.gives(),
            Self::Rule(rule) => rule.id().entry().kind,
        }
    }
}

/// How MSAA reads a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MsaaRead {
    /// As its row of the property table says.
    Row(MsaaRow),
    /// By a rule of its own ([`crate::facts`]).
    Rule(ObjectRule),
}

impl MsaaRead {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Row(row) => row.gives(),
            Self::Rule(rule) => rule.id().entry().kind,
        }
    }

    /// Whether the read can find no value while its object is there
    /// ([`MsaaRow::can_miss`]).
    #[must_use]
    pub const fn can_miss(self) -> bool {
        match self {
            Self::Row(row) => row.can_miss(),
            Self::Rule(rule) => rule.about().can_miss,
        }
    }

    /// Whether the read is a call to the object itself, so that it fails as
    /// every such call does once the object has gone
    /// ([`MsaaRow::calls_the_object`]): false for a rule that asks by its
    /// window's messages.
    #[must_use]
    pub const fn calls_the_object(self) -> bool {
        match self {
            Self::Row(row) => row.calls_the_object(),
            Self::Rule(rule) => rule.about().calls_the_object,
        }
    }
}

/// How `IAccessible2` reads a property that MSAA has none of. Neither can
/// miss: an object that gives no attributes answers an empty set. What both
/// read, the role, the states and the place, is an [`MsaaRead`], which asks an
/// `IAccessible2` object through it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ia2Read {
    /// By a rule of its own ([`crate::facts`]).
    Rule(Ia2Rule),
    /// `uniqueID`.
    UniqueId,
}

impl Ia2Read {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Rule(rule) => rule.id().entry().kind,
            Self::UniqueId => ValueKind::Integer,
        }
    }
}

/// How the property `id` is read from the cache, `None` when it is not.
#[must_use]
pub const fn cached(id: PropertyId) -> Option<CachedRead> {
    match CacheRule::of(id) {
        Some(rule) => Some(CachedRead::Rule(rule)),
        None => cached_row(id),
    }
}

/// The rows of the cache, which the property table holds.
const fn cached_row(id: PropertyId) -> Option<CachedRead> {
    match id.entry().uia {
        Some(UiaRow { ids, conversion }) => Some(CachedRead::Row { ids, conversion }),
        None => None,
    }
}

/// How UI Automation reads `id`, `None` when it does not.
#[must_use]
pub const fn uia(id: PropertyId) -> Option<UiaRead> {
    if let Some(rule) = ElementRule::of(id) {
        return Some(UiaRead::Rule(rule));
    }
    match (CachedId::of(id), cached(id)) {
        (Some(id), Some(read)) => Some(UiaRead::Cached(id, read)),
        _ => None,
    }
}

/// How MSAA reads `id`, `None` when it does not.
#[must_use]
pub const fn msaa(id: PropertyId) -> Option<MsaaRead> {
    match ObjectRule::of(id) {
        Some(rule) => Some(MsaaRead::Rule(rule)),
        None => match id.entry().msaa {
            Some(row) => Some(MsaaRead::Row(row)),
            None => None,
        },
    }
}

/// How `IAccessible2` reads `id`, `None` when it adds nothing to MSAA's read,
/// if there is one.
#[must_use]
pub const fn ia2(id: PropertyId) -> Option<Ia2Read> {
    match Ia2Rule::of(id) {
        Some(rule) => Some(Ia2Read::Rule(rule)),
        None => ia2_row(id),
    }
}

/// The rows of `IAccessible2`.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "the check below holds what is read here to the table's `apis`"
)]
const fn ia2_row(id: PropertyId) -> Option<Ia2Read> {
    match id {
        PropertyId::Ia2UniqueId => Some(Ia2Read::UniqueId),
        _ => None,
    }
}

/// The fact of its window that a window read plain answers `id` by
/// ([`crate::values::read_plain`]): MSAA's row, where that is one. `None` when it
/// does not, as for the class name, which is its window's alone though MSAA
/// answers both by it. A fact with a rule for it is read by that instead
/// ([`crate::facts::PlainRule`]).
#[must_use]
pub const fn plain_row(id: PropertyId) -> Option<WindowRead> {
    match id.entry().msaa {
        Some(MsaaRow::OfWindow(fact)) if !matches!(id, PropertyId::ClassName) => Some(fact),
        _ => None,
    }
}

// Each API's reads agree with the table's `apis`: an API reads a property
// exactly when its entry names it. A property that stops the build here has an
// API in its entry and no read of it above, or a read and not the API. Nor has a
// property a rule and a row for one API, whose row would never be read.
const _: () = {
    let mut rest = PROPERTIES;
    while let [entry, after @ ..] = rest {
        assert!(uia(entry.id).is_some() == entry.apis.uia.is_some());
        let of_cache = matches!(entry.apis.uia, Some(UiaBy::Cache));
        assert!(cached(entry.id).is_some() == of_cache);
        assert!(matches!(uia(entry.id), Some(UiaRead::Cached(..))) == of_cache);
        assert!(msaa(entry.id).is_some() == entry.apis.msaa);
        assert!(ia2(entry.id).is_some() == entry.apis.ia2);
        assert!(
            CacheRule::of(entry.id).is_none() || cached_row(entry.id).is_none(),
            "a property has a rule and a row for the cache"
        );
        assert!(
            ObjectRule::of(entry.id).is_none() || entry.msaa.is_none(),
            "a property has a rule and a row for MSAA"
        );
        assert!(
            Ia2Rule::of(entry.id).is_none() || ia2_row(entry.id).is_none(),
            "a property has a rule and a row for IAccessible2"
        );
        rest = after;
    }
};

/// How UI Automation reads `property`. Its `None` is a defect arm: a
/// [`UiaProperty`] is made only from an id whose entry names UI
/// Automation, and the check above holds [`uia`] to agree, so it is logged
/// as a defect and the property is not read.
#[must_use]
pub fn uia_read(property: UiaProperty) -> Option<UiaRead> {
    let read = uia(property.id());
    if read.is_none() {
        log::defect!(Category::Uia, id = ?property.id(),
            "a UI Automation property has no UI Automation read");
    }
    read
}

/// How `property` is read from the cache. Its `None` is a defect arm, as
/// [`uia_read`]'s is.
#[must_use]
pub fn cached_read(property: CachedId) -> Option<CachedRead> {
    let UiaRead::Cached(_, read) = uia_read(property.into())? else {
        return None;
    };
    Some(read)
}

/// How MSAA reads `property`. Its `None` is a defect arm, as
/// [`uia_read`]'s is.
#[must_use]
pub fn msaa_read(property: MsaaProperty) -> Option<MsaaRead> {
    let read = msaa(property.id());
    if read.is_none() {
        log::defect!(Category::Msaa, id = ?property.id(),
            "an MSAA property has no MSAA read");
    }
    read
}

/// How `IAccessible2` reads `property`. Its `None` is a defect arm, as
/// [`uia_read`]'s is.
#[must_use]
pub fn ia2_read(property: Ia2Property) -> Option<Ia2Read> {
    let read = ia2(property.id());
    if read.is_none() {
        log::defect!(Category::Msaa, id = ?property.id(),
            "an IAccessible2 property has no IAccessible2 read");
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each entry's kind is the kind each of its reads gives, so that no
    /// answer for it is malformed by the table itself.
    #[test]
    fn every_entry_is_of_the_kind_its_reads_give() {
        let mismatched: Vec<_> = PROPERTIES
            .iter()
            .filter(|entry| {
                let of_uia = uia(entry.id).is_some_and(|read| read.gives() != entry.kind);
                let of_msaa = msaa(entry.id).is_some_and(|read| read.gives() != entry.kind);
                let of_ia2 = ia2(entry.id).is_some_and(|read| read.gives() != entry.kind);
                of_uia || of_msaa || of_ia2
            })
            .map(|entry| entry.name)
            .collect();
        assert_eq!(mismatched, [""; 0]);
    }

    /// Each property read from the cache is read as its own.
    #[test]
    fn a_cached_property_is_read_as_itself() {
        for entry in PROPERTIES {
            if let Some(UiaRead::Cached(id, _)) = uia(entry.id) {
                assert_eq!(id.id(), entry.id);
            }
        }
    }

    /// Only the runtime id, a call of its own, caches nothing.
    #[test]
    fn only_the_runtime_id_caches_nothing() {
        for entry in PROPERTIES {
            if let Some(read) = uia(entry.id) {
                let live = read == UiaRead::Rule(ElementRule::RuntimeId);
                assert_eq!(read.ids().is_empty(), live, "{}", entry.name);
            }
        }
    }
}
