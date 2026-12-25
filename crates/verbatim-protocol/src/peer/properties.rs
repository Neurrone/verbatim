//! Properties by the API that reads them, and what a step reads of a node
//! by the type of reference it answers. The one table stays the model's
//! ([`verbatim_model::property`]); each newtype here is made only from an id
//! whose entry names its API among the APIs that read it, so a reader is
//! never asked a property its API has no read of, and `Ok(None)` means only
//! that the object has none. How the API reads it is the reader's.

use std::fmt;
use std::marker::PhantomData;

use serde::{Deserialize, Serialize};

use super::ids::{NamesIds, SeenRef};
use super::reference::{MsaaNodeRef, NodeRef, ReaderMsaaNodeRef, ReaderNodeRef};
use super::subject::{Ability as _, Can, Slot};
use verbatim_model::property::{PropertyApis, PropertyId};

/// Declares a property newtype, made only from an id whose table entry
/// `$reads`, which on the wire is the id itself and whose decoding is that
/// same parse.
macro_rules! api_property {
    ($(#[$doc:meta])* $name:ident $api:literal, |$apis:ident| $reads:expr) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name {
            id: PropertyId,
        }

        impl $name {
            #[doc = ::core::concat!("`id` as ", $api, " reads it, `None` when its entry has no such read.")]
            #[must_use]
            pub const fn of(id: PropertyId) -> Option<Self> {
                let $apis: PropertyApis = id.entry().apis;
                if $reads { Some(Self { id }) } else { None }
            }

            /// The property.
            #[must_use]
            pub const fn id(self) -> PropertyId {
                self.id
            }
        }

        impl From<$name> for PropertyId {
            fn from(property: $name) -> Self {
                property.id
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                self.id.serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let id = PropertyId::deserialize(deserializer)?;
                Self::of(id).ok_or_else(|| {
                    serde::de::Error::custom(NotOfApi { id, api: $api })
                })
            }
        }
    };
}

api_property!(
    /// A property both UI Automation and MSAA read, so that a read of it is
    /// asked of a node of any API: a plain window answers the ones Windows
    /// gives it, and none for the rest, as NVDA's plain `Window` has none.
    CommonProperty "both UI Automation and MSAA",
    |apis| apis.uia && apis.msaa
);
api_property!(
    /// A property UI Automation reads.
    UiaProperty "UI Automation",
    |apis| apis.uia
);
api_property!(
    /// A property MSAA reads, of an MSAA object or an `IAccessible2` one.
    MsaaProperty "MSAA",
    |apis| apis.msaa
);
api_property!(
    /// A property `IAccessible2` reads.
    Ia2Property "IAccessible2",
    |apis| apis.ia2
);

impl CommonProperty {
    /// [`CommonProperty::of`], as a constant is evaluated.
    #[must_use]
    pub const fn of_const(id: PropertyId) -> Option<Self> {
        Self::of(id)
    }
}

impl From<CommonProperty> for UiaProperty {
    fn from(common: CommonProperty) -> Self {
        Self { id: common.id }
    }
}

impl From<CommonProperty> for MsaaProperty {
    fn from(common: CommonProperty) -> Self {
        Self { id: common.id }
    }
}

/// Declares [`CachedId`], each variant the [`PropertyId`] of its name,
/// which must be one UI Automation reads.
macro_rules! cached_ids {
    ($($name:ident),* $(,)?) => {
        /// A property UI Automation's reader answers from an element's
        /// cache and the windows' own facts alone, with no call into the
        /// application: all an event kind's tell can carry from its
        /// callback. A property whose read makes a call, as the parent's
        /// automation id does, has no variant, so no kind can name it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum CachedId {
            $(
                #[doc = ::core::concat!("[`PropertyId::", ::core::stringify!($name), "`].")]
                $name,
            )*
        }

        impl CachedId {
            /// The property.
            #[must_use]
            pub const fn id(self) -> PropertyId {
                match self {
                    $( Self::$name => PropertyId::$name, )*
                }
            }
        }

        const _: () = {
            $( assert!(PropertyId::$name.entry().apis.uia); )*
        };
    };
}

