//! What the Verbatim that loads the tests' files can act on.

use verbatim_extension_rules::Supported;

/// Everything the format documents.
pub fn all() -> Supported {
    Supported::whole_format()
}

/// A file with these values and no section, which a match may not have.
pub fn inline(file: &toml::Value) -> String {
    let lines = file.as_table().into_iter().flatten();
    let lines: Vec<String> = lines
        .map(|(key, value)| format!("{key:?} = {value}"))
        .collect();
    lines.join("\n")
}
