use super::*;
use verbatim_model::act::Act;
use verbatim_protocol::peer::batch::OpKind;
use verbatim_protocol::peer::tell::EVENT_KINDS;

const FILE: &str = include_str!("../../../../crates/verbatim-protocol/matrix.txt");

/// The phases the roadmap's index links to, each a file in
/// `docs/roadmap/`, as `cargo xtask docs` holds every link to resolve.
fn phases() -> Vec<String> {
    let index = include_str!("../../../../docs/roadmap.md");
    let mut phases: Vec<String> = index
        .split("](roadmap/")
        .skip(1)
        .filter_map(|rest| rest.split_once(".md").map(|(stem, _)| stem.to_owned()))
        .collect();
    phases.sort();
    phases.dedup();
    phases
}

fn check_with_phases(text: &str) -> Vec<String> {
    let phases = phases();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/roadmap");
    let phases: Vec<(String, String)> = phases
        .into_iter()
        .map(|stem| {
            let text = std::fs::read_to_string(folder.join(format!("{stem}.md"))).unwrap();
            (stem, text)
        })
        .collect();
    let phases: Vec<(&str, &str)> = phases
        .iter()
        .map(|(stem, text)| (stem.as_str(), text.as_str()))
        .collect();
    check(text, &phases)
}

/// The line, counted from 1, of the first line of `text` equal to `line`.
fn line_of(text: &str, line: &str) -> usize {
    text.lines().position(|found| found == line).unwrap() + 1
}

/// `text` with the first line equal to `from` made `to`.
fn with_line(text: &str, from: &str, to: &str) -> String {
    let at = line_of(text, from) - 1;
    let lines: Vec<&str> = text
        .lines()
        .enumerate()
        .map(|(place, line)| if place == at { to } else { line })
        .collect();
    lines.join("\n") + "\n"
}

/// `text` without the row whose heading is `heading`, and the blank line
/// after it.
fn without_row(text: &str, heading: &str) -> String {
    let start = text.find(&format!("\n{heading}\n")).unwrap() + 1;
    let end = text[start..]
        .find("\n\n")
        .map_or(text.len(), |end| start + end + 2);
    format!("{}{}", &text[..start], &text[end..])
}

#[test]
fn the_file_holds_each_member_of_the_four_lists_once_each_well_formed() {
    assert_eq!(check_with_phases(FILE), Vec::<String>::new());
    let (rows, problems) = parse(FILE);
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(
        rows.iter()
            .map(|row| (row.kind, row.name.clone()))
            .collect::<Vec<_>>(),
        members()
    );
    assert_eq!(
        members().len(),
        OpKind::ALL.len() + ASKS.len() + PROPERTIES.len() + EVENT_KINDS.len() + Act::ALL.len()
    );
}

#[test]
fn a_cell_that_is_no_kind_of_cell_fails_the_check() {
    let broken = with_line(
        FILE,
        "  uia: supported uia::step_read",
        "  uia: plan skeleton",
    );
    let at = line_of(FILE, "  uia: supported uia::step_read");
    assert_eq!(
        check_with_phases(&broken),
        vec![
            format!(
                "matrix.txt:{at}: the `uia` cell `plan skeleton` is none of `supported <module>`, `supported contract`, `planned <phase>` and `not applicable, <reason>`"
            ),
            "matrix.txt: no row `step Read`".to_owned(),
        ]
    );
}

#[test]
fn a_cell_in_another_columns_place_fails_the_check() {
    let broken = with_line(
        FILE,
        "  uia-remote: supported contract",
        "  msaa: planned skeleton",
    );
    let at = line_of(FILE, "  uia-remote: supported contract");
    assert_eq!(
        check_with_phases(&broken),
        vec![
            format!(
                "matrix.txt:{at}: row `step Caret` has `msaa: planned skeleton` where its `uia-remote` cell goes"
            ),
            "matrix.txt: no row `step Caret`".to_owned(),
        ]
    );
}

#[test]
fn a_missing_row_fails_the_check() {
    let broken = without_row(FILE, "act MovePointer");
    assert_eq!(
        check_with_phases(&broken),
        vec!["matrix.txt: no row `act MovePointer`".to_owned()]
    );
}

#[test]
fn a_row_that_is_no_member_fails_the_check() {
    let broken = with_line(FILE, "act MovePointer", "act MovePointers");
    let at = line_of(FILE, "act MovePointer");
    assert_eq!(
        check_with_phases(&broken),
        vec![
            "matrix.txt: no row `act MovePointer`".to_owned(),
            format!("matrix.txt:{at}: `act MovePointers` is no member of its list"),
        ]
    );
}

