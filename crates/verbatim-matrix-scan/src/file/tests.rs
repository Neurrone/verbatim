use super::*;

/// A small file, which each test of the check breaks in one place.
const TEXT: &str = "\
step Read
  uia: supported uia::step_read
  uia-remote: not applicable, run by calls
  msaa: supported msaa::step_read
  messages: not applicable, no message walks
  ia2: planned later
  java: planned later
  office: not applicable, no object model walks

step Caret
  uia: supported uia::step_caret
  uia-remote: supported contract
  msaa: not applicable, no text interface
  messages: planned later
  ia2: planned later
  java: planned later
  office: planned later

step FindText
  uia: planned later
  uia-remote: planned later: An open item
  msaa: not applicable, no text interface
  messages: planned later
  ia2: planned later
  java: planned later
  office: planned later

read UiaProvider
  msaa: supported msaa::read_uia_provider
  live: A first bug
  live: A second bug

act MovePointer
  messages: planned later
";

/// The problems with `text`, a file of [`TEXT`]'s members and one phase.
fn problems_of(text: &str) -> Vec<String> {
    let phases = [("later", "- [ ] An open item.\n- [x] A done item.\n")];
    let members = [
        (RowKind::Step, "Read"),
        (RowKind::Step, "Caret"),
        (RowKind::Step, "FindText"),
        (RowKind::Read, "UiaProvider"),
        (RowKind::Act, "MovePointer"),
    ];
    let members = members.map(|(kind, name)| (kind, name.to_owned()));
    check(text, &phases, &members)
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

/// The repository's file, against the phases that the roadmap's index links to, each
/// a file that `cargo xtask docs` holds to be there.
#[test]
fn the_file_holds_each_member_of_the_lists_once_each_well_formed() {
    let index = include_str!("../../../../docs/roadmap.md");
    let folder = xtask::workspace_root().join("docs/roadmap");
    let links = index.split("](roadmap/").skip(1);
    let phases: std::collections::BTreeMap<&str, String> = links
        .filter_map(|rest| rest.split_once(".md"))
        .map(|(stem, _)| {
            let text = std::fs::read_to_string(folder.join(format!("{stem}.md")));
            (stem, text.unwrap())
        })
        .collect();
    let phases: Vec<_> = phases
        .iter()
        .map(|(&stem, text)| (stem, text.as_str()))
        .collect();
    let file = include_str!("../../../../crates/deterministic/verbatim-protocol/matrix.txt");
    assert_eq!(check(file, &phases, &members()), Vec::<String>::new());
}

#[test]
fn a_cell_that_is_no_kind_of_cell_fails_the_check() {
    let cell = "  uia: supported uia::step_read";
    let at = line_of(TEXT, cell);
    assert_eq!(
        problems_of(&with_line(TEXT, cell, "  uia: plan later")),
        [
            format!(
                "matrix.txt:{at}: the `uia` cell `plan later` is none of `supported <module>`, `supported contract`, `planned <phase>` and `not applicable, <reason>`"
            ),
            "matrix.txt: no row `step Read`".to_owned(),
        ]
    );
}

#[test]
fn a_cell_in_another_columns_place_fails_the_check() {
    let cell = "  uia-remote: supported contract";
    let at = line_of(TEXT, cell);
    assert_eq!(
        problems_of(&with_line(TEXT, cell, "  msaa: planned later")),
        [
            format!(
                "matrix.txt:{at}: row `step Caret` has `msaa: planned later` where its `uia-remote` cell goes"
            ),
            "matrix.txt: no row `step Caret`".to_owned(),
        ]
    );
}

#[test]
fn a_row_that_is_no_member_fails_the_check() {
    let at = line_of(TEXT, "act MovePointer");
    assert_eq!(
        problems_of(&with_line(TEXT, "act MovePointer", "act MovePointers")),
        [
            "matrix.txt: no row `act MovePointer`".to_owned(),
            format!("matrix.txt:{at}: `act MovePointers` is no member of its list"),
        ]
    );
}

#[test]
fn a_second_row_of_a_member_fails_the_check() {
    let row = "act MovePointer\n  messages: planned later\n";
    let at = TEXT.lines().count() + 2;
    assert_eq!(
        problems_of(&format!("{TEXT}\n{row}")),
        [format!(
            "matrix.txt:{at}: `act MovePointer` is a second row of one member"
        )]
    );
}

#[test]
fn a_phase_with_no_file_in_the_roadmap_fails_the_check() {
    let at = line_of(TEXT, "step Read");
    assert_eq!(
        problems_of(&with_line(
            TEXT,
            "  ia2: planned later",
            "  ia2: planned never"
        )),
        [format!(
            "matrix.txt:{at}: `step Read`'s `ia2` cell plans phase `never`, which has no file in docs/roadmap/"
        )]
    );
}

#[test]
fn rows_out_of_the_lists_order_fail_the_check() {
    let mut rows: Vec<&str> = TEXT.split("\n\n").collect();
    rows.swap(0, 1);
    assert_eq!(
        problems_of(&rows.join("\n\n")),
        [
            "matrix.txt:1: `step Caret` is out of the lists' order: steps, reads, events and acts, each in its list's order"
        ]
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
    let (rows, _) = parse(TEXT);
    let provider = rows.iter().find(|row| row.name == "UiaProvider").unwrap();
    assert_eq!(provider.live, ["A first bug", "A second bug"]);
    let at = line_of(TEXT, "  live: A second bug");
    assert_eq!(
        problems_of(&with_line(
            TEXT,
            "  live: A second bug",
            "  alive: A second bug"
        )),
        [format!(
            "matrix.txt:{at}: after its cells a row holds only `live: <heading>` lines, not `alive: A second bug`"
        ),]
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
    let row = |kind: RowKind, name: &str| {
        let name = name.to_owned();
        assert!(members().contains(&(kind, name.clone())), "{name}");
        Row {
            kind,
            name,
            line: Some(1),
            cells: [const { Status::NotApplicable }; 7],
            live: Vec::new(),
        }
    };
    let (uia, msaa) = (0, 2);
    let outcomes = |kind, name, column| row(kind, name).outcomes(column).to_vec();
    assert_eq!(outcomes(RowKind::Read, "RawWindow", uia), ["value"]);
    assert_eq!(
        outcomes(RowKind::Read, "RawWindow", msaa),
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

/// The problems when `step FindText`'s `uia-remote` cell is `cell`.
fn with_find_text_remote(cell: &str) -> Vec<String> {
    let was = "  uia-remote: planned later: An open item";
    problems_of(&with_line(TEXT, was, &format!("  uia-remote: {cell}")))
}

#[test]
fn a_planned_program_names_an_open_item_of_its_phase() {
    let line = line_of(TEXT, "step FindText");
    for item in ["No such item", "A done item"] {
        assert_eq!(
            with_find_text_remote(&format!("planned later: {item}")),
            [format!(
                "matrix.txt:{line}: `step FindText`'s `uia-remote` cell: no open item of docs/roadmap/later.md contains `{item}`"
            )]
        );
    }
    let unnamed = with_find_text_remote("planned later");
    let names = |problem: &String| problem.contains("names its item");
    assert!(unnamed.iter().any(names), "{unnamed:?}");
}

#[test]
fn a_text_step_of_ui_automations_is_never_said_impossible_for_a_program() {
    let line = line_of(TEXT, "step FindText");
    assert_eq!(
        with_find_text_remote("not applicable, run by calls"),
        [format!(
            "matrix.txt:{line}: `step FindText` is over a text and UI Automation does it, so a remote program can: its `uia-remote` cell is `supported contract` or `planned <phase>: <item>`"
        )]
    );
}
