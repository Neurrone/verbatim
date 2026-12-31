//! Fixture parsing: the JSON tree format scripted trees are authored in.
//!
//! A fixture is one JSON object per node: `id` (unique string), `role` (a
//! [`Role`] name in snake case, e.g. `check_box`), optional `name` and
//! `value` strings, `states` (an array of [`State`] names in snake case,
//! e.g. `read_only`), optional detail properties — `description` and
//! `keyboard_shortcut` strings, and one-based `position_in_set`,
//! `set_size`, and `level` integers (each backend serves the subset its
//! API can express), an optional `default_action`
//! string (MSAA's `accDefaultAction`, which `accDoDefaultAction` then
//! performs), an optional `controller_for`
//! (the `id` of the node this one controls, served as UIA's
//! `ControllerFor` relation, as a search box names its suggestion list),
//! an optional `cell` (`row` and `column`, zero-based as UIA's `GridItem`
//! pattern has them, `row_span` and `column_span`, one by default, and
//! `grid`, the `id` of the node that is its `ContainingGrid`) —
//! and `children` (an array of nested nodes). The root node conceptually corresponds to the host
//! window itself.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde::Deserialize;
use verbatim_model::{Role, State, StateSet};
use windows::Win32::UI::Accessibility::{self, UIA_PROPERTY_ID};

pub(crate) use crate::edit::EditKind;

/// Everything that can go wrong loading a fixture: the file, its JSON, or an
/// unrecognized role or state name.
#[derive(Debug)]
pub(crate) enum FixtureError {
    /// The fixture file could not be read.
    Io(std::io::Error),
    /// The fixture's contents were not valid JSON in the expected shape.
    Json(serde_json::Error),
    /// A `role` field did not match any known snake-case [`Role`] name.
    UnknownRole { id: String, role: String },
    /// A `states` entry did not match any known snake-case [`State`] name.
    UnknownState { id: String, state: String },
    /// Two nodes in the fixture declared the same `id`.
    DuplicateId(String),
    /// A node asked for both `edit_version_6` and `edit_read_only`, a
    /// pairing no stand-in has.
    TwoEditKinds(String),
    /// A `controller_for` named an `id` no node declares.
    UnknownControlled { id: String, controlled: String },
    /// A `cell`'s `grid` named an `id` no node declares.
    UnknownGrid { id: String, grid: String },
    /// A `cell`'s header named an `id` no node declares.
    UnknownHeader { id: String, header: String },
}

impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "could not read fixture file: {error}"),
            Self::Json(error) => write!(f, "could not parse fixture JSON: {error}"),
            Self::UnknownRole { id, role } => {
                write!(f, "node {id:?} has unknown role {role:?}")
            }
            Self::UnknownState { id, state } => {
                write!(f, "node {id:?} has unknown state {state:?}")
            }
            Self::DuplicateId(id) => write!(f, "duplicate node id {id:?}"),
            Self::TwoEditKinds(id) => {
                write!(f, "node {id:?} sets both edit_version_6 and edit_read_only")
            }
            Self::UnknownControlled { id, controlled } => {
                write!(f, "node {id:?} controls unknown node {controlled:?}")
            }
            Self::UnknownGrid { id, grid } => {
                write!(f, "cell {id:?} is in unknown grid {grid:?}")
            }
            Self::UnknownHeader { id, header } => {
                write!(f, "cell {id:?} has unknown header {header:?}")
            }
        }
    }
}

impl std::error::Error for FixtureError {}

/// Where a node is in a grid (`cell` in a fixture).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FixtureCell {
    /// The zero-based row.
    pub(crate) row: u32,
    /// The zero-based column.
    pub(crate) column: u32,
    /// How many rows it spans, one unless the fixture says.
    #[serde(default = "one")]
    pub(crate) row_span: u32,
    /// How many columns it spans, one unless the fixture says.
    #[serde(default = "one")]
    pub(crate) column_span: u32,
    /// The `id` of its containing grid.
    pub(crate) grid: String,
    /// The `id`s of its row headers (UIA `TableItem`), which make its grid a
    /// table.
    #[serde(default)]
    pub(crate) row_headers: Vec<String>,
    /// The `id`s of its column headers.
    #[serde(default)]
    pub(crate) column_headers: Vec<String>,
}

