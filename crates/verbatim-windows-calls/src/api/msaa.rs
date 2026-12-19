//! MSAA's and `IAccessible2`'s calls, Windows' messages to a window, and
//! Uniscribe's breaks over an edit control's line
//! (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"): each one
//! call, answered raw.

use serde::{Deserialize, Serialize};
use verbatim_model::WindowHandle;

use super::{I2, Ob, Objects, P, Reach};
use crate::raw::Raw;
use crate::utf16::Utf16;

/// An object's text field, each read by its `get_acc` property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// What an object reached from another is (`accNavigate`, `accFocus` and
/// each entry of `AccessibleChildren`).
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

/// The unit Uniscribe's breaks find around an offset, as NVDA's
/// `_calculateUniscribeOffsets` takes it
/// (`nvda/source/textInfos/offsets.py` 436 to 478).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakUnit {
    /// A character, by `calculateCharacterOffsets`.
    Character,
    /// A word, by `calculateWordOffsets`.
    Word,
}

api! {
    /// MSAA's calls.
    pub trait MsaaApi, calls MsaaCall, kinds MsaaKind, in Msaa, gated {
        /// `AccessibleObjectFromEvent`: the object and the child id it
        /// gives.
        ObjectFromEvent => fn object_from_event(window: P<WindowHandle>, object: P<i32>, child: P<i32>) -> Result<(Ob, P<i32>), P<i32>>, counts Msaa;
        /// The same `IAccessible` at another child id: no call into the
        /// application, but a new object.
        WithChild => fn with_child(object: Ob, child: P<i32>) -> Ob, counts nothing;
        /// `WindowFromAccessibleObject`, none for none.
        WindowOf => fn window_of(object: Ob) -> Result<P<Option<WindowHandle>>, P<i32>>, counts Msaa;
        /// `QueryInterface` for `IAccIdentity`: whether the object has one.
        /// It crosses into the application the first time an object's proxy
        /// is asked, as a measurement over mockapp's objects showed (about
        /// as long as `accChildCount`, and waiting while the application's
        /// thread is held), so it counts.
        QueryIdentity => fn query_identity(object: Ob) -> Result<P<bool>, P<i32>>, counts Msaa;
        /// `IAccIdentity::GetIdentityString`, none for an object with none.
        /// Its own query for the interface, after [`MsaaApi::query_identity`]
        /// answered, is the proxy's, in the process.
        IdentityString => fn identity_string(object: Ob) -> Result<P<Option<Vec<u8>>>, P<i32>>, counts Msaa;
        /// `IAccPropServices::DecomposeHwndIdentityString`: the window,
        /// object and child ids, none for an identity that names none.
        AddressOf => fn address_of(identity: P<Vec<u8>>) -> Result<P<Option<(isize, i32, i32)>>, P<i32>>, counts nothing;
        /// The address of the object's canonical `IUnknown`, none when the
        /// query fails.
        Canonical => fn canonical(object: Ob) -> P<Option<usize>>, counts nothing;
        /// A text field's `get_acc` read.
        TextField => fn text_field(object: Ob, field: P<TextField>) -> Result<P<Utf16>, P<i32>>, counts Msaa;
        /// `get_accRole`.
        Role => fn role(object: Ob) -> Result<P<Raw>, P<i32>>, counts Msaa;
        /// `get_accState`.
        State => fn state(object: Ob) -> Result<P<Raw>, P<i32>>, counts Msaa;
        /// `accLocation`: left, top, width and height.
        Location => fn location(object: Ob) -> Result<P<(i32, i32, i32, i32)>, P<i32>>, counts Msaa;
        /// `get_accParent`, none for none.
        Parent => fn parent(object: Ob) -> Result<Option<Ob>, P<i32>>, counts Msaa;
        /// `AccessibleChildren` of up to `count` children from place
        /// `start`, each object of its own asked for `IAccessible`, a query
        /// the call's answer brings with it, in this process
        /// (`books/dev/src/reference/performance.md`, "What counts as a
        /// call").
        Children => fn children(object: Ob, start: P<i32>, count: P<usize>) -> Result<Vec<Reach>, P<i32>>, counts Msaa;
        /// The object's `IAccessible2`, as NVDA asks for it as it makes an
        /// MSAA object at `CHILDID_SELF` (`normalizeIAccessible`,
        /// `nvda/source/IAccessibleHandler/__init__.py` 326 to 348): a
        /// `QueryInterface` for `IServiceProvider`, then its
        /// `QueryService` for `IAccessible2` under `IAccessible`'s service.
        /// None when the object has no service provider or the service
        /// answers a null pointer, as NVDA treats a null; the error of a
        /// query or service that failed otherwise. It crosses into the
        /// application as [`MsaaApi::query_identity`] does, so it counts.
        Ia2Of => fn ia2_of(object: Ob) -> Result<Option<I2>, P<i32>>, counts Msaa;
        /// `get_accChildCount`.
        ChildCount => fn child_count(object: Ob) -> Result<P<i32>, P<i32>>, counts Msaa;
        /// `get_accFocus`.
        Focus => fn focus(object: Ob) -> Result<Reach, P<i32>>, counts Msaa;
        /// `accNavigate` in direction `navdir`.
        Navigate => fn navigate(object: Ob, navdir: P<NavDir>) -> Result<Reach, P<i32>>, counts Msaa;
        /// `accSelect` with `SELFLAG_TAKEFOCUS`.
        TakeFocus => fn take_focus(object: Ob) -> Result<P<()>, P<i32>>, counts Msaa;
        /// `SendMessageTimeoutW` of a message whose parameters and answer
        /// are integers, its failure the thread's last error as an
        /// `HRESULT`, 0 when it set none.
        SendMessage => fn send_message(window: P<WindowHandle>, message: P<IntegerMessage>, w: P<usize>, l: P<isize>) -> Result<P<isize>, P<i32>>, counts WindowMessage;
        /// `SendMessageTimeoutW` of `EM_GETSEL` with two `DWORD`s, which
        /// Windows marshals into the sender's memory: the selection's start
        /// and end, its failure as [`MsaaApi::send_message`]'s.
        EditSelection => fn edit_selection(window: P<WindowHandle>) -> Result<P<(u32, u32)>, P<i32>>, counts WindowMessage;
        /// `SendMessageTimeoutW` of `WM_GETTEXT` into a buffer of
        /// `length + 2` UTF-16 units, offering `length + 1`, as NVDA's
        /// `windowText` sizes it (`nvda/source/NVDAObjects/window/__init__.py`
        /// 234 to 238): the units copied, as many as the answer counts, its
        /// failure as [`MsaaApi::send_message`]'s.
        WindowText => fn window_text(window: P<WindowHandle>, length: P<u32>) -> Result<P<Utf16>, P<i32>>, counts WindowMessage;
        /// `SendMessageTimeoutW` of `EM_GETLINE` for line `line`, counted
        /// from 0, into a buffer of `length` UTF-16 units whose first word
        /// holds that size, as the message asks, so a line is read by it
        /// to 65,535 units: the units copied, as many as the answer counts
        /// and at most `length`, its failure as [`MsaaApi::send_message`]'s.
        EditLine => fn edit_line(window: P<WindowHandle>, line: P<u32>, length: P<u16>) -> Result<P<Utf16>, P<i32>>, counts WindowMessage;
        /// Uniscribe's `unit` around UTF-16 offset `at` of a line's `text`,
        /// as NVDA's `calculateCharacterOffsets` and `calculateWordOffsets`
        /// give it: start and end, relative to the line, or Uniscribe's
        /// failure. It calls nothing in an application.
        Breaks => fn breaks(text: P<Utf16>, unit: P<BreakUnit>, at: P<u32>) -> Result<P<(u32, u32)>, P<i32>>, counts nothing;
    }
}

/// `IAccessible2`'s calls. Each takes an [`I2`], which only
/// [`MsaaApi::ia2_of`] gives, so that none is made on a plain MSAA object
/// or a UI Automation element; a call `IAccessible2` inherits from
/// `IAccessible` is [`MsaaApi`]'s, on the `IAccessible` the reader holds
/// beside it. It declares no call yet: each is added by `api!` with the
/// first port that makes it, since no call NVDA never makes is declared.
pub trait Ia2Api: Objects {}

impl<A: Ia2Api + super::Live> Ia2Api for super::Recorded<A> {}

impl<S: super::Source> Ia2Api for super::Replayed<S> {}

impl<A: Ia2Api, C> Ia2Api for super::Gated<A, C> {}
