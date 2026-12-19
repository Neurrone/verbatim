//! What a theme can present: each indication, its category, its id, and the
//! segment or earcon it stands for.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::presentation::{IndicationSetting, Presentation, SoundSource, Tone};
use verbatim_model::{Earcon, Message, Phrase, Role, SegmentContent, State, TextFormat};

/// The categories of the catalogue, in the order the theme panel lists
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IndicationCategory {
    /// Roles: "link", "button".
    Roles,
    /// States and their negations: "checked", "not checked".
    States,
    /// Properties: description, position, keyboard shortcut, level.
    Properties,
    /// Text formatting: spelling and grammar errors, font, color, capitals.
    TextFormatting,
    /// Structure: blank lines, skipped terminal lines.
    Structure,
    /// Events: start and exit, errors, modes, suggestions, progress, an
    /// application not responding.
    Events,
}

impl IndicationCategory {
    /// Every category, in display order.
    pub const ALL: [Self; 6] = [
        Self::Roles,
        Self::States,
        Self::Properties,
        Self::TextFormatting,
        Self::Structure,
        Self::Events,
    ];
}

/// The states that are indications, which a theme can sound, reword or
/// silence. The reducer never speaks focusable, selectable or checkable, so
/// they have none. Focused, offscreen and invisible are spoken only on a
/// query, and always then, so they deliberately have no entry either.
const SPOKEN_STATES: [State; 17] = [
    State::Selected,
    State::Checked,
    State::Mixed,
    State::Disabled,
    State::ReadOnly,
    State::Multiline,
    State::Expanded,
    State::Collapsed,
    State::Pressed,
    State::HalfPressed,
    State::HasPopup,
    State::Busy,
    State::Protected,
    State::Required,
    State::InvalidEntry,
    State::Visited,
    State::Linked,
];

/// The states whose absence is spoken: "not checked", "not selected", "not
/// pressed".
const NEGATED_STATES: [State; 3] = [State::Checked, State::Selected, State::Pressed];

/// One kind of thing Verbatim can report: an entry of the indication
/// catalogue. Each has a stable id ([`id`](Self::id)), which theme files
/// use, and a category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Indication {
    /// A role, such as "link"; id `role-link`.
    Role(Role),
    /// A state, such as "checked"; id `state-checked`.
    State(State),
    /// A state's absence, such as "not checked"; id `state-not-checked`.
    NegatedState(State),
    /// An object's description; id `description`.
    Description,
    /// An object's keyboard shortcut; id `shortcut`.
    Shortcut,
    /// An object's position in its set, "3 of 7"; id `position`.
    Position,
    /// An object's nesting level, "level 2"; id `level`.
    Level,
    /// A table cell's row and column, "row 3", "column 2"; id
    /// `cell-coordinates`.
    CellCoordinates,
    /// A spelling error in text, where it starts and ends; id
    /// `spelling-error`.
    SpellingError,
    /// A grammar error in text; id `grammar-error`.
    GrammarError,
    /// The font of text; id `font-name`.
    FontName,
    /// The size of text; id `font-size`.
    FontSize,
    /// The color of text; id `color`.
    Color,
    /// The background color of text; id `background-color`.
    BackgroundColor,
    /// Bold, italic, and underlined text, NVDA's font attributes; id
    /// `font-attributes`.
    FontAttributes,
    /// Text struck through, and how: "strikethrough", "double
    /// strikethrough"; id `strikethrough`.
    Strikethrough,
    /// The kind of underline: "double underline", "wave underline"; when
    /// it is on, underlining is reported with its kind in place of the
    /// font attributes' "underlined"; id `underline-style`.
    UnderlineStyle,
    /// The bullet of a list item, spoken at the start of its line; id
    /// `bullet-style`.
    BulletStyle,
    /// A link within text, where it starts and ends; id `link`.
    Link,
    /// A capital letter spoken on its own: speech raises its pitch, a sound
    /// plays a tone; id `capital`.
    Capital,
    /// Nothing to read, "blank"; id `blank`.
    Blank,
    /// Terminal output skipped as too much to read; id `skipped-lines`.
    SkippedLines,
    /// An application is not responding; id `app-not-responding`.
    AppNotResponding,
    /// Verbatim started; id `start`.
    Start,
    /// Verbatim is exiting; id `exit`.
    Exit,
    /// An error was logged; id `error`.
    Error,
    /// Browse mode turned on; id `browse-mode`.
    BrowseMode,
    /// Focus mode turned on; id `focus-mode`.
    FocusMode,
    /// Suggestions appeared; id `suggestions-opened`.
    SuggestionsOpened,
    /// Suggestions went away; id `suggestions-closed`.
    SuggestionsClosed,
    /// A progress bar moved, its tone's pitch rising with the percentage;
    /// id `progress`.
    Progress,
}