/// What a node answers for properties of UI Automation, by Windows' own name for each,
/// such as `UIA_AriaRolePropertyId` (`answers` in a fixture), with the value UI
/// Automation is given. So the number answered at is Windows', and not the one that the
/// reader asks by. A fixture that names no property of UI Automation's
/// ([`uia_numbers!`](verbatim_windows_calls::uia_numbers)) is refused; one that no
/// read asks is taken. A property that shapes more of a node than its own answer has a
/// field of its own instead.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(try_from = "BTreeMap<String, Answer>")]
pub(crate) struct Answers(Vec<(UIA_PROPERTY_ID, Answer)>);

/// The property of UI Automation that Windows names `name`, if there is one.
fn windows_property(name: &str) -> Option<UIA_PROPERTY_ID> {
    macro_rules! by_name {
        (property { $($ours:ident = $windows:ident($id:literal),)+ } $($others:tt)*) => {
            match name {
                $(stringify!($windows) => Some(Accessibility::$windows),)+
                _ => None,
            }
        };
    }
    verbatim_windows_calls::uia_numbers!(by_name)
}

impl TryFrom<BTreeMap<String, Answer>> for Answers {
    type Error = String;

    fn try_from(answers: BTreeMap<String, Answer>) -> Result<Self, String> {
        let numbered = answers.into_iter().map(|(name, answer)| {
            let property = windows_property(&name)
                .ok_or_else(|| format!("`answers`: UI Automation has no property `{name}`"))?;
            Ok((property, answer))
        });
        numbered.collect::<Result<_, _>>().map(Self)
    }
}

impl Answers {
    /// What is answered for UI Automation's property `id`, if anything is.
    pub(crate) fn of(&self, id: UIA_PROPERTY_ID) -> Option<&Answer> {
        let mut answers = self.0.iter();
        answers.find_map(|(property, answer)| (*property == id).then_some(answer))
    }
}

/// One of [`Answers`].
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Answer {
    /// Yes or no, given as a `VT_BOOL`.
    Flag(bool),
    /// A number, given as a `VT_I4`.
    Number(i32),
    /// A text, given as a `VT_BSTR`.
    Text(String),
}

/// What a text pattern's `SupportedTextSelection` answers (`text_selection` in
/// a fixture): one selection unless the fixture says.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextSelection {
    /// The call fails with `E_FAIL`.
    Fails,
    /// `SupportedTextSelection_None`.
    None,
    /// `SupportedTextSelection_Single`.
    #[default]
    Single,
}

/// What a node's legacy MSAA pattern answers beside its checked state
/// (`legacy` in a fixture), as a Windows Forms menu item's does.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Legacy {
    /// MSAA's state bits.
    pub(crate) state: u32,
    /// `accDescription`.
    pub(crate) description: String,
}

/// The span of a cell that spans nothing else.
const fn one() -> u32 {
    1
}

/// What a node's `IAccessible2` answers (`ia2` in a fixture), in the
/// interface's own numbers, as an application gives them.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FixtureIa2 {
    /// `role`: one of MSAA's or an `IA2_ROLE_*`, 0 unless the fixture says.
    #[serde(default)]
    pub(crate) role: i32,
    /// `states`, the `IA2_STATE_*` bits.
    #[serde(default)]
    pub(crate) states: i32,
    /// `groupPosition`: the level, the size of the set and the place in it. No
    /// value is valid (`S_FALSE`) when left out.
    #[serde(default)]
    pub(crate) group_position: Option<[i32; 3]>,
    /// `uniqueID`.
    pub(crate) unique_id: i32,
    /// `attributes`, as an application writes them, none (`S_FALSE`) when left
    /// out.
    #[serde(default)]
    pub(crate) attributes: Option<String>,
}

