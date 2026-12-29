//! What a line says of a JSON parse that failed.

use serde_json::error::Category;

/// Why JSON did not parse, for a line: the error's class and its place,
/// without `serde_json`'s message, which can quote the text it read, such as
/// text the user is being spoken.
#[must_use]
pub fn json_error(error: &serde_json::Error) -> String {
    let class = match error.classify() {
        Category::Io => "a failed read",
        Category::Syntax => "malformed JSON",
        Category::Data => "JSON of another shape",
        Category::Eof => "JSON cut short",
    };
    format!(
        "{class} at line {}, column {}",
        error.line(),
        error.column()
    )
}

#[cfg(test)]
mod tests {
    use super::json_error;

    /// Each class and its place, and none of the text read.
    #[test]
    fn a_parse_error_says_its_class_and_place_and_quotes_nothing() {
        let said = |text: &str| json_error(&serde_json::from_str::<u32>(text).unwrap_err());
        assert_eq!(
            said("\"secret\""),
            "JSON of another shape at line 1, column 8"
        );
        assert_eq!(said("secret"), "malformed JSON at line 1, column 1");
        assert_eq!(said(""), "JSON cut short at line 1, column 0");
    }
}
