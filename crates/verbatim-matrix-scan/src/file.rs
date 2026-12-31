//! The real-API matrix's file, `crates/deterministic/verbatim-protocol/matrix.txt`:
//! a row per
//! batch step, ask, read, event and act, each with one cell per interface.
//!
//! [`parse`] turns the file into [`Row`]s once; `check`, built for the unit
//! test below, holds them to the five lists they mirror (`members`) and to
//! the phase files a planned cell names, run on the file itself; and the
//! matrix's scan ([`super`]) reads the parsed rows for the test modules
//! and the live quirks they name.
//!
//! The format, one row a block:
//!
//! - A heading line, at the start of a line: the row's kind (`step`, `ask`,
//!   `read`, `event` or `act`) and its name as the build names it.
//! - Lines indented by two spaces, one per column in [`COLUMNS`]'
//!   order, `<column>: <cell>`: all seven of a step or an ask, and of a read,
//!   an event or an act only those that apply, since most do not
//!   ([`RowKind::leaves_out_cells`]): at least one, and of a read those of
//!   each API the property table reads it by. A read is left out where that is all,
//!   each cell the module of the read's name ([`unwritten`]).
//! - Then any number of `live: <heading>` lines, also indented.
//!
//! A line starting with `#` is a comment; blank lines are ignored. The rows end
//! at the first `system` block, whose list [`super::system`] reads.

use verbatim_model::property::PROPERTIES;
use verbatim_reader_rules::api_reads::{self, MsaaRead};

use super::system::WORD;

/// The columns, in their order in each row.
pub const COLUMNS: [&str; 7] = [
    "uia",
    "uia-remote",
    "msaa",
    "messages",
    "ia2",
    "java",
    "office",
];

/// The column a `supported contract` cell may stand in.
pub const CONTRACT_COLUMN: &str = "uia-remote";

/// What a row names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowKind {
    /// A batch step, by its [`verbatim_protocol::peer::batch::OpKind`].
    Step,
    /// An ask of a pair beside the batch that calls into an application,
    /// by its name in `ASKS`.
    Ask,
    /// A property, by its id in the property table.
    Read,
    /// An event kind.
    Event,
    /// An act outside the batch, by its [`verbatim_model::act::Act`].
    Act,
}

impl RowKind {
    /// The word a row's heading starts with.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Ask => "ask",
            Self::Read => "read",
            Self::Event => "event",
            Self::Act => "act",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Step, Self::Ask, Self::Read, Self::Event, Self::Act]
            .into_iter()
            .find(|kind| kind.word() == word)
    }

    /// Whether its rows leave out the cells that are not applicable. A step's
    /// and an ask's write them with their reasons, so that one that a program
    /// could run is not passed over.
    const fn leaves_out_cells(self) -> bool {
        matches!(self, Self::Read | Self::Event | Self::Act)
    }

    /// The outcomes a supported cell's test module holds one test of each,
    /// but for a read that cannot miss or whose `gone` is its
    /// column's `step Read`'s ([`Row::outcomes`]).
    #[must_use]
    pub const fn outcomes(self) -> &'static [&'static str] {
        match self {
            Self::Read => &["value", "missing", "gone"],
            Self::Step | Self::Ask => &["value", "gone", "hang"],
            Self::Event => &["delivered", "order"],
            Self::Act => &["effect", "gone"],
        }
    }
}

/// One cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Tested by the matrix crate's module of this path, such as
    /// `uia::read_name`.
    Supported {
        /// The module's path in the matrix crate.
        module: String,
    },
    /// Tested by the remote-program contract suite.
    SupportedContract,
    /// To be filled in a phase.
    Planned {
        /// The phase, a file's stem in `docs/roadmap/`.
        phase: String,
        /// In the [`CONTRACT_COLUMN`], words of the open item of the phase
        /// that builds it; none in any other column.
        item: Option<String>,
    },
    /// Never filled: written with its reason, or left out
    /// ([`RowKind::leaves_out_cells`]).
    NotApplicable,
}

