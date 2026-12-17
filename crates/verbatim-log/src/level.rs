//! The levels of the log a user chooses among, after NVDA's
//! `LoggingLevel` (`nvda/source/config/configFlags.py` 412 to 442), each
//! with the lines it writes as a filter.

use serde::{Deserialize, Serialize};

use crate::{Category, LineKind};

/// How much is logged, each level adding to the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// Nothing.
    Disabled,
    /// Errors, defects, warnings, and starts, stops and launches.
    #[default]
    Info,
    /// What went wrong and Verbatim coped with.
    DebugWarning,
    /// Gestures, spoken text and the latency line.
    InputOutput,
    /// Routine detail: that of [`Category::General`], and of no other
    /// category until it is switched on ([`Level::filter`]).
    Debug,
}

/// The start of every target of Verbatim's own, which each level's filter
/// names.
const OWN: &str = "verbatim";
/// The start of the targets of [`LineKind::InputOutput`].
const IO: &str = "verbatim::io";

impl Level {
    /// Every level, from the least written to the most.
    pub const ALL: [Self; 5] = [
        Self::Disabled,
        Self::Info,
        Self::DebugWarning,
        Self::InputOutput,
        Self::Debug,
    ];

    /// Its name in `settings.toml`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Info => "info",
            Self::DebugWarning => "debug_warning",
            Self::InputOutput => "input_output",
            Self::Debug => "debug",
        }
    }

    /// The level `name` names.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }

    /// The lines it writes, as the text of a `RUST_LOG` filter
    /// (`tracing-subscriber`'s `EnvFilter`), third-party crates' at `warn`.
    /// A developer switches a category's detail on by adding its target at
    /// `trace` to a level's filter, such as
    /// `warn,verbatim=debug,verbatim::uia=trace`: the target alone writes
    /// that category's lines and no other.
    #[must_use]
    pub fn filter(self) -> String {
        let own = |kind: LineKind| format!("warn,{OWN}={}", directive(kind));
        match self {
            Self::Disabled => "off".to_owned(),
            Self::Info => own(LineKind::Info),
            Self::DebugWarning => format!("{},{IO}=off", own(LineKind::DebugWarning)),
            Self::InputOutput => own(LineKind::InputOutput),
            Self::Debug => format!(
                "{},{}={}",
                own(LineKind::InputOutput),
                Category::General.target(LineKind::Debug),
                directive(LineKind::Debug)
            ),
        }
    }
}

/// `filter`, the text of a `RUST_LOG` filter or empty, with every line the
/// end-to-end harness judges ([`LineKind::judged`]) written whatever it
/// says: a filter's longest target wins, and of two alike the later, so
/// each judged line's own target is named, last.
#[must_use]
pub fn with_judged(filter: &str) -> String {
    let judged = LineKind::ALL
        .into_iter()
        .filter(|kind| kind.judged())
        .flat_map(|kind| {
            Category::ALL
                .iter()
                .map(move |category| format!("{}={}", category.target(kind), directive(kind)))
        });
    let given = (!filter.is_empty()).then(|| filter.to_owned());
    given
        .into_iter()
        .chain(judged)
        .collect::<Vec<_>>()
        .join(",")
}

/// `kind`'s `tracing` level as a filter names it.
fn directive(kind: LineKind) -> String {
    kind.tracing_level().as_str().to_ascii_lowercase()
}

/// `settings.toml`'s `log_level` as it was given, parsed once: a name of no
/// level is kept, so that Core warns of it and a save keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum LevelSetting {
    /// A level's name.
    Known(Level),
    /// Text that names no level.
    Unknown(String),
}

impl Default for LevelSetting {
    fn default() -> Self {
        Self::Known(Level::default())
    }
}

impl From<String> for LevelSetting {
    fn from(text: String) -> Self {
        Level::named(&text).map_or(Self::Unknown(text), Self::Known)
    }
}

impl From<LevelSetting> for String {
    fn from(setting: LevelSetting) -> Self {
        match setting {
            LevelSetting::Known(level) => level.name().to_owned(),
            LevelSetting::Unknown(text) => text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Category, IO, Level, LevelSetting, LineKind, OWN};

    /// Each level's filter, and its name read back.
    #[test]
    fn each_level_has_its_filter_and_its_name() {
        let filters = Level::ALL.map(|level| (level.name(), level.filter()));
        assert_eq!(
            filters
                .iter()
                .map(|(name, filter)| (*name, filter.as_str()))
                .collect::<Vec<_>>(),
            [
                ("disabled", "off"),
                ("info", "warn,verbatim=info"),
                ("debug_warning", "warn,verbatim=debug,verbatim::io=off"),
                ("input_output", "warn,verbatim=debug"),
                ("debug", "warn,verbatim=debug,verbatim::general=trace"),
            ]
        );
        for level in Level::ALL {
            assert_eq!(Level::named(level.name()), Some(level));
        }
        assert_eq!(Level::named("debug warning"), None);
    }

    /// Every target starts as the filters name it, and the input and
    /// output's as theirs, no other line's.
    #[test]
    fn every_target_is_under_the_names_the_filters_use() {
        for category in Category::ALL {
            for kind in LineKind::ALL {
                let target = category.target(kind);
                assert!(target.starts_with(OWN), "{target}");
                assert_eq!(
                    target.starts_with(IO),
                    kind == LineKind::InputOutput,
                    "{target}"
                );
            }
        }
    }

    /// Text that names no level is kept as it was.
    #[test]
    fn an_unknown_level_keeps_its_text() {
        let unknown = LevelSetting::from("loud".to_owned());
        assert_eq!(unknown, LevelSetting::Unknown("loud".to_owned()));
        assert_eq!(String::from(unknown), "loud");
        assert_eq!(
            LevelSetting::from("input_output".to_owned()),
            LevelSetting::Known(Level::InputOutput)
        );
    }
}
