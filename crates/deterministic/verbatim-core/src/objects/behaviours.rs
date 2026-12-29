//! A control's behaviours: NVDA's overlay classes that define handlers,
//! scripts or property overrides, as named values
//! (ADR 0007, "The rewrite", "How the source is organized"). The general
//! ones are here, as `NVDAObjects/behaviors.py` holds them; each API's
//! overlays and its part of the choice are in its own module, as NVDA's
//! `NVDAObjects/IAccessible/`, `UIA/` and `window/` hold theirs
//! ([`iaccessible`](super::iaccessible), [`uia`](super::uia),
//! [`window`](super::window)). [`choose`] decides them from what was read of
//! the control, the program's rules add or remove some, and each present
//! behaviour brings those it needs, as an NVDA class brings its bases. A
//! control of the focus ancestry keeps them, with their facts, in its
//! [`Composed`]; any other control's are a value of its event, [`Judged`].

use verbatim_model::Role;
use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::NodeApi;
use verbatim_rule_matcher::SeenClass;

use super::iaccessible::web;
use super::{iaccessible, uia, window};
use crate::features::announcement::{Presented, Rewrite};
use crate::features::own_program;

/// Declares [`Is`] and makes [`Is::ALL`] from the same lines.
macro_rules! behaviours {
    ($($(#[$doc:meta])* $is:ident = $number:literal,)+) => {
        /// A behaviour, by its number in Core's saved form. A new one is placed
        /// in [`Is::needs`] and in [`Composed::has`], for which the compiler
        /// asks, and in [`choose`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Is {
            $($(#[$doc])* $is = $number,)+
        }

        impl Is {
            /// Every behaviour, in the order they are declared.
            pub const ALL: [Self; [$(Self::$is,)+].len()] = [$(Self::$is,)+];
        }
    };
}

behaviours! {
    /// Editable text with a caret: `EditableTextWithAutoSelectDetection`
    /// and its bases (`NVDAObjects/behaviors.py` 239 to 360,
    /// `editableText.py`).
    EditableText = 0,
    /// Editable text whose caret events tell a change of its selection:
    /// `EditableTextWithAutoSelectDetection` (`NVDAObjects/behaviors.py` 325
    /// to 360).
    SelectionDetected = 10,
    /// An item of a Win32 tree view (`NVDAObjects/IAccessible/sysTreeView32.py`
    /// 46 to 226).
    TreeViewItem = 1,
    /// An item of a Win32 list view
    /// (`NVDAObjects/IAccessible/sysListView32.py` 389 to 612).
    ListViewItem = 11,
    /// A progress bar, NVDA's `ProgressBar` (`NVDAObjects/behaviors.py` 40 to
    /// 86).
    ProgressBar = 12,
    /// The desktop window, NVDA's `Desktop` (`NVDAObjects/window/__init__.py`
    /// 409 to 413).
    Desktop = 2,
    /// A dialog, NVDA's `Dialog` (`NVDAObjects/behaviors.py` 89 to 202):
    /// its description is its text when it has none of its own, read as the
    /// commit enters it (`features::announcement::dialog`), and it has no
    /// value.
    Dialog = 3,
    /// A generic client with no children, NVDA's `ContentGenericClient`
    /// (`NVDAObjects/IAccessible/__init__.py` 760 to 777, 2288 to 2291):
    /// its role is unknown. Its content presentation is not ported, since an
    /// object with no children is never an entered ancestor, where alone
    /// Verbatim judges a presentation.
    // TODO(port): its display-model text (2289), once Verbatim has a
    // display model.
    GenericClient = 4,
    /// A toggle button of a Chromium page, NVDA's `ToggleButton`
    /// (`NVDAObjects/IAccessible/chromium.py` 134 to 139): it is not
    /// checkable, as Chromium says it is.
    ChromiumToggleButton = 5,
    /// An object of a web page, NVDA's `Ia2Web`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 103 to 255), of which its row's
    /// presentation is ported (`features::announcement::presentation`).
    PageObject = 7,
    /// A named region of a web page, NVDA's `Region`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 280 and 281), which browsers say is
    /// a landmark.
    Region = 8,
    /// A switch of a web page, NVDA's `Switch`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 458 to 471): on or off, where
    /// browsers say a toggle button that is checked or not.
    Switch = 6,
    /// An item of a list of suggestions or a context menu, NVDA's
    /// `SuggestionListItem` (`NVDAObjects/UIA/__init__.py` 2885 to 2891):
    /// a list item, whatever its control type.
    SuggestionItem = 9,
    /// A popup menu of Verbatim's own program, its tray menu, which NVDA names
    /// as it makes the object (`event_NVDAObject_init`, `appModules/nvda.py` 198
    /// to 202; [`own_program`]).
    OwnMenu = 13,
}

impl Is {
    /// The behaviours this one brings, as an NVDA class brings its bases.
    #[must_use]
    pub const fn needs(self) -> &'static [Self] {
        match self {
            Self::EditableText
            | Self::TreeViewItem
            | Self::ListViewItem
            | Self::ProgressBar
            | Self::Desktop
            | Self::Dialog
            | Self::GenericClient
            | Self::PageObject
            | Self::SuggestionItem
            | Self::OwnMenu => &[],
            Self::SelectionDetected => &[Self::EditableText],
            Self::ChromiumToggleButton | Self::Region | Self::Switch => &[Self::PageObject],
        }
    }

    /// Its bit in a [`Behaviours`]: its number where it is declared.
    #[expect(
        clippy::as_conversions,
        reason = "a variant's number has no other conversion"
    )]
    const fn bit(self) -> u64 {
        1 << self as u64
    }
}

