//! The owned, mutable scripted tree (the scripted provider of the real-API matrix and of recordings).
//!
//! Parsed once from the fixture at startup into a flat arena (nodes are
//! never reallocated, so indices are stable for the process's lifetime),
//! then mutated by stdin commands and read by whichever provider backend is
//! active. Index 0 is always the root, which conceptually corresponds to
//! the host window itself.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use verbatim_model::{Role, State, StateSet};

use crate::fixture::{Answers, FixtureCell, FixtureNode};

/// Where a node is in a grid.
#[derive(Clone, Copy)]
pub(crate) struct GridCell {
    /// The zero-based row.
    pub(crate) row: u32,
    /// The zero-based column.
    pub(crate) column: u32,
    /// How many rows it spans.
    pub(crate) row_span: u32,
    /// How many columns it spans.
    pub(crate) column_span: u32,
    /// The index of its containing grid.
    pub(crate) grid: usize,
}

/// One node's live data.
#[derive(Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches the fixture's commands set one by one"
)]
pub(crate) struct NodeData {
    pub(crate) role: Role,
    pub(crate) name: Option<String>,
    /// The UIA class name (`ClassName`).
    pub(crate) class_name: Option<String>,
    pub(crate) legacy: Option<crate::fixture::Legacy>,
    /// Whether UIA has its value by the `RangeValue` pattern alone.
    pub(crate) range_only: bool,
    /// What it answers for properties of UI Automation by name.
    pub(crate) answers: Answers,
    pub(crate) value: Option<String>,
    pub(crate) states: StateSet,
    /// Accessible description (UIA `FullDescription`, MSAA `accDescription`).
    pub(crate) description: Option<String>,
    /// Advertised keyboard shortcut (UIA `AccessKey`, MSAA
    /// `accKeyboardShortcut`).
    pub(crate) keyboard_shortcut: Option<String>,
    /// The UIA automation id (`AutomationId`).
    pub(crate) automation_id: Option<String>,
    /// The default action's name (MSAA `accDefaultAction`).
    pub(crate) default_action: Option<String>,
    /// One-based position within the containing set (UIA `PositionInSet`;
    /// plain MSAA cannot express it).
    pub(crate) position_in_set: Option<u32>,
    /// Size of the containing set (UIA `SizeOfSet`).
    pub(crate) set_size: Option<u32>,
    /// One-based nesting level (UIA `Level`).
    pub(crate) level: Option<u32>,
    /// The node this one controls (UIA `ControllerFor`).
    pub(crate) controller_for: Option<usize>,
    /// Where it is in a grid (UIA `GridItem`).
    pub(crate) cell: Option<GridCell>,
    /// The nodes that are its row headers, of a cell with headers (UIA
    /// `TableItem`).
    pub(crate) row_headers: Vec<usize>,
    /// The nodes that are its column headers.
    pub(crate) column_headers: Vec<usize>,
    /// Whether it is the grid of a cell with headers (UIA `Table`).
    pub(crate) table: bool,
    /// The fixture's `cell`, until every id has its index.
    fixture_cell: Option<FixtureCell>,
    /// The node's text as UTF-16, served through UIA's text pattern.
    pub(crate) text: Option<Vec<u16>>,
    /// Where the node lies in the text of the node above it that has one,
    /// UTF-16 offsets, if it is in one (the fixture's `span`).
    pub(crate) span: Option<(usize, usize)>,
    /// The text's selection, start and end as UTF-16 offsets; the caret is
    /// at its start, and a collapsed selection is the caret alone.
    pub(crate) selection: (usize, usize),
    /// `TextPattern2`'s caret is the selection's end, not its start
    /// (`caret <id> <start> <end> end`).
    pub(crate) caret_at_end: bool,
    /// The text's spelling errors and bold stretches, UTF-16 offsets.
    pub(crate) formats: Formats,
    pub(crate) parent: Option<usize>,
    pub(crate) children: Vec<usize>,
    /// Whether the node has died where it stands (`disconnect`): its parent
    /// still lists it, but every call on its elements fails as on an
    /// element that is gone.
    pub(crate) dead: bool,
    /// The node's MSAA location, left, top, width and height, from the
    /// fixture's `location` (all 0 when it gives none).
    pub(crate) location: [i32; 4],
    /// Whether UIA counts the node as content (`IsContentElement`).
    pub(crate) content: bool,
    /// Whether UIA counts the node as a control (`IsControlElement`).
    pub(crate) control: bool,
    /// Whether MSAA reads the node's role as a window's client area's
    /// (the fixture's `client_role`).
    pub(crate) client_role: bool,
    /// What its `IAccessible2` answers; none for a node that has only MSAA
    /// (the fixture's `ia2`).
    pub(crate) ia2: Option<Box<crate::fixture::FixtureIa2>>,
}

