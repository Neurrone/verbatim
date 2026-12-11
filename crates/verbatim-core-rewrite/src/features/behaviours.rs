//! A control's behaviours: NVDA's overlay classes that define handlers,
//! scripts or property overrides (`NVDAObjects/behaviors.py` and the
//! classes of each API), as named values (`docs/design/rewrite/design.md`,
//! "Behaviours of a control"). [`choose`] decides them from what was read of
//! the control, the program's rules add or remove some, and each present
//! behaviour brings those it needs, as an NVDA class brings its bases. A
//! control of the focus line keeps them, with their facts, in its
//! [`Composed`]; any other control's are a value of its event, [`Judged`].

use verbatim_model::Role;
use verbatim_model::class;
use verbatim_model::objects::{MsaaIds, objid};

use super::announcement::{Presented, Rewrite};

/// A behaviour. A new one is placed in [`Is::ALL`], in its own bit, in
/// [`Is::needs`], in [`Composed::has`] and in [`choose`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    /// Editable text with a caret: `EditableTextWithAutoSelectDetection`
    /// and its bases (`NVDAObjects/behaviors.py` 239 to 360,
    /// `editableText.py`).
    EditableText,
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
}

impl Is {
    /// Every behaviour.
    pub const ALL: [Self; 5] = [
        Self::EditableText,
        Self::TreeViewItem,
        Self::Desktop,
        Self::Dialog,
        Self::GenericClient,
    ];

    /// The behaviours this one brings, as an NVDA class brings its bases.
    #[must_use]
    pub const fn needs(self) -> &'static [Self] {
        match self {
            Self::EditableText
            | Self::TreeViewItem
            | Self::Desktop
            | Self::Dialog
            | Self::GenericClient => &[],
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
        }
    }
}

/// A set of behaviours: what [`choose`] answers and the program's rules
/// change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

/// A focus-line control's behaviours, with the facts of each behaviour that
/// keeps any, made once at the commit that brings the control into the line.
/// A behaviour with facts is present exactly when its facts are.
#[derive(Debug)]
pub struct Composed {
    /// The behaviours that keep no facts; written only by [`Composed::new`].
    plain: Behaviours,
    edit: Option<EditFacts>,
}

/// What an edit field keeps: its feature's facts, which [`Composed::edit`]
/// lends. It keeps none of its own yet: its presence is what the hook's view
/// reads (`features::focus_text`).
#[derive(Debug)]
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
            Is::TreeViewItem | Is::Desktop | Is::Dialog | Is::GenericClient => self.plain.has(is),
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

/// What NVDA's predicates read of a control to choose its behaviours:
/// made where they are chosen, from a read or the values cached with a
/// tell, and never kept. Each field is `None` when the control has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassRead {
    role: Option<Role>,
    window_class: Option<String>,
    text_pattern: Option<bool>,
    msaa: Option<MsaaIds>,
    client_children: Option<u32>,
}

impl ClassRead {
    /// A control with `role`, whose nearest window is of `window_class`,
    /// which has a UI Automation text pattern when `text_pattern` says so
    /// (only UI Automation answers that), and which is the MSAA object at
    /// `msaa`, as its identity holds it: `None` for an element, or an object
    /// with no address.
    #[must_use]
    pub const fn new(
        role: Option<Role>,
        window_class: Option<String>,
        text_pattern: Option<bool>,
        msaa: Option<MsaaIds>,
    ) -> Self {
        Self {
            role,
            window_class,
            text_pattern,
            msaa,
            client_children: None,
        }
    }

    /// The same, of a generic client with `count` children, as the reader
    /// reads [`props::ClientChildCount`](verbatim_model::property::props::ClientChildCount):
    /// `None` for any other control, or one whose count was not read.
    #[must_use]
    pub const fn with_client_children(mut self, count: Option<u32>) -> Self {
        self.client_children = count;
        self
    }
}

/// An event's control's behaviours, as its list's behaviour entries judge
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged(Judgement);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Judgement {
    /// A focus-line entry's, kept since its commit, or another control's,
    /// chosen from what was read or cached of it.
    Chosen(Behaviours),
    /// Nothing they are chosen from was read or cached, as for an MSAA
    /// event about a control outside the focus line, whose tell caches no
    /// value: no behaviour's entry runs.
    // TODO(port): a read of the control, once such a list has a behaviour's
    // entry.
    Unread,
}