/// The fixed ids of the indications that carry no role or state, in
/// catalogue order (which is category order).
const FIXED: [(Indication, &str); 28] = [
    (Indication::Description, "description"),
    (Indication::Shortcut, "shortcut"),
    (Indication::Position, "position"),
    (Indication::Level, "level"),
    (Indication::CellCoordinates, "cell-coordinates"),
    (Indication::SpellingError, "spelling-error"),
    (Indication::GrammarError, "grammar-error"),
    (Indication::FontName, "font-name"),
    (Indication::FontSize, "font-size"),
    (Indication::Color, "color"),
    (Indication::BackgroundColor, "background-color"),
    (Indication::FontAttributes, "font-attributes"),
    (Indication::Strikethrough, "strikethrough"),
    (Indication::UnderlineStyle, "underline-style"),
    (Indication::BulletStyle, "bullet-style"),
    (Indication::Link, "link"),
    (Indication::Capital, "capital"),
    (Indication::Blank, "blank"),
    (Indication::SkippedLines, "skipped-lines"),
    (Indication::AppNotResponding, "app-not-responding"),
    (Indication::Start, "start"),
    (Indication::Exit, "exit"),
    (Indication::Error, "error"),
    (Indication::BrowseMode, "browse-mode"),
    (Indication::FocusMode, "focus-mode"),
    (Indication::SuggestionsOpened, "suggestions-opened"),
    (Indication::SuggestionsClosed, "suggestions-closed"),
    (Indication::Progress, "progress"),
];

impl Indication {
    /// The whole catalogue, in display order: by category, and within a
    /// category in the order the theme panel lists it.
    #[must_use]
    pub fn catalogue() -> Vec<Self> {
        let mut all = Vec::with_capacity(Role::ALL.len().saturating_add(40));
        all.extend(Role::ALL.iter().map(|role| Self::Role(*role)));
        for state in SPOKEN_STATES {
            all.push(Self::State(state));
            if NEGATED_STATES.contains(&state) {
                all.push(Self::NegatedState(state));
            }
        }
        all.extend(FIXED.iter().map(|(indication, _)| *indication));
        all
    }

    /// The category the indication is listed under.
    #[must_use]
    pub const fn category(self) -> IndicationCategory {
        match self {
            Self::Role(_) => IndicationCategory::Roles,
            Self::State(_) | Self::NegatedState(_) => IndicationCategory::States,
            Self::Description
            | Self::Shortcut
            | Self::Position
            | Self::Level
            | Self::CellCoordinates => IndicationCategory::Properties,
            Self::SpellingError
            | Self::GrammarError
            | Self::FontName
            | Self::FontSize
            | Self::Color
            | Self::BackgroundColor
            | Self::FontAttributes
            | Self::Strikethrough
            | Self::UnderlineStyle
            | Self::BulletStyle
            | Self::Link
            | Self::Capital => IndicationCategory::TextFormatting,
            Self::Blank | Self::SkippedLines => IndicationCategory::Structure,
            Self::AppNotResponding
            | Self::Start
            | Self::Exit
            | Self::Error
            | Self::BrowseMode
            | Self::FocusMode
            | Self::SuggestionsOpened
            | Self::SuggestionsClosed
            | Self::Progress => IndicationCategory::Events,
        }
    }

