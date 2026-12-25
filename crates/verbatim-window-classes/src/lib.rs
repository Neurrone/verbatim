//! NVDA's window-class rules that Core and the readers both apply: its
//! normalization of a class name, its tree view test, its verdict on
//! whether a window is read through UI Automation or MSAA before any probe
//! (`nvda/source/UIAHandler/__init__.py` 1206 to 1244,
//! `_isUIAWindowHelper`), and the classes
//! whose shows it accepts. Each is written once here, so Core and the
//! readers cannot judge one window two ways. Strings and pure functions
//! only, with no Windows bindings, so the replay runs them.
//!
//! The lists an application module can override in NVDA (the good, bad and
//! show classes) are given here as NVDA's defaults; the verdict takes its
//! lists as an argument ([`by_classes`]), so that once Core owns the lists
//! and sends them to the readers, the function stays and the defaults go.
//!
//! Tier: logic. It has no thread of its own: its pure functions run on Core's reducer thread and in the readers' code, so the replay runs them as it runs live. Start reading at `normalize` and `by_classes`, whose docs cite NVDA's source.
//!
//! - Every rule is written once here, so Core and the readers cannot judge one window two ways; all compare normalized class names.
//! - NVDA's application modules can override the good, bad and show lists. Here they are NVDA's defaults, and the verdict takes its lists as an argument, so the function stays once Core owns the lists and sends them to the readers.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

use verbatim_model::Backend;
use verbatim_model::class::Class;

/// NVDA's class map, each name with the name it is normalized to
/// (`NVDAObjects/window/__init__.py` 444 to 490).
pub const CLASS_MAP: &[(&str, &str)] = &[
    ("EDIT", "Edit"),
    ("TTntEdit.UnicodeClass", "Edit"),
    ("TMaskEdit", "Edit"),
    ("TTntMemo.UnicodeClass", "Edit"),
    ("TRichViewEdit", "Edit"),
    ("TInEdit.UnicodeClass", "Edit"),
    ("TInEdit", "Edit"),
    ("TEdit", "Edit"),
    ("TFilenameEdit", "Edit"),
    ("TSpinEdit", "Edit"),
    ("ThunderRT6TextBox", "Edit"),
    ("TMemo", "Edit"),
    ("TPasswordEdit", "Edit"),
    ("THppEdit.UnicodeClass", "Edit"),
    ("TUnicodeTextEdit.UnicodeClass", "Edit"),
    ("TTextEdit", "Edit"),
    ("TPropInspEdit", "Edit"),
    ("TFilterbarEdit.UnicodeClass", "Edit"),
    ("EditControl", "Edit"),
    ("TNavigableTntMemo.UnicodeClass", "Edit"),
    ("TNavigableTntEdit.UnicodeClass", "Edit"),
    ("TAltEdit.UnicodeClass", "Edit"),
    ("TAltEdit", "Edit"),
    ("TDefEdit", "Edit"),
    ("TAccessibleEdit", "Edit"),
    ("TNumEdit", "Edit"),
    ("TRichEdit", "RichEdit20"),
    ("WFMAINRE", "RichEdit20"),
    ("RichEdit20A", "RichEdit20"),
    ("RichEdit20W", "RichEdit20"),
    ("TChatRichEdit", "RichEdit20"),
    ("TskRichEdit.UnicodeClass", "RichEdit20"),
    ("RichEdit20WPT", "RichEdit20"),
    ("TChatRichEdit.UnicodeClass", "RichEdit20"),
    ("TMyRichEdit", "RichEdit20"),
    ("TExRichEdit", "RichEdit20"),
    ("RichTextWndClass", "RichEdit20"),
    ("TSRichEdit", "RichEdit20"),
    ("TRxRichEdit", "RichEdit20"),
    ("TAccessibleRichEdit", "RichEdit20"),
    ("RICHEDIT", "RichEdit"),
    ("TRichEditViewer", "RichEdit"),
    ("RICHEDIT60W", "RICHEDIT50W"),
    ("RICHEDIT60W_WLXPRIVATE", "RICHEDIT50W"),
    ("ScintillaWindowImpl", "Scintilla"),
];

/// NVDA's default list of the classes read through UI Automation
/// (`UIAHandler/__init__.py` 96 to 107).
pub const GOOD: &[&str] = &[
    "RAIL_WINDOW",
    "Microsoft.UI.Content.DesktopChildSiteBridge",
    "CASCADIA_HOSTING_WINDOW_CLASS",
];

/// NVDA's default list of the classes read through MSAA
/// (`UIAHandler/__init__.py` 109 to 125).
pub const BAD: &[&str] = &[
    "Microsoft.IME.CandidateWindow.View",
    "SysTreeView32",
    "WuDuiListView",
    "ComboBox",
    "msctls_progress32",
    "msctls_trackbar32",
    "Edit",
    "CommonPlacesWrapperWndClass",
    "SysMonthCal32",
    "SUPERGRID",
    "RichEdit",
    "RichEdit20",
    "RICHEDIT50W",
    "Button",
    "FoxitDocWnd",
    "MozillaWindowClass",
    "MozillaDropShadowWindowClass",
    "MozillaDialogClass",
    "MozillaContentWindowClass",
];