#[test]
fn a_phase_with_no_file_in_the_roadmap_fails_the_check() {
    let broken = with_line(FILE, "  ia2: planned browse", "  ia2: planned browsing");
    let at = line_of(FILE, "step Read");
    assert_eq!(
        check_with_phases(&broken),
        vec![format!(
            "matrix.txt:{at}: `step Read`'s `ia2` cell plans phase `browsing`, which has no file in docs/roadmap/"
        )]
    );
}

#[test]
fn rows_out_of_the_lists_order_fail_the_check() {
    let read = FILE.find("\nstep Read\n").unwrap() + 1;
    let test = FILE.find("\nstep Test\n").unwrap() + 1;
    let next = FILE.find("\nstep IsOneOf\n").unwrap() + 1;
    let swapped = format!(
        "{}{}{}{}",
        &FILE[..read],
        &FILE[test..next],
        &FILE[read..test],
        &FILE[next..]
    );
    let at = line_of(&swapped, "step Test");
    assert_eq!(
        check_with_phases(&swapped),
        vec![format!(
            "matrix.txt:{at}: `step Test` is out of the lists' order: steps, reads, events and acts, each in its list's order"
        )]
    );
}

#[test]
fn supported_contract_stands_only_in_the_remote_column() {
    assert_eq!(
        parse_cell("uia-remote", "supported contract"),
        Ok(Status::SupportedContract)
    );
    assert_eq!(
        parse_cell("msaa", "supported contract"),
        Err("`supported contract` stands only in the `uia-remote` column, not `msaa`".to_owned())
    );
    assert_eq!(
        parse_cell("uia", "supported uia::read_name"),
        Ok(Status::Supported {
            module: "uia::read_name".to_owned()
        })
    );
    assert_eq!(
        parse_cell("uia", "supported uia::ReadName"),
        Err("`uia::ReadName` in the `uia` cell is not a module's path".to_owned())
    );
    assert_eq!(
        parse_cell("office", "not applicable, "),
        Err("the `office` cell gives no reason".to_owned())
    );
}

/// A row left with no cell says nothing of its member, and a read that leaves
/// out an API the property table reads it by hides a cell to be tested.
#[test]
fn a_row_with_no_cell_or_without_an_api_of_its_property_fails_the_check() {
    for row in ["read Made", "event FocusChanged", "act CopyText"] {
        let (rows, problems) = parse(&format!("{row}\n"));
        assert_eq!(rows, []);
        assert_eq!(problems, [format!("matrix.txt:1: row `{row}` has no cell")]);
    }
    for (read, kept, left_out) in [
        ("Name", "msaa", "uia"),
        ("Name", "uia", "msaa"),
        ("Ia2Attributes", "java", "ia2"),
    ] {
        let (_, problems) = parse(&format!("read {read}\n  {kept}: planned browse\n"));
        assert_eq!(
            problems,
            [format!(
                "matrix.txt:1: row `read {read}` leaves out its `{left_out}` cell, an API the property table reads it by"
            )]
        );
    }
}

/// A read, an event and an act leave out what is not applicable, in the
/// columns' order still; a step and an ask leave out nothing.
#[test]
fn only_a_read_an_event_and_an_act_leave_out_cells() {
    let (rows, problems) =
        parse("read Name\n  uia: planned browse\n  msaa: planned browse\n  ia2: planned browse\n");
    assert_eq!(problems, Vec::<String>::new());
    let planned = Status::Planned {
        phase: "browse".to_owned(),
        item: None,
    };
    let na = Status::NotApplicable;
    assert_eq!(
        rows[0].cells,
        [
            planned.clone(),
            na.clone(),
            planned.clone(),
            na.clone(),
            planned,
            na.clone(),
            na
        ]
    );
    let (_, problems) = parse("act CopyText\n  ia2: planned browse\n  uia: planned browse\n");
    assert_eq!(
        problems,
        [
            "matrix.txt:3: after its cells a row holds only `live: <heading>` lines, not `uia: planned browse`"
        ]
    );
    for kind in ["step Read", "ask Follow"] {
        let (rows, problems) = parse(&format!("{kind}\n  uia: planned browse\n"));
        assert_eq!(rows, Vec::<Row>::new());
        assert_eq!(
            problems,
            [format!(
                "matrix.txt:1: row `{kind}` has no `uia-remote` cell"
            )]
        );
    }
}