    /// The stable id theme files name the indication by: `role-` and
    /// `state-` followed by the role's or state's name in kebab case,
    /// `state-not-` for a negated state, and a fixed id otherwise (see each
    /// variant). Renaming a `Role` or `State` variant would change its id,
    /// so variants are never renamed.
    #[must_use]
    pub fn id(self) -> String {
        match self {
            Self::Role(role) => format!("role-{}", kebab(&format!("{role:?}"))),
            Self::State(state) => format!("state-{}", kebab(&format!("{state:?}"))),
            Self::NegatedState(state) => format!("state-not-{}", kebab(&format!("{state:?}"))),
            fixed @ (Self::Description
            | Self::Shortcut
            | Self::Position
            | Self::Level
            | Self::CellCoordinates
            | Self::SpellingError
            | Self::GrammarError
            | Self::FontName
            | Self::FontSize
            | Self::Color
            | Self::BackgroundColor
            | Self::FontAttributes
            | Self::Strikethrough
            | Self::UnderlineStyle
            | Self::BulletStyle
            | Self::Link
            | Self::Capital
            | Self::Blank
            | Self::SkippedLines
            | Self::AppNotResponding
            | Self::Start
            | Self::Exit
            | Self::Error
            | Self::BrowseMode
            | Self::FocusMode
            | Self::SuggestionsOpened
            | Self::SuggestionsClosed
            | Self::Progress) => FIXED
                .iter()
                .find(|(indication, _)| *indication == fixed)
                .map_or_else(String::new, |(_, id)| (*id).to_owned()),
        }
    }