/// The raw JSON shape, deserialized before role and state names are
/// validated against the normalized vocabulary.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent fixture option"
)]
struct RawNode {
    id: String,
    role: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    states: Vec<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    keyboard_shortcut: Option<String>,
    #[serde(default)]
    automation_id: Option<String>,
    #[serde(default)]
    default_action: Option<String>,
    #[serde(default)]
    position_in_set: Option<u32>,
    #[serde(default)]
    set_size: Option<u32>,
    #[serde(default)]
    level: Option<u32>,
    #[serde(default)]
    controller_for: Option<String>,
    #[serde(default)]
    cell: Option<FixtureCell>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    span: Option<(usize, usize)>,
    #[serde(default)]
    spelling_errors: Vec<(usize, usize)>,
    #[serde(default)]
    annotations_of_a_part: bool,
    #[serde(default)]
    range_fails: bool,
    #[serde(default)]
    lists_itself: bool,
    #[serde(default)]
    no_children_is_null: bool,
    #[serde(default)]
    bold: Vec<(usize, usize)>,
    #[serde(default)]
    italic: Vec<(usize, usize)>,
    #[serde(default)]
    italic_fails: bool,
    #[serde(default)]
    find_text_fails: bool,
    /// What its text pattern's `SupportedTextSelection` answers.
    #[serde(default)]
    text_selection: TextSelection,
    #[serde(default)]
    no_selection: bool,
    #[serde(default)]
    empty_text_fails: bool,
    #[serde(default)]
    find_backward_fails: bool,
    #[serde(default)]
    find_misses_answer_a_range: bool,
    #[serde(default)]
    no_order_across: Option<usize>,
    #[serde(default)]
    lines_clamp: bool,
    #[serde(default)]
    cultures: Vec<(usize, usize, i32)>,
    /// Boxed, so a node nested sixty deep still parses on the main
    /// thread's stack.
    #[serde(default)]
    styles: Box<Styles>,
    #[serde(default)]
    backward_moves_positive: bool,
    #[serde(default)]
    moves_to_the_end: bool,
    #[serde(default)]
    page_lines: Option<usize>,
    #[serde(default)]
    native: Option<String>,
    #[serde(default)]
    control_id: u16,
    #[serde(default)]
    window_class: Option<String>,
    #[serde(default)]
    class_name: Option<String>,
    /// Its legacy MSAA pattern's answers.
    #[serde(default)]
    legacy: Option<Legacy>,
    #[serde(default)]
    answers: Answers,
    #[serde(default)]
    columns: Vec<(String, i32)>,
    #[serde(default)]
    range_only: bool,
    #[serde(default)]
    state_images: bool,
    #[serde(default)]
    check_boxes: bool,
    #[serde(default)]
    edit_version_6: bool,
    #[serde(default)]
    edit_read_only: bool,
    #[serde(default = "shown_by_default")]
    content: bool,
    #[serde(default = "shown_by_default")]
    control: bool,
    #[serde(default)]
    client_role: bool,
    #[serde(default)]
    ia2: Option<Box<FixtureIa2>>,
    /// Its MSAA location, left, top, width and height.
    #[serde(default)]
    location: [i32; 4],
    /// How many groups of its own the node is placed under, between it and
    /// its parent: for a tree deeper than a fixture's JSON can nest.
    #[serde(default)]
    nested: u32,
    #[serde(default)]
    /// Kept as JSON values, each made a node only when it is converted:
    /// deserializing a node's many fields takes a large stack frame in a
    /// debug build (about 17 KB), and nested inside its parent's, sixty
    /// levels overflowed the main thread's 1 MB stack, where parsing JSON
    /// values nests in small frames.
    children: Vec<serde_json::Value>,
}

/// A text's other formatting, each a list of stretches, as UTF-16 offsets
/// from a start up to an end, with the value UIA's attribute has there.
/// An attribute whose list is absent is not supported: UIA's "not
/// supported" answers it everywhere, as Windows Terminal answers the
/// attributes it lacks. One whose list is present is supported, with its
/// default value outside the stretches listed. The format unit ends
/// wherever one of these stretches starts or ends.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Styles {
    /// The font size in points, 11 elsewhere; supported always.
    #[serde(default)]
    pub(crate) font_sizes: Vec<(usize, usize, f64)>,
    /// The underline style, a `TextDecorationLineStyle`, 0 elsewhere;
    /// supported always.
    #[serde(default)]
    pub(crate) underlines: Vec<(usize, usize, i32)>,
    /// The strikethrough style, 0 elsewhere.
    #[serde(default)]
    pub(crate) strikethroughs: Option<Vec<(usize, usize, i32)>>,
    /// The background color, a `COLORREF`, white (0xFFFFFF) elsewhere.
    #[serde(default)]
    pub(crate) backgrounds: Option<Vec<(usize, usize, i32)>>,
    /// The foreground color, a `COLORREF`, black (0) elsewhere. Unlike the
    /// other lists, the foreground is supported without it, black
    /// everywhere.
    #[serde(default)]
    pub(crate) foregrounds: Option<Vec<(usize, usize, i32)>>,
    /// Whether every character has colors of its own, from its offset: its
    /// foreground the offset and its background white less the offset, so
    /// every character's differ from its neighbors', a terminal colour
    /// read's worst case. Overrides both color lists.
    #[serde(default)]
    pub(crate) distinct_colors: bool,
    /// Whether the colors over a range of two or more characters are
    /// answered from every character but its last, as both terminals'
    /// providers answer them (measured 2026-10-24): the first character's
    /// when the rest but the last agree, mixed otherwise.
    #[serde(default)]
    pub(crate) colors_skip_last: bool,
    /// The bullet style, 0 elsewhere.
    #[serde(default)]
    pub(crate) bullets: Option<Vec<(usize, usize, i32)>>,
    /// Links, each served as its own range; null elsewhere.
    #[serde(default)]
    pub(crate) links: Option<Vec<(usize, usize)>>,
}

