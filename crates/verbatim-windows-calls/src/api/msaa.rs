//! MSAA's and `IAccessible2`'s calls, and Windows' messages to a window: each one
//! call, answered raw.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use verbatim_model::WindowHandle;

use super::{P, Recorded, Records, Replays, Shape, ShapeIn, Wire, Writes};
use crate::blob::Hash;
use crate::object::ObjectId;
use crate::raw::Raw;
use crate::utf16::Utf16;

pub mod numbers;

/// An object's text field, each read by its `get_acc` property: one more is a line
/// here and its call in `verbatim-ia2`'s `Accessible::text_field`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextField {
    /// `get_accName`.
    Name,
    /// `get_accValue`.
    Value,
    /// `get_accDescription`.
    Description,
    /// `get_accKeyboardShortcut`.
    Shortcut,
}

/// An `accNavigate` direction, of those the readers take, written in a
/// line by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavDir {
    /// `NAVDIR_NEXT`.
    Next,
    /// `NAVDIR_PREVIOUS`.
    Previous,
    /// `NAVDIR_FIRSTCHILD`.
    FirstChild,
    /// `NAVDIR_LASTCHILD`.
    LastChild,
}

/// What an object reached from another is (`accNavigate`, `accFocus`,
/// `accSelection` and each entry of `AccessibleChildren`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reached<O> {
    /// Nothing: an empty `VARIANT`.
    Nothing,
    /// A child of the object asked, by its child id; `CHILDID_SELF` is the
    /// object itself.
    Child(i32),
    /// An object of its own, at `CHILDID_SELF`.
    Object(O),
    /// An object that is not an `IAccessible`, or another answer.
    Other,
}

impl<O> Reached<O> {
    /// The same answer, its object made `P` by `make`.
    pub fn map<P>(self, make: impl FnOnce(O) -> P) -> Reached<P> {
        match self {
            Self::Nothing => Reached::Nothing,
            Self::Child(child) => Reached::Child(child),
            Self::Object(object) => Reached::Object(make(object)),
            Self::Other => Reached::Other,
        }
    }
}

/// A window message whose parameters and answer are integers, the only
/// messages the readers send.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegerMessage {
    /// `TVM_MAPACCIDTOHTREEITEM`: a tree view item for an MSAA child id.
    TreeViewItemOfChild,
    /// `TVM_GETNEXTITEM`: a tree view item related to another.
    TreeViewNextItem,
    /// `TVM_GETITEMSTATE`: the state bits of a tree view item a mask names.
    TreeViewItemState,
    /// `LVM_GETITEMCOUNT`: how many items a list view holds.
    ListViewItemCount,
    /// `EM_LINEFROMCHAR`: the line of an edit control that holds an offset.
    LineFromChar,
    /// `EM_LINEINDEX`: the offset where a line of an edit control starts.
    LineIndex,
    /// `EM_LINELENGTH`: how long the line holding an offset is, without its
    /// line break.
    LineLength,
    /// `EM_GETLINECOUNT`: how many lines an edit control has.
    LineCount,
    /// `WM_GETTEXTLENGTH`: how many UTF-16 units a window's text has.
    TextLength,
}

objects! {
    /// The objects MSAA's and `IAccessible2`'s calls hand out.
    pub trait MsaaObjects {
        /// An MSAA object.
        Ob => Object: Clone;
        /// An `IAccessible2` object, which only [`MsaaApi::ia2_of`] gives,
        /// so that no `IAccessible2` call can be made on a plain MSAA
        /// object.
        I2 => Ia2: Clone;
    }
}

/// An MSAA object reached from another ([`Reached`]).
pub enum Reach {}

impl Wire for Reach {
    type Line = Reached<ObjectId>;

    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>) {
        if let Reached::Object(object) = at {
            out.push(*object);
        }
    }

    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId)) {
        if let Reached::Object(object) = at {
            change(object);
        }
    }

    fn blobs(_: &Self::Line, _: &mut Vec<Hash>) {}
}

impl<O: MsaaObjects> Shape<O> for Reach {
    type At = Reached<O::Object>;
}

impl<A: MsaaObjects> Records<A> for Reach {
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        at.map(|object| <Ob as Records<A>>::held(object, recorder))
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        Some(match at {
            Reached::Nothing => Reached::Nothing,
            Reached::Child(child) => Reached::Child(*child),
            Reached::Object(object) => Reached::Object(<Ob as Records<A>>::wire(object)?),
            Reached::Other => Reached::Other,
        })
    }
}