/// The root classes of the Windows 11 shell's windows that NVDA's File
/// Explorer module reads through UI Automation, other than the Start
/// button (`appModules/explorer.py` 453 to 480, `isGoodUIAWindow`). The
/// rule belongs to the built-in Explorer extension, which does not exist
/// yet; until it does, Verbatim applies it in every process, as part of
/// the default lists ([`UiaLists::DEFAULT`]).
pub const SHELL_ROOTS: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_InputSwitchTopLevelWindow",
    "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

/// The lists the UI Automation class verdict judges by ([`by_classes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiaLists {
    /// The normalized classes read through UI Automation.
    pub good: &'static [&'static str],
    /// The normalized classes read through MSAA.
    pub bad: &'static [&'static str],
    /// The root classes whose windows, but the Start button, are read
    /// through UI Automation.
    pub shell_roots: &'static [&'static str],
}

impl UiaLists {
    /// NVDA's defaults, with the Explorer module's shell roots.
    pub const DEFAULT: Self = Self {
        good: GOOD,
        bad: BAD,
        shell_roots: SHELL_ROOTS,
    };
}

/// The class of a standard tooltip, help balloons included.
pub const TOOLTIP_CLASS: &str = "tooltips_class32";

/// The classes whose shows NVDA accepts (`eventHandler.py` 506 to 515):
/// Core's acceptance judges by them, and the readers' hook tells the
/// shows of no other class.
pub const SHOW_CLASSES: [&str; 6] = [
    "Frame Notification Bar",
    TOOLTIP_CLASS,
    "mscandui21.candidate",
    "mscandui40.candidate",
    "MSCandUIWindow_Candidate",
    "TTrayAlert",
];

/// `class`'s inner name when it is a Windows Forms name (`WindowsForms`,
/// any digits, a dot, the inner name up to the last `.app.`, and anything
/// after) or an `ATL:` name; an empty inner name is none.
fn inner_name(class: &str) -> Option<&str> {
    let inner = if let Some(inner) = class.strip_prefix("ATL:") {
        inner
    } else {
        let rest = class
            .strip_prefix("WindowsForms")?
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .strip_prefix('.')?;
        rest.get(..rest.rfind(".app.")?)?
    };
    (!inner.is_empty()).then_some(inner)
}

/// `class` normalized as NVDA normalizes a window's class name
/// (`NVDAObjects/window/__init__.py` 338 to 360): replaced by its target
/// in the class map; otherwise a Windows Forms or `ATL:` name reduced to
/// its inner name, then looked up in the map; otherwise kept.
#[must_use]
pub fn normalize(class: &str) -> &str {
    let mapped = |name: &str| {
        CLASS_MAP
            .iter()
            .find(|(from, _)| *from == name)
            .map(|(_, to)| *to)
    };
    if let Some(to) = mapped(class) {
        return to;
    }
    match inner_name(class) {
        Some(inner) => mapped(inner).unwrap_or(inner),
        None => class,
    }
}

/// Whether a window of `class` is a Win32 tree view, whose outline and menu
/// items are tree view items to NVDA's static map: its class normalized is
/// `SysTreeView32` (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 2866 to 2868, `_staticMap`). Core's choice of a control's
/// behaviours and the reader's reads of such an item both judge by it.
#[must_use]
pub fn is_tree_view(class: &str) -> bool {
    normalize(class) == "SysTreeView32"
}

/// Whether NVDA gives a window of `class` a class that edits text by the
/// window's class alone (`nvda/source/NVDAObjects/window/__init__.py` 128 to 137,
/// and for Word's windows and a console's,
/// `nvda/source/NVDAObjects/IAccessible/__init__.py` 622 to 646 and 731 to 734),
/// so that it is not asked whether its thread's caret is in it (138 to 148).
#[must_use]
pub fn edits_text(class: &str) -> bool {
    matches!(
        normalize(class),
        "Edit"
            | "RichEdit"
            | "RichEdit20"
            | "REComboBox20W"
            | "RICHEDIT50W"
            | "Scintilla"
            | "TScintilla"
            | "AkelEditW"
            | "AkelEditA"
            | "_WwG"
            | "_WwN"
            | "_WwO"
            | "ConsoleWindowClass"
    )
}

/// [`by_classes`] for class names as Windows gives them, an empty name
/// being none.
#[must_use]
pub fn by_class(class: &str, root_class: &str, lists: &UiaLists) -> Option<Backend> {
    by_classes(&Class::of(class), &Class::of(root_class), lists)
}

