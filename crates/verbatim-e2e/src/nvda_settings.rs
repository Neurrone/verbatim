//! NVDA's settings file for a reference run: the suite's own, `nvda/nvda.ini`,
//! with the settings a scenario sets.

use std::io;

use verbatim_scenario::scenario::Saved;

/// What every run has.
pub(crate) const SETTINGS: &str = include_str!("../nvda/nvda.ini");

/// The file of a run with the settings `set` by its scenario, by NVDA's names
/// and values.
///
/// # Errors
///
/// NVDA has none like one of them, or its file cannot hold the value.
pub(crate) fn file(set: &[Saved]) -> io::Result<String> {
    let mut lines: Vec<String> = SETTINGS.lines().map(str::to_owned).collect();
    for one in set {
        let (name, value) = one.nvda().map_err(io::Error::other)?;
        if value.contains(['"', '\n']) {
            return Err(io::Error::other(format!(
                "NVDA's {name} cannot be written as {value:?}"
            )));
        }
        let mut sections: Vec<&str> = name.split('.').collect();
        let key = sections.pop().unwrap_or_default();
        put(&mut lines, &sections, key, &value);
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

/// Puts `key` at `value` in the section `sections` names, in place of a line it
/// has. A key of a section stands before the first section in it, as NVDA's
/// format has it (configobj, `nvda/source/config/__init__.py`).
fn put(lines: &mut Vec<String>, sections: &[&str], key: &str, value: &str) {
    let mut from = 0;
    for (depth, section) in (1..).zip(sections) {
        let (open, close) = ("[".repeat(depth), "]".repeat(depth));
        let heading = format!("{open}{section}{close}");
        // Where the section around it ends: at the next one as deep or less.
        let ends = |line: &String| {
            let deep = line.chars().take_while(|each| *each == '[').count();
            (1..depth).contains(&deep)
        };
        let end = lines.iter().skip(from).position(ends);
        let end = end.map_or(lines.len(), |end| from + end);
        let within = lines[from..end].iter().position(|line| *line == heading);
        from = if let Some(at) = within {
            from + at + 1
        } else {
            lines.insert(end, heading);
            end + 1
        };
    }
    let own = lines[from..]
        .iter()
        .take_while(|line| !line.starts_with('['));
    let has = |line: &String| {
        line.split('=')
            .next()
            .is_some_and(|name| name.trim() == key)
    };
    let line = format!("{key} = \"{value}\"");
    match own.into_iter().position(has) {
        Some(at) => lines[from + at] = line,
        None => lines.insert(from, line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting goes among the keys of its own section, in place of the one
    /// there, and a section the file lacks is added.
    #[test]
    fn a_setting_is_put_in_its_section() {
        assert_eq!(file(&[]).expect("a file"), SETTINGS.replace("\r\n", "\n"));
        let mut lines: Vec<String> = ["[a]", "x = 1", "[[in]]", "y = 2", "[b]", "z = 3"]
            .map(str::to_owned)
            .to_vec();
        for (sections, key, value) in [
            (&["a"][..], "new", "4"),
            (&["a", "in"], "y", "5"),
            (&["a", "other"], "w", "6"),
            (&["b", "in"], "y", "7"),
            (&["c"], "v", "8"),
        ] {
            put(&mut lines, sections, key, value);
        }
        assert_eq!(
            lines,
            [
                "[a]",
                "new = \"4\"",
                "x = 1",
                "[[in]]",
                "y = \"5\"",
                "[[other]]",
                "w = \"6\"",
                "[b]",
                "z = 3",
                "[[in]]",
                "y = \"7\"",
                "[c]",
                "v = \"8\"",
            ]
        );
    }
}
