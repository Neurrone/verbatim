//! The simple review tree: NVDA's `presentationType` (`NVDAObjects/__init__.py`
//! 910 to 980) as a pure function, and `_findSimpleNext` (988 to 1018) with
//! `simpleFirstChild` and `simpleLastChild` (1026 to 1046) as a stack
//! machine that asks one relation at a time, so that Core classifies each
//! object a reader answers before it chooses the next question
//! (`docs/design/objects.md`, "The simple tree").

use verbatim_model::peer::batch::Relation;
use verbatim_model::{Role, State, StateSet};

/// The most objects one walk visits before it is cut (Claude, 2026-12-09).
pub(crate) const MAX_VISITS: u32 = 1_000;

/// How an object is presented in the simple tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presentation {
    /// It is not shown and is skipped with its descendants.
    Unavailable,
    /// It only lays others out: skipped, its descendants walked.
    Layout,
    /// It is shown.
    Content,
}

/// What UI Automation says of an element's content and control flags,
/// parsed from the read and the object's kind by [`Content::of`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Content(UiaContent);

impl Content {
    /// The flags as read: `both` whether the element is both a content and
    /// a control element, or `None` when they were not read, and `uia`
    /// whether the object is a UI Automation element. An element whose
    /// flags were not read is NVDA's raised read.
    pub(crate) const fn of(both: Option<bool>, uia: bool) -> Self {
        Self(match (both, uia) {
            (Some(both), _) => UiaContent::Both(both),
            (None, true) => UiaContent::ReadFailed,
            (None, false) => UiaContent::NotApplicable,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UiaContent {
    /// Not a UI Automation element.
    NotApplicable,
    /// Whether it is both a content and a control element.
    Both(bool),
    /// The element's cached read failed: NVDA's script raises and says
    /// nothing.
    ReadFailed,
}

/// The settings the classification reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Formatting {
    /// `reportTables`.
    tables: bool,
    /// `reportTableCellCoords`.
    cell_coords: bool,
}

impl Formatting {
    /// The settings `reportTables` and `reportTableCellCoords`.
    pub(crate) const fn new(tables: bool, cell_coords: bool) -> Self {
        Self {
            tables,
            cell_coords,
        }
    }
}

/// What the classification reads of one object.
#[derive(Clone, Debug)]
pub(crate) struct Facts<'a> {
    /// Its role; an absent role is NVDA's unknown.
    role: Option<Role>,
    /// Its states.
    states: StateSet,
    /// Its name.
    name: Option<&'a str>,
    /// Its description.
    description: Option<&'a str>,
    /// A static text's text: `basicText`, or its document's text when it has
    /// a text pattern (`NVDAObjects/__init__.py` 927 to 929).
    text: &'a str,
    /// Its content and control flags.
    content: Content,
}

impl<'a> Facts<'a> {
    /// The facts of one object, as the fields say.
    pub(crate) const fn new(
        role: Option<Role>,
        states: StateSet,
        (name, description): (Option<&'a str>, Option<&'a str>),
        text: &'a str,
        content: Content,
    ) -> Self {
        Self {
            role,
            states,
            name,
            description,
            text,
            content,
        }
    }
}

/// The classification ended the walk: NVDA's raised read, which says
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unclassified;

/// Whether `text` is missing or only whitespace, as NVDA's tests are.
fn blank(text: Option<&str>) -> bool {
    text.is_none_or(|text| text.trim().is_empty())
}

/// NVDA's `presentationType` (910 to 980), with UI Automation's override
/// (`UIA/__init__.py` 2121 to 2128).
// TODO(port): a landmark or region with `reportLandmarks` off is layout
// (915 to 919), and `roleText` is content (921 to 924), with the backends
// that report them (`docs/design/objects.md`, "The simple tree"); none of
// the model's roles is either, so `ReportLandmarks` is not read yet. The
// presentation classes NVDA chooses first (window roots, the desktop,
// generic clients, list view panes and title bars) are not built: see
// `docs/design/objects.md`, "The simple tree".
pub(crate) fn classify(
    facts: &Facts<'_>,
    formatting: Formatting,
) -> Result<Presentation, Unclassified> {
    let presented = base(facts, formatting);
    match (presented, facts.content.0) {
        (Presentation::Content, UiaContent::Both(false)) => Ok(Presentation::Layout),
        (_, UiaContent::ReadFailed) => Err(Unclassified),
        (presented, UiaContent::NotApplicable | UiaContent::Both(_)) => Ok(presented),
    }
}

/// The base class's `presentationType`. An absent role is NVDA's unknown.
fn base(facts: &Facts<'_>, formatting: Formatting) -> Presentation {
    if facts.states.contains(State::Invisible) {
        return Presentation::Unavailable;
    }
    let role = facts.role.unwrap_or(Role::Unknown);
    if role == Role::StaticText {
        return if blank(Some(facts.text)) {
            Presentation::Layout
        } else {
            Presentation::Content
        };
    }
    let layout = [
        Role::Unknown,
        Role::Pane,
        Role::TitleBar,
        Role::Whitespace,
        Role::Border,
    ];
    if layout.contains(&role) {
        return Presentation::Layout;
    }
    if !(blank(facts.name) && blank(facts.description)) {
        return Presentation::Content;
    }
    let grouping = [Role::Window, Role::PropertyPage, Role::Group];
    let part = [Role::Row, Role::Column, Role::Cell];
    let without_tables = role == Role::Table && !formatting.tables;
    let without_coords = part.contains(&role) && !(formatting.tables && formatting.cell_coords);
    if grouping.contains(&role) || without_tables || without_coords {
        Presentation::Layout
    } else {
        Presentation::Content
    }
}

/// Which way a walk goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// Next and first child.
    Forward,
    /// Previous and last child.
    Back,
}

impl Way {
    const fn sibling(self) -> Relation {
        match self {
            Self::Forward => Relation::NextSibling,
            Self::Back => Relation::PreviousSibling,
        }
    }