/// One row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it names.
    pub kind: RowKind,
    /// The name, as the build names it.
    pub name: String,
    /// Its heading's line, counted from 1; none for a read that the file leaves out
    /// ([`unwritten`]).
    pub line: Option<usize>,
    /// One cell per column, in [`COLUMNS`]' order.
    pub cells: [Status; 7],
    /// The headings of `books/dev/src/reference/uia-bugs.md` its `live:`
    /// lines name.
    pub live: Vec<String>,
}

impl Row {
    /// The outcomes the test module of its cell in column `column`, an
    /// index into [`COLUMNS`], holds one test of each: its kind's, but for
    /// a read and for the comparison of an edit control's selection, which takes
    /// what its batch's caret read: a control that has gone is that step's `gone`.
    /// A read that cannot miss through that column's API has no
    /// `missing` ([`api_reads::UiaRead::can_miss`],
    /// [`MsaaRead::can_miss`]), and one whose `gone` is
    /// its column's `step Read`'s has no `gone` ([`Row::gone_is_step_reads`]).
    #[must_use]
    pub fn outcomes(&self, column: usize) -> &'static [&'static str] {
        if self.kind == RowKind::Step
            && self.name == "CompareSelection"
            && COLUMNS.get(column) == Some(&"messages")
        {
            return &["value", "hang"];
        }
        if self.kind != RowKind::Read {
            return self.kind.outcomes();
        }
        match (self.can_miss(column), self.gone_is_step_reads(column)) {
            (true, false) => &["value", "missing", "gone"],
            (true, true) => &["value", "missing"],
            (false, false) => &["value", "gone"],
            (false, true) => &["value"],
        }
    }

    /// Whether a read row's `gone` outcome is the same as its column's
    /// `step Read`'s, whose `gone` test then covers it: through UI
    /// Automation every read of an element first fills its cache in one
    /// call, whatever property it names, and through MSAA a read that is a
    /// call to the object fails as every such call does
    /// ([`MsaaRead::calls_the_object`]). `IAccessible2` reads only an object
    /// that MSAA reached, so its `gone` is the `msaa` column's. How each failure
    /// becomes the step's outcome is `verbatim-reader-rules`'s unit
    /// test `a_read_of_any_one_property_of_a_node_gone_is_not_there`.
    #[must_use]
    pub fn gone_is_step_reads(&self, column: usize) -> bool {
        if self.kind != RowKind::Read {
            return false;
        }
        let Some(entry) = PROPERTIES
            .iter()
            .find(|entry| format!("{:?}", entry.id) == self.name)
        else {
            return false;
        };
        match COLUMNS.get(column) {
            Some(&"uia") => entry.apis.uia.is_some(),
            Some(&"msaa") => api_reads::msaa(entry.id).is_some_and(MsaaRead::calls_the_object),
            Some(&"ia2") => true,
            _ => false,
        }
    }

    /// Whether a read row's property can miss through column `column`'s
    /// API; true where the property table does not say otherwise.
    fn can_miss(&self, column: usize) -> bool {
        let Some(entry) = PROPERTIES
            .iter()
            .find(|entry| format!("{:?}", entry.id) == self.name)
        else {
            return true;
        };
        match COLUMNS.get(column) {
            Some(&("uia" | "uia-remote")) => {
                api_reads::uia(entry.id).is_none_or(api_reads::UiaRead::can_miss)
            }
            Some(&"msaa") => api_reads::msaa(entry.id).is_none_or(MsaaRead::can_miss),
            Some(&"ia2") => api_reads::ia2(entry.id).is_none(),
            _ => true,
        }
    }
}

/// The asks of a pair beside the batch that call into an application: an
/// outpost's `Follow`, which registers for its node's events. A `Ping` and
/// a `Barrier` make no call.
#[cfg(test)]
pub const ASKS: &[&str] = &["Follow"];