cached_ids!(
    Name,
    Role,
    States,
    Description,
    KeyboardShortcut,
    PositionInSet,
    SetSize,
    Level,
    Rect,
    ClassName,
    AutomationId,
    NativeWindow,
    Process,
    HasKeyboardFocus,
    HasTextPattern,
    RangeValue,
    Cell,
    TableCounts,
    ValueFromSelection,
    HasValuePattern,
    ValueIsReadOnly,
    WindowClass,
    ComboBoxList,
    WindowShown,
    IsContent,
    ListShortcut,
    FrameworkId,
    ProviderDescription,
    Offscreen,
    ItemStatus,
    ControlType,
    RowSpan,
    ColumnSpan,
    LocalizedControlType,
    AriaRole,
    AriaProperties,
    LandmarkType,
    HasTablePattern,
    HasInvokePattern,
    WindowControlId,
    ParentWindowClass,
    TopLevelWindowClass,
    LiveSetting,
    LegacyState,
    LegacyDescription,
);

impl From<CachedId> for UiaProperty {
    fn from(cached: CachedId) -> Self {
        Self { id: cached.id() }
    }
}

/// Why an id is not a property of an API: its entry has no read of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotOfApi {
    /// The property.
    pub id: PropertyId,
    /// The API.
    pub api: &'static str,
}

impl fmt::Display for NotOfApi {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} has no {} read",
            self.id.entry().name,
            self.api
        )
    }
}

impl std::error::Error for NotOfApi {}

/// Which API reads a node, by its reference's variant: what a read set asks
/// of it, and what a report of the node says it was read through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeApi {
    /// A UI Automation element.
    Uia,
    /// A plain MSAA object.
    Msaa,
    /// An `IAccessible2` object, which is an MSAA object too.
    Ia2,
    /// A plain window, which Windows alone reads.
    Window,
}

impl NodeApi {
    /// The API of the node `node` names.
    #[must_use]
    pub const fn of(node: &ReaderNodeRef) -> Self {
        match node {
            ReaderNodeRef::Uia(_) => Self::Uia,
            ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(_)) => Self::Msaa,
            ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(_)) => Self::Ia2,
            ReaderNodeRef::Window(_) => Self::Window,
        }
    }

    /// The API of the node Core holds as `node`.
    #[must_use]
    pub const fn of_held(node: &NodeRef) -> Self {
        match node {
            NodeRef::Uia(_) => Self::Uia,
            NodeRef::Msaa(MsaaNodeRef::Plain(_)) => Self::Msaa,
            NodeRef::Msaa(MsaaNodeRef::Ia2(_)) => Self::Ia2,
            NodeRef::Window(_) => Self::Window,
        }
    }
}

/// What a step reads of each node it answers, typed by the reference type
/// `R` the step answers: the common properties, and one list per API, each
/// read only of a node of that API, so that a property is never asked of a
/// node whose API has no read of it. A list `R` cannot read is empty, and
/// none can be written, as a UI Automation property in a set of MSAA nodes:
///
/// ```compile_fail,E0599
/// use verbatim_protocol::peer::{MsaaNodeRef, ReadSet, UiaProperty};
/// use verbatim_protocol::peer::set::PropertyId;
///
/// let id = UiaProperty::of(PropertyId::AutomationId).unwrap();
/// let _ = ReadSet::<MsaaNodeRef>::new().uia(id);
/// ```
///
/// A set of nodes of any API holds it:
///
/// ```
/// use verbatim_protocol::peer::{NodeRef, ReadSet, UiaProperty};
/// use verbatim_protocol::peer::set::PropertyId;
///
/// let id = UiaProperty::of(PropertyId::AutomationId).unwrap();
/// let _ = ReadSet::<NodeRef>::new().uia(id);
/// ```
///
/// On the wire, a list its type cannot read that is not empty does not
/// decode.
#[derive(Serialize, Deserialize)]
#[serde(
    try_from = "ReadSetFields",
    into = "ReadSetFields",
    bound(serialize = "R: Slot", deserialize = "R: Slot")
)]
pub struct ReadSet<R> {
    common: Vec<CommonProperty>,
    uia: Vec<UiaProperty>,
    msaa: Vec<MsaaProperty>,
    ia2: Vec<Ia2Property>,
    of: PhantomData<fn() -> R>,
}

