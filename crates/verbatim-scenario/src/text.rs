//! Text in the scenario and speech files: as it is to the line's end, or a
//! JSON string in double quotes where that could not be read back.

/// `text` as a line holds it.
#[must_use]
pub fn write(text: &str) -> String {
    let plain = !text.is_empty()
        && text.trim() == text
        && !text.starts_with('"')
        && !text.contains(char::is_control);
    if plain { text.to_owned() } else { quote(text) }
}

/// `text` as a JSON string.
#[must_use]
pub fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The text a line holds as `written`.
///
/// # Errors
///
/// Returns an error when it is empty, or starts as a JSON string and is not
/// one.
pub fn read(written: &str) -> Result<String, String> {
    if written.is_empty() {
        return Err("no text: empty text is written \"\"".to_owned());
    }
    if written.starts_with('"') {
        return serde_json::from_str(written)
            .map_err(|error| format!("{written} is not a JSON string: {error}"));
    }
    Ok(written.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_quoted_only_where_it_could_not_be_read_back() {
        for (text, written) in [
            ("blank", "blank"),
            ("# 1", "# 1"),
            ("", "\"\""),
            (" a", "\" a\""),
            ("\"a\"", r#""\"a\"""#),
            ("a\nb", r#""a\nb""#),
        ] {
            assert_eq!(write(text), written);
            assert_eq!(read(written).as_deref(), Ok(text));
        }
        assert!(read("").is_err());
        assert!(read("\"a").is_err());
    }
}