/// The five lists' members, in the order the file holds them: the steps,
/// the asks, the property table, the event kinds and the acts.
#[cfg(test)]
#[must_use]
pub fn members() -> Vec<(RowKind, String)> {
    use verbatim_model::act::Act;
    use verbatim_protocol::peer::batch::OpKind;
    use verbatim_protocol::peer::tell::EVENT_KINDS;

    let steps = OpKind::ALL
        .iter()
        .map(|kind| (RowKind::Step, format!("{kind:?}")));
    let asks = ASKS.iter().map(|ask| (RowKind::Ask, (*ask).to_owned()));
    let reads = PROPERTIES
        .iter()
        .map(|entry| (RowKind::Read, format!("{:?}", entry.id)));
    let events = EVENT_KINDS
        .iter()
        .map(|kind| (RowKind::Event, format!("{kind:?}")));
    let acts = Act::ALL
        .iter()
        .map(|act| (RowKind::Act, format!("{act:?}")));
    steps
        .chain(asks)
        .chain(reads)
        .chain(events)
        .chain(acts)
        .collect()
}

/// A row being read: its heading, and the lines of its block so far.
struct Block<'a> {
    heading: &'a str,
    line: usize,
    body: Vec<(usize, &'a str)>,
}

/// The file's rows, and a problem line for each line that does not parse,
/// `matrix.txt:<line>: <problem>`. A row with a problem is left out.
#[must_use]
pub fn parse(text: &str) -> (Vec<Row>, Vec<String>) {
    let mut problems = Vec::new();
    let mut blocks: Vec<Block<'_>> = Vec::new();
    let rows = text.lines().take_while(|line| !line.starts_with(WORD));
    for (number, line) in (1_usize..).zip(rows) {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(body) = line.strip_prefix("  ") {
            match blocks.last_mut() {
                Some(block) => block.body.push((number, body)),
                None => problems.push(format!(
                    "matrix.txt:{number}: an indented line before any row's heading"
                )),
            }
        } else {
            blocks.push(Block {
                heading: line,
                line: number,
                body: Vec::new(),
            });
        }
    }
    let rows = blocks
        .into_iter()
        .filter_map(|block| match parse_row(&block) {
            Ok(row) => Some(row),
            Err(mut found) => {
                problems.append(&mut found);
                None
            }
        })
        .collect();
    (rows, problems)
}

/// The rows of the reads that the file, whose rows are `written`, leaves out: each
/// API that the property table reads one by does, in the module of its name. A cell
/// planned for an API that the table does not read one by yet is stated by its row
/// alone, so nothing tells that such a row was deleted; nor does anything tell that a
/// deleted row held `live:` lines, which go with it.
#[must_use]
pub fn unwritten(written: &[Row]) -> Vec<Row> {
    let names = PROPERTIES.iter().map(|entry| format!("{:?}", entry.id));
    let left_out = names.filter(|name| {
        let mut reads = written.iter().filter(|row| row.kind == RowKind::Read);
        !reads.any(|row| row.name == *name)
    });
    let row = |name: String| Row {
        kind: RowKind::Read,
        line: None,
        cells: COLUMNS.map(|column| {
            if read_by(&name, column) {
                Status::Supported {
                    module: format!("{column}::read{}", super::snake(&name)),
                }
            } else {
                Status::NotApplicable
            }
        }),
        live: Vec::new(),
        name,
    };
    left_out.map(row).collect()
}

/// Whether the property table reads the property `name` by `column`'s API.
fn read_by(name: &str, column: &str) -> bool {
    let entry = PROPERTIES
        .iter()
        .find(|entry| format!("{:?}", entry.id) == name);
    entry.is_some_and(|entry| match column {
        "uia" => entry.apis.uia.is_some(),
        "msaa" => entry.apis.msaa,
        "ia2" => entry.apis.ia2,
        _ => false,
    })
}