/// A [`ReadSet`] as it travels.
#[derive(Clone, Serialize, Deserialize)]
struct ReadSetFields {
    common: Vec<CommonProperty>,
    uia: Vec<UiaProperty>,
    msaa: Vec<MsaaProperty>,
    ia2: Vec<Ia2Property>,
}

impl<R: Slot> TryFrom<ReadSetFields> for ReadSet<R> {
    type Error = &'static str;

    fn try_from(fields: ReadSetFields) -> Result<Self, Self::Error> {
        let reads = |list_empty: bool, can: bool| list_empty || can;
        if !(reads(fields.uia.is_empty(), R::Uia::YES)
            && reads(fields.msaa.is_empty(), R::Msaa::YES)
            && reads(fields.ia2.is_empty(), R::Ia2::YES))
        {
            return Err("a read set asks a property of an API its nodes are not of");
        }
        Ok(Self {
            common: fields.common,
            uia: fields.uia,
            msaa: fields.msaa,
            ia2: fields.ia2,
            of: PhantomData,
        })
    }
}

impl<R> From<ReadSet<R>> for ReadSetFields {
    fn from(set: ReadSet<R>) -> Self {
        Self {
            common: set.common,
            uia: set.uia,
            msaa: set.msaa,
            ia2: set.ia2,
        }
    }
}

impl<R> Clone for ReadSet<R> {
    fn clone(&self) -> Self {
        Self {
            common: self.common.clone(),
            uia: self.uia.clone(),
            msaa: self.msaa.clone(),
            ia2: self.ia2.clone(),
            of: PhantomData,
        }
    }
}

impl<R> fmt::Debug for ReadSet<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids = |list: Vec<PropertyId>| list;
        formatter
            .debug_struct("ReadSet")
            .field("common", &ids(self.common.iter().map(|p| p.id).collect()))
            .field("uia", &ids(self.uia.iter().map(|p| p.id).collect()))
            .field("msaa", &ids(self.msaa.iter().map(|p| p.id).collect()))
            .field("ia2", &ids(self.ia2.iter().map(|p| p.id).collect()))
            .finish()
    }
}

impl<R> PartialEq for ReadSet<R> {
    fn eq(&self, other: &Self) -> bool {
        (&self.common, &self.uia, &self.msaa, &self.ia2)
            == (&other.common, &other.uia, &other.msaa, &other.ia2)
    }
}

impl<R> Default for ReadSet<R> {
    fn default() -> Self {
        Self {
            common: Vec::new(),
            uia: Vec::new(),
            msaa: Vec::new(),
            ia2: Vec::new(),
            of: PhantomData,
        }
    }
}

impl<R> NamesIds for ReadSet<R> {
    fn names_ids(&mut self, _seen: &mut SeenRef<'_>) {}
}

/// Adds `item` to `list` unless it holds it.
fn add<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

impl<R> ReadSet<R> {
    /// The set that reads nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The same, reading `property` too.
    #[must_use]
    pub fn common(mut self, property: CommonProperty) -> Self {
        add(&mut self.common, property);
        self
    }

    /// Whether it reads nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.common.is_empty() && self.uia.is_empty() && self.msaa.is_empty() && self.ia2.is_empty()
    }