impl<S> Replays<S> for Reach {
    fn resolved(
        at: Self::Line,
        _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::Line> {
        Some(at)
    }
}

api! {
    /// MSAA's calls.
    pub trait MsaaApi, calls MsaaCall, kinds MsaaKind, in Msaa, gated, over MsaaObjects {
        /// `AccessibleObjectFromEvent`: the object and the child id it
        /// gives.
        ObjectFromEvent => fn object_from_event(window: P<WindowHandle>, object: P<i32>, child: P<i32>) -> Result<(Ob, P<i32>), P<i32>>, reads, counts Msaa;
        /// The same `IAccessible` at another child id: no call into the
        /// application, but a new object.
        WithChild => fn with_child(object: Ob, child: P<i32>) -> Ob, reads, counts nothing;
        /// `WindowFromAccessibleObject`, none for none.
        WindowOf => fn window_of(object: Ob) -> Result<P<Option<WindowHandle>>, P<i32>>, reads, counts Msaa;
        /// `QueryInterface` for `IAccIdentity`: whether the object has one.
        /// It crosses into the application the first time an object's proxy
        /// is asked, as a measurement over mockapp's objects showed (about
        /// as long as `accChildCount`, and waiting while the application's
        /// thread is held), so it counts.
        QueryIdentity => fn query_identity(object: Ob) -> Result<P<bool>, P<i32>>, reads, counts Msaa;
        /// `IAccIdentity::GetIdentityString`, none for an object with none.
        /// Its own query for the interface, after [`MsaaApi::query_identity`]
        /// answered, is the proxy's, in the process.
        IdentityString => fn identity_string(object: Ob) -> Result<P<Option<Vec<u8>>>, P<i32>>, reads, counts Msaa;
        /// `IAccPropServices::DecomposeHwndIdentityString`: the window,
        /// object and child ids, none for an identity that names none.
        AddressOf => fn address_of(identity: P<Vec<u8>>) -> Result<P<Option<(isize, i32, i32)>>, P<i32>>, reads, counts nothing;
        /// The address of the object's canonical `IUnknown`, none when the
        /// query fails.
        Canonical => fn canonical(object: Ob) -> P<Option<usize>>, reads, counts nothing;
        /// A text field's `get_acc` read, none for no string.
        TextField => fn text_field(object: Ob, field: P<TextField>) -> Result<P<Option<Utf16>>, P<i32>>, reads, counts Msaa;
        /// `get_accRole`.
        Role => fn role(object: Ob) -> Result<P<Raw>, P<i32>>, reads, counts Msaa;
        /// `get_accState`.
        State => fn state(object: Ob) -> Result<P<Raw>, P<i32>>, reads, counts Msaa;
        /// `accLocation`: left, top, width and height.
        Location => fn location(object: Ob) -> Result<P<(i32, i32, i32, i32)>, P<i32>>, reads, counts Msaa;
        /// `get_accParent`, none for none.
        Parent => fn parent(object: Ob) -> Result<Option<Ob>, P<i32>>, reads, counts Msaa;
        /// `AccessibleChildren` of up to `count` children from place
        /// `start`, each object of its own asked for `IAccessible`, a query
        /// the call's answer brings with it, in this process.
        Children => fn children(object: Ob, start: P<i32>, count: P<usize>) -> Result<Vec<Reach>, P<i32>>, reads, counts Msaa;
        /// The object's `IAccessible2`, as NVDA asks for it as it makes an
        /// MSAA object at `CHILDID_SELF` (`normalizeIAccessible`,
        /// `nvda/source/IAccessibleHandler/__init__.py` 326 to 348): a
        /// `QueryInterface` for `IServiceProvider`, then its
        /// `QueryService` for `IAccessible2` under `IAccessible`'s service.
        /// None when the object has no service provider or the service
        /// answers a null pointer, as NVDA treats a null; the error of a
        /// query or service that failed otherwise. It crosses into the
        /// application as [`MsaaApi::query_identity`] does, so it counts.
        Ia2Of => fn ia2_of(object: Ob) -> Result<Option<I2>, P<i32>>, reads, counts Msaa;
        /// `get_accChildCount`.
        ChildCount => fn child_count(object: Ob) -> Result<P<i32>, P<i32>>, reads, counts Msaa;
        /// `get_accFocus`.
        Focus => fn focus(object: Ob) -> Result<Reach, P<i32>>, reads, counts Msaa;
        /// `get_accSelection`: the one child selected, or the first of the
        /// several an `IEnumVARIANT` holds, whose query and `Next` are two
        /// calls more.
        SelectedChild => fn selected_child(object: Ob) -> Result<Reach, P<i32>>, reads, counts Msaa;
        /// `accNavigate` in direction `navdir`.
        Navigate => fn navigate(object: Ob, navdir: P<NavDir>) -> Result<Reach, P<i32>>, reads, counts Msaa;
        /// `accSelect` with `SELFLAG_TAKEFOCUS`.
        TakeFocus => fn take_focus(object: Ob) -> Result<P<()>, P<i32>>, acts, counts Msaa;
        /// `SendMessageTimeoutW` of a message whose parameters and answer
        /// are integers, its failure the thread's last error as an
        /// `HRESULT`, 0 when it set none.
        SendMessage => fn send_message(window: P<WindowHandle>, message: P<IntegerMessage>, w: P<usize>, l: P<isize>) -> Result<P<isize>, P<i32>>, reads, counts WindowMessage;
        /// `SendMessageTimeoutW` of `EM_GETSEL` with two `DWORD`s, which
        /// Windows marshals into the sender's memory: the selection's start
        /// and end, its failure as [`MsaaApi::send_message`]'s.
        EditSelection => fn edit_selection(window: P<WindowHandle>) -> Result<P<(u32, u32)>, P<i32>>, reads, counts WindowMessage;
        /// `SendMessageTimeoutW` of `WM_GETTEXT` into a buffer of
        /// `length + 2` UTF-16 units, offering `length + 1`, as NVDA's
        /// `windowText` sizes it (`nvda/source/NVDAObjects/window/__init__.py`
        /// 234 to 238): the units copied, as many as the answer counts, its
        /// failure as [`MsaaApi::send_message`]'s.
        WindowText => fn window_text(window: P<WindowHandle>, length: P<u32>) -> Result<P<Utf16>, P<i32>>, reads, counts WindowMessage;
        /// `SendMessageTimeoutW` of `EM_GETLINE` for line `line`, counted
        /// from 0, into a buffer of `length` UTF-16 units whose first word
        /// holds that size, as the message asks, so a line is read by it
        /// to 65,535 units: the units copied, as many as the answer counts
        /// and at most `length`, its failure as [`MsaaApi::send_message`]'s.
        EditLine => fn edit_line(window: P<WindowHandle>, line: P<u32>, length: P<u16>) -> Result<P<Utf16>, P<i32>>, reads, counts WindowMessage;
    }
}

api! {
    /// `IAccessible2`'s calls. Each takes an [`I2`], which only
    /// [`MsaaApi::ia2_of`] gives, so that none is made on a plain MSAA object
    /// or a UI Automation element; a call `IAccessible2` inherits from
    /// `IAccessible` is [`MsaaApi`]'s, on the `IAccessible` the reader holds
    /// beside it. Each is added with the first port that makes it, since no
    /// call NVDA never makes is declared.
    pub trait Ia2Api, calls Ia2Call, kinds Ia2Kind, in Ia2, gated, over MsaaObjects {
        /// `IAccessible2::role`: an MSAA role, or one of `IA2_ROLE_*`.
        Role => fn ia2_role(object: I2) -> Result<P<i32>, P<i32>>, reads, counts Msaa;
        /// `IAccessible2::states`: the `IA2_STATE_*` bits.
        States => fn ia2_states(object: I2) -> Result<P<i32>, P<i32>>, reads, counts Msaa;
        /// `IAccessible2::uniqueID`.
        UniqueId => fn ia2_unique_id(object: I2) -> Result<P<i32>, P<i32>>, reads, counts Msaa;
        /// `IAccessible2::groupPosition`: the level, the size of the group and
        /// the place in it, none when the application says no number is valid
        /// (`S_FALSE`).
        GroupPosition => fn ia2_group_position(object: I2) -> Result<P<Option<(i32, i32, i32)>>, P<i32>>, reads, counts Msaa;
        /// `IAccessible2::attributes`, as the application wrote them.
        Attributes => fn ia2_attributes(object: I2) -> Result<P<String>, P<i32>>, reads, counts Msaa;
    }
}