#[test]
fn a_rows_live_lines_follow_its_cells() {
    let (rows, _) = parse(FILE);
    let provider = rows
        .iter()
        .find(|row| row.kind == RowKind::Read && row.name == "UiaProvider")
        .unwrap();
    assert_eq!(
        provider.live,
        vec![
            "UiaHasServerSideProvider says no for a new conhost window while another process has an event handler".to_owned(),
            "A new connection fails while another process's remote operation is queued".to_owned(),
        ]
    );
    let broken = FILE.replace(
        "  live: A new connection fails while another process's remote operation is queued\n\nread ListShortcut",
        "  alive: A new connection\n\nread ListShortcut",
    );
    assert_ne!(broken, FILE);
    let at = line_of(&broken, "  alive: A new connection");
    assert_eq!(
        check_with_phases(&broken),
        vec![
            format!(
                "matrix.txt:{at}: after its cells a row holds only `live: <heading>` lines, not `alive: A new connection`"
            ),
            "matrix.txt: no row `read UiaProvider`".to_owned(),
        ]
    );
}

/// A read of its window's facts from Windows cannot miss, so its cells
/// need no `missing`; a read through a call, and MSAA's provider probe, can.
/// A read whose failure on a node gone is its column's `step Read`'s needs
/// no `gone`: every read through UI Automation, and an MSAA call to the
/// object, but not an MSAA read of the window. A step's outcomes are its
/// kind's in every column.
#[test]
fn a_reads_outcomes_leave_out_what_cannot_miss_and_what_step_read_covers() {
    let (rows, problems) = parse(FILE);
    assert_eq!(problems, Vec::<String>::new());
    let row = |kind: RowKind, name: &str| {
        rows.iter()
            .find(|row| row.kind == kind && row.name == name)
            .unwrap()
            .clone()
    };
    let (uia, msaa) = (0, 2);
    let outcomes = |kind, name, column| row(kind, name).outcomes(column).to_vec();
    assert_eq!(outcomes(RowKind::Read, "WindowClass", uia), ["value"]);
    assert_eq!(
        outcomes(RowKind::Read, "WindowClass", msaa),
        ["value", "gone"]
    );
    assert_eq!(
        outcomes(RowKind::Read, "UiaProvider", msaa),
        ["value", "missing", "gone"]
    );
    assert_eq!(outcomes(RowKind::Read, "Name", msaa), ["value", "missing"]);
    assert_eq!(outcomes(RowKind::Read, "Name", uia), ["value", "missing"]);
    assert_eq!(
        outcomes(RowKind::Step, "Read", msaa),
        ["value", "gone", "hang"]
    );
}

/// The `uia-remote` cell of `step FindText` made `cell`, and the problems.
fn with_find_text_remote(cell: &str) -> Vec<String> {
    let (before, row) = FILE.split_once("step FindText\n").unwrap();
    let (uia, rest) = row.split_once("\n  uia-remote: ").unwrap();
    let (_, rest) = rest.split_once('\n').unwrap();
    check_with_phases(&format!(
        "{before}step FindText\n{uia}\n  uia-remote: {cell}\n{rest}"
    ))
}

#[test]
fn a_planned_program_names_an_open_item_of_its_phase() {
    let line = line_of(FILE, "step FindText");
    // No such item, and one that is done.
    for (phase, item) in [
        ("terminals", "No such item"),
        ("skeleton", "The matrix's file, its build check"),
    ] {
        assert_eq!(
            with_find_text_remote(&format!("planned {phase}: {item}")),
            [format!(
                "matrix.txt:{line}: `step FindText`'s `uia-remote` cell: no open item of docs/roadmap/{phase}.md contains `{item}`"
            )]
        );
    }
    let unnamed = with_find_text_remote("planned terminals");
    assert!(
        unnamed
            .iter()
            .any(|problem| problem.contains("names its item")),
        "{unnamed:?}"
    );
}

#[test]
fn a_text_step_of_ui_automations_is_never_said_impossible_for_a_program() {
    let line = line_of(FILE, "step FindText");
    assert_eq!(
        with_find_text_remote("not applicable, run by calls"),
        [format!(
            "matrix.txt:{line}: `step FindText` is over a text and UI Automation does it, so a remote program can: its `uia-remote` cell is `supported contract` or `planned <phase>: <item>`"
        )]
    );
}