impl Judged {
    /// Nothing they are chosen from was read or cached, as for an MSAA
    /// event about a control outside the focus line, whose tell caches no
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
/// `NVDAObjects/IAccessible/__init__.py` 581 to 771,
/// `NVDAObjects/window/__init__.py` 123 to 151).
#[must_use]
pub fn choose(read: &ClassRead) -> Behaviours {
    let mut chosen = Behaviours::NONE;
    let window_class = read.window_class.as_deref().map(class::normalize);
    // UI Automation's, 1222 to 1480.
    // TODO(port): every predicate before editable text: placeholder menu
    // items, WPF rows, Excel, Word, toasts, tool tips, Edge, Chromium, PDFs,
    // DevExpress, progress bars, Control Panel links, column headers, menu
    // items, combo boxes, list items, search fields, suggestions,
    // Visual Studio, consoles, terminals and list views.
    // 1481 to 1491: a text pattern, and text that is navigable or can be
    // selected. Only UI Automation answers whether a control has a text
    // pattern.
    // TODO(port): `XamlEditableText` and `WpfTextView` (1486 to 1490), and a
    // pattern whose `SupportedTextSelection` is not none (1484).
    if read.text_pattern == Some(true) && navigable(read.role) {
        chosen.add(Is::EditableText);
    }
    // MSAA's, 581 to 771.
    // TODO(port): Java, unfocusable containers and IAccessible2 text (582 to
    // 595), the rest of the static map, the special cases after it (621 to
    // 757) and the window roots (759 to 771).
    // 599 to 619, by `_staticMap` (2840; its entries 2867 and 2868): a Win32
    // tree view's items.
    // NVDA reads a `SysTreeView32` window only through MSAA
    // (`badUIAWindowClassNames`, `UIAHandler/__init__.py` 109 to 112), as
    // `verbatim_model::class::BAD` has Verbatim read it, so the class names
    // the API.
    if read
        .window_class
        .as_deref()
        .is_some_and(class::is_tree_view)
        && matches!(read.role, Some(Role::TreeItem | Role::MenuItem))
    {
        chosen.add(Is::TreeViewItem);
    }
    if is_dialog(read, window_class) {
        chosen.add(Is::Dialog);
    }
    // The window's, `window/__init__.py` 123 to 151, which MSAA reaches only
    // for its window's client object (`IAccessible/__init__.py` 761 to 771):
    // the window's own object, its scroll bars and its caret share its class.
    // `Edit`, `RichEdit`, `RichEdit20` and `RICHEDIT50W` are read only
    // through MSAA (`class::BAD`).
    // TODO(port): a UI Automation window element's (`UIA/__init__.py` 1493
    // to 1506), as of a `REComboBox20W` window with no text pattern.
    // TODO(port): "not `IAccessible2`" (765), once Verbatim reads any object
    // through `IAccessible2` (`verbatim_model::property::Ia2Read`); until
    // then every MSAA object is a plain `IAccessible`.
    // 138 to 139: the desktop window, whatever reads it.
    if window_class == Some(crate::machinery::thing::DESKTOP_CLASS) {
        chosen.add(Is::Desktop);
    }
    // TODO(port): `Scintilla`, `AkelEdit` and `EXCEL7`, the caret's `UnidentifiedEdit` and
    // `DisplayModelEditableText` (138 to 148), and a windowless rich edit's
    // `Edit` (`IAccessible/__init__.py` 736 to 750).
    if is_client(read.msaa)
        && matches!(
            window_class,
            Some("Edit" | "RichEdit" | "RichEdit20" | "REComboBox20W" | "RICHEDIT50W")
        )
    {
        // `Edit`, `RichEdit`, `RichEdit20` and `RichEdit50`, each an
        // `EditableTextWithAutoSelectDetection` (`window/edit.py` 1037 to
        // 1113).
        chosen.add(Is::EditableText);
    }
    if chosen == Behaviours::NONE && is_generic_client(read, window_class) {
        chosen.add(Is::GenericClient);
    }
    chosen
}

/// Whether NVDA makes the control a `ContentGenericClient`
/// (`IAccessible/__init__.py` 760 to 777): a client object whose MSAA role
/// is client, with no children, when no other class was chosen. The reader
/// reads the count only of a client object of that role, so a count read
/// is that test. A window class whose rules may give such a client another
/// class, not yet ported, is not one: the static map's client entries
/// (2836 to 2920), the special cases and extra classes by window class
/// (621 to 735), and the window's classes (`window/__init__.py` 123 to
/// 151), so that a client no port judges is never taken for a generic one.
// TODO(port): each of these classes, in its phase; and the caret's
// `UnidentifiedEdit` and `DisplayModelEditableText` (`window/__init__.py`
// 140 to 148), which a client with a blinking caret takes.
fn is_generic_client(read: &ClassRead, window_class: Option<&str>) -> bool {
    /// The window classes the static map gives a client object a class.
    const MAPPED: [&str; 25] = [
        "ReBarWindow32",
        "TRxRichEdit",
        "TRichView",
        "TRichViewEdit",
        "TTntDrawGrid.UnicodeClass",
        "TWizardForm",
        "SysLink",
        "TGroupBox",
        "TFormOptions",
        "TMessageForm",
        "TTabSheet",
        "MsiDialogCloseClass",
        "AcrobatSDIWindow",
        "SysMonthCal32",
        "Scintilla",
        "TScintilla",
        "AkelEditW",
        "AkelEditA",
        "MSOUNISTAT",
        "QWidget",
        "Shell_TrayWnd",
        "Shell DocObject View",
        "listview",
        "NUIDialog",
        "_WwB",
    ];
    /// The window classes NVDA's special cases and the window's classes
    /// may give a client object a class that `choose` does not port. A
    /// `wxWindowNR` client is not among them: its one extra class,
    /// `WxWebView` (`IAccessible/wx.py`), is a web view's, which has a child.
    const SPECIAL: [&str; 12] = [
        "Frame Notification Bar",
        "Microsoft.IME.CandidateWindow.View",
        "Microsoft.IME.UIManager.CandidateWindow.Host",
        "_WwG",
        "_WwN",
        "_WwO",
        "MsoCommandBar",
        "AVL_AVView",
        "FoxitDocWnd",
        "WebViewWindowClass",
        "ConsoleWindowClass",
        "EXCEL7",
    ];
    /// The window class prefixes NVDA's extra classes are chosen by.
    const PREFIXES: [&str; 4] = ["Mozilla", "Internet Explorer_", "Chrome_", "bosa_sdm"];
    let Some(class) = window_class else {
        return false;
    };
    // `mscandui` alone is matched in any case (`IAccessible/__init__.py`
    // 650).
    let claimed = MAPPED.contains(&class)
        || SPECIAL.contains(&class)
        || PREFIXES.iter().any(|prefix| class.starts_with(prefix))
        || class.to_ascii_lowercase().starts_with("mscandui");
    is_client(read.msaa) && read.client_children == Some(0) && !claimed
}

/// Whether NVDA makes the control a `Dialog`: by its role, a dialog, an
/// alert or a property page (`_staticMap`, `IAccessible/__init__.py` 2847
/// to 2849), which for UI Automation is the dialog role its reader gives an
/// element whose `IsDialog` holds or a window of a dialog class
/// (`UIA/__init__.py` 1407 to 1417), and an MSAA client object of an
/// `MsiDialogCloseClass` window (2884).
// TODO(port): `NUIDialog`'s client (2914), Office's, which is a dialog with
// the dialog role.
fn is_dialog(read: &ClassRead, window_class: Option<&str>) -> bool {
    matches!(
        read.role,
        Some(Role::Dialog | Role::Alert | Role::PropertyPage)
    ) || (is_client(read.msaa) && window_class == Some("MsiDialogCloseClass"))
}

/// Whether the MSAA object at `msaa` is its window's client object, as
/// NVDA's `event_objectID` is `OBJID_CLIENT` and its `event_childID` 0.
fn is_client(msaa: Option<MsaaIds>) -> bool {
    msaa.is_some_and(|ids| ids.object == objid::CLIENT && ids.child == 0)
}

/// Whether text with this role is navigable, NVDA's `_hasNavigableText` for
/// a control with a text pattern (`NVDAObjects/__init__.py` 1590 to 1603).
// TODO(port): the editable state (1599), which Verbatim's states do not
// carry.
const fn navigable(role: Option<Role>) -> bool {
    matches!(
        role,
        Some(Role::EditableText | Role::Terminal | Role::Document)
    )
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
/// then those it adds (`docs/design/rewrite/extensions-design.md`,
/// section 8).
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
    // TODO(port): the modules loaded for the control's program
    // (`docs/design/rewrite/extensions-design.md`, sections 7 and 8).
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
    (Is::Desktop, desktop),
    (Is::Dialog, dialog),
    (Is::GenericClient, generic_client),
];

/// NVDA's `ContentGenericClient.role` (`NVDAObjects/IAccessible/__init__.py`
/// 2291).
fn generic_client(presented: &mut Presented) {
    presented.set_role(Some(Role::Unknown));
}

/// NVDA's `Dialog.value = None` (`NVDAObjects/behaviors.py` 193).
fn dialog(presented: &mut Presented) {
    presented.set_value(None);
}

/// NVDA's `Desktop._get_name` (`NVDAObjects/window/__init__.py` 412 to
/// 413), its translated "Desktop".
fn desktop(presented: &mut Presented) {
    let name = super::announcement::Name::message(verbatim_model::Message::Desktop);
    presented.set_name(Some(name));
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

    use super::{
        BehaviourRule, Behaviours, ClassRead, Composed, Is, Judged, Override, Rules, needs_by,
        present_by,
    };
    use crate::features::announcement::{Change, Presented, Rewrite};
    use crate::features::{FocusRead, FocusReadFields, Placed};

    fn set(behaviours: &[Is]) -> Behaviours {
        behaviours.iter().copied().collect()
    }

    fn class(role: Role, window_class: &str, text_pattern: Option<bool>) -> ClassRead {
        ClassRead::new(
            Some(role),
            Some(window_class.to_owned()),
            text_pattern,
            None,
        )
    }

    /// A control with `role` in a window of class `window_class`, the MSAA
    /// object at `object` and `child` of it.
    fn msaa(role: Role, window_class: &str, object: i32, child: i32) -> ClassRead {
        let ids = MsaaIds {
            window: WindowHandle(7),
            object,
            child,
        };
        ClassRead::new(Some(role), Some(window_class.to_owned()), None, Some(ids))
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
                Is::Desktop | Is::Dialog | Is::GenericClient => &[],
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
            set(&[Is::EditableText])
        );
        assert_eq!(
            chosen(Role::EditableText, "Edit", Some(true)),
            set(&[Is::EditableText])
        );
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
        let edit = set(&[Is::EditableText]);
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
        let unaddressed = ClassRead::new(
            Some(Role::EditableText),
            Some("Edit".to_owned()),
            None,
            None,
        );
        for other in [child, element, unaddressed] {
            assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
        }
        // A client object of another class.
        let combo = msaa(Role::EditableText, "ComboBox", CLIENT, 0);
        assert_eq!(super::choose(&combo), Behaviours::NONE);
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

    /// NVDA's `ContentGenericClient` (`NVDAObjects/IAccessible/__init__.py`
    /// 760 to 777): a client object whose role is client, as the reader's
    /// count says, with no children and no other class.
    #[test]
    fn a_childless_generic_client_is_one_and_its_role_is_unknown() {
        use verbatim_model::objects::objid::CLIENT;
        let generic = |class: &str, object: i32, children: Option<u32>| {
            msaa(Role::Pane, class, object, 0).with_client_children(children)
        };
        let frame = generic("wxWindowNR", CLIENT, Some(0));
        assert_eq!(super::choose(&frame), set(&[Is::GenericClient]));
        // With children, with no count read (another role, or an element),
        // or not the client object, it is not one.
        for other in [
            generic("wxWindowNR", CLIENT, Some(2)),
            generic("wxWindowNR", CLIENT, None),
            generic("wxWindowNR", 0, Some(0)),
            class(Role::Pane, "wxWindowNR", None).with_client_children(Some(0)),
        ] {
            assert_eq!(super::choose(&other), Behaviours::NONE, "{other:?}");
        }
        // Another class is chosen first: a dialog by its window class, and
        // the edit classes; and a class whose rules NVDA has and Verbatim
        // does not yet is never taken for a generic client.
        let dialog = generic("MsiDialogCloseClass", CLIENT, Some(0));
        assert_eq!(super::choose(&dialog), set(&[Is::Dialog]));
        let edit = generic("Edit", CLIENT, Some(0));
        assert_eq!(super::choose(&edit), set(&[Is::EditableText]));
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