/// A set of behaviours: what [`choose`] answers and the program's rules
/// change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Behaviours(u64);

impl Behaviours {
    /// No behaviour.
    pub const NONE: Self = Self(0);

    /// Whether `is` is in the set.
    #[must_use]
    pub const fn has(self, is: Is) -> bool {
        self.0 & is.bit() != 0
    }

    /// Adds `is`.
    pub const fn add(&mut self, is: Is) {
        self.0 |= is.bit();
    }

    /// Removes `is`.
    pub const fn remove(&mut self, is: Is) {
        self.0 &= !is.bit();
    }

    /// The behaviours in the set, in [`Is::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = Is> {
        Is::ALL.into_iter().filter(move |is| self.has(*is))
    }
}

impl FromIterator<Is> for Behaviours {
    fn from_iter<I: IntoIterator<Item = Is>>(behaviours: I) -> Self {
        let mut set = Self::NONE;
        behaviours.into_iter().for_each(|is| set.add(is));
        set
    }
}

/// A focus-ancestry control's behaviours, with the facts of each behaviour that
/// keeps any, made once at the commit that brings the control into the
/// ancestry. A behaviour with facts is present exactly when its facts are.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Composed {
    /// The behaviours that keep no facts; written only by [`Composed::new`].
    plain: Behaviours,
    edit: Option<EditFacts>,
}

/// What an edit field keeps: its feature's facts, which [`Composed::edit`]
/// lends. It keeps none of its own yet: its presence is what the hook's view
/// reads (`features::focus_text`).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct EditFacts {}

impl Composed {
    /// The behaviours `chosen`, with the facts of each that keeps any.
    #[must_use]
    pub fn new(chosen: Behaviours) -> Self {
        let mut plain = chosen;
        plain.remove(Is::EditableText);
        Self {
            plain,
            edit: chosen.has(Is::EditableText).then_some(EditFacts {}),
        }
    }