fn parse_row(block: &Block<'_>) -> Result<Row, Vec<String>> {
    let at = block.line;
    let mut problems = Vec::new();
    let heading = block.heading.split_once(' ').and_then(|(word, name)| {
        let name_ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
        RowKind::parse(word)
            .filter(|_| name_ok)
            .map(|kind| (kind, name))
    });
    let Some((kind, name)) = heading else {
        return Err(vec![format!(
            "matrix.txt:{at}: a row's heading is `step`, `ask`, `read`, `event` or `act` and a name, not `{}`",
            block.heading
        )]);
    };
    let mut any = false;
    let mut lines = block.body.iter().peekable();
    let mut cells = Vec::with_capacity(COLUMNS.len());
    for column in COLUMNS {
        let written = |line: &str| {
            line.split_once(": ")
                .is_some_and(|(found, _)| found == column)
        };
        if kind.leaves_out_cells() && !lines.peek().is_some_and(|(_, line)| written(line)) {
            if kind == RowKind::Read && read_by(name, column) {
                problems.push(format!(
                    "matrix.txt:{at}: row `{} {name}` leaves out its `{column}` cell, an API the property table reads it by",
                    kind.word()
                ));
            }
            cells.push(Status::NotApplicable);
            continue;
        }
        any = true;
        let Some(&(number, line)) = lines.next() else {
            problems.push(format!(
                "matrix.txt:{at}: row `{} {name}` has no `{column}` cell",
                kind.word()
            ));
            break;
        };
        match line.split_once(": ") {
            Some((found, cell)) if found == column => match parse_cell(column, cell) {
                Ok(cell) => cells.push(cell),
                Err(problem) => problems.push(format!("matrix.txt:{number}: {problem}")),
            },
            _ => problems.push(format!(
                "matrix.txt:{number}: row `{} {name}` has `{line}` where its `{column}` cell goes",
                kind.word()
            )),
        }
    }
    if !any && problems.is_empty() {
        problems.push(format!(
            "matrix.txt:{at}: row `{} {name}` has no cell",
            kind.word()
        ));
    }
    let mut live = Vec::new();
    for &(number, line) in lines {
        match line.strip_prefix("live: ") {
            Some(heading) if !heading.trim().is_empty() => live.push(heading.to_owned()),
            _ => problems.push(format!(
                "matrix.txt:{number}: after its cells a row holds only `live: <heading>` lines, not `{line}`"
            )),
        }
    }
    let cells: [Status; 7] = match cells.try_into() {
        Ok(cells) if problems.is_empty() => cells,
        _ => return Err(problems),
    };
    Ok(Row {
        kind,
        name: name.to_owned(),
        line: Some(at),
        cells,
        live,
    })
}

fn parse_cell(column: &str, cell: &str) -> Result<Status, String> {
    if let Some(reason) = cell.strip_prefix("not applicable, ") {
        if reason.trim().is_empty() {
            return Err(format!("the `{column}` cell gives no reason"));
        }
        return Ok(Status::NotApplicable);
    }
    if let Some(phase) = cell.strip_prefix("planned ") {
        // A step no program runs yet needs the item that builds one, so that
        // the program is planned and not found missing in use.
        let (phase, item) = match phase.split_once(": ") {
            Some((phase, item)) => (phase, Some(item.trim())),
            None => (phase, None),
        };
        if (column == CONTRACT_COLUMN) != item.is_some_and(|item| !item.is_empty()) {
            return Err(format!(
                "a planned `{CONTRACT_COLUMN}` cell, and no other, names its item, `planned <phase>: <item>`, not `{cell}` in `{column}`"
            ));
        }
        if phase.is_empty() || !phase.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
            return Err(format!(
                "`{phase}` in the `{column}` cell is not a phase's name"
            ));
        }
        return Ok(Status::Planned {
            phase: phase.to_owned(),
            item: item.map(str::to_owned),
        });
    }
    if cell == "supported contract" {
        if column != CONTRACT_COLUMN {
            return Err(format!(
                "`supported contract` stands only in the `{CONTRACT_COLUMN}` column, not `{column}`"
            ));
        }
        return Ok(Status::SupportedContract);
    }
    if let Some(module) = cell.strip_prefix("supported ") {
        let path_ok = module.split("::").all(|part| {
            part.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        });
        if !path_ok {
            return Err(format!(
                "`{module}` in the `{column}` cell is not a module's path"
            ));
        }
        return Ok(Status::Supported {
            module: module.to_owned(),
        });
    }
    Err(format!(
        "the `{column}` cell `{cell}` is none of `supported <module>`, `supported contract`, `planned <phase>` and `not applicable, <reason>`"
    ))
}

