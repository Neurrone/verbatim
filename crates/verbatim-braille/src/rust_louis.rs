//! Safe Rust translation through louis-rs's public API.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use ::louis::{Direction, TranslationMode, TranslationOptions, Translator};

use crate::{Error, Translation};

const MAX_INPUT: usize = 65_536;
const MAX_OUTPUT: usize = 1_048_576;

/// A pair of compiled louis-rs translators for output and completed input.
///
/// Tables compile once at construction. Translation does no file lookup,
/// DLL loading, global locking or environment-variable access in this adapter.
/// The engine remains subject to louis-rs's documented compatibility gaps.
pub struct RustLouis {
    forward: Translator,
    backward: Translator,
}

impl RustLouis {
    /// Compile the ordered tables using only the supplied search directories.
    /// Absolute table paths also need their include directories in `search_path`.
    ///
    /// # Errors
    /// Returns an error for an empty table list or unreadable or invalid tables.
    pub fn load(tables: &[PathBuf], search_path: &[PathBuf]) -> Result<Self, Error> {
        if tables.is_empty() {
            return Err(Error::Invalid("at least one braille table is required"));
        }
        let compile = |direction| {
            Translator::with_search_path(tables, direction, search_path.iter().cloned())
                .map_err(|error| Error::Tables(Box::new(error)))
        };
        Ok(Self {
            forward: compile(Direction::Forward)?,
            backward: compile(Direction::Backward)?,
        })
    }

    /// Compile a self-contained table without filesystem access or includes.
    ///
    /// # Errors
    /// Returns an error for invalid source or an `include` directive.
    pub fn from_table_source(source: &str) -> Result<Self, Error> {
        let compile = |direction| {
            Translator::from_table_source(source, direction)
                .map_err(|error| Error::Tables(Box::new(error)))
        };
        Ok(Self {
            forward: compile(Direction::Forward)?,
            backward: compile(Direction::Backward)?,
        })
    }

    /// Translate text and map its optional scalar-value caret into the cells.
    ///
    /// # Errors
    /// Rejects NUL, an invalid caret, excessive input/output, non-braille engine
    /// output, or position maps outside the input and output.
    pub fn translate(&self, text: &str, cursor: Option<usize>) -> Result<Translation, Error> {
        let count = text.chars().count();
        if text.contains('\0') || count > MAX_INPUT || cursor.is_some_and(|p| p > count) {
            return Err(Error::Invalid("invalid braille source text or caret"));
        }
        let options = cursor.map_or_else(TranslationOptions::default, |position| {
            TranslationOptions::default().with_cursor_position(position)
        });
        let translated = self.forward.translate_with_options(text, &options);
        // Check before allocating an additional copy of the translated cells.
        if translated.input_positions().len() > MAX_OUTPUT {
            return Err(Error::OutputLimit);
        }
        let cells = translated
            .output()
            .chars()
            .map(|ch| {
                u32::from(ch)
                    .checked_sub(0x2800)
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or(Error::Invalid(
                        "translator output is not eight-dot Unicode braille",
                    ))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Translation::new(
            cells,
            translated.input_positions().to_vec(),
            translated.output_positions().to_vec(),
            translated.cursor_position(),
        )
    }

    /// Back-translate a complete cell sequence, omitting undefined patterns.
    /// This does not decide when a user's unfinished word is safe to commit.
    ///
    /// # Errors
    /// Rejects input over 65536 cells or output over the configured limit.
    pub fn back_translate(&self, cells: &[u8]) -> Result<String, Error> {
        if cells.len() > MAX_INPUT {
            return Err(Error::Invalid("braille input exceeds 65536 cells"));
        }
        let braille: String = cells
            .iter()
            .filter_map(|&v| char::from_u32(0x2800 + u32::from(v)))
            .collect();
        let options = TranslationOptions::default()
            .with_modes([TranslationMode::NoUndefined].into_iter().collect());
        let translated = self.backward.translate_with_options(&braille, &options);
        if translated.input_positions().len() > MAX_OUTPUT {
            return Err(Error::OutputLimit);
        }
        Ok(translated.output().to_owned())
    }
}