    /// The indication with this id, or `None` for an id this version does
    /// not know (a theme made by a later version can name one).
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        if let Some(name) = id.strip_prefix("role-") {
            return Role::ALL
                .iter()
                .find(|role| kebab(&format!("{role:?}")) == name)
                .map(|role| Self::Role(*role));
        }
        if let Some(name) = id.strip_prefix("state-not-") {
            return State::ALL
                .iter()
                .find(|state| kebab(&format!("{state:?}")) == name)
                .map(|state| Self::NegatedState(*state));
        }
        if let Some(name) = id.strip_prefix("state-") {
            return State::ALL
                .iter()
                .find(|state| kebab(&format!("{state:?}")) == name)
                .map(|state| Self::State(*state));
        }
        FIXED
            .iter()
            .find(|(_, fixed)| *fixed == id)
            .map(|(indication, _)| *indication)
    }

    /// The indication an utterance span reports, or `None` for a span that
    /// is content rather than an indication (a label, a value, literal
    /// text, a character, a mark, and messages other than "blank"), which
    /// is always spoken.
    #[must_use]
    pub fn of_segment(content: &SegmentContent) -> Option<Self> {
        Some(match content {
            SegmentContent::Role(role) => Self::Role(*role),
            SegmentContent::State(state) => Self::State(*state),
            SegmentContent::NegatedState(state) => Self::NegatedState(*state),
            SegmentContent::Description(_) => Self::Description,
            SegmentContent::Shortcut(_) => Self::Shortcut,
            SegmentContent::Position { .. } => Self::Position,
            SegmentContent::Level(_) => Self::Level,
            SegmentContent::Row(_) | SegmentContent::Column(_) => Self::CellCoordinates,
            SegmentContent::SpelledCapital(_) => Self::Capital,
            SegmentContent::Message(Message::Blank) => Self::Blank,
            SegmentContent::Phrase(
                Phrase::SkippedLines(_)
                | Phrase::SkippedUncountedLines
                | Phrase::SkippedMoreThanLines(_)
                | Phrase::SkippedAboutLines(_),
            ) => Self::SkippedLines,
            SegmentContent::Format(format) => match format {
                TextFormat::SpellingError | TextFormat::NotSpellingError => Self::SpellingError,
                TextFormat::GrammarError | TextFormat::NotGrammarError => Self::GrammarError,
                TextFormat::FontName(_) => Self::FontName,
                TextFormat::FontSize(_) => Self::FontSize,
                TextFormat::Color(_) => Self::Color,
                TextFormat::BackgroundColor(_) | TextFormat::OnBackgroundColor(_) => {
                    Self::BackgroundColor
                }
                TextFormat::Bold
                | TextFormat::NotBold
                | TextFormat::Italic
                | TextFormat::NotItalic
                | TextFormat::Underline
                | TextFormat::NotUnderline => Self::FontAttributes,
                TextFormat::Strikethrough(_) => Self::Strikethrough,
                TextFormat::UnderlineStyle(_) => Self::UnderlineStyle,
                TextFormat::Bullet(_) => Self::BulletStyle,
                TextFormat::Link | TextFormat::NotLink => Self::Link,
            },
            SegmentContent::Text(_)
            | SegmentContent::Label(_)
            | SegmentContent::Value(_)
            | SegmentContent::Message(_)
            | SegmentContent::Character(_)
            | SegmentContent::CharacterDescription(_)
            | SegmentContent::Mark(_)
            | SegmentContent::Phrase(_) => return None,
        })
    }

    /// The Events indication of an earcon.
    #[must_use]
    pub const fn of_earcon(earcon: Earcon) -> Self {
        match earcon {
            Earcon::AppNotResponding => Self::AppNotResponding,
            Earcon::Start => Self::Start,
            Earcon::Exit => Self::Exit,
            Earcon::Error => Self::Error,
            Earcon::BrowseMode => Self::BrowseMode,
            Earcon::FocusMode => Self::FocusMode,
            Earcon::SuggestionsOpened => Self::SuggestionsOpened,
            Earcon::SuggestionsClosed => Self::SuggestionsClosed,
            Earcon::Progress(_) => Self::Progress,
        }
    }

    /// How the built-in default theme reports the indication: everything
    /// spoken as NVDA speaks it, and sounds where NVDA plays them by
    /// default (the mode switches, suggestions, errors, start and exit,
    /// and the spelling error sound alongside its words), plus Verbatim's
    /// own cues for an application not responding and skipped terminal
    /// lines, and tones for progress bars. Font name, size, color,
    /// background color, the font attributes, strikethrough, and the kind
    /// of underline are off, as NVDA's font and color reporting is by
    /// default; links are spoken, as NVDA reports them by default
    /// (`nvda/source/config/configSpec.py` 243 to 274, `documentFormatting`);
    /// bullets are off, since NVDA does not report UIA's bullet style
    /// (`nvda/source/NVDAObjects/UIA/__init__.py` 357 to 451,
    /// `_getFormatFieldAtRange`, which asks for no bullet style).
    /// A capital is raised in pitch.
    #[must_use]
    pub fn default_setting(self) -> IndicationSetting {
        let file = |name: &str| Some(SoundSource::File(name.to_owned()));
        let tone = |frequency_hz, duration_ms| {
            Some(SoundSource::Tone(Tone {
                frequency_hz,
                duration_ms,
            }))
        };
        let (report, sound) = match self {
            Self::SpellingError => (Presentation::SpeechAndSound, file("textError.wav")),
            Self::FontName
            | Self::FontSize
            | Self::Color
            | Self::BackgroundColor
            | Self::FontAttributes
            | Self::Strikethrough
            | Self::UnderlineStyle
            | Self::BulletStyle => (Presentation::Off, None),
            Self::Capital => (Presentation::Speech, tone(1_760, 40)),
            Self::SkippedLines => (Presentation::SpeechAndSound, tone(330, 80)),
            Self::AppNotResponding => (Presentation::Sound, tone(220, 150)),
            Self::Start => (Presentation::Sound, file("start.wav")),
            Self::Exit => (Presentation::Sound, file("exit.wav")),
            Self::Error => (Presentation::Sound, file("error.wav")),
            Self::BrowseMode => (Presentation::Sound, file("browseMode.wav")),
            Self::FocusMode => (Presentation::Sound, file("focusMode.wav")),
            Self::SuggestionsOpened => (Presentation::Sound, file("suggestionsOpened.wav")),
            Self::SuggestionsClosed => (Presentation::Sound, file("suggestionsClosed.wav")),
            Self::Progress => (Presentation::Sound, tone(PROGRESS_BASE_HZ, 40)),
            Self::Role(_)
            | Self::State(_)
            | Self::NegatedState(_)
            | Self::Description
            | Self::Shortcut
            | Self::Position
            | Self::Level
            | Self::CellCoordinates
            | Self::GrammarError
            | Self::Link
            | Self::Blank => (Presentation::Speech, None),
        };
        IndicationSetting {
            report,
            sound,
            ..IndicationSetting::default()
        }
    }
}

/// The frequency of the default theme's progress tone at 0 percent.
const PROGRESS_BASE_HZ: u32 = 220;