/// Whether `rows` has the row of `member`.
#[cfg(test)]
fn has_row(rows: &[Row], (kind, name): (RowKind, &str)) -> bool {
    rows.iter().any(|row| row.kind == kind && row.name == name)
}

/// Every problem with the file `text`, one line each: a line that does not
/// parse, one of `members` but a read ([`unwritten`]) with no row, a row that is no member
/// or is there twice, rows out of the lists' order, and a planned cell
/// whose phase is not one of `phases`, the stems of the files in
/// `docs/roadmap/` with their text; an item that no open item of its phase
/// contains; and a step over a text whose `uia-remote` cell says that no
/// remote operation can do it, while its `uia` cell does not say the same
/// of UI Automation.
#[cfg(test)]
#[must_use]
pub fn check(text: &str, phases: &[(&str, &str)], members: &[(RowKind, String)]) -> Vec<String> {
    let (rows, mut problems) = parse(text);
    for (kind, name) in members {
        if *kind != RowKind::Read && !has_row(&rows, (*kind, name)) {
            problems.push(format!("matrix.txt: no row `{} {name}`", kind.word()));
        }
    }
    for (place, row) in rows.iter().enumerate() {
        let line = row.line.unwrap_or_default();
        let key = (row.kind, row.name.clone());
        if !members.contains(&key) {
            problems.push(format!(
                "matrix.txt:{}: `{} {}` is no member of its list",
                line,
                row.kind.word(),
                row.name
            ));
        }
        if rows
            .iter()
            .take(place)
            .any(|other| other.kind == row.kind && other.name == row.name)
        {
            problems.push(format!(
                "matrix.txt:{}: `{} {}` is a second row of one member",
                line,
                row.kind.word(),
                row.name
            ));
        }
        for (column, cell) in COLUMNS.iter().zip(&row.cells) {
            let Status::Planned { phase, item } = cell else {
                continue;
            };
            let Some((_, roadmap)) = phases.iter().find(|(stem, _)| stem == phase) else {
                problems.push(format!(
                    "matrix.txt:{}: `{} {}`'s `{column}` cell plans phase `{phase}`, which has no file in docs/roadmap/",
                    line,
                    row.kind.word(),
                    row.name
                ));
                continue;
            };
            let open = |item: &String| {
                roadmap
                    .lines()
                    .any(|line| line.trim_start().starts_with("- [ ] ") && line.contains(item))
            };
            if let Some(item) = item.as_ref().filter(|item| !open(item)) {
                problems.push(format!(
                    "matrix.txt:{}: `{} {}`'s `{column}` cell: no open item of docs/roadmap/{phase}.md contains `{item}`",
                    line,
                    row.kind.word(),
                    row.name
                ));
            }
        }
        if let [uia, Status::NotApplicable, ..] = &row.cells
            && !matches!(uia, Status::NotApplicable)
            && row.kind == RowKind::Step
            && verbatim_protocol::peer::batch::OpKind::ALL
                .iter()
                .any(|kind| kind.is_text() && format!("{kind:?}") == row.name)
        {
            problems.push(format!(
                "matrix.txt:{}: `step {}` is over a text and UI Automation does it, so a remote program can: its `{CONTRACT_COLUMN}` cell is `supported contract` or `planned <phase>: <item>`",
                line, row.name
            ));
        }
    }
    // Once every member that needs a row has one, and nothing else has, a row whose place
    // holds another member is out of order.
    if problems.is_empty()
        && let Some((row, _)) = rows
            .iter()
            .zip(
                members
                    .iter()
                    .filter(|(kind, name)| has_row(&rows, (*kind, name))),
            )
            .find(|(row, (kind, name))| row.kind != *kind || row.name != *name)
    {
        let line = row.line.unwrap_or_default();
        problems.push(format!(
            "matrix.txt:{}: `{} {}` is out of the lists' order: steps, reads, events and acts, each in its list's order",
            line,
            row.kind.word(),
            row.name
        ));
    }
    problems
}

#[cfg(test)]
mod tests;
