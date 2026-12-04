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

/// The words of `line`, separated by white space outside double quotes: a
/// word is plain, a JSON string, or a name, `=` and either.
///
/// # Errors
///
/// Returns an error when a quote is not closed.
pub fn words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in line.chars() {
        if c.is_whitespace() && !quoted {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        if c == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = quoted && c == '\\' && !escaped;
        word.push(c);
    }
    if quoted {
        return Err(format!("a quote is not closed: {line}"));
    }
    if !word.is_empty() {
        words.push(word);
    }
    Ok(words)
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

    #[test]
    fn a_quoted_word_holds_white_space_and_escaped_quotes() {
        assert_eq!(
            words(r#"notepad  text="a \" b" x"#),
            Ok(vec![
                "notepad".to_owned(),
                r#"text="a \" b""#.to_owned(),
                "x".to_owned()
            ])
        );
        assert!(words("a \"b").is_err());
    }
}