    const fn child(self) -> Relation {
        match self {
            Self::Forward => Relation::FirstChild,
            Self::Back => Relation::LastChild,
        }
    }
}

/// Whether a call climbs when it finds no sibling: `useParent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Climb {
    Yes,
    No,
}

/// Where one call of `_findSimpleNext`, or of `simpleFirstChild`, is.
#[derive(Clone, Debug)]
enum Stage<N> {
    /// `simpleFirstChild` or `simpleLastChild` asking its child (1026 to
    /// 1046), which ends the walk when it returns.
    Children,
    /// Asking the first (or last) child: `useChild`; then
    /// `Sibling { then: Climb::No }`, since NVDA's child call never climbs
    /// (1005, 1012).
    Child,
    /// Asking the next (or previous) sibling; `then` says whether the call
    /// climbs when there is none (1015).
    Sibling { then: Climb },
    /// Climbing: asking `at`'s parent, then that parent's siblings (1015 to
    /// 1018).
    Climbing { at: N },
}

/// One call on `node`.
#[derive(Clone, Debug)]
struct Frame<N> {
    node: N,
    stage: Stage<N>,
}

/// What the walk wants next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Next<N> {
    /// The object one `relation` from `of`.
    Ask {
        /// The object.
        of: N,
        /// Which way.
        relation: Relation,
    },
    /// The walk found this object.
    Found(N),
    /// There is none.
    Edge,
    /// The walk visited [`MAX_VISITS`] objects.
    Cut,
}

/// A walk of the simple tree, over nodes `N`.
#[derive(Clone, Debug)]
pub(crate) struct Walk<N> {
    frames: Vec<Frame<N>>,
    way: Way,
    visited: u32,
}

impl<N: Clone> Walk<N> {
    /// `simpleNext` or `simplePrevious` of `node`: `_findSimpleNext()` with
    /// `useParent` (1020 to 1024).
    pub(crate) fn next(node: N, way: Way) -> Self {
        let stage = Stage::Sibling { then: Climb::Yes };
        Self::from(Frame { node, stage }, way)
    }

    /// `simpleFirstChild` or `simpleLastChild` of `node`.
    pub(crate) fn child(node: N, way: Way) -> Self {
        let stage = Stage::Children;
        Self::from(Frame { node, stage }, way)
    }

    fn from(frame: Frame<N>, way: Way) -> Self {
        Self {
            frames: vec![frame],
            way,
            visited: 0,
        }
    }

    /// Its question now.
    pub(crate) fn question(&self) -> Next<N> {
        let Some(frame) = self.frames.last() else {
            return Next::Edge;
        };
        let (of, relation) = match &frame.stage {
            Stage::Children | Stage::Child => (frame.node.clone(), self.way.child()),
            Stage::Sibling { .. } => (frame.node.clone(), self.way.sibling()),
            Stage::Climbing { at } => (at.clone(), Relation::Parent),
        };
        Next::Ask { of, relation }
    }