    /// Whether the control has `is`.
    #[must_use]
    pub const fn has(&self, is: Is) -> bool {
        match is {
            Is::EditableText => self.edit.is_some(),
            Is::SelectionDetected
            | Is::TreeViewItem
            | Is::ListViewItem
            | Is::ProgressBar
            | Is::Desktop
            | Is::Dialog
            | Is::GenericClient
            | Is::ChromiumToggleButton
            | Is::PageObject
            | Is::Region
            | Is::Switch
            | Is::SuggestionItem
            | Is::OwnMenu => self.plain.has(is),
        }
    }

    /// Its behaviours, as a set.
    #[must_use]
    pub fn behaviours(&self) -> Behaviours {
        Is::ALL.into_iter().filter(|is| self.has(*is)).collect()
    }

    /// An edit field's facts, when it is one.
    #[must_use]
    pub const fn edit(&self) -> Option<&EditFacts> {
        self.edit.as_ref()
    }
}

/// What NVDA's predicates read of a control to choose its behaviours: the one
/// input of [`of`], made from a read, with which the focus ancestry keeps it, or
/// from the values cached with a tell. Each field but the API is `None` when
/// the control has none. A new fact is a field here and an argument of
/// [`ClassRead::new`], so each place that makes one says where it reads the
/// fact, or, for one known only after the read, has a function of its own, as
/// [`ClassRead::under`].
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClassRead {
    /// The API its node was read through: an `IAccessible2` object takes no
    /// class of its window's (`NVDAObjects/IAccessible/__init__.py` 760 to
    /// 768).
    api: NodeApi,
    /// Its role.
    role: Option<Role>,
    /// The class its nearest window is seen as by the rules of extensions, `None`
    /// where its real one was not read.
    window_class: Option<SeenClass>,
    /// What only UI Automation answers of it.
    uia: UiaFacts,
    /// The MSAA object it is, as its identity holds it: `None` for an element,
    /// or an object with no address.
    msaa: Option<EventIds>,
    /// A generic client's count of children, as the reader reads
    /// [`props::ClientChildCount`](verbatim_model::property::props::ClientChildCount):
    /// `None` for any other control, or one whose count was not read.
    client_children: Option<u32>,
    /// The first of the ARIA roles its page gives it, `IAccessible2`'s
    /// attribute `xml-roles`: `None` for a control with none.
    aria_role: Option<String>,
    /// Whether Core's own process serves its window
    /// ([`ClassRead::in_own_program`]): `None` for a control whose process was
    /// not compared.
    own_program: Option<bool>,
}

/// What only UI Automation answers of a control, each `None` when it was not
/// read, or failed; a text a control does not give is empty.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UiaFacts {
    /// Whether it has a text pattern.
    text_pattern: Option<bool>,
    /// Whether its text can be selected, asked of a focus alone, and only where
    /// its role does not say ([`ClassRead::with_text_selection`]).
    text_can_be_selected: Option<bool>,
    /// The class name the element itself has, not its window's.
    class_name: Option<String>,
    /// Its automation id.
    automation_id: Option<String>,
    /// The framework it is made with.
    framework: Option<String>,
    /// Its parent's automation id, the next control's up in the focus ancestry
    /// or an event's own read of it ([`ClassRead::under`]).
    parent_automation_id: Option<String>,
}

impl UiaFacts {
    /// A control UI Automation does not read.
    pub(crate) const NONE: Self = Self::new(None, None, None, None, None);

    /// Every fact of an element, in the order of the fields.
    pub(crate) const fn new(
        text_pattern: Option<bool>,
        class_name: Option<String>,
        automation_id: Option<String>,
        framework: Option<String>,
        parent_automation_id: Option<String>,
    ) -> Self {
        Self {
            text_pattern,
            text_can_be_selected: None,
            class_name,
            automation_id,
            framework,
            parent_automation_id,
        }
    }
}