/// One parsed, validated fixture node, still shaped as a tree (not yet an
/// arena); [`crate::tree::Tree::build`] flattens it.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent fixture option"
)]
pub(crate) struct FixtureNode {
    pub(crate) id: String,
    pub(crate) role: Role,
    pub(crate) name: Option<String>,
    pub(crate) value: Option<String>,
    pub(crate) states: StateSet,
    pub(crate) description: Option<String>,
    pub(crate) keyboard_shortcut: Option<String>,
    /// The UIA automation id the node reports ("Text Area" for a console
    /// host's text area).
    pub(crate) automation_id: Option<String>,
    pub(crate) default_action: Option<String>,
    pub(crate) position_in_set: Option<u32>,
    pub(crate) set_size: Option<u32>,
    pub(crate) level: Option<u32>,
    /// The `id` of the node this one controls (UIA `ControllerFor`).
    pub(crate) controller_for: Option<String>,
    /// Where it is in a grid (UIA `GridItem`).
    pub(crate) cell: Option<FixtureCell>,
    /// The node's text, served through UIA's text pattern, or for the MSAA
    /// backend by a real Win32 edit control.
    pub(crate) text: Option<String>,
    /// Where the node lies in the text of the node above it that has one, a
    /// start and an end UTF-16 offset: an element in the text, such as a
    /// link, which UIA's `GetChildren`, `GetEnclosingElement` and
    /// `RangeFromChild` answer (`crate::uia::text`).
    pub(crate) span: Option<(usize, usize)>,
    /// Stretches of the text that are spelling errors, as UTF-16 offsets
    /// from a start up to an end, served as UIA's annotation types.
    pub(crate) spelling_errors: Vec<(usize, usize)>,
    /// Whether a range answers the annotations of a part of it as its own, and
    /// not as mixed, as Word's does (NVDA's `NVDAObjects/UIA/wordDocument.py`,
    /// 528).
    pub(crate) annotations_of_a_part: bool,
    /// Whether the text pattern fails to give this element's range, as NVDA
    /// allows for (`NVDAObjects/UIA/__init__.py` 787 to 794 and 901 to 910).
    pub(crate) range_fails: bool,
    /// Whether the children of a range in this element begin with the element
    /// itself, as NVDA allows for (the same, 886 to 893).
    pub(crate) lists_itself: bool,
    /// Whether a range of this text with no child answers null for its children,
    /// as WPF's does (`crate::uia::text`).
    pub(crate) no_children_is_null: bool,
    /// Stretches of the text in bold, served as UIA's font weight.
    pub(crate) bold: Vec<(usize, usize)>,
    /// Stretches of the text in italics, served as UIA's `IsItalic`; the
    /// format unit does not end at them, as Windows Terminal's and the
    /// console host's do not, so a stretch of it reads as mixed.
    pub(crate) italic: Vec<(usize, usize)>,
    /// Whether reading the text's `IsItalic` attribute fails, as a provider
    /// that fails an attribute read does.
    pub(crate) italic_fails: bool,
    /// Whether `FindText` on the text fails, as Windows Terminal's has
    /// thrown.
    pub(crate) find_text_fails: bool,
    /// What its text pattern's `SupportedTextSelection` answers.
    pub(crate) text_selection: TextSelection,
    /// Whether the text reports no selection at all, not even an empty
    /// one at its caret, as a terminal with no cursor does.
    pub(crate) no_selection: bool,
    /// Whether `GetText` on an empty range fails, as some providers'
    /// does.
    pub(crate) empty_text_fails: bool,
    /// Whether `FindText` fails when it searches backward alone, so a
    /// search's failure in one direction can be told from one in both.
    pub(crate) find_backward_fails: bool,
    /// Whether a `FindText` that finds nothing answers a range rather
    /// than null, as Windows Terminal's does (`crate::uia::text`).
    pub(crate) find_misses_answer_a_range: bool,
    /// The offset that a comparison of a place before it with one at or after it
    /// fails across, as Microsoft Edge's does of two places that it cannot order
    /// (`crate::uia::text`).
    pub(crate) no_order_across: Option<usize>,
    /// Whether expanding to a line below the last line with text gives
    /// that line instead, as the console host's provider does.
    pub(crate) lines_clamp: bool,
    /// Stretches of the text in a language other than English, each a
    /// start and an end UTF-16 offset and a Windows locale id, served as
    /// UIA's `Culture` attribute.
    pub(crate) cultures: Vec<(usize, usize, i32)>,
    /// The text's other formatting ([`Styles`]), boxed as in the JSON.
    pub(crate) styles: Box<Styles>,
    /// Whether a backward `Move` or `MoveEndpointByUnit` answers with a
    /// positive count, as some providers do.
    pub(crate) backward_moves_positive: bool,
    /// Whether a collapsed range moved forward from the last unit goes to the
    /// text's end and answers that it moved, as Microsoft Edge's and
    /// Notepad's do (seen 2026-12-25), where the console hosts' stays.
    pub(crate) moves_to_the_end: bool,
    /// How many lines make a page of the text, which is otherwise one
    /// page.
    pub(crate) page_lines: Option<usize>,
    /// The real control the node becomes instead of a scripted node:
    /// `tree_view` for a comctl32 tree view ([`crate::tree_view`]),
    /// `list_view` for a comctl32 list view in the report view
    /// ([`crate::list_view`]), `group_box` for a group box and the push
    /// buttons beside it ([`crate::group_box`]), or `check_box`,
    /// `push_button`, `radio_buttons`, `combo_box`, `list_box`, `slider` or
    /// `progress_bar` for one of a dialog's ([`crate::dialog_control`]).
    pub(crate) native: Option<String>,
    /// The control id a real list view is made with, 0 for none.
    pub(crate) control_id: u16,
    /// The window class a real control is registered under, a superclass
    /// of the comctl32 one, as Windows Forms names its controls.
    pub(crate) window_class: Option<String>,
    /// The UIA class name the node reports (`TermControl` for a terminal
    /// as Windows Terminal's control is known).
    pub(crate) class_name: Option<String>,
    /// What its legacy MSAA pattern answers.
    pub(crate) legacy: Option<Legacy>,
    /// What it answers for properties of UI Automation by name.
    pub(crate) answers: Answers,
    /// A real list view's columns, each its header and width in pixels.
    pub(crate) columns: Vec<(String, i32)>,
    /// Whether UIA has the node's `value` by the `RangeValue` pattern and not
    /// the `Value` pattern, as a slider of XAML's.
    pub(crate) range_only: bool,
    /// Whether a real tree view gives its items state images, as
    /// applications that draw their own check boxes do.
    pub(crate) state_images: bool,
    /// Whether a real tree view draws its items' check boxes itself
    /// (`TVS_CHECKBOXES`) and changes one by Space.
    pub(crate) check_boxes: bool,
    /// On the MSAA backend, which edit control holds the node's text
    /// (fixture `edit_version_6` or `edit_read_only`, the classic one when
    /// neither is set).
    pub(crate) edit: EditKind,
    /// Whether UIA counts the node as content (`IsContentElement`), as
    /// every node is unless the fixture says `"content": false`, which
    /// makes it layout to a client that, as NVDA, presents a UIA element
    /// only when it is both a control and content.
    pub(crate) content: bool,
    /// Whether UIA counts the node as a control (`IsControlElement`), as
    /// every node is unless the fixture says `"control": false`, which
    /// leaves it out of the control view, NVDA's children.
    pub(crate) control: bool,
    /// On the MSAA backend: whether the node answers its role as
    /// `ROLE_SYSTEM_CLIENT`, a window's client area's, as a Windows Forms
    /// form's client area does, rather than its role's own MSAA role.
    pub(crate) client_role: bool,
    /// What its `IAccessible2` answers; none for a node that has only MSAA.
    pub(crate) ia2: Option<Box<FixtureIa2>>,
    /// Its location, left, top, width and height (fixture
    /// `location`, all 0 when left out).
    pub(crate) location: [i32; 4],
    pub(crate) children: Vec<FixtureNode>,
}