/// The verdict a window's classes give by `lists`, in NVDA's order
/// (`UIAHandler/__init__.py` 1206 to 1241): a normalized class on the good
/// list is UI Automation; then a window whose root's class is a shell root,
/// other than the Start button, is UI Automation; then a normalized class
/// on the bad list is MSAA; otherwise none, and the window is probed. An
/// unnamed class is on no list and is no shell root.
#[must_use]
pub fn by_classes(class: &Class, root_class: &Class, lists: &UiaLists) -> Option<Backend> {
    let class = class.name().map(normalize);
    if class.is_some_and(|class| lists.good.contains(&class)) {
        return Some(Backend::Uia);
    }
    let shell_root = root_class
        .name()
        .is_some_and(|root| lists.shell_roots.contains(&root));
    if shell_root && class != Some("Start") {
        return Some(Backend::Uia);
    }
    class
        .is_some_and(|class| lists.bad.contains(&class))
        .then_some(Backend::Msaa)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_default(class: &str, root_class: &str) -> Option<Backend> {
        by_class(class, root_class, &UiaLists::DEFAULT)
    }

    #[test]
    fn a_tree_view_is_its_class_normalized() {
        for class in [
            "SysTreeView32",
            "WindowsForms10.SysTreeView32.app.0.1",
            "ATL:SysTreeView32",
        ] {
            assert!(super::is_tree_view(class), "{class}");
        }
        for class in ["SysTreeView32Ex", "SysListView32", ""] {
            assert!(!super::is_tree_view(class), "{class}");
        }
    }

    #[test]
    fn a_mapped_class_is_normalized_to_its_target() {
        assert_eq!(normalize("TEdit"), "Edit");
        assert_eq!(normalize("RichEdit20W"), "RichEdit20");
        assert_eq!(normalize("RICHEDIT60W"), "RICHEDIT50W");
        assert_eq!(normalize("ScintillaWindowImpl"), "Scintilla");
    }

    #[test]
    fn a_windows_forms_or_atl_class_is_reduced_to_its_inner_name_then_mapped() {
        assert_eq!(
            normalize("WindowsForms10.EDIT.app.0.141b42a_r9_ad1"),
            "Edit"
        );
        assert_eq!(
            normalize("WindowsForms10.SysTreeView32.app.0.1"),
            "SysTreeView32"
        );
        assert_eq!(normalize("WindowsForms.EDIT.app.0"), "Edit");
        assert_eq!(normalize("WindowsForms123.EDIT.app.0"), "Edit");
        assert_eq!(normalize("WindowsForms10.A.app.B.app.0"), "A.app.B");
        assert_eq!(normalize("ATL:EDIT"), "Edit");
        assert_eq!(normalize("ATL:SysListView32"), "SysListView32");
    }

    #[test]
    fn any_other_class_is_kept() {
        assert_eq!(
            normalize("Windows.UI.Core.CoreWindow"),
            "Windows.UI.Core.CoreWindow"
        );
        assert_eq!(normalize("WindowsForms10.EDIT"), "WindowsForms10.EDIT");
    }

    #[test]
    fn a_good_class_is_read_through_ui_automation() {
        assert_eq!(
            by_default(
                "CASCADIA_HOSTING_WINDOW_CLASS",
                "CASCADIA_HOSTING_WINDOW_CLASS"
            ),
            Some(Backend::Uia)
        );
        assert_eq!(by_default("RAIL_WINDOW", ""), Some(Backend::Uia));
    }

    #[test]
    fn a_bad_class_is_read_through_msaa_once_normalized() {
        assert_eq!(by_default("Button", "#32770"), Some(Backend::Msaa));
        assert_eq!(by_default("TEdit", "TForm1"), Some(Backend::Msaa));
        assert_eq!(
            by_default("MozillaWindowClass", "MozillaWindowClass"),
            Some(Backend::Msaa)
        );
    }

    #[test]
    fn a_window_under_a_shell_root_is_read_through_ui_automation_but_the_start_button() {
        assert_eq!(
            by_default("Windows.UI.Input.InputSite.WindowClass", "Shell_TrayWnd"),
            Some(Backend::Uia)
        );
        assert_eq!(by_default("Button", "Shell_TrayWnd"), Some(Backend::Uia));
        assert_eq!(by_default("Start", "Shell_TrayWnd"), None);
        assert_eq!(
            by_default("Button", "XamlExplorerHostIslandWindow"),
            Some(Backend::Uia)
        );
    }

    #[test]
    fn a_class_on_no_list_gives_no_verdict() {
        assert_eq!(
            by_default("Windows.UI.Core.CoreWindow", "ApplicationFrameWindow"),
            None
        );
        assert_eq!(by_default("DirectUIHWND", "CabinetWClass"), None);
    }

    /// The verdict judges by the lists it is given, not by the defaults.
    #[test]
    fn the_verdict_judges_by_the_lists_it_is_given() {
        let lists = UiaLists {
            good: &["Button"],
            bad: &["RAIL_WINDOW"],
            shell_roots: &[],
        };
        assert_eq!(by_class("Button", "#32770", &lists), Some(Backend::Uia));
        assert_eq!(by_class("RAIL_WINDOW", "", &lists), Some(Backend::Msaa));
        assert_eq!(
            by_class("Button", "Shell_TrayWnd", &lists),
            Some(Backend::Uia)
        );
        assert_eq!(by_class("Edit", "Shell_TrayWnd", &lists), None);
    }
}
