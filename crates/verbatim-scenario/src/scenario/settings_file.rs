//! The settings file a scenario's reader finds, as the field `settings-file` gives it.

use std::path::Path;

use verbatim_config::Loaded;

use crate::text;

/// The settings file the reader finds as it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsFile {
    /// A run's own, with the scenario's settings: the default.
    Own,
    /// The same, which nothing can write over while the run lasts, so that each
    /// save fails: `settings-file unwritable`.
    Unwritable,
    /// This text, which fails to load: `settings-file text="<text>"`.
    Broken(String),
}

impl SettingsFile {
    pub(super) fn parse(written: &str) -> Result<Self, String> {
        if written == "unwritable" {
            return Ok(Self::Unwritable);
        }
        let Some(quoted) = written
            .strip_prefix("text=")
            .filter(|text| text.starts_with('"'))
        else {
            return Err(format!(
                "{written:?} is not unwritable or text= with a JSON string"
            ));
        };
        let text = text::read(quoted)?;
        match Loaded::of(Path::new(""), Ok(text.clone().into_bytes())) {
            Loaded::Unreadable(_) => Ok(Self::Broken(text)),
            Loaded::File(_) | Loaded::Missing => Err(format!(
                "{quoted} loads: what a file that loads holds is given by the field setting"
            )),
        }
    }
}