    /// The common properties, which a plain window is read for.
    pub fn commons(&self) -> impl Iterator<Item = CommonProperty> + '_ {
        self.common.iter().copied()
    }

    /// What a UI Automation element is read for: the common properties,
    /// then UI Automation's, each once.
    #[must_use]
    pub fn of_uia(&self) -> Vec<UiaProperty> {
        let mut list: Vec<UiaProperty> =
            self.common.iter().copied().map(UiaProperty::from).collect();
        for property in &self.uia {
            add(&mut list, *property);
        }
        list
    }

    /// What an MSAA object is read for: the common properties, then
    /// MSAA's, each once.
    #[must_use]
    pub fn of_msaa(&self) -> Vec<MsaaProperty> {
        let mut list: Vec<MsaaProperty> = self
            .common
            .iter()
            .copied()
            .map(MsaaProperty::from)
            .collect();
        for property in &self.msaa {
            add(&mut list, *property);
        }
        list
    }

    /// What an `IAccessible2` object is read for beyond
    /// [`of_msaa`](Self::of_msaa).
    #[must_use]
    pub fn of_ia2(&self) -> &[Ia2Property] {
        &self.ia2
    }

    /// The properties asked of a node of `api`, in the order a reader
    /// answers them.
    #[must_use]
    pub fn asked_of(&self, api: NodeApi) -> Vec<PropertyId> {
        match api {
            NodeApi::Uia => self.of_uia().into_iter().map(UiaProperty::id).collect(),
            NodeApi::Msaa => self.of_msaa().into_iter().map(MsaaProperty::id).collect(),
            NodeApi::Ia2 => {
                let msaa = self.of_msaa().into_iter().map(MsaaProperty::id);
                msaa.chain(self.ia2.iter().map(|p| p.id)).collect()
            }
            NodeApi::Window => self.common.iter().map(|p| p.id).collect(),
        }
    }

    /// Every property it names, each once.
    #[must_use]
    pub fn ids(&self) -> Vec<PropertyId> {
        let mut ids = Vec::new();
        let common = self.common.iter().map(|p| p.id);
        let apis = self
            .uia
            .iter()
            .map(|p| p.id)
            .chain(self.msaa.iter().map(|p| p.id));
        for id in common.chain(apis).chain(self.ia2.iter().map(|p| p.id)) {
            add(&mut ids, id);
        }
        ids
    }

    /// The same, reading what `other` reads too.
    #[must_use]
    pub fn with(mut self, other: &Self) -> Self {
        for property in &other.common {
            add(&mut self.common, *property);
        }
        for property in &other.uia {
            add(&mut self.uia, *property);
        }
        for property in &other.msaa {
            add(&mut self.msaa, *property);
        }
        for property in &other.ia2 {
            add(&mut self.ia2, *property);
        }
        self
    }
}

impl<R> ReadSet<R> {
    /// The same set, of a node of any API.
    #[must_use]
    pub fn widened(&self) -> ReadSet<NodeRef> {
        ReadSet {
            common: self.common.clone(),
            uia: self.uia.clone(),
            msaa: self.msaa.clone(),
            ia2: self.ia2.clone(),
            of: PhantomData,
        }
    }
}

impl<R: Slot<Uia = Can<true>>> ReadSet<R> {
    /// The set of a UI Automation element reading those of `ids` that UI
    /// Automation reads, each in its list.
    #[must_use]
    pub fn of_an_element(ids: &[PropertyId]) -> Self {
        let mut set = Self::new();
        for &id in ids {
            if let Some(common) = CommonProperty::of(id) {
                set = set.common(common);
            } else if let Some(uia) = UiaProperty::of(id) {
                set = set.uia(uia);
            }
        }
        set
    }
}

impl<R: Slot<Uia = Can<true>>> ReadSet<R> {
    /// The same, reading `property` of a UI Automation node too.
    #[must_use]
    pub fn uia(mut self, property: UiaProperty) -> Self {
        add(&mut self.uia, property);
        self
    }
}

impl<R: Slot<Msaa = Can<true>>> ReadSet<R> {
    /// The same, reading `property` of an MSAA node too.
    #[must_use]
    pub fn msaa(mut self, property: MsaaProperty) -> Self {
        add(&mut self.msaa, property);
        self
    }
}

impl<R: Slot<Ia2 = Can<true>>> ReadSet<R> {
    /// The same, reading `property` of an `IAccessible2` node too.
    #[must_use]
    pub fn ia2(mut self, property: Ia2Property) -> Self {
        add(&mut self.ia2, property);
        self
    }
}

impl ReadSet<NodeRef> {
    /// The set of a node of any API reading `ids`, each in the list of the
    /// APIs that read it: a property both UI Automation and MSAA read is
    /// common, and any other is in the list of each API that reads it.
    #[must_use]
    pub fn of(ids: &[PropertyId]) -> Self {
        let mut set = Self::new();
        for &id in ids {
            if let Some(common) = CommonProperty::of(id) {
                set = set.common(common);
                continue;
            }
            if let Some(uia) = UiaProperty::of(id) {
                set = set.uia(uia);
            }
            if let Some(msaa) = MsaaProperty::of(id) {
                set = set.msaa(msaa);
            }
            if let Some(ia2) = Ia2Property::of(id) {
                set = set.ia2(ia2);
            }
        }
        set
    }
}