    /// Takes the answer to its question: the object found with its
    /// presentation, or none, which is also what a failed call gives
    /// (`UIA/__init__.py` 2162 to 2164).
    pub(crate) fn answer(&mut self, found: Option<(N, Presentation)>) -> Next<N> {
        if found.is_some() {
            self.visited = self.visited.saturating_add(1);
            if self.visited > MAX_VISITS {
                self.frames.clear();
                return Next::Cut;
            }
        }
        let Some(frame) = self.frames.last_mut() else {
            return Next::Edge;
        };
        match (&frame.stage, found) {
            (
                Stage::Climbing { .. },
                Some((parent, Presentation::Layout | Presentation::Unavailable)),
            ) => {
                frame.stage = Stage::Climbing { at: parent.clone() };
                let stage = Stage::Sibling { then: Climb::No };
                self.frames.push(Frame {
                    node: parent,
                    stage,
                });
                self.question()
            }
            (Stage::Climbing { .. }, Some((_, Presentation::Content)) | None) => {
                self.frames.pop();
                self.returned()
            }
            (_, Some((node, Presentation::Content))) => {
                self.frames.clear();
                Next::Found(node)
            }
            (_, Some((node, Presentation::Layout))) => {
                self.frames.push(Frame {
                    node,
                    stage: Stage::Child,
                });
                self.question()
            }
            (_, Some((node, Presentation::Unavailable))) => {
                let stage = Stage::Sibling { then: Climb::No };
                self.frames.push(Frame { node, stage });
                self.question()
            }
            (_, None) => self.after_none(),
        }
    }

    /// The top call's question found nothing: it goes on to its next stage,
    /// or returns none.
    fn after_none(&mut self) -> Next<N> {
        let Some(frame) = self.frames.last_mut() else {
            return Next::Edge;
        };
        match &frame.stage {
            Stage::Child => {
                frame.stage = Stage::Sibling { then: Climb::No };
                self.question()
            }
            Stage::Sibling { then: Climb::Yes } => {
                frame.stage = Stage::Climbing {
                    at: frame.node.clone(),
                };
                self.question()
            }
            Stage::Children | Stage::Sibling { then: Climb::No } | Stage::Climbing { .. } => {
                self.frames.pop();
                self.returned()
            }
        }
    }