/// A node is content unless its fixture says otherwise.
fn shown_by_default() -> bool {
    true
}

impl FixtureNode {
    /// Takes the nodes that become real controls out of the tree, depth
    /// first: they are created as child windows rather than served as
    /// scripted nodes.
    pub(crate) fn take_native(&mut self) -> Vec<FixtureNode> {
        let mut taken = Vec::new();
        let children = std::mem::take(&mut self.children);
        for mut child in children {
            if child.native.is_some() {
                taken.push(child);
            } else {
                taken.extend(child.take_native());
                self.children.push(child);
            }
        }
        taken
    }

    /// The edit control the first node with text, depth first, the one the
    /// MSAA backend's edit control holds, asks for.
    pub(crate) fn edit_kind(&self) -> EditKind {
        self.first_text()
            .map_or(EditKind::Classic, |node| node.edit.clone())
    }

    /// The first node with text, depth first.
    fn first_text(&self) -> Option<&FixtureNode> {
        if self.text.is_some() {
            return Some(self);
        }
        self.children.iter().find_map(FixtureNode::first_text)
    }
}

/// Loads and validates a fixture file.
///
/// # Errors
///
/// Returns [`FixtureError`] if the file cannot be read, is not valid JSON in
/// the fixture shape, or names an unknown role, unknown state, or a
/// duplicate node id.
pub(crate) fn load(path: &Path) -> Result<FixtureNode, FixtureError> {
    let text = std::fs::read_to_string(path).map_err(FixtureError::Io)?;
    parse(&text)
}