/// One answer that a node's provider gives as few applications do (`fault <id>
/// <fault>`), whose place in a client is its reading of just that answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Fault {
    /// `GetSelection` answers null, as Microsoft documents it of a text with no
    /// caret.
    NullSelection,
    /// `GetVisibleRanges` answers null.
    NullVisibleRanges,
    /// `GetVisibleRanges` answers two ranges of a text that is shown in part: its
    /// second character, and the last but one.
    ShownInPart,
    /// The children of a range begin with a null one, which NVDA skips
    /// (`NVDAObjects/UIA/__init__.py` 886 to 892).
    NullChild,
    /// The link attribute is an unsigned number (`VT_UI4`).
    UnsignedLink,
    /// The link attribute is a 64-bit number (`VT_I8`).
    LongLink,
    /// The font size is a single-precision number, 11 (`VT_R4`).
    SingleFontSize,
    /// A backward `Move` or `MoveEndpointByUnit` answers with a positive count, as
    /// some providers do, which NVDA turns (the same, 1089 to 1091).
    PositiveMoves,
    /// The end of a range is not compared with an endpoint of a range of other text,
    /// while its start is.
    EndsApart,
}

/// A text's formatting: stretches that are spelling errors, that are bold,
/// and that are italic, each a start and an end UTF-16 offset, whether its
/// `IsItalic` attribute fails to read, whether `FindText` fails, whether
/// lines below the last with text clamp back to it, stretches in another
/// language, each with its locale id, and its other formatting.
#[derive(Clone, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent fixture option"
)]
pub(crate) struct Formats {
    pub(crate) spelling_errors: Vec<(usize, usize)>,
    /// See [`crate::fixture::FixtureNode::annotations_of_a_part`].
    pub(crate) annotations_of_a_part: bool,
    /// The text pattern fails to give the element's range.
    pub(crate) range_fails: bool,
    /// The children of a range in the element begin with itself.
    pub(crate) lists_itself: bool,
    /// A range of the text with no child answers null for its children.
    pub(crate) no_children_is_null: bool,
    /// What it answers at fault from now on, none in every fixture.
    pub(crate) fault: Option<Fault>,
    pub(crate) bold: Vec<(usize, usize)>,
    pub(crate) italic: Vec<(usize, usize)>,
    pub(crate) italic_fails: bool,
    pub(crate) find_text_fails: bool,
    /// What its text pattern's `SupportedTextSelection` answers.
    pub(crate) text_selection: crate::fixture::TextSelection,
    pub(crate) no_selection: bool,
    pub(crate) empty_text_fails: bool,
    pub(crate) find_backward_fails: bool,
    pub(crate) find_misses_answer_a_range: bool,
    pub(crate) no_order_across: Option<usize>,
    pub(crate) lines_clamp: bool,
    pub(crate) cultures: Vec<(usize, usize, i32)>,
    pub(crate) styles: crate::fixture::Styles,
    pub(crate) moves_to_the_end: bool,
    pub(crate) page_lines: Option<usize>,
}