impl ClassRead {
    /// Every fact of a control, in the order of the fields.
    pub(crate) const fn new(
        api: NodeApi,
        role: Option<Role>,
        window_class: Option<SeenClass>,
        uia: UiaFacts,
        msaa: Option<EventIds>,
        client_children: Option<u32>,
        aria_role: Option<String>,
    ) -> Self {
        Self {
            api,
            role,
            window_class,
            uia,
            msaa,
            client_children,
            aria_role,
            own_program: None,
        }
    }

    /// A control read through `api`, of which only the role was read.
    pub(crate) const fn of_role(api: NodeApi, role: Option<Role>) -> Self {
        Self::new(api, role, None, UiaFacts::NONE, None, None, None)
    }

    /// The same control, below a parent with the automation id `parent`, which
    /// only UI Automation has it choose by.
    pub(crate) fn under(mut self, parent: Option<&str>) -> Self {
        if self.api == NodeApi::Uia {
            self.uia.parent_automation_id = parent.map(str::to_owned);
        }
        self
    }

    /// The same control, in a window that Core's own process serves when `own`,
    /// which its read tells with the control's window, not of the control.
    pub(crate) const fn in_own_program(mut self, own: bool) -> Self {
        self.own_program = Some(own);
        self
    }

    /// The same control, a focus, whose own read says whether its text can be
    /// selected, which is asked of no other: NVDA asks as it makes any object,
    /// and an event's object outside the focus is given no caret key.
    pub(crate) fn with_text_selection(mut self, can_be: Option<bool>) -> Self {
        if self.api == NodeApi::Uia {
            self.uia.text_can_be_selected = can_be;
        }
        self
    }

    /// Whether its text can be selected, as far as it was asked.
    pub(super) fn text_can_be_selected(&self) -> bool {
        self.uia.text_can_be_selected == Some(true)
    }

    /// Its parent's automation id.
    pub(super) fn parent_automation_id(&self) -> Option<&str> {
        self.uia.parent_automation_id.as_deref()
    }

    /// The API its node was read through.
    pub(crate) const fn api(&self) -> NodeApi {
        self.api
    }

    /// Its role.
    pub(super) const fn role(&self) -> Option<Role> {
        self.role
    }

    /// The class its nearest window is seen as.
    pub(crate) fn window_class(&self) -> Option<&str> {
        self.window_class.as_ref()?.name()
    }

    /// Whether it has a UI Automation text pattern.
    pub(super) const fn text_pattern(&self) -> Option<bool> {
        self.uia.text_pattern
    }

    /// Whether NVDA chooses `WordDocument` for it
    /// (`NVDAObjects/UIA/__init__.py` 1264 to 1273): an element that offers the
    /// text pattern, whose class name or window's class is `_WwG` or whose
    /// automation id starts with `UIA_AutomationId_Word_Content`, with the
    /// document role. A read that failed matches nothing, as NVDA's cached
    /// read that raises leaves the class unchosen.
    pub(crate) fn is_word_document(&self) -> bool {
        const WORD: Option<&str> = Some("_WwG");
        let content = self.uia.automation_id.as_deref();
        let named = self.uia.class_name.as_deref() == WORD
            || self.window_class() == WORD
            || content.is_some_and(|id| id.starts_with("UIA_AutomationId_Word_Content"));
        self.uia.text_pattern == Some(true) && named && self.role == Some(Role::Document)
    }

    /// Whether NVDA's class for it takes the text's own change events: a
    /// document of that kind, a console or a terminal, whose words for a
    /// changed selection turn on them (`NVDAObjects/UIA/__init__.py` 1264 to
    /// 1273 and 1452 to 1474).
    pub(super) fn takes_text_changes(&self) -> bool {
        self.is_word_document()
            || self.window_class() == Some("ConsoleWindowClass")
            || matches!(
                self.uia.class_name.as_deref(),
                Some("TermControl" | "WPFTermControl")
            )
    }

    /// The MSAA object it is.
    pub(super) const fn msaa(&self) -> Option<EventIds> {
        self.msaa
    }

    /// A generic client's count of children.
    pub(super) const fn client_children(&self) -> Option<u32> {
        self.client_children
    }