/// The fixture `text` describes.
fn parse(text: &str) -> Result<FixtureNode, FixtureError> {
    let raw: RawNode = serde_json::from_str(text).map_err(FixtureError::Json)?;
    let mut seen_ids = std::collections::HashSet::new();
    let root = convert(raw, &mut seen_ids)?;
    check_controlled(&root, &seen_ids)?;
    Ok(root)
}

/// Checks that every `controller_for` and `cell`'s `grid` names a node the
/// fixture declares.
fn check_controlled(
    node: &FixtureNode,
    ids: &std::collections::HashSet<String>,
) -> Result<(), FixtureError> {
    if let Some(controlled) = node.controller_for.as_ref().filter(|id| !ids.contains(*id)) {
        return Err(FixtureError::UnknownControlled {
            id: node.id.clone(),
            controlled: controlled.clone(),
        });
    }
    if let Some(cell) = node.cell.as_ref().filter(|cell| !ids.contains(&cell.grid)) {
        return Err(FixtureError::UnknownGrid {
            id: node.id.clone(),
            grid: cell.grid.clone(),
        });
    }
    let headers = node
        .cell
        .iter()
        .flat_map(|cell| cell.row_headers.iter().chain(&cell.column_headers));
    if let Some(header) = headers.into_iter().find(|header| !ids.contains(*header)) {
        return Err(FixtureError::UnknownHeader {
            id: node.id.clone(),
            header: header.clone(),
        });
    }
    node.children
        .iter()
        .try_for_each(|child| check_controlled(child, ids))
}