/// The whole scripted tree: an arena of [`NodeData`] plus a lookup from
/// fixture id to arena index, and the currently focused and selected nodes
/// if any.
pub(crate) struct Tree {
    pub(crate) nodes: Vec<NodeData>,
    by_fixture_id: HashMap<String, usize>,
    pub(crate) focused: Option<usize>,
}

/// A tree shared between the window thread (which owns every provider COM
/// object) and the stdin-command handling that runs on that same thread;
/// the `Arc` lets provider objects hold their own reference without
/// borrowing from the window's state.
pub(crate) type SharedTree = Arc<Mutex<Tree>>;

impl Tree {
    /// Flattens a parsed fixture tree into the arena, depth-first, so the
    /// root is always index 0. The focus starts on the first node in the
    /// `focused` state, if any, as an application's window opens with its
    /// focus already on a control.
    #[must_use]
    pub(crate) fn build(root: FixtureNode) -> Self {
        let mut nodes = Vec::new();
        let mut by_fixture_id = HashMap::new();
        let mut controllers = Vec::new();
        insert(&mut nodes, &mut by_fixture_id, &mut controllers, root, None);
        // Resolved once every id has its index; the fixture loader has
        // already checked that each names a node.
        for (index, controlled) in controllers {
            nodes[index].controller_for = by_fixture_id.get(&controlled).copied();
        }
        let mut tables: Vec<usize> = Vec::new();
        for node in &mut nodes {
            node.cell = node.fixture_cell.take().and_then(|cell| {
                let indices = |ids: &[String]| -> Vec<usize> {
                    let indices = ids.iter().filter_map(|id| by_fixture_id.get(id));
                    indices.copied().collect()
                };
                node.row_headers = indices(&cell.row_headers);
                node.column_headers = indices(&cell.column_headers);
                if !(cell.row_headers.is_empty() && cell.column_headers.is_empty()) {
                    tables.extend(by_fixture_id.get(&cell.grid));
                }
                Some(GridCell {
                    row: cell.row,
                    column: cell.column,
                    row_span: cell.row_span,
                    column_span: cell.column_span,
                    grid: by_fixture_id.get(&cell.grid).copied()?,
                })
            });
        }
        for table in tables {
            nodes[table].table = true;
        }
        let focused = nodes
            .iter()
            .position(|node| node.states.contains(State::Focused));
        Self {
            nodes,
            by_fixture_id,
            focused,
        }
    }

    /// Looks up a node's arena index by its fixture id.
    #[must_use]
    pub(crate) fn index_of(&self, fixture_id: &str) -> Option<usize> {
        self.by_fixture_id.get(fixture_id).copied()
    }

    /// Moves the focus to node `id` (`focus`), from the node that had it;
    /// its index.
    pub(crate) fn focus(&mut self, id: &str) -> Result<usize, String> {
        let index = self
            .index_of(id)
            .ok_or_else(|| format!("no node has the id {id}"))?;
        for node in &mut self.nodes {
            node.states.remove(State::Focused);
        }
        self.nodes[index].states.insert(State::Focused);
        self.focused = Some(index);
        Ok(index)
    }

    /// Node `id` dies where it stands, its parent still listing it
    /// (`disconnect`). The root cannot die.
    pub(crate) fn disconnect(&mut self, id: &str) -> Result<(), String> {
        let index = self
            .index_of(id)
            .ok_or_else(|| format!("no node has the id {id}"))?;
        if index == 0 || self.nodes[index].dead {
            return Err(format!("{id} cannot be disconnected"));
        }
        self.nodes[index].dead = true;
        Ok(())
    }

    /// Node `id` gives node `to` as its last child too, which keeps the
    /// parent it has (`loop`): with a node above it, a tree that loops.
    pub(crate) fn loop_to(&mut self, id: &str, to: &str) -> Result<(), String> {
        let [index, to] = [id, to].map(|id| {
            self.index_of(id)
                .ok_or_else(|| format!("no node has the id {id}"))
        });
        let (index, to) = (index?, to?);
        self.nodes[index].children.push(to);
        Ok(())
    }

