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
use verbatim_window_classes as class;

use super::iaccessible::web;
use super::{iaccessible, uia, window};
use crate::features::announcement::{Presented, Rewrite};

/// A behaviour. A new one is placed in [`Is::ALL`], in its own bit, in
/// [`Is::needs`], in [`Composed::has`] and in [`choose`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    /// Editable text with a caret: `EditableTextWithAutoSelectDetection`
    /// and its bases (`NVDAObjects/behaviors.py` 239 to 360,
    /// `editableText.py`).
    EditableText,
    /// Editable text whose caret events tell a change of its selection:
    /// `EditableTextWithAutoSelectDetection` (`NVDAObjects/behaviors.py` 325
    /// to 360).
    SelectionDetected,
    /// An item of a Win32 tree view (`NVDAObjects/IAccessible/sysTreeView32.py`
    /// 46 to 226).
    TreeViewItem,
    /// The desktop window, NVDA's `Desktop` (`NVDAObjects/window/__init__.py`
    /// 409 to 413).
    Desktop,
    /// A dialog, NVDA's `Dialog` (`NVDAObjects/behaviors.py` 89 to 202):
    /// its description is its text when it has none of its own, read as the
    /// commit enters it (`features::announcement::dialog`), and it has no
    /// value.
    Dialog,
    /// A generic client with no children, NVDA's `ContentGenericClient`
    /// (`NVDAObjects/IAccessible/__init__.py` 760 to 777, 2288 to 2291):
    /// its role is unknown. Its content presentation is not ported, since an
    /// object with no children is never an entered ancestor, where alone
    /// Verbatim judges a presentation.
    // TODO(port): its display-model text (2289), once Verbatim has a
    // display model.
    GenericClient,
    /// A toggle button of a Chromium page, NVDA's `ToggleButton`
    /// (`NVDAObjects/IAccessible/chromium.py` 134 to 139): it is not
    /// checkable, as Chromium says it is.
    ChromiumToggleButton,
    /// An object of a web page, NVDA's `Ia2Web`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 103 to 255), of which its row's
    /// presentation is ported (`features::announcement::presentation`).
    PageObject,
    /// A named region of a web page, NVDA's `Region`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 280 and 281), which browsers say is
    /// a landmark.
    Region,
    /// A switch of a web page, NVDA's `Switch`
    /// (`NVDAObjects/IAccessible/ia2Web.py` 458 to 471): on or off, where
    /// browsers say a toggle button that is checked or not.
    Switch,
    /// An item of a list of suggestions or a context menu, NVDA's
    /// `SuggestionListItem` (`NVDAObjects/UIA/__init__.py` 2885 to 2891):
    /// a list item, whatever its control type.
    SuggestionItem,
}

impl Is {
    /// Every behaviour.
    pub const ALL: [Self; 11] = [
        Self::EditableText,
        Self::SelectionDetected,
        Self::TreeViewItem,
        Self::Desktop,
        Self::Dialog,
        Self::GenericClient,
        Self::ChromiumToggleButton,
        Self::PageObject,
        Self::Region,
        Self::Switch,
        Self::SuggestionItem,
    ];