fn convert(
    raw: RawNode,
    seen_ids: &mut std::collections::HashSet<String>,
) -> Result<FixtureNode, FixtureError> {
    if !seen_ids.insert(raw.id.clone()) {
        return Err(FixtureError::DuplicateId(raw.id));
    }
    let nested = raw.nested;
    let role = role_from_fixture_str(&raw.role).ok_or_else(|| FixtureError::UnknownRole {
        id: raw.id.clone(),
        role: raw.role.clone(),
    })?;
    let mut states = StateSet::new();
    for state_name in &raw.states {
        let state =
            state_from_fixture_str(state_name).ok_or_else(|| FixtureError::UnknownState {
                id: raw.id.clone(),
                state: state_name.clone(),
            })?;
        states.insert(state);
    }
    let edit = match (raw.edit_version_6, raw.edit_read_only) {
        (false, false) => EditKind::Classic,
        (true, false) => EditKind::Version6,
        (false, true) => EditKind::ReadOnly {
            label: raw.name.clone(),
        },
        (true, true) => return Err(FixtureError::TwoEditKinds(raw.id)),
    };
    let mut children = Vec::with_capacity(raw.children.len());
    for child in raw.children {
        let child: RawNode = serde_json::from_value(child).map_err(FixtureError::Json)?;
        children.push(convert(child, seen_ids)?);
    }
    let node = FixtureNode {
        id: raw.id,
        role,
        name: raw.name,
        value: raw.value,
        states,
        description: raw.description,
        keyboard_shortcut: raw.keyboard_shortcut,
        automation_id: raw.automation_id,
        default_action: raw.default_action,
        position_in_set: raw.position_in_set,
        set_size: raw.set_size,
        level: raw.level,
        controller_for: raw.controller_for,
        cell: raw.cell,
        text: raw.text,
        span: raw.span,
        spelling_errors: raw.spelling_errors,
        annotations_of_a_part: raw.annotations_of_a_part,
        range_fails: raw.range_fails,
        lists_itself: raw.lists_itself,
        no_children_is_null: raw.no_children_is_null,
        bold: raw.bold,
        italic: raw.italic,
        italic_fails: raw.italic_fails,
        find_text_fails: raw.find_text_fails,
        text_selection: raw.text_selection,
        no_selection: raw.no_selection,
        empty_text_fails: raw.empty_text_fails,
        find_backward_fails: raw.find_backward_fails,
        find_misses_answer_a_range: raw.find_misses_answer_a_range,
        no_order_across: raw.no_order_across,
        lines_clamp: raw.lines_clamp,
        cultures: raw.cultures,
        styles: raw.styles,
        backward_moves_positive: raw.backward_moves_positive,
        moves_to_the_end: raw.moves_to_the_end,
        page_lines: raw.page_lines,
        native: raw.native,
        control_id: raw.control_id,
        window_class: raw.window_class,
        class_name: raw.class_name,
        legacy: raw.legacy,
        answers: raw.answers,
        columns: raw.columns,
        range_only: raw.range_only,
        state_images: raw.state_images,
        check_boxes: raw.check_boxes,
        edit,
        content: raw.content,
        control: raw.control,
        client_role: raw.client_role,
        ia2: raw.ia2,
        location: raw.location,
        children,
    };
    nest(node, nested, seen_ids)
}

/// `node` placed under `nested` groups of its own (a node's `nested`),
/// outermost first `<id>-nest-1`, named `Nest 1`, to `<id>-nest-<nested>`
/// right above it.
fn nest(
    mut node: FixtureNode,
    nested: u32,
    seen_ids: &mut std::collections::HashSet<String>,
) -> Result<FixtureNode, FixtureError> {
    let id = node.id.clone();
    for level in (1..=nested).rev() {
        let raw: RawNode = serde_json::from_value(serde_json::json!({
            "id": format!("{id}-nest-{level}"),
            "role": "group",
            "name": format!("Nest {level}"),
        }))
        .map_err(FixtureError::Json)?;
        let mut group = convert(raw, seen_ids)?;
        group.children = vec![node];
        node = group;
    }
    Ok(node)
}

/// Maps a fixture's snake-case role name to a [`Role`]. `None` for any name
/// outside the vocabulary a fixture author might use.
fn role_from_fixture_str(name: &str) -> Option<Role> {
    Some(match name {
        "window" => Role::Window,
        "dialog" => Role::Dialog,
        "pane" => Role::Pane,
        "property_page" => Role::PropertyPage,
        "group" => Role::Group,
        "menu_bar" => Role::MenuBar,
        "menu" => Role::Menu,
        "menu_item" => Role::MenuItem,
        "button" => Role::Button,
        "toggle_button" => Role::ToggleButton,
        "check_box" => Role::CheckBox,
        "radio_button" => Role::RadioButton,
        "combo_box" => Role::ComboBox,
        "list" => Role::List,
        "list_item" => Role::ListItem,
        "slider" => Role::Slider,
        "spin_button" => Role::SpinButton,
        "tab_control" => Role::TabControl,
        "tab" => Role::Tab,
        "static_text" => Role::StaticText,
        "editable_text" => Role::EditableText,
        "link" => Role::Link,
        "graphic" => Role::Graphic,
        "document" => Role::Document,
        "tool_bar" => Role::ToolBar,
        "status_bar" => Role::StatusBar,
        "tree" => Role::Tree,
        "tree_item" => Role::TreeItem,
        "progress_bar" => Role::ProgressBar,
        "tool_tip" => Role::ToolTip,
        "help_balloon" => Role::HelpBalloon,
        "alert" => Role::Alert,
        "unknown" => Role::Unknown,
        _ => return None,
    })
}

