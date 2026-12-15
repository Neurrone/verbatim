//! The text a phase writes: words in tokens, wrapped, and Markdown drawn.

use std::fmt::Write as _;

/// The text the ways stream: three sentences, each shorter than a row of
/// 120 cells, together three rows, with words long enough to be split
/// between tokens and characters of two and three bytes.
pub const PLAIN: &str = "Streaming begins: each token arrives as it is written, and words split between tokens. \
Some are long, like incomprehensibilities, and some are not ASCII: naïve, café, crème brûlée. \
The last sentence ends with a dash — an ellipsis… and a check mark ✓";

/// The text the Markdown way streams: a heading, a list with bold and code
/// spans, a table whose first column widens as its rows come, and a
/// paragraph of two rows whose bold span closes on its second.
pub const MARKDOWN: &str = "## Plan\n\
- Read the **terminal model** first, then the **oracle**.\n\
- Run `cargo xtask ci` and fix what fails.\n\
| File | Lines |\n\
| --- | --- |\n\
| terminal_rows.rs | 812 |\n\
| align.rs | 95 |\n\
Each line is restyled once its markup closes, so rows drawn earlier change as the text streams, \
and **a bold span that starts on one row closes on the next one**, which rewraps the paragraph.";

/// The lines of earlier output each phase starts with, below a cleared
/// screen: enough to fill the screen but four rows, so that the streamed
/// text scrolls it.
pub(super) fn prelude(height: usize) -> Vec<String> {
    (1..=height.saturating_sub(4))
        .map(|line| format!("earlier output {line:02}: step {line} of the build finished"))
        .collect()
}

/// How a token's end is chosen: a linear congruential generator from a
/// fixed seed, so every run streams the same tokens.
pub(super) fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

/// The ends of the tokens `text` is streamed in, as byte offsets, the last
/// the text's end: 2 to 12 bytes each. With `inside` a token may end inside
/// a character's encoding, and does at least inside "é" and twice inside
/// "✓"; without it each end moves on to the next character's start.
pub fn token_ends(text: &str, inside: bool) -> Vec<usize> {
    let mut state = 20_261_024;
    let mut ends = Vec::new();
    let mut at = 0;
    while at < text.len() {
        at = (at + 2 + usize::try_from(next(&mut state) % 11).unwrap_or(0)).min(text.len());
        ends.push(at);
    }
    if inside {
        for character in ["é", "✓"] {
            let start = text.find(character).unwrap_or(0);
            ends.push(start + 1);
            if character.len() == 3 {
                ends.push(start + 2);
            }
        }
    } else {
        for end in &mut ends {
            while !text.is_char_boundary(*end) {
                *end += 1;
            }
        }
    }
    ends.sort_unstable();
    ends.dedup();
    ends
}

/// The rows a program wrapping `chars` at `width` draws them in: as many
/// words as fit on each row, a word longer than a row split, the spaces
/// where a row ends left out. Ranges into `chars`.
pub fn wrap(chars: &[char], width: usize) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        if chars.len() - start <= width {
            rows.push(start..chars.len());
            break;
        }
        let limit = start + width;
        let end = (start + 1..=limit).rev().find(|&at| chars[at] == ' ');
        let (mut row_end, mut next_start) = match end {
            Some(space) => (space, space + 1),
            None => (limit, limit),
        };
        while row_end > start && chars[row_end - 1] == ' ' {
            row_end -= 1;
        }
        while next_start < chars.len() && chars[next_start] == ' ' {
            next_start += 1;
        }
        rows.push(start..row_end);
        start = next_start;
    }
    rows
}

/// `text` wrapped at `width`, as the rows' text.
pub(super) fn wrapped(text: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    wrap(&chars, width)
        .into_iter()
        .map(|row| chars[row].iter().collect())
        .collect()
}

/// How many characters two texts start with alike.
pub(super) fn common(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(left, right)| left == right)
        .count()
}

/// A style the Markdown renderer gives a stretch of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Plain,
    Bold,
    Code,
}

