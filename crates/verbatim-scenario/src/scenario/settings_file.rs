//! The settings file a scenario's reader finds, as the field `settings-file` gives it.

/// The settings file the reader finds as it starts: a run's own, with the
/// scenario's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsFile {
    /// One Verbatim can write: the default.
    Own,
    /// One which nothing can write over while the run lasts, so that each
    /// save fails: `settings-file unwritable`.
    Unwritable,
}

impl SettingsFile {
    pub(super) fn parse(written: &str) -> Result<Self, String> {
        match written {
            "unwritable" => Ok(Self::Unwritable),
            _ => Err(format!("{written:?} is not unwritable")),
        }
    }
}