    /// The first of the ARIA roles its page gives it.
    pub(super) fn aria_role(&self) -> Option<&str> {
        self.aria_role.as_deref()
    }

    /// Whether it is an `IAccessible2` object.
    pub(super) const fn is_ia2(&self) -> bool {
        matches!(self.api, NodeApi::Ia2)
    }
}

/// An event's control's behaviours, as its list's behaviour entries judge
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged(Judgement);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Judgement {
    /// A focus-ancestry entry's, kept since its commit, or another control's,
    /// chosen from what was read or cached of it.
    Chosen(Behaviours),
    /// Nothing they are chosen from was read or cached, as for an MSAA
    /// event about a control outside the focus ancestry, whose tell caches no
    /// value: no behaviour's entry runs.
    // TODO(port): a read of the control, once such a list has a behaviour's
    // entry.
    Unread,
}

impl Judged {
    /// Nothing they are chosen from was read or cached, as for an MSAA
    /// event about a control outside the focus ancestry, whose tell caches no
    /// value: no behaviour's entry runs.
    pub const UNREAD: Self = Self(Judgement::Unread);

    /// `behaviours`, chosen or kept.
    #[must_use]
    pub const fn chosen(behaviours: Behaviours) -> Self {
        Self(Judgement::Chosen(behaviours))
    }

    /// The behaviours, `None` when they are unread.
    #[must_use]
    pub const fn known(self) -> Option<Behaviours> {
        match self.0 {
            Judgement::Chosen(behaviours) => Some(behaviours),
            Judgement::Unread => None,
        }
    }
}

/// The behaviours of a control read as `read`, under the program's `rules`:
/// [`choose`], then the rules, then each behaviour's needs.
#[must_use]
pub fn of(read: &ClassRead, rules: &Rules<'_>) -> Behaviours {
    needs(rules.apply(choose(read)))
}

/// The behaviours NVDA's overlay classes give a control read as `read`: each
/// API's `findOverlayClasses`, then the window's, in NVDA's order of
/// predicates (`NVDAObjects/UIA/__init__.py` 1221 to 1497,
/// `NVDAObjects/IAccessible/__init__.py` 581 to 777,
/// `NVDAObjects/window/__init__.py` 123 to 151). Each adds to a set, so
/// only the generic client, chosen when nothing else is, depends on the
/// order, and MSAA's choice, which makes it, is last.
#[must_use]
pub fn choose(read: &ClassRead) -> Behaviours {
    let mut chosen = Behaviours::NONE;
    let window_class = read.window_class();
    uia::choose(read, &mut chosen);
    if is_dialog(read.role) {
        chosen.add(Is::Dialog);
    }
    // The desktop window, whatever reads it.
    // By the role in both APIs (`IAccessible/__init__.py` 2856 and 2887,
    // `UIA/__init__.py` 1363).
    if read.role == Some(Role::ProgressBar) {
        chosen.add(Is::ProgressBar);
    }
    // Verbatim's own module's (`appModules/nvda.py` 184 to 202).
    if read.own_program == Some(true) && read.role == Some(Role::Menu) {
        chosen.add(Is::OwnMenu);
    }
    window::choose(window_class, &mut chosen);
    iaccessible::choose(read, window_class, &mut chosen);
    chosen
}

/// Whether NVDA makes the control a `Dialog` by its role: a dialog, an alert
/// or a property page (`_staticMap`, `IAccessible/__init__.py` 2847 to
/// 2849), which for UI Automation is the dialog role its reader gives an
/// element whose `IsDialog` holds or a window of a dialog class
/// (`UIA/__init__.py` 1407 to 1417). MSAA's client of a dialog class is its
/// own ([`iaccessible`](super::iaccessible)).
const fn is_dialog(role: Option<Role>) -> bool {
    matches!(role, Some(Role::Dialog | Role::Alert | Role::PropertyPage))
}