impl fmt::Display for Indication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id())
    }
}

impl Serialize for Indication {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.id())
    }
}

impl<'de> Deserialize<'de> for Indication {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Self::from_id(&id)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown indication `{id}`")))
    }
}

/// `MenuItem` as `menu-item`.
fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len().saturating_add(4));
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() {
            if index > 0 {
                out.push('-');
            }
            out.extend(character.to_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_model::{BulletStyle, LineStyle};

    #[test]
    fn every_catalogue_id_round_trips_and_is_unique() {
        let catalogue = Indication::catalogue();
        let mut ids: Vec<String> = catalogue.iter().map(|i| i.id()).collect();
        for (indication, id) in catalogue.iter().zip(&ids) {
            assert_eq!(Indication::from_id(id), Some(*indication), "{id}");
            assert!(
                id.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{id} is a bare TOML key"
            );
        }
        let count = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), count, "ids are unique");
    }

    #[test]
    fn ids_are_stable() {
        assert_eq!(Indication::Role(Role::MenuItem).id(), "role-menu-item");
        assert_eq!(Indication::State(State::HasPopup).id(), "state-has-popup");
        assert_eq!(
            Indication::NegatedState(State::Checked).id(),
            "state-not-checked"
        );
        assert_eq!(Indication::SpellingError.id(), "spelling-error");
        assert_eq!(Indication::BackgroundColor.id(), "background-color");
        assert_eq!(Indication::Strikethrough.id(), "strikethrough");
        assert_eq!(Indication::UnderlineStyle.id(), "underline-style");
        assert_eq!(Indication::BulletStyle.id(), "bullet-style");
        assert_eq!(Indication::Link.id(), "link");
        assert_eq!(Indication::from_id("link"), Some(Indication::Link));
        assert_eq!(Indication::from_id("state-unheard-of"), None);
    }

    #[test]
    fn the_catalogue_lists_categories_in_order() {
        let catalogue = Indication::catalogue();
        let categories: Vec<IndicationCategory> = catalogue
            .iter()
            .map(|indication| indication.category())
            .collect();
        let mut sorted = categories.clone();
        sorted.sort();
        assert_eq!(categories, sorted);
        for category in IndicationCategory::ALL {
            assert!(categories.contains(&category), "{category:?} has entries");
        }
        assert_eq!(
            catalogue.len(),
            Role::ALL.len() + SPOKEN_STATES.len() + NEGATED_STATES.len() + 28
        );
    }

    #[test]
    fn spans_and_earcons_find_their_indications() {
        assert_eq!(
            Indication::of_segment(&SegmentContent::Format(TextFormat::NotSpellingError)),
            Some(Indication::SpellingError)
        );
        assert_eq!(
            Indication::of_segment(&SegmentContent::Message(Message::Blank)),
            Some(Indication::Blank)
        );
        for (format, indication) in [
            (
                TextFormat::BackgroundColor("grey".to_owned()),
                Indication::BackgroundColor,
            ),
            (
                TextFormat::OnBackgroundColor("grey".to_owned()),
                Indication::BackgroundColor,
            ),
            (
                TextFormat::Strikethrough(LineStyle::None),
                Indication::Strikethrough,
            ),
            (
                TextFormat::UnderlineStyle(LineStyle::Wavy),
                Indication::UnderlineStyle,
            ),
            (
                TextFormat::Bullet(BulletStyle::FilledRound),
                Indication::BulletStyle,
            ),
            (TextFormat::Link, Indication::Link),
            (TextFormat::NotLink, Indication::Link),
        ] {
            assert_eq!(
                Indication::of_segment(&SegmentContent::Format(format)),
                Some(indication)
            );
        }
        assert_eq!(
            Indication::of_segment(&SegmentContent::Label("OK".to_owned())),
            None
        );
        assert_eq!(
            Indication::of_earcon(Earcon::Progress(50)),
            Indication::Progress
        );
    }

    /// Each span that reports an indication finds its own, a row and a
    /// column both the cell's coordinates, each skipped-lines phrase the
    /// one sound; content, and every other phrase or message, finds none.
    #[test]
    fn every_kind_of_span_finds_its_indication_or_none() {
        use verbatim_model::Phrase;
        let found = [
            (
                SegmentContent::Role(Role::Button),
                Indication::Role(Role::Button),
            ),
            (
                SegmentContent::State(State::Checked),
                Indication::State(State::Checked),
            ),
            (
                SegmentContent::NegatedState(State::Checked),
                Indication::NegatedState(State::Checked),
            ),
            (
                SegmentContent::Description("hint".to_owned()),
                Indication::Description,
            ),
            (
                SegmentContent::Shortcut("Alt+O".to_owned()),
                Indication::Shortcut,
            ),
            (
                SegmentContent::Position {
                    position: 2,
                    set_size: Some(5),
                },
                Indication::Position,
            ),
            (SegmentContent::Level(3), Indication::Level),
            (SegmentContent::Row(1), Indication::CellCoordinates),
            (SegmentContent::Column(4), Indication::CellCoordinates),
            (
                SegmentContent::SpelledCapital("A".to_owned()),
                Indication::Capital,
            ),
            (
                SegmentContent::Phrase(Phrase::SkippedLines(3)),
                Indication::SkippedLines,
            ),
            (
                SegmentContent::Phrase(Phrase::SkippedUncountedLines),
                Indication::SkippedLines,
            ),
            (
                SegmentContent::Phrase(Phrase::SkippedMoreThanLines(9001)),
                Indication::SkippedLines,
            ),
            (
                SegmentContent::Phrase(Phrase::SkippedAboutLines(40)),
                Indication::SkippedLines,
            ),
            (
                SegmentContent::Format(TextFormat::GrammarError),
                Indication::GrammarError,
            ),
            (
                SegmentContent::Format(TextFormat::FontName("Arial".to_owned())),
                Indication::FontName,
            ),
            (
                SegmentContent::Format(TextFormat::FontSize("12 pt".to_owned())),
                Indication::FontSize,
            ),
            (
                SegmentContent::Format(TextFormat::Color("red".to_owned())),
                Indication::Color,
            ),
            (
                SegmentContent::Format(TextFormat::NotItalic),
                Indication::FontAttributes,
            ),
        ];
        for (content, indication) in found {
            assert_eq!(
                Indication::of_segment(&content),
                Some(indication),
                "{content:?}"
            );
        }
        let content = [
            SegmentContent::Text("words".to_owned()),
            SegmentContent::Value("50".to_owned()),
            SegmentContent::Character("a".to_owned()),
            SegmentContent::CharacterDescription("alpha".to_owned()),
            SegmentContent::Phrase(Phrase::TableCounts {
                rows: 2,
                columns: 3,
            }),
        ];
        for content in content {
            assert_eq!(Indication::of_segment(&content), None, "{content:?}");
        }
    }

    /// Each earcon is reported as its own Events indication.
    #[test]
    fn each_earcon_is_its_events_indication() {
        let earcons = [
            Earcon::AppNotResponding,
            Earcon::Start,
            Earcon::Exit,
            Earcon::Error,
            Earcon::BrowseMode,
            Earcon::FocusMode,
            Earcon::SuggestionsOpened,
            Earcon::SuggestionsClosed,
        ];
        assert_eq!(
            earcons.map(Indication::of_earcon),
            [
                Indication::AppNotResponding,
                Indication::Start,
                Indication::Exit,
                Indication::Error,
                Indication::BrowseMode,
                Indication::FocusMode,
                Indication::SuggestionsOpened,
                Indication::SuggestionsClosed,
            ]
        );
    }

    /// An indication is written in a theme as its id, and an id this
    /// version does not know is refused naming it.
    #[test]
    fn an_indication_is_written_as_its_id() {
        let negated = Indication::NegatedState(State::Checked);
        assert_eq!(negated.to_string(), "state-not-checked");
        let json = serde_json::to_string(&[negated, Indication::SkippedLines]).unwrap();
        assert_eq!(json, r#"["state-not-checked","skipped-lines"]"#);
        assert_eq!(
            serde_json::from_str::<Vec<Indication>>(&json).unwrap(),
            [negated, Indication::SkippedLines]
        );
        let unknown = serde_json::from_str::<Indication>(r#""state-not-there""#).unwrap_err();
        assert_eq!(unknown.to_string(), "unknown indication `state-not-there`");
    }
}