    /// A call returned none to the call below it, which goes on: a
    /// climbing call asks its parent's parent, any other as if its own
    /// question had found nothing.
    fn returned(&mut self) -> Next<N> {
        match self.frames.last() {
            None => Next::Edge,
            Some(Frame {
                stage: Stage::Climbing { .. },
                ..
            }) => self.question(),
            Some(_) => self.after_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::peer::batch::Relation;
    use verbatim_model::{Role, State, StateSet};

    use super::{
        Content, Facts, Formatting, MAX_VISITS, Next, Presentation, UiaContent, Unclassified, Walk,
        Way, classify,
    };

    const ON: Formatting = Formatting {
        tables: true,
        cell_coords: true,
    };

    fn facts(role: Option<Role>, name: Option<&'static str>) -> Facts<'static> {
        Facts {
            role,
            states: StateSet::default(),
            name,
            description: None,
            text: "",
            content: Content(UiaContent::NotApplicable),
        }
    }

    fn class(facts: &Facts<'_>) -> Presentation {
        classify(facts, ON).expect("classified")
    }

    /// `NVDAObjects/__init__.py` 912 to 913, and 927 to 929.
    #[test]
    fn an_invisible_object_is_unavailable_and_a_static_text_is_judged_by_its_text() {
        let mut button = facts(Some(Role::Button), Some("OK"));
        button.states.insert(State::Invisible);
        assert_eq!(class(&button), Presentation::Unavailable);
        let mut text = facts(Some(Role::StaticText), Some("Name"));
        text.text = " \t";
        assert_eq!(class(&text), Presentation::Layout);
        text.text = "Name";
        assert_eq!(class(&text), Presentation::Content);
    }

    /// 931 to 946, then 951 to 967.
    #[test]
    fn layout_roles_and_unnamed_containers_are_layout() {
        for role in [Role::Pane, Role::TitleBar, Role::Whitespace, Role::Border] {
            assert_eq!(
                class(&facts(Some(role), Some("named"))),
                Presentation::Layout
            );
        }
        assert_eq!(class(&facts(None, Some("named"))), Presentation::Layout);
        let unknown = facts(Some(Role::Unknown), Some("named"));
        assert_eq!(class(&unknown), Presentation::Layout);
        for role in [Role::Window, Role::PropertyPage, Role::Group] {
            assert_eq!(class(&facts(Some(role), Some(" "))), Presentation::Layout);
            assert_eq!(class(&facts(Some(role), None)), Presentation::Layout);
            assert_eq!(
                class(&facts(Some(role), Some("Options"))),
                Presentation::Content
            );
        }
        let mut described = facts(Some(Role::Group), None);
        described.description = Some("Choose one");
        assert_eq!(class(&described), Presentation::Content);
    }

    /// 969 to 979.
    #[test]
    fn tables_and_their_parts_follow_the_table_settings() {
        let off = Formatting {
            tables: false,
            ..ON
        };
        let no_coords = Formatting {
            cell_coords: false,
            ..ON
        };
        let table = facts(Some(Role::Table), None);
        assert_eq!(classify(&table, ON), Ok(Presentation::Content));
        assert_eq!(classify(&table, off), Ok(Presentation::Layout));
        assert_eq!(classify(&table, no_coords), Ok(Presentation::Content));
        for role in [Role::Row, Role::Column, Role::Cell] {
            let part = facts(Some(role), None);
            assert_eq!(classify(&part, ON), Ok(Presentation::Content));
            assert_eq!(classify(&part, off), Ok(Presentation::Layout));
            assert_eq!(classify(&part, no_coords), Ok(Presentation::Layout));
        }
    }

    /// `UIA/__init__.py` 2121 to 2128.
    #[test]
    fn an_element_is_content_only_as_both_a_content_and_a_control_element() {
        let mut button = facts(Some(Role::Button), Some("OK"));
        button.content = Content(UiaContent::Both(false));
        assert_eq!(class(&button), Presentation::Layout);
        button.content = Content(UiaContent::Both(true));
        assert_eq!(class(&button), Presentation::Content);
        let mut pane = facts(Some(Role::Pane), None);
        pane.content = Content(UiaContent::Both(true));
        assert_eq!(class(&pane), Presentation::Layout);
        button.content = Content(UiaContent::ReadFailed);
        assert_eq!(classify(&button, ON), Err(Unclassified));
    }

    /// A unit tree written from NVDA's walk: each node's children, and its
    /// presentation.
    struct Tree(&'static [(u32, &'static [u32], Presentation)]);

    impl Tree {
        fn node(&self, id: u32) -> &(u32, &'static [u32], Presentation) {
            let found = self.0.iter().find(|(node, ..)| *node == id);
            found.expect("a node of the tree")
        }

        fn parent(&self, id: u32) -> Option<u32> {
            let parent = self
                .0
                .iter()
                .find(|(_, children, _)| children.contains(&id));
            parent.map(|(node, ..)| *node)
        }

        fn related(&self, of: u32, relation: Relation) -> Option<u32> {
            let siblings = |id| {
                let parent = self.parent(id)?;
                let children = self.node(parent).1;
                let at = children.iter().position(|child| *child == id)?;
                Some((children, at))
            };
            match relation {
                Relation::Parent => self.parent(of),
                Relation::FirstChild => self.node(of).1.first().copied(),
                Relation::LastChild => self.node(of).1.last().copied(),
                Relation::NextSibling => {
                    let (children, at) = siblings(of)?;
                    children.get(at + 1).copied()
                }
                Relation::PreviousSibling => {
                    let (children, at) = siblings(of)?;
                    children.get(at.checked_sub(1)?).copied()
                }
                Relation::ControllerFor | Relation::FirstSelectedItem => {
                    panic!("a walk asks no {relation:?}")
                }
            }
        }

        /// Runs `walk` to its end: the object found, or `None` at an edge.
        fn run(&self, mut walk: Walk<u32>) -> Next<u32> {
            let mut next = walk.question();
            loop {
                match next {
                    Next::Ask { of, relation } => {
                        let found = self.related(of, relation);
                        next = walk.answer(found.map(|id| (id, self.node(id).2)));
                    }
                    end @ (Next::Found(_) | Next::Edge | Next::Cut) => return end,
                }
            }
        }
    }

    use Presentation::{Content as C, Layout as L, Unavailable as U};

    /// 1 holds 2 (content), 3 (layout, holding 4 unavailable holding 5,
    /// then 6 content), 7 (unavailable holding 8) and 9 (content); 10 is a
    /// layout parent of 1 beside 11, under the content root 12.
    const TREE: Tree = Tree(&[
        (12, &[10, 11], C),
        (10, &[1], L),
        (11, &[], C),
        (1, &[2, 3, 7, 9], C),
        (2, &[], C),
        (3, &[4, 6], L),
        (4, &[5], U),
        (5, &[], C),
        (6, &[], C),
        (7, &[8], U),
        (8, &[], C),
        (9, &[], C),
    ]);

    #[test]
    fn simple_next_enters_a_layout_sibling_and_skips_an_unavailable_one() {
        // 1009 to 1012: 3 is layout, its first content descendant is 6, as
        // 4 is unavailable and is not entered (1013 to 1014).
        assert_eq!(TREE.run(Walk::next(2, Way::Forward)), Next::Found(6));
        // 7 is unavailable: skipped without entering it, to 9.
        assert_eq!(TREE.run(Walk::next(3, Way::Forward)), Next::Found(9));
    }

    #[test]
    fn simple_next_climbs_out_of_a_layout_parent_and_stops_at_a_content_one() {
        // 1015 to 1018: 9 has no next; 1 is content, so the climb ends.
        assert_eq!(TREE.run(Walk::next(9, Way::Forward)), Next::Edge);
        // 6 has no next; its parent 3 is layout, whose next is 7, then 9.
        assert_eq!(TREE.run(Walk::next(6, Way::Forward)), Next::Found(9));
        // 1 has no next; its parent 10 is layout, whose next is 11.
        assert_eq!(TREE.run(Walk::next(1, Way::Forward)), Next::Found(11));
    }

    #[test]
    fn simple_previous_mirrors_it_by_last_children() {
        // 989 to 990: 7 is unavailable, 3 layout: its last content child 6.
        assert_eq!(TREE.run(Walk::next(9, Way::Back)), Next::Found(6));
        assert_eq!(TREE.run(Walk::next(6, Way::Back)), Next::Found(2));
        assert_eq!(TREE.run(Walk::next(2, Way::Back)), Next::Edge);
    }

    #[test]
    fn simple_first_and_last_child_enter_layout_and_pass_unavailable_children() {
        // 1026 to 1033: 10's first child 1 is content.
        assert_eq!(TREE.run(Walk::child(10, Way::Forward)), Next::Found(1));
        // 3's first child 4 is unavailable: its next sibling's, 6.
        assert_eq!(TREE.run(Walk::child(3, Way::Forward)), Next::Found(6));
        // 1035 to 1046: 1's last child is 9.
        assert_eq!(TREE.run(Walk::child(1, Way::Back)), Next::Found(9));
        assert_eq!(TREE.run(Walk::child(2, Way::Forward)), Next::Edge);
    }

    #[test]
    fn a_child_call_never_climbs_out_of_the_object_it_entered() {
        // 1013: the child call has `useParent=False`, so an empty layout
        // child of the layout 2 ends the walk, though 2's next is content.
        let tree = Tree(&[(1, &[2, 4], C), (2, &[3], L), (3, &[], L), (4, &[], C)]);
        assert_eq!(tree.run(Walk::child(2, Way::Forward)), Next::Edge);
    }

    #[test]
    fn a_failed_relation_is_no_object_and_the_walk_goes_on() {
        let mut walk = Walk::next(2, Way::Forward);
        assert_eq!(
            walk.question(),
            Next::Ask {
                of: 2,
                relation: Relation::NextSibling
            }
        );
        // The sibling's call failed: no next, so the walk climbs to 1.
        assert_eq!(
            walk.answer(None),
            Next::Ask {
                of: 2,
                relation: Relation::Parent
            }
        );
        assert_eq!(walk.answer(Some((1, C))), Next::Edge);
    }

    #[test]
    fn a_tree_that_loops_is_cut() {
        // Each layout object's first child is itself.
        let mut walk = Walk::child(0, Way::Forward);
        let mut next = walk.question();
        let mut asked = 0;
        while let Next::Ask { .. } = next {
            asked += 1;
            next = walk.answer(Some((0, L)));
        }
        assert_eq!(next, Next::Cut);
        assert_eq!(asked, MAX_VISITS + 1);
    }
}