    /// The behaviours this one brings, as an NVDA class brings its bases.
    #[must_use]
    pub const fn needs(self) -> &'static [Self] {
        match self {
            Self::EditableText
            | Self::TreeViewItem
            | Self::Desktop
            | Self::Dialog
            | Self::GenericClient
            | Self::PageObject
            | Self::SuggestionItem => &[],
            Self::SelectionDetected => &[Self::EditableText],
            Self::ChromiumToggleButton | Self::Region | Self::Switch => &[Self::PageObject],
        }
    }

    /// Its place in a [`Behaviours`].
    const fn bit(self) -> u64 {
        match self {
            Self::EditableText => 1,
            Self::TreeViewItem => 1 << 1,
            Self::Desktop => 1 << 2,
            Self::Dialog => 1 << 3,
            Self::GenericClient => 1 << 4,
            Self::ChromiumToggleButton => 1 << 5,
            Self::Switch => 1 << 6,
            Self::PageObject => 1 << 7,
            Self::Region => 1 << 8,
            Self::SuggestionItem => 1 << 9,
            Self::SelectionDetected => 1 << 10,
        }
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
            | Is::Desktop
            | Is::Dialog
            | Is::GenericClient
            | Is::ChromiumToggleButton
            | Is::PageObject
            | Is::Region
            | Is::Switch
            | Is::SuggestionItem => self.plain.has(is),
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
/// input of [`of`], made where they are chosen, from a read or the values
/// cached with a tell, and never kept. Each field but the API is `None` when
/// the control has none. A new fact is a field here and an argument of
/// [`ClassRead::new`], so each place that makes one says where it reads the
/// fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassRead {
    /// The API its node was read through: an `IAccessible2` object takes no
    /// class of its window's (`NVDAObjects/IAccessible/__init__.py` 760 to
    /// 768).
    api: NodeApi,
    /// Its role.
    role: Option<Role>,
    /// Its nearest window's class, as read.
    window_class: Option<String>,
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
}