/// The rows `text`, as much of [`MARKDOWN`] as has streamed, renders to at
/// `width`, each with its colours, as a renderer draws them: a heading is
/// bold once its line is complete, a list item's "- " a bullet, a bold or
/// code span styled once it closes, its markers left out, and a table's
/// cells padded to its widest so far, its rule drawn in box lines.
pub(super) fn markdown(text: &str, width: usize) -> Vec<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let complete = |index: usize| index + 1 < lines.len();
    let mut rendered: Vec<Vec<(char, Style)>> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.starts_with('|') {
            let end = (index..lines.len())
                .find(|&at| !lines[at].starts_with('|'))
                .unwrap_or(lines.len());
            rendered.extend(table(&lines[index..end]));
            index = end;
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ").filter(|_| complete(index)) {
            rendered.push(heading.chars().map(|c| (c, Style::Bold)).collect());
        } else if let Some(item) = line.strip_prefix("- ") {
            let mut row = vec![('•', Style::Plain), (' ', Style::Plain)];
            row.extend(inline(item));
            rendered.push(row);
        } else if !line.is_empty() || complete(index) {
            rendered.push(inline(line));
        }
        index += 1;
    }
    let mut rows = Vec::new();
    for line in rendered {
        let chars: Vec<char> = line.iter().map(|(c, _)| *c).collect();
        if chars.is_empty() {
            rows.push(String::new());
        }
        for range in wrap(&chars, width) {
            rows.push(styled(&line[range]));
        }
    }
    rows
}

/// A line's text with its closed bold and code spans styled and their
/// markers left out; an unclosed span's marker stays as written.
fn inline(text: &str) -> Vec<(char, Style)> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let bold = rest.find("**");
        let code = rest.find('`');
        let (at, marker, style) = match (bold, code) {
            (Some(b), Some(c)) if c < b => (c, "`", Style::Code),
            (Some(b), _) => (b, "**", Style::Bold),
            (None, Some(c)) => (c, "`", Style::Code),
            (None, None) => (rest.len(), "", Style::Plain),
        };
        out.extend(rest[..at].chars().map(|c| (c, Style::Plain)));
        rest = &rest[at..];
        if marker.is_empty() {
            break;
        }
        let inner = &rest[marker.len()..];
        if let Some(close) = inner.find(marker) {
            out.extend(inner[..close].chars().map(|c| (c, style)));
            rest = &inner[close + marker.len()..];
        } else {
            out.extend(rest.chars().map(|c| (c, Style::Plain)));
            break;
        }
    }
    out
}

/// A table's rows: each cell padded to its column's widest cell so far,
/// columns two spaces apart, and a rule row drawn in box lines.
fn table(lines: &[&str]) -> Vec<Vec<(char, Style)>> {
    let cells: Vec<Vec<String>> = lines
        .iter()
        .map(|line| {
            let inner = line.trim_start_matches('|');
            let inner = inner.strip_suffix('|').unwrap_or(inner);
            inner
                .split('|')
                .map(|cell| cell.trim().to_owned())
                .collect()
        })
        .collect();
    let rule = |row: &[String]| {
        !row.is_empty()
            && row
                .iter()
                .all(|cell| !cell.is_empty() && cell.chars().all(|c| c == '-'))
    };
    let mut widths: Vec<usize> = Vec::new();
    for row in cells.iter().filter(|row| !rule(row)) {
        for (column, cell) in row.iter().enumerate() {
            let cells = cell.chars().count();
            match widths.get_mut(column) {
                Some(width) => *width = (*width).max(cells),
                None => widths.push(cells),
            }
        }
    }
    cells
        .iter()
        .map(|row| {
            let mut text = String::new();
            for (column, cell) in row.iter().enumerate() {
                let width = widths.get(column).copied().unwrap_or(0);
                if column > 0 {
                    text.push_str("  ");
                }
                if rule(row) {
                    text.push_str(&"─".repeat(width));
                } else {
                    let _ = write!(text, "{cell:width$}");
                }
            }
            text.trim_end().chars().map(|c| (c, Style::Plain)).collect()
        })
        .collect()
}

/// A row's characters with the colours of their styles.
fn styled(row: &[(char, Style)]) -> String {
    let mut out = String::new();
    let mut current = Style::Plain;
    for &(c, style) in row {
        if style != current {
            out.push_str(match (current, style) {
                (Style::Bold, _) => "\x1b[22m",
                (Style::Code, _) => "\x1b[39m",
                (Style::Plain, _) => "",
            });
            out.push_str(match style {
                Style::Bold => "\x1b[1m",
                Style::Code => "\x1b[36m",
                Style::Plain => "",
            });
            current = style;
        }
        out.push(c);
    }
    out.push_str(match current {
        Style::Bold => "\x1b[22m",
        Style::Code => "\x1b[39m",
        Style::Plain => "",
    });
    out
}

/// How many cells a row drawn with colours fills.
pub(super) fn cells(row: &str) -> usize {
    let mut count = 0;
    let mut escape = false;
    for c in row.chars() {
        match c {
            '\x1b' => escape = true,
            'm' if escape => escape = false,
            _ if escape => {}
            _ => count += 1,
        }
    }
    count
}

/// A cursor position, counted from 1.
pub(super) fn to(row: usize, column: usize) -> String {
    format!("\x1b[{row};{column}H")
}
