//! The lines a person asked for, parsed once from text.

use std::fmt;
use std::str::FromStr;

use crate::level::directive;
use crate::{Category, Level, LineKind, READ};

/// A level, and at [`Level::Debug`] the categories whose routine detail is
/// switched on beside [`Category::General`]'s: `info`, `debug` or
/// `debug,uia,speech`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    /// A level's own lines.
    Level(Level),
    /// [`Level::Debug`]'s lines and the routine detail of at least one
    /// category more.
    DebugOf {
        /// The first category.
        first: Category,
        /// The others.
        rest: Vec<Category>,
    },
}

/// Why a text is no [`Selection`]. Its `Display` says what would be one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoSelection {
    /// Its start names no level.
    Level(String),
    /// What names no category.
    Category(String),
    /// Categories after a level other than `debug`.
    CategoriesAt(Level),
}

impl fmt::Display for NoSelection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Level(text) => {
                let levels = Level::ALL.map(Level::name).join(", ");
                write!(formatter, "{text:?} is no level; the levels are {levels}")
            }
            Self::Category(text) => {
                let words: Vec<_> = Category::ALL.iter().map(|one| one.word()).collect();
                let words = words.join(", ");
                write!(
                    formatter,
                    "{text:?} is no category; the categories are {words}"
                )
            }
            Self::CategoriesAt(level) => write!(
                formatter,
                "{} takes no category; only {} does",
                level.name(),
                Level::Debug.name()
            ),
        }
    }
}

impl std::error::Error for NoSelection {}

impl FromStr for Selection {
    type Err = NoSelection;

    fn from_str(text: &str) -> Result<Self, NoSelection> {
        let mut parts = text.split(',');
        let name = parts.next().unwrap_or_default();
        let level = Level::named(name).ok_or_else(|| NoSelection::Level(name.to_owned()))?;
        let mut categories = parts.map(|word| {
            Category::named(word).ok_or_else(|| NoSelection::Category(word.to_owned()))
        });
        match (level, categories.next()) {
            (_, None) => Ok(Self::Level(level)),
            (Level::Debug, Some(first)) => Ok(Self::DebugOf {
                first: first?,
                rest: categories.collect::<Result<_, _>>()?,
            }),
            (_, Some(_)) => Err(NoSelection::CategoriesAt(level)),
        }
    }
}

impl Selection {
    /// The lines it writes, as the text of a `RUST_LOG` filter.
    #[must_use]
    pub fn filter(&self) -> String {
        match self {
            Self::Level(level) => level.filter(),
            Self::DebugOf { first, rest } => {
                let mut filter = Level::Debug.filter();
                for category in std::iter::once(first).chain(rest) {
                    add(&mut filter, *category, LineKind::Debug);
                }
                filter
            }
        }
    }

    /// [`Self::filter`] with every line the end-to-end harness judges
    /// written too: each line it judges ([`LineKind::judged`]), and those its
    /// checks read a fact from ([`READ`]), which only a selection below their
    /// kind lacks. A filter's longest target wins, so each line's own is
    /// named.
    #[must_use]
    pub fn filter_with_judged(&self) -> String {
        let mut filter = self.filter();
        for kind in LineKind::ALL.into_iter().filter(|kind| kind.judged()) {
            for category in Category::ALL {
                add(&mut filter, *category, kind);
            }
        }
        // `disabled` alone writes nothing of `info`'s; at any other level the
        // line's target would lower what its category writes.
        if *self == Self::Level(Level::Disabled) {
            let (category, kind) = READ;
            add(&mut filter, category, kind);
        }
        filter
    }
}

/// Adds the lines of `kind` in `category` to `filter`.
fn add(filter: &mut String, category: Category, kind: LineKind) {
    filter.push(',');
    filter.push_str(category.target(kind));
    filter.push('=');
    filter.push_str(&directive(kind));
}

#[cfg(test)]
mod tests {
    use super::{Category, Level, NoSelection, Selection};

    /// Each level alone, and `debug` with categories, with its filter.
    #[test]
    fn a_level_and_debugs_categories_are_read() {
        for level in Level::ALL {
            let read: Selection = level.name().parse().unwrap();
            assert_eq!(read, Selection::Level(level));
            assert_eq!(read.filter(), level.filter());
        }
        let read: Selection = "debug,uia,speech".parse().unwrap();
        let expected = Selection::DebugOf {
            first: Category::Uia,
            rest: vec![Category::Speech],
        };
        assert_eq!(read, expected);
        assert_eq!(
            read.filter(),
            "warn,verbatim=debug,verbatim::general=trace,verbatim::uia=trace,\
             verbatim::speech=trace"
        );
    }

    /// Anything else is refused, saying what would be taken.
    #[test]
    fn any_other_text_is_refused_by_what_it_would_take() {
        let level = |text: &str| NoSelection::Level(text.to_owned());
        let category = |text: &str| NoSelection::Category(text.to_owned());
        for (text, why) in [
            ("", level("")),
            ("loud", level("loud")),
            ("verbatim=debug", level("verbatim=debug")),
            (",uia", level("")),
            ("debug,", category("")),
            ("debug,uai", category("uai")),
            ("debug,uia,", category("")),
            ("debug,uia,spech", category("spech")),
            ("info,uia", NoSelection::CategoriesAt(Level::Info)),
        ] {
            assert_eq!(text.parse::<Selection>(), Err(why), "{text:?}");
        }
        let said = level("loud").to_string();
        let levels = Level::ALL.map(Level::name).join(", ");
        assert!(
            said.starts_with("\"loud\" is no level") && said.ends_with(&levels),
            "{said}"
        );
        assert_eq!(
            NoSelection::CategoriesAt(Level::Info).to_string(),
            "info takes no category; only debug does"
        );
        let said = category("uai").to_string();
        for category in Category::ALL {
            assert!(said.contains(category.word()), "{said}");
        }
    }
}