/// `chosen`, with every behaviour a present one needs, and those they need.
#[must_use]
pub fn needs(chosen: Behaviours) -> Behaviours {
    needs_by(chosen, Is::needs)
}

fn needs_by(chosen: Behaviours, needs: fn(Is) -> &'static [Is]) -> Behaviours {
    let mut set = chosen;
    loop {
        let wider: Behaviours = set
            .iter()
            .flat_map(needs)
            .copied()
            .chain(set.iter())
            .collect();
        if wider == set {
            return set;
        }
        set = wider;
    }
}

/// One layer's `behaviours` rule for a program: the behaviours it removes,
/// then those it adds.
#[derive(Clone, Copy, Debug)]
pub struct BehaviourRule {
    remove: Behaviours,
    add: Behaviours,
}

impl BehaviourRule {
    /// The rule that removes `remove`, then adds `add`.
    #[must_use]
    pub const fn new(remove: Behaviours, add: Behaviours) -> Self {
        Self { remove, add }
    }
}

/// The rules of the modules loaded for a control's program that change what
/// it is: each layer's `behaviours` rule and node rules, lowest layer first.
#[derive(Debug)]
pub struct Rules<'a> {
    behaviours: &'a [BehaviourRule],
    nodes: &'a [Rewrite],
}

impl<'a> Rules<'a> {
    /// No rule.
    pub const NONE: Rules<'static> = Rules {
        behaviours: &[],
        nodes: &[],
    };

    /// The `behaviours` rules and node rules given, lowest layer first.
    #[must_use]
    pub const fn new(behaviours: &'a [BehaviourRule], nodes: &'a [Rewrite]) -> Self {
        Self { behaviours, nodes }
    }

    /// The rules in force.
    // TODO(port): the modules loaded for the control's program.
    #[must_use]
    pub const fn loaded() -> Rules<'static> {
        Rules::NONE
    }

    /// `chosen`, changed by each layer's `behaviours` rule, the lowest first,
    /// so the highest layer's wins.
    #[must_use]
    pub fn apply(&self, chosen: Behaviours) -> Behaviours {
        self.behaviours.iter().fold(chosen, |mut set, rule| {
            rule.remove.iter().for_each(|is| set.remove(is));
            rule.add.iter().for_each(|is| set.add(is));
            set
        })
    }

    /// Applies the node rules to `presented`, the lowest layer first.
    pub(crate) fn present(&self, presented: &mut Presented) {
        for rule in self.nodes {
            presented.rewrite(rule.clone());
        }
    }
}

/// A behaviour's property override.
pub type Override = fn(&mut Presented);

/// Every behaviour's property overrides, applied top to bottom to a control
/// that has the behaviour, so a later entry wins: the more specific class is
/// written lower, as it shadows the general one in NVDA's order
/// (`NVDAObjects/__init__.py` 180 to 185).
pub const PRESENT: &[(Is, Override)] = &[
    (Is::Desktop, window::desktop),
    (Is::Dialog, dialog),
    (Is::GenericClient, iaccessible::generic_client),
    (Is::ChromiumToggleButton, web::chromium_toggle_button),
    (Is::Region, web::region),
    (Is::Switch, web::switch),
    (Is::SuggestionItem, uia::suggestion_item),
    // A program's module changes an object after its classes made it.
    (Is::OwnMenu, own_program::menu),
];

/// NVDA's `Dialog.value = None` (`NVDAObjects/behaviors.py` 193).
fn dialog(presented: &mut Presented) {
    presented.set_value(None);
}

/// `presented`, with the overrides of `list` that `behaviours` has, top to
/// bottom.
pub(crate) fn present_by(
    presented: &mut Presented,
    behaviours: Behaviours,
    list: &[(Is, Override)],
) {
    for (is, change) in list {
        if behaviours.has(*is) {
            change(presented);
        }
    }
}

#[cfg(test)]
mod tests;