/// What only UI Automation answers of a control, each `None` when it was not
/// read, or failed; a text a control does not give is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiaFacts {
    /// Whether it has a text pattern.
    text_pattern: Option<bool>,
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
        window_class: Option<String>,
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

    /// Its nearest window's class, as read.
    pub(crate) fn window_class(&self) -> Option<&str> {
        self.window_class.as_deref()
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
            || self.window_class.as_deref() == WORD
            || content.is_some_and(|id| id.starts_with("UIA_AutomationId_Word_Content"));
        self.uia.text_pattern == Some(true) && named && self.role == Some(Role::Document)
    }

    /// Whether NVDA's class for it takes the text's own change events: a
    /// document of that kind, a console or a terminal, whose words for a
    /// changed selection turn on them (`NVDAObjects/UIA/__init__.py` 1264 to
    /// 1273 and 1452 to 1474).
    pub(super) fn takes_text_changes(&self) -> bool {
        self.is_word_document()
            || self.window_class.as_deref() == Some("ConsoleWindowClass")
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
    let window_class = read.window_class.as_deref().map(class::normalize);
    uia::choose(read, &mut chosen);
    if is_dialog(read.role) {
        chosen.add(Is::Dialog);
    }
    // The desktop window, whatever reads it.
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
mod tests {
    use verbatim_model::objects::MsaaIds;
    use verbatim_model::{Role, WindowHandle};
    use verbatim_protocol::peer::NodeApi;

    use super::{
        BehaviourRule, Behaviours, ClassRead, Composed, Is, Judged, Override, Rules, UiaFacts,
        needs_by, present_by,
    };
    use crate::features::announcement::{Change, Presented, Rewrite};
    use crate::features::{FocusRead, FocusReadFields, Placed};

    fn set(behaviours: &[Is]) -> Behaviours {
        behaviours.iter().copied().collect()
    }

    fn class(role: Role, window_class: &str, text_pattern: Option<bool>) -> ClassRead {
        ClassRead {
            window_class: Some(window_class.to_owned()),
            uia: UiaFacts::new(text_pattern, None, None, None, None),
            ..ClassRead::of_role(NodeApi::Uia, Some(role))
        }
    }

    /// A control with `role` in a window of class `window_class`, the plain
    /// MSAA object at `object` and `child` of it.
    fn msaa(role: Role, window_class: &str, object: i32, child: i32) -> ClassRead {
        msaa_of(NodeApi::Msaa, role, window_class, object, child)
    }

    /// The same, read through `api`.
    fn msaa_of(api: NodeApi, role: Role, window_class: &str, object: i32, child: i32) -> ClassRead {
        let ids = MsaaIds {
            window: WindowHandle::of::<7>(),
            object,
            child,
        };
        ClassRead {
            window_class: Some(window_class.to_owned()),
            msaa: Some(ids.event_ids()),
            ..ClassRead::of_role(api, Some(role))
        }
    }

    fn read(role: Role) -> FocusRead {
        FocusRead::new(FocusReadFields {
            name: Ok(None),
            role: Ok(Some(role)),
            value: Ok(Some("2".to_owned())),
            states: Ok(None),
            description: Ok(None),
            position_in_set: Ok(None),
            set_size: Ok(None),
            is_content: Ok(None),
            system_menu: Ok(None),
            automation_id: Ok(None),
            ia2_attributes: Ok(None),
        })
    }

    #[test]
    fn each_layers_rule_removes_then_adds_and_the_highest_layer_wins() {
        let built_in = BehaviourRule::new(set(&[Is::EditableText]), set(&[Is::TreeViewItem]));
        let installed = BehaviourRule::new(set(&[Is::TreeViewItem]), set(&[Is::EditableText]));
        let one = [built_in];
        let removes_and_adds = Rules::new(&one, &[]);
        assert_eq!(
            removes_and_adds.apply(set(&[Is::EditableText])),
            set(&[Is::TreeViewItem])
        );
        let two = [built_in, installed];
        let both = Rules::new(&two, &[]);
        assert_eq!(
            both.apply(set(&[Is::EditableText])),
            set(&[Is::EditableText])
        );
        assert_eq!(
            Rules::NONE.apply(set(&[Is::TreeViewItem])),
            set(&[Is::TreeViewItem])
        );
    }

    #[test]
    fn a_base_a_rule_removed_comes_back_with_a_behaviour_that_needs_it() {
        // A table in which a tree view item is a kind of edit field, and
        // that brings a tree view item in turn: the needs are followed
        // until nothing more is added.
        fn needs(is: Is) -> &'static [Is] {
            match is {
                Is::EditableText => &[Is::TreeViewItem],
                Is::TreeViewItem => &[Is::EditableText],
                Is::Desktop
                | Is::Dialog
                | Is::GenericClient
                | Is::ChromiumToggleButton
                | Is::PageObject
                | Is::Region
                | Is::Switch
                | Is::SuggestionItem
                | Is::SelectionDetected => &[],
            }
        }
        let rule = [BehaviourRule::new(
            set(&[Is::TreeViewItem]),
            Behaviours::NONE,
        )];
        let removed = Rules::new(&rule, &[]);
        let left = removed.apply(set(&[Is::EditableText, Is::TreeViewItem]));
        assert_eq!(left, set(&[Is::EditableText]));
        assert_eq!(
            needs_by(left, needs),
            set(&[Is::EditableText, Is::TreeViewItem])
        );
        assert_eq!(needs_by(Behaviours::NONE, needs), Behaviours::NONE);
        assert_eq!(super::needs(set(&Is::ALL)), set(&Is::ALL));
    }

    #[test]
    fn a_composed_control_has_exactly_the_behaviours_chosen() {
        for is in Is::ALL {
            let composed = Composed::new(set(&[is]));
            for other in Is::ALL {
                assert_eq!(composed.has(other), other == is, "{is:?} has {other:?}");
            }
            assert_eq!(composed.behaviours(), set(&[is]));
            assert_eq!(composed.edit().is_some(), is == Is::EditableText);
        }
        assert_eq!(Composed::new(set(&Is::ALL)).behaviours(), set(&Is::ALL));
        assert_eq!(
            Composed::new(Behaviours::NONE).behaviours(),
            Behaviours::NONE
        );
    }

    #[test]
    fn a_text_pattern_with_navigable_text_is_an_edit_field_and_a_win32_tree_views_items_are_its_items()
     {
        let chosen = |role, window, pattern| super::choose(&class(role, window, pattern));
        assert_eq!(
            chosen(Role::Document, "RichEditD2DPT", Some(true)),
            set(&[Is::EditableText, Is::SelectionDetected])
        );
        assert_eq!(
            chosen(Role::EditableText, "Edit", Some(true)),
            set(&[Is::EditableText, Is::SelectionDetected])
        );
        // The classes that take the text's own change events.
        for window in ["ConsoleWindowClass", "_WwG"] {
            let kept = chosen(Role::Document, window, Some(true));
            assert_eq!(kept, set(&[Is::EditableText]), "{window}");
        }
        for name in ["TermControl", "WPFTermControl"] {
            let mut terminal = class(Role::Document, "Pane", Some(true));
            terminal.uia.class_name = Some(name.to_owned());
            assert_eq!(super::choose(&terminal), set(&[Is::EditableText]), "{name}");
        }
        assert_eq!(
            chosen(Role::Document, "RichEditD2DPT", Some(false)),
            Behaviours::NONE
        );
        assert_eq!(
            chosen(Role::ListItem, "DirectUIHWND", Some(true)),
            Behaviours::NONE
        );
        assert_eq!(
            chosen(Role::TreeItem, "SysTreeView32", None),
            set(&[Is::TreeViewItem])
        );
        assert_eq!(
            chosen(Role::MenuItem, "SysTreeView32", None),
            set(&[Is::TreeViewItem])
        );
        let windows_forms = "WindowsForms10.SysTreeView32.app.0.1";
        assert_eq!(
            chosen(Role::TreeItem, windows_forms, None),
            set(&[Is::TreeViewItem])
        );
        assert_eq!(chosen(Role::TreeItem, "QWidget", None), Behaviours::NONE);
        assert_eq!(chosen(Role::List, "SysTreeView32", None), Behaviours::NONE);
    }

    /// NVDA's `Window.findOverlayClasses` (`window/__init__.py` 123 to 151),
    /// which MSAA reaches for a window's client object alone
    /// (`IAccessible/__init__.py` 761 to 771).
    #[test]
    fn the_client_object_of_an_edit_or_rich_edit_window_is_an_edit_field() {
        use verbatim_model::objects::objid::CLIENT;
        let edit = set(&[Is::EditableText, Is::SelectionDetected]);
        for window in [
            "Edit",
            "WindowsForms10.EDIT.app.0.34f5582_r6_ad1",
            "TEdit",
            "RICHEDIT",
            "RichEdit20W",
            "WindowsForms10.RichEdit20W.app.0.1",
            "REComboBox20W",
            "RICHEDIT50W",
            "RICHEDIT60W",
        ] {
            let client = msaa(Role::EditableText, window, CLIENT, 0);
            assert_eq!(super::choose(&client), edit, "{window}");
        }
        let forms = "WindowsForms10.EDIT.app.0.34f5582_r6_ad1";
        // The parts of a Windows Forms text box's window that share its
        // class in MSAA: the window's own object, its vertical scroll bar
        // and that bar's line up button.
        let window = msaa(Role::Window, forms, 0, 0);
        let scroll_bar = msaa(Role::ScrollBar, forms, -5, 0);
        let line_up = msaa(Role::Button, forms, -5, 1);
        for part in [window, scroll_bar, line_up] {
            assert_eq!(super::choose(&part), Behaviours::NONE, "{part:?}");
        }
        // A client object's child, a UI Automation element and an object
        // with no address are not the client object.
        let child = msaa(Role::EditableText, "Edit", CLIENT, 1);
        let element = class(Role::EditableText, "Edit", None);
        let unaddressed = ClassRead {
            window_class: Some("Edit".to_owned()),
            ..ClassRead::of_role(NodeApi::Msaa, Some(Role::EditableText))
        };
        for other in [child, element, unaddressed] {
            assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
        }
        // A client object of another class.
        let combo = msaa(Role::EditableText, "ComboBox", CLIENT, 0);
        assert_eq!(super::choose(&combo), Behaviours::NONE);
        // An `IAccessible2` client object takes no class of its window's
        // (765, #3872).
        let ia2 = msaa_of(NodeApi::Ia2, Role::EditableText, "Edit", CLIENT, 0);
        assert_eq!(super::choose(&ia2), Behaviours::NONE);
    }

    #[test]
    fn a_later_override_wins_and_the_node_rules_apply_last() {
        let list: &[(Is, Override)] = &[
            (Is::EditableText, |presented| {
                presented.set_value(Some("first".to_owned()));
            }),
            (Is::TreeViewItem, |presented| {
                presented.set_value(Some("second".to_owned()));
            }),
            (Is::EditableText, |presented| {
                presented.set_value(Some("third".to_owned()));
            }),
        ];
        let read = read(Role::MenuItem);
        let mut presented = Presented::read(&read, &Placed::TOLD);
        present_by(
            &mut presented,
            set(&[Is::EditableText, Is::TreeViewItem]),
            list,
        );
        assert_eq!(presented.value(), Some("third"));
        let mut presented = Presented::read(&read, &Placed::TOLD);
        present_by(&mut presented, set(&[Is::TreeViewItem]), list);
        assert_eq!(presented.value(), Some("second"));
        // The desktop's own override names it; a node rule, applied after
        // it, sets the value.
        let desktop = Judged::chosen(set(&[Is::Desktop]));
        let presented = Presented::of(&read, &Placed::TOLD, desktop, &Rules::NONE);
        let name = crate::features::announcement::Name::message(verbatim_model::Message::Desktop);
        assert_eq!(
            (presented.name(), presented.value()),
            (Some(&name), Some("2"))
        );
        let named = Change::To(Some("level 2".to_owned()));
        let rule = Rewrite::new(Change::Keep, named, Change::Keep, Change::Keep);
        let rules = [rule];
        let presented = Presented::of(&read, &Placed::TOLD, desktop, &Rules::new(&[], &rules));
        assert_eq!(presented.name(), Some(&name));
        assert_eq!(presented.value(), Some("level 2"));
        // A control whose behaviours are unread is presented as read.
        let presented = Presented::of(&read, &Placed::TOLD, Judged::UNREAD, &Rules::NONE);
        assert_eq!(
            (presented.role(), presented.value()),
            (Some(Role::MenuItem), Some("2"))
        );
    }

    /// The desktop is named by Verbatim's translated phrase, as NVDA's
    /// `Desktop._get_name` returns `_("Desktop")`.
    #[test]
    fn the_desktop_is_named_in_the_users_language() {
        let mut presented = Presented::default();
        present_by(&mut presented, set(&[Is::Desktop]), super::PRESENT);
        let name = crate::features::announcement::Name::message(verbatim_model::Message::Desktop);
        assert_eq!(presented.name(), Some(&name));
    }

    /// An `IAccessible2` object with `role`, of the ARIA role `aria`, in a
    /// window of class `window_class`.
    fn page(role: Role, aria: &str, window_class: &str) -> ClassRead {
        ClassRead {
            aria_role: Some(aria.to_owned()),
            ..msaa_of(NodeApi::Ia2, role, window_class, -4, -7)
        }
    }

    /// NVDA's `ToggleButton` and `Switch` are chosen in a browser's window
    /// alone, and the first only in Chromium's.
    #[test]
    fn a_pages_toggle_buttons_and_switches_are_told_apart() {
        const CHROME: &str = "Chrome_RenderWidgetHostHWND";
        let chosen = |role, aria, class| super::choose(&page(role, aria, class));
        assert_eq!(
            chosen(Role::ToggleButton, "button", CHROME),
            set(&[Is::PageObject, Is::ChromiumToggleButton])
        );
        assert_eq!(
            chosen(Role::ToggleButton, "switch", CHROME),
            set(&[Is::PageObject, Is::ChromiumToggleButton, Is::Switch])
        );
        assert_eq!(
            chosen(Role::ToggleButton, "switch", "MozillaWindowClass"),
            set(&[Is::PageObject, Is::Switch])
        );
        assert_eq!(
            chosen(Role::Landmark, "region", "MozillaWindowClass"),
            set(&[Is::PageObject, Is::Region])
        );
        for plain in [
            page(Role::ToggleButton, "button", "MozillaWindowClass"),
            page(Role::CheckBox, "checkbox", CHROME),
        ] {
            assert_eq!(super::choose(&plain), set(&[Is::PageObject]), "{plain:?}");
        }
        for none in [
            page(Role::ToggleButton, "switch", "Edit"),
            msaa(Role::ToggleButton, CHROME, -4, -7),
        ] {
            assert_eq!(super::choose(&none), Behaviours::NONE, "{none:?}");
        }
    }

    /// Chromium's toggle button is no more checkable, and a switch is on or
    /// not, neither pressed nor checked.
    #[test]
    fn a_pages_toggle_buttons_and_switches_have_their_own_states() {
        use verbatim_model::{State, StateSet};
        let shown = |states: &[State], is: &[Is]| {
            let states = states.iter().fold(StateSet::new(), |set, &it| set.with(it));
            let mut presented = crate::features::announcement::Presented::default();
            presented.set_role(Some(Role::ToggleButton));
            presented.set_states(states);
            present_by(&mut presented, set(is), super::PRESENT);
            (
                presented.role(),
                presented.states().iter().collect::<Vec<_>>(),
            )
        };
        let toggle = [State::Pressed, State::Checkable];
        let button = shown(&toggle, &[Is::ChromiumToggleButton]);
        assert_eq!(button, (Some(Role::ToggleButton), vec![State::Pressed]));
        let on = [
            State::Focused,
            State::Checked,
            State::Checkable,
            State::Pressed,
        ];
        let switch = shown(&on, &[Is::ChromiumToggleButton, Is::Switch]);
        assert_eq!(
            switch,
            (Some(Role::Switch), vec![State::Focused, State::On])
        );
        let off = shown(&[State::Checkable], &[Is::Switch]);
        assert_eq!(off, (Some(Role::Switch), vec![]));
    }

    /// NVDA's `ContentGenericClient` (`NVDAObjects/IAccessible/__init__.py`
    /// 760 to 777): a client object whose role is client, as the reader's
    /// count says, with no children and no other class.
    #[test]
    fn a_childless_generic_client_is_one_and_its_role_is_unknown() {
        use verbatim_model::objects::objid::CLIENT;
        let generic = |class: &str, object: i32, children: Option<u32>| ClassRead {
            client_children: children,
            ..msaa(Role::Pane, class, object, 0)
        };
        let frame = generic("wxWindowNR", CLIENT, Some(0));
        assert_eq!(super::choose(&frame), set(&[Is::GenericClient]));
        // With children, with no count read (another role, or an element),
        // or not the client object, it is not one.
        for other in [
            generic("wxWindowNR", CLIENT, Some(2)),
            generic("wxWindowNR", CLIENT, None),
            generic("wxWindowNR", 0, Some(0)),
            ClassRead {
                client_children: Some(0),
                ..msaa_of(NodeApi::Ia2, Role::Pane, "wxWindowNR", CLIENT, 0)
            },
            ClassRead {
                client_children: Some(0),
                ..class(Role::Pane, "wxWindowNR", None)
            },
        ] {
            assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
        }
        // Another class is chosen first: a dialog by its window class, and
        // the edit classes; and a class whose rules NVDA has and Verbatim
        // does not yet is never taken for a generic client.
        let dialog = generic("MsiDialogCloseClass", CLIENT, Some(0));
        assert_eq!(super::choose(&dialog), set(&[Is::Dialog]));
        let edit = generic("Edit", CLIENT, Some(0));
        assert_eq!(
            super::choose(&edit),
            set(&[Is::EditableText, Is::SelectionDetected])
        );
        for claimed in [
            "ConsoleWindowClass",
            "Chrome_RenderWidgetHostHWND",
            "SysLink",
        ] {
            let client = generic(claimed, CLIENT, Some(0));
            assert_eq!(super::choose(&client), Behaviours::NONE, "{claimed}");
        }
        let mut presented = Presented::read(&read(Role::Pane), &Placed::TOLD);
        present_by(&mut presented, set(&[Is::GenericClient]), super::PRESENT);
        assert_eq!(presented.role(), Some(Role::Unknown));
    }
}