/// Maps a fixture's snake-case state name to a [`State`]. `None` for any
/// name outside the vocabulary a fixture author might use.
pub(crate) fn state_from_fixture_str(name: &str) -> Option<State> {
    Some(match name {
        "focused" => State::Focused,
        "focusable" => State::Focusable,
        "selected" => State::Selected,
        "selectable" => State::Selectable,
        "checked" => State::Checked,
        "mixed" => State::Mixed,
        "multi_selectable" => State::MultiSelectable,
        "has_comment" => State::HasComment,
        "dragging" => State::Dragging,
        "disabled" => State::Disabled,
        "read_only" => State::ReadOnly,
        "expanded" => State::Expanded,
        "collapsed" => State::Collapsed,
        "pressed" => State::Pressed,
        "has_popup" => State::HasPopup,
        "protected" => State::Protected,
        "required" => State::Required,
        "invalid_entry" => State::InvalidEntry,
        "checkable" => State::Checkable,
        "offscreen" => State::Offscreen,
        "invisible" => State::Invisible,
        "busy" => State::Busy,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixture of `depth` groups, each the only child of the one before,
    /// around one button.
    fn nested(depth: usize) -> String {
        use std::fmt::Write as _;
        let mut text = String::new();
        for level in 0..depth {
            let _ = write!(
                text,
                "{{\"id\":\"n{level}\",\"role\":\"group\",\"children\":["
            );
        }
        text.push_str("{\"id\":\"leaf\",\"role\":\"button\"}");
        for _ in 0..depth {
            text.push_str("]}");
        }
        text
    }

    #[test]
    fn a_fixture_nested_as_deep_as_json_allows_loads_on_the_main_threads_stack() {
        // Each level is an object and its children's array, so 63 levels
        // and the leaf are 127 nested containers, within the 128 that
        // serde_json parses; the main thread's stack is 1 MB on Windows.
        let text = nested(63);
        let loaded = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let root = parse(&text).expect("the fixture parses");
                crate::tree::Tree::build(root).nodes.len()
            })
            .expect("a thread")
            .join()
            .expect("the fixture loads without overflowing the stack");
        assert_eq!(loaded, 64);
    }

    /// An id used twice, and a role and a state that none has, such as a
    /// mistyped one, are each refused by name.
    #[test]
    fn what_a_fixture_may_not_hold_is_refused() {
        for (child, refused) in [
            (
                r#"{"id":"root","role":"button"}"#,
                r#"duplicate node id "root""#,
            ),
            (
                r#"{"id":"ok","role":"buton"}"#,
                r#"node "ok" has unknown role "buton""#,
            ),
            (
                r#"{"id":"ok","role":"button","states":["focussed"]}"#,
                r#"node "ok" has unknown state "focussed""#,
            ),
        ] {
            let text = format!(r#"{{"id":"root","role":"window","children":[{child}]}}"#);
            let raw: RawNode = serde_json::from_str(&text).unwrap();
            let mut seen = std::collections::HashSet::new();
            let error = convert(raw, &mut seen).unwrap_err();
            assert_eq!(error.to_string(), refused);
        }
    }

    /// A setting that no node and no cell has, such as a mistyped one, is
    /// refused by name, in the root and below it.
    #[test]
    fn a_misspelt_setting_is_refused() {
        for (node, setting) in [
            (
                r#"{"id":"a","role":"button","descripton":"b"}"#,
                "descripton",
            ),
            (
                r#"{"id":"a","role":"list_item","cell":{"row":0,"column":0,"grid":"a","colum_span":2}}"#,
                "colum_span",
            ),
        ] {
            let below = format!(r#"{{"id":"root","role":"window","children":[{node}]}}"#);
            for text in [node, below.as_str()] {
                let Err(error) = parse(text) else {
                    panic!("{text} is a fixture");
                };
                let refused = format!("could not parse fixture JSON: unknown field `{setting}`");
                assert!(error.to_string().starts_with(&refused), "{text}: {error}");
            }
        }
    }
}