    /// The sibling one step in `offset` direction from `index` (`1` for
    /// next, `-1` for previous), `None` at either end or for the root.
    #[must_use]
    pub(crate) fn sibling(&self, index: usize, offset: isize) -> Option<usize> {
        let parent = self.nodes[index].parent?;
        let siblings = &self.nodes[parent].children;
        let position = siblings.iter().position(|&child| child == index)?;
        let target = position.checked_add_signed(offset)?;
        siblings.get(target).copied()
    }
}

/// Refuses a selection from `start` to `end` in a text `length` code
/// units long unless it lies within the text, start first.
pub(crate) fn check_selection(start: usize, end: usize, length: usize) -> Result<(), String> {
    if start > end {
        return Err(format!(
            "the selection's start {start} is after its end {end}"
        ));
    }
    if end > length {
        return Err(format!(
            "the selection's end {end} is past the text's end {length}"
        ));
    }
    Ok(())
}

fn insert(
    nodes: &mut Vec<NodeData>,
    by_fixture_id: &mut HashMap<String, usize>,
    controllers: &mut Vec<(usize, String)>,
    node: FixtureNode,
    parent: Option<usize>,
) -> usize {
    let index = nodes.len();
    nodes.push(NodeData {
        role: node.role,
        name: node.name,
        class_name: node.class_name,
        legacy: node.legacy,
        range_only: node.range_only,
        answers: node.answers,
        row_headers: Vec::new(),
        column_headers: Vec::new(),
        table: false,
        value: node.value,
        states: node.states,
        description: node.description,
        keyboard_shortcut: node.keyboard_shortcut,
        automation_id: node.automation_id,
        default_action: node.default_action,
        position_in_set: node.position_in_set,
        set_size: node.set_size,
        level: node.level,
        controller_for: None,
        cell: None,
        fixture_cell: node.cell,
        text: node.text.map(|text| text.encode_utf16().collect()),
        span: node.span,
        selection: (0, 0),
        caret_at_end: false,
        formats: Formats {
            spelling_errors: node.spelling_errors,
            annotations_of_a_part: node.annotations_of_a_part,
            range_fails: node.range_fails,
            lists_itself: node.lists_itself,
            no_children_is_null: node.no_children_is_null,
            fault: None,
            bold: node.bold,
            italic: node.italic,
            italic_fails: node.italic_fails,
            find_text_fails: node.find_text_fails,
            text_selection: node.text_selection,
            no_selection: node.no_selection,
            empty_text_fails: node.empty_text_fails,
            find_backward_fails: node.find_backward_fails,
            find_misses_answer_a_range: node.find_misses_answer_a_range,
            no_order_across: node.no_order_across,
            lines_clamp: node.lines_clamp,
            cultures: node.cultures,
            styles: *node.styles,
            moves_to_the_end: node.moves_to_the_end,
            page_lines: node.page_lines,
        },
        parent,
        children: Vec::new(),
        dead: false,
        location: node.location,
        content: node.content,
        control: node.control,
        client_role: node.client_role,
        ia2: node.ia2,
    });
    by_fixture_id.insert(node.id, index);
    if let Some(controlled) = node.controller_for {
        controllers.push((index, controlled));
    }
    let mut child_indices = Vec::with_capacity(node.children.len());
    for child in node.children {
        child_indices.push(insert(
            nodes,
            by_fixture_id,
            controllers,
            child,
            Some(index),
        ));
    }
    nodes[index].children = child_indices;
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_is_refused_unless_it_lies_within_the_text_start_first() {
        assert_eq!(check_selection(2, 8, 8), Ok(()));
        assert_eq!(check_selection(8, 8, 8), Ok(()));
        assert_eq!(
            check_selection(3, 2, 8),
            Err("the selection's start 3 is after its end 2".to_owned())
        );
        assert_eq!(
            check_selection(2, 9, 8),
            Err("the selection's end 9 is past the text's end 8".to_owned())
        );
    }

    fn node(id: &str, role: Role, name: &str, children: Vec<FixtureNode>) -> FixtureNode {
        FixtureNode {
            id: id.to_owned(),
            role,
            name: Some(name.to_owned()),
            value: None,
            states: StateSet::new(),
            description: None,
            keyboard_shortcut: None,
            automation_id: None,
            default_action: None,
            position_in_set: None,
            set_size: None,
            level: None,
            controller_for: None,
            cell: None,
            text: None,
            span: None,
            spelling_errors: Vec::new(),
            annotations_of_a_part: false,
            range_fails: false,
            lists_itself: false,
            no_children_is_null: false,
            bold: Vec::new(),
            italic: Vec::new(),
            italic_fails: false,
            find_text_fails: false,
            text_selection: crate::fixture::TextSelection::Single,
            no_selection: false,
            empty_text_fails: false,
            find_backward_fails: false,
            find_misses_answer_a_range: false,
            no_order_across: None,
            lines_clamp: false,
            cultures: Vec::new(),
            styles: Box::default(),
            moves_to_the_end: false,
            page_lines: None,
            native: None,
            control_id: 0,
            window_class: None,
            class_name: None,
            legacy: None,
            answers: Answers::default(),
            columns: Vec::new(),
            range_only: false,
            state_images: false,
            check_boxes: false,
            edit: crate::fixture::EditKind::Classic,
            content: true,
            control: true,
            client_role: false,
            ia2: None,
            location: [0; 4],
            children,
        }
    }

    fn sample() -> FixtureNode {
        node(
            "root",
            Role::Window,
            "Root",
            vec![
                node("a", Role::Button, "A", vec![]),
                node(
                    "b",
                    Role::Button,
                    "B",
                    vec![node("b1", Role::StaticText, "B1", vec![])],
                ),
            ],
        )
    }

    #[test]
    fn root_is_index_zero_and_children_follow() {
        let tree = Tree::build(sample());
        let indices: Vec<_> = ["root", "a", "b", "b1"]
            .iter()
            .map(|id| tree.index_of(id))
            .collect();
        assert_eq!(indices, [Some(0), Some(1), Some(2), Some(3)], "depth first");
        assert_eq!(tree.index_of("nosuch"), None);
        assert_eq!(tree.nodes[0].children, [1, 2]);
    }

    #[test]
    fn siblings() {
        let tree = Tree::build(sample());
        let a = tree.index_of("a").unwrap();
        let b = tree.index_of("b").unwrap();
        assert_eq!(tree.sibling(a, 1), Some(b));
        assert_eq!(tree.sibling(b, 1), None);
        assert_eq!(tree.sibling(a, -1), None);
    }

    #[test]
    fn nested_child_is_reachable() {
        let tree = Tree::build(sample());
        let b = tree.index_of("b").unwrap();
        let b1 = tree.index_of("b1").unwrap();
        assert_eq!(tree.nodes[b].children, vec![b1]);
        assert_eq!(tree.nodes[b1].parent, Some(b));
    }

    #[test]
    fn a_looped_node_gives_a_node_again() {
        let mut tree = Tree::build(sample());
        let [b, b1] = ["b", "b1"].map(|id| tree.index_of(id).unwrap());
        tree.loop_to("b1", "b").unwrap();
        assert_eq!(tree.nodes[b1].children, [b]);
        assert_eq!(tree.nodes[b].parent, Some(0), "b keeps its parent");
        assert!(tree.loop_to("b1", "nosuch").is_err());
    }

    #[test]
    fn a_disconnected_node_dies_where_it_stands() {
        let mut tree = Tree::build(sample());
        let [b, b1] = ["b", "b1"].map(|id| tree.index_of(id).unwrap());
        tree.disconnect("b1").unwrap();
        assert!(tree.nodes[b1].dead);
        assert_eq!(tree.nodes[b].children, [b1], "its parent still lists it");
        assert!(tree.disconnect("b1").is_err(), "b1 is already dead");
        assert!(tree.disconnect("root").is_err(), "the root cannot die");
    }
}
