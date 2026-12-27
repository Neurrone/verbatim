//! The names of what is read: characters, roles, states, places in a list or a
//! table, and the theme's indications.

use i18n_embed::fluent::FluentLanguageLoader;
use unic_langid::LanguageIdentifier;

use crate::locale::loader;

/// The name a character is spoken by on its own, from the character table
/// of `language` (a BCP 47 tag; `None`, or a language with no table loaded,
/// uses the loaded languages, English last): "comma" for a comma, "space"
/// for a space. `None` when the character has no name, as letters and
/// digits have none, or when `character` is more than one code point. The
/// table is the `character-name-` messages of each locale's Fluent file,
/// keyed by code point, so another language's names are data, not code.
#[must_use]
pub fn character_name(
    loader: &FluentLanguageLoader,
    character: &str,
    language: Option<&str>,
) -> Option<String> {
    let code = single_code_point(character)?;
    lookup(loader, &format!("character-name-{code:04x}"), language)
}

/// `letter`, a capital, with the word that tells it is one: "cap A".
#[must_use]
pub fn capital_letter(loader: &FluentLanguageLoader, letter: &str) -> String {
    i18n_embed_fl::fl!(loader, "capital-letter", letter = letter)
}

/// The description a character is spoken by when it is asked for twice
/// ("Alfa" for a), from the character table of `language`; a capital
/// letter has its small letter's description, by the language's casing:
/// in Turkish and Azerbaijani the small letter of I is the dotless ı, and
/// of the dotted İ is i. `None` when the table has none for it.
#[must_use]
pub fn character_description(
    loader: &FluentLanguageLoader,
    character: &str,
    language: Option<&str>,
) -> Option<String> {
    let code = single_code_point(character)?;
    let capital = char::from_u32(code)?;
    let turkic = language.is_some_and(|tag| {
        let primary = tag.split(['-', '_']).next().unwrap_or("");
        primary.eq_ignore_ascii_case("tr") || primary.eq_ignore_ascii_case("az")
    });
    let small = match capital {
        'I' if turkic => '\u{131}',
        '\u{130}' if turkic => 'i',
        _ => {
            let mut lower = capital.to_lowercase();
            let first = lower.next()?;
            if lower.next().is_some() {
                return None;
            }
            first
        }
    };
    lookup(
        loader,
        &format!("character-description-{:04x}", u32::from(small)),
        language,
    )
}

/// The code point of a character that is one code point in its composed
/// form (`verbatim_text::composed`), so a letter written with a combining
/// accent is looked up as the precomposed letter.
fn single_code_point(character: &str) -> Option<u32> {
    let character = verbatim_text::composed(character);
    let mut chars = character.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(u32::from(first))
}

/// A table message by runtime id, in `language` when it parses, falling
/// back to the loaded languages; `None` when no loaded language has it.
fn lookup(loader: &FluentLanguageLoader, id: &str, language: Option<&str>) -> Option<String> {
    if let Some(language) = language.and_then(|tag| tag.parse::<LanguageIdentifier>().ok()) {
        let chosen = loader.select_languages(&[language]);
        if chosen.has(id) {
            return Some(chosen.get(id));
        }
    }
    loader.has(id).then(|| loader.get(id))
}

/// The localized spoken name of a role, used by the speech pipeline when it
/// renders utterance tokens.
#[must_use]
pub fn role_name(loader: &FluentLanguageLoader, role: verbatim_model::Role) -> String {
    use verbatim_model::Role;
    match role {
        Role::Window => i18n_embed_fl::fl!(loader, "role-window"),
        Role::Dialog => i18n_embed_fl::fl!(loader, "role-dialog"),
        Role::Pane => i18n_embed_fl::fl!(loader, "role-pane"),
        Role::PropertyPage => i18n_embed_fl::fl!(loader, "role-property-page"),
        Role::Group => i18n_embed_fl::fl!(loader, "role-group"),
        Role::MenuBar => i18n_embed_fl::fl!(loader, "role-menu-bar"),
        Role::Menu => i18n_embed_fl::fl!(loader, "role-menu"),
        Role::MenuItem => i18n_embed_fl::fl!(loader, "role-menu-item"),
        Role::Button => i18n_embed_fl::fl!(loader, "role-button"),
        Role::ToggleButton => i18n_embed_fl::fl!(loader, "role-toggle-button"),
        Role::CheckBox => i18n_embed_fl::fl!(loader, "role-check-box"),
        Role::RadioButton => i18n_embed_fl::fl!(loader, "role-radio-button"),
        Role::ComboBox => i18n_embed_fl::fl!(loader, "role-combo-box"),
        Role::List => i18n_embed_fl::fl!(loader, "role-list"),
        Role::ListItem => i18n_embed_fl::fl!(loader, "role-list-item"),
        Role::Slider => i18n_embed_fl::fl!(loader, "role-slider"),
        Role::SpinButton => i18n_embed_fl::fl!(loader, "role-spin-button"),
        Role::TabControl => i18n_embed_fl::fl!(loader, "role-tab-control"),
        Role::Tab => i18n_embed_fl::fl!(loader, "role-tab"),
        Role::StaticText => i18n_embed_fl::fl!(loader, "role-static-text"),
        Role::EditableText => i18n_embed_fl::fl!(loader, "role-editable-text"),
        Role::Link => i18n_embed_fl::fl!(loader, "role-link"),
        Role::ToolBar => i18n_embed_fl::fl!(loader, "role-tool-bar"),
        Role::StatusBar => i18n_embed_fl::fl!(loader, "role-status-bar"),
        Role::Tree => i18n_embed_fl::fl!(loader, "role-tree"),
        Role::TreeItem => i18n_embed_fl::fl!(loader, "role-tree-item"),
        Role::SplitButton => i18n_embed_fl::fl!(loader, "role-split-button"),
        Role::DropDownButton => i18n_embed_fl::fl!(loader, "role-drop-down-button"),
        Role::MenuButton => i18n_embed_fl::fl!(loader, "role-menu-button"),
        Role::Graphic => i18n_embed_fl::fl!(loader, "role-graphic"),
        Role::ProgressBar => i18n_embed_fl::fl!(loader, "role-progress-bar"),
        Role::ScrollBar => i18n_embed_fl::fl!(loader, "role-scroll-bar"),
        Role::Table => i18n_embed_fl::fl!(loader, "role-table"),
        Role::Row => i18n_embed_fl::fl!(loader, "role-row"),
        Role::Cell => i18n_embed_fl::fl!(loader, "role-cell"),
        Role::ColumnHeader => i18n_embed_fl::fl!(loader, "role-column-header"),
        Role::RowHeader => i18n_embed_fl::fl!(loader, "role-row-header"),
        Role::Header => i18n_embed_fl::fl!(loader, "role-header"),
        Role::HeaderItem => i18n_embed_fl::fl!(loader, "role-header-item"),
        Role::DataGrid => i18n_embed_fl::fl!(loader, "role-data-grid"),
        Role::DataItem => i18n_embed_fl::fl!(loader, "role-data-item"),
        Role::Calendar => i18n_embed_fl::fl!(loader, "role-calendar"),
        Role::ToolTip => i18n_embed_fl::fl!(loader, "role-tool-tip"),
        Role::TitleBar => i18n_embed_fl::fl!(loader, "role-title-bar"),
        Role::Separator => i18n_embed_fl::fl!(loader, "role-separator"),
        Role::Document => i18n_embed_fl::fl!(loader, "role-document"),
        Role::Application => i18n_embed_fl::fl!(loader, "role-application"),
        Role::Alert => i18n_embed_fl::fl!(loader, "role-alert"),
        Role::HotkeyField => i18n_embed_fl::fl!(loader, "role-hotkey-field"),
        Role::Thumb => i18n_embed_fl::fl!(loader, "role-thumb"),
        Role::Terminal => i18n_embed_fl::fl!(loader, "role-terminal"),
        Role::IpAddress => i18n_embed_fl::fl!(loader, "role-ip-address"),
        Role::Animation => i18n_embed_fl::fl!(loader, "role-animation"),
        Role::Clock => i18n_embed_fl::fl!(loader, "role-clock"),
        Role::DropList => i18n_embed_fl::fl!(loader, "role-drop-list"),
        Role::Dial => i18n_embed_fl::fl!(loader, "role-dial"),
        Role::Grip => i18n_embed_fl::fl!(loader, "role-grip"),
        Role::Indicator => i18n_embed_fl::fl!(loader, "role-indicator"),
        Role::Border => i18n_embed_fl::fl!(loader, "role-border"),
        Role::Whitespace => i18n_embed_fl::fl!(loader, "role-whitespace"),
        Role::Math => i18n_embed_fl::fl!(loader, "role-math"),
        Role::Chart => i18n_embed_fl::fl!(loader, "role-chart"),
        Role::Diagram => i18n_embed_fl::fl!(loader, "role-diagram"),
        Role::Column => i18n_embed_fl::fl!(loader, "role-column"),
        Role::Character => i18n_embed_fl::fl!(loader, "role-character"),
        Role::Sound => i18n_embed_fl::fl!(loader, "role-sound"),
        Role::TreeViewButton => i18n_embed_fl::fl!(loader, "role-tree-view-button"),
        Role::DropDownButtonGrid => i18n_embed_fl::fl!(loader, "role-drop-down-button-grid"),
        Role::HelpBalloon => i18n_embed_fl::fl!(loader, "role-help-balloon"),
        Role::Caret => i18n_embed_fl::fl!(loader, "role-caret"),
        Role::Cursor => i18n_embed_fl::fl!(loader, "role-cursor"),
        Role::BusyIndicator => i18n_embed_fl::fl!(loader, "role-busy-indicator"),
        Role::Heading => i18n_embed_fl::fl!(loader, "role-heading"),
        Role::Paragraph => i18n_embed_fl::fl!(loader, "role-paragraph"),
        Role::BlockQuote => i18n_embed_fl::fl!(loader, "role-block-quote"),
        Role::Section => i18n_embed_fl::fl!(loader, "role-section"),
        Role::Article => i18n_embed_fl::fl!(loader, "role-article"),
        Role::Region => i18n_embed_fl::fl!(loader, "role-region"),
        Role::Landmark => i18n_embed_fl::fl!(loader, "role-landmark"),
        Role::Figure => i18n_embed_fl::fl!(loader, "role-figure"),
        Role::Caption => i18n_embed_fl::fl!(loader, "role-caption"),
        Role::Footnote => i18n_embed_fl::fl!(loader, "role-footnote"),
        Role::Endnote => i18n_embed_fl::fl!(loader, "role-endnote"),
        Role::Note => i18n_embed_fl::fl!(loader, "role-note"),
        Role::Comment => i18n_embed_fl::fl!(loader, "role-comment"),
        Role::Suggestion => i18n_embed_fl::fl!(loader, "role-suggestion"),
        Role::Definition => i18n_embed_fl::fl!(loader, "role-definition"),
        Role::MarkedContent => i18n_embed_fl::fl!(loader, "role-marked-content"),
        Role::InsertedContent => i18n_embed_fl::fl!(loader, "role-inserted-content"),
        Role::DeletedContent => i18n_embed_fl::fl!(loader, "role-deleted-content"),
        Role::Page => i18n_embed_fl::fl!(loader, "role-page"),
        Role::Footer => i18n_embed_fl::fl!(loader, "role-footer"),
        Role::Form => i18n_embed_fl::fl!(loader, "role-form"),
        Role::Frame => i18n_embed_fl::fl!(loader, "role-frame"),
        Role::InternalFrame => i18n_embed_fl::fl!(loader, "role-internal-frame"),
        Role::TextFrame => i18n_embed_fl::fl!(loader, "role-text-frame"),
        Role::EmbeddedObject => i18n_embed_fl::fl!(loader, "role-embedded-object"),
        Role::Icon => i18n_embed_fl::fl!(loader, "role-icon"),
        Role::DesktopIcon => i18n_embed_fl::fl!(loader, "role-desktop-icon"),
        Role::ImageMap => i18n_embed_fl::fl!(loader, "role-image-map"),
        Role::Canvas => i18n_embed_fl::fl!(loader, "role-canvas"),
        Role::Shape => i18n_embed_fl::fl!(loader, "role-shape"),
        Role::ChartElement => i18n_embed_fl::fl!(loader, "role-chart-element"),
        Role::Video => i18n_embed_fl::fl!(loader, "role-video"),
        Role::Audio => i18n_embed_fl::fl!(loader, "role-audio"),
        Role::Switch => i18n_embed_fl::fl!(loader, "role-switch"),
        Role::Label => i18n_embed_fl::fl!(loader, "role-label"),
        Role::Box => i18n_embed_fl::fl!(loader, "role-box"),
        Role::Panel => i18n_embed_fl::fl!(loader, "role-panel"),
        Role::Filler => i18n_embed_fl::fl!(loader, "role-filler"),
        Role::Line => i18n_embed_fl::fl!(loader, "role-line"),
        Role::Ruler => i18n_embed_fl::fl!(loader, "role-ruler"),
        Role::Viewport => i18n_embed_fl::fl!(loader, "role-viewport"),
        Role::LayeredPane => i18n_embed_fl::fl!(loader, "role-layered-pane"),
        Role::RootPane => i18n_embed_fl::fl!(loader, "role-root-pane"),
        Role::ScrollPane => i18n_embed_fl::fl!(loader, "role-scroll-pane"),
        Role::SplitPane => i18n_embed_fl::fl!(loader, "role-split-pane"),
        Role::GlassPane => i18n_embed_fl::fl!(loader, "role-glass-pane"),
        Role::OptionPane => i18n_embed_fl::fl!(loader, "role-option-pane"),
        Role::DesktopPane => i18n_embed_fl::fl!(loader, "role-desktop-pane"),
        Role::DirectoryPane => i18n_embed_fl::fl!(loader, "role-directory-pane"),
        Role::InputWindow => i18n_embed_fl::fl!(loader, "role-input-window"),
        Role::EditBar => i18n_embed_fl::fl!(loader, "role-edit-bar"),
        Role::RichEdit => i18n_embed_fl::fl!(loader, "role-rich-edit"),
        Role::PasswordEdit => i18n_embed_fl::fl!(loader, "role-password-edit"),
        Role::DateEditor => i18n_embed_fl::fl!(loader, "role-date-editor"),
        Role::CheckMenuItem => i18n_embed_fl::fl!(loader, "role-check-menu-item"),
        Role::RadioMenuItem => i18n_embed_fl::fl!(loader, "role-radio-menu-item"),
        Role::TearOffMenu => i18n_embed_fl::fl!(loader, "role-tear-off-menu"),
        Role::ColorChooser => i18n_embed_fl::fl!(loader, "role-color-chooser"),
        Role::FileChooser => i18n_embed_fl::fl!(loader, "role-file-chooser"),
        Role::FontChooser => i18n_embed_fl::fl!(loader, "role-font-chooser"),
        Role::TableBody => i18n_embed_fl::fl!(loader, "role-table-body"),
        Role::TableFooter => i18n_embed_fl::fl!(loader, "role-table-footer"),
        Role::RedundantObject => i18n_embed_fl::fl!(loader, "role-redundant-object"),
        Role::Unknown => i18n_embed_fl::fl!(loader, "role-unknown"),
    }
}

/// The localized spoken name of a state, or `None` for states that are
/// not announced (focusable, selectable, checkable, and those read ahead of the
/// features that announce them).
#[must_use]
pub fn state_name(loader: &FluentLanguageLoader, state: verbatim_model::State) -> Option<String> {
    use verbatim_model::State;
    Some(match state {
        State::Focused => i18n_embed_fl::fl!(loader, "state-focused"),
        State::Offscreen => i18n_embed_fl::fl!(loader, "state-offscreen"),
        State::Selected => i18n_embed_fl::fl!(loader, "state-selected"),
        State::Checked => i18n_embed_fl::fl!(loader, "state-checked"),
        State::Mixed => i18n_embed_fl::fl!(loader, "state-mixed"),
        State::HalfPressed => i18n_embed_fl::fl!(loader, "state-half-pressed"),
        State::Disabled => i18n_embed_fl::fl!(loader, "state-disabled"),
        State::ReadOnly => i18n_embed_fl::fl!(loader, "state-read-only"),
        State::Multiline => i18n_embed_fl::fl!(loader, "state-multi-line"),
        State::Expanded => i18n_embed_fl::fl!(loader, "state-expanded"),
        State::Collapsed => i18n_embed_fl::fl!(loader, "state-collapsed"),
        State::Invisible => i18n_embed_fl::fl!(loader, "state-invisible"),
        State::Pressed => i18n_embed_fl::fl!(loader, "state-pressed"),
        State::HasPopup => i18n_embed_fl::fl!(loader, "state-has-popup"),
        State::Busy => i18n_embed_fl::fl!(loader, "state-busy"),
        State::Protected => i18n_embed_fl::fl!(loader, "state-protected"),
        State::Required => i18n_embed_fl::fl!(loader, "state-required"),
        State::InvalidEntry => i18n_embed_fl::fl!(loader, "state-invalid-entry"),
        State::Visited => i18n_embed_fl::fl!(loader, "state-visited"),
        State::Linked => i18n_embed_fl::fl!(loader, "state-linked"),
        State::Autocomplete => i18n_embed_fl::fl!(loader, "state-autocomplete"),
        State::Iconified => i18n_embed_fl::fl!(loader, "state-iconified"),
        State::Editable => i18n_embed_fl::fl!(loader, "state-editable"),
        State::Pinned => i18n_embed_fl::fl!(loader, "state-pinned"),
        State::On => i18n_embed_fl::fl!(loader, "state-on"),
        State::Focusable
        | State::Selectable
        | State::Checkable
        | State::MultiSelectable
        | State::HasComment
        | State::Dragging
        | State::Modal
        | State::Defunct => return None,
    })
}

/// The localized announcement for the notable absence of a state — "not
/// checked" for an unchecked check box — or `None` when the absence is not
/// announced.
#[must_use]
pub fn negated_state_name(
    loader: &FluentLanguageLoader,
    state: verbatim_model::State,
) -> Option<String> {
    use verbatim_model::State;
    Some(match state {
        State::Checked => i18n_embed_fl::fl!(loader, "state-not-checked"),
        State::Selected => i18n_embed_fl::fl!(loader, "state-not-selected"),
        State::Pressed => i18n_embed_fl::fl!(loader, "state-not-pressed"),
        State::On => i18n_embed_fl::fl!(loader, "state-not-on"),
        State::Focused
        | State::Focusable
        | State::Selectable
        | State::Mixed
        | State::Disabled
        | State::ReadOnly
        | State::Expanded
        | State::Collapsed
        | State::HasPopup
        | State::Offscreen
        | State::Busy
        | State::Protected
        | State::Required
        | State::InvalidEntry
        | State::Checkable
        | State::Multiline
        | State::Visited
        | State::Linked
        | State::Invisible
        | State::HalfPressed
        | State::MultiSelectable
        | State::HasComment
        | State::Dragging
        | State::Editable
        | State::Modal
        | State::Autocomplete
        | State::Iconified
        | State::Pinned
        | State::Defunct => return None,
    })
}

/// The localized "2 of 5" phrase for a position within a set.
///
/// Both numbers pass as pre-rendered strings, not Fluent numbers, so no
/// locale applies digit grouping to what is an ordinal position.
#[must_use]
pub fn position_in_set(loader: &FluentLanguageLoader, position: u32, set_size: u32) -> String {
    i18n_embed_fl::fl!(
        loader,
        "object-position-in-set",
        position = position.to_string(),
        set_size = set_size.to_string()
    )
}

/// The localized "level 3" phrase for a nesting level.
#[must_use]
pub fn level(loader: &FluentLanguageLoader, level: u32) -> String {
    i18n_embed_fl::fl!(loader, "object-level", level = level.to_string())
}

/// The localized "row 3" phrase for a table cell's one-based row.
#[must_use]
pub fn cell_row(loader: &FluentLanguageLoader, row: u32) -> String {
    i18n_embed_fl::fl!(loader, "object-row", row = row.to_string())
}

/// The localized "column 2" phrase for a table cell's one-based column.
#[must_use]
pub fn cell_column(loader: &FluentLanguageLoader, column: u32) -> String {
    i18n_embed_fl::fl!(loader, "object-column", column = column.to_string())
}

/// The localized name of the built-in default theme, which has no name of
/// its own in the theme model.
#[must_use]
pub fn theme_default_name() -> String {
    i18n_embed_fl::fl!(loader(), "theme-default-name")
}

/// The localized description of the built-in default theme.
#[must_use]
pub fn theme_default_description() -> String {
    i18n_embed_fl::fl!(loader(), "theme-default-description")
}

/// The localized name of an indication category, as the theme panel lists
/// it ("Text formatting").
#[must_use]
pub fn indication_category_name(category: verbatim_config::IndicationCategory) -> String {
    use verbatim_config::IndicationCategory;
    let loader = loader();
    match category {
        IndicationCategory::Roles => i18n_embed_fl::fl!(loader, "indication-category-roles"),
        IndicationCategory::States => i18n_embed_fl::fl!(loader, "indication-category-states"),
        IndicationCategory::Properties => {
            i18n_embed_fl::fl!(loader, "indication-category-properties")
        }
        IndicationCategory::TextFormatting => {
            i18n_embed_fl::fl!(loader, "indication-category-text-formatting")
        }
        IndicationCategory::Structure => {
            i18n_embed_fl::fl!(loader, "indication-category-structure")
        }
        IndicationCategory::Events => i18n_embed_fl::fl!(loader, "indication-category-events"),
    }
}

/// The localized name of an indication, as the theme panel lists it: a
/// role's or state's spoken name ("link", "not checked"), and the
/// indication's own name otherwise ("spelling error").
#[must_use]
pub fn indication_name(indication: verbatim_config::Indication) -> String {
    use verbatim_config::Indication;
    let loader = loader();
    match indication {
        Indication::Role(role) => role_name(loader, role),
        Indication::State(state) => state_name(loader, state).unwrap_or_else(|| indication.id()),
        Indication::NegatedState(state) => {
            negated_state_name(loader, state).unwrap_or_else(|| indication.id())
        }
        Indication::Description => i18n_embed_fl::fl!(loader, "indication-description"),
        Indication::Shortcut => i18n_embed_fl::fl!(loader, "indication-shortcut"),
        Indication::Position => i18n_embed_fl::fl!(loader, "indication-position"),
        Indication::Level => i18n_embed_fl::fl!(loader, "indication-level"),
        Indication::CellCoordinates => i18n_embed_fl::fl!(loader, "indication-cell-coordinates"),
        Indication::SpellingError => i18n_embed_fl::fl!(loader, "indication-spelling-error"),
        Indication::GrammarError => i18n_embed_fl::fl!(loader, "indication-grammar-error"),
        Indication::FontName => i18n_embed_fl::fl!(loader, "indication-font-name"),
        Indication::FontSize => i18n_embed_fl::fl!(loader, "indication-font-size"),
        Indication::Color => i18n_embed_fl::fl!(loader, "indication-color"),
        Indication::BackgroundColor => i18n_embed_fl::fl!(loader, "indication-background-color"),
        Indication::FontAttributes => i18n_embed_fl::fl!(loader, "indication-font-attributes"),
        Indication::Strikethrough => i18n_embed_fl::fl!(loader, "indication-strikethrough"),
        Indication::UnderlineStyle => i18n_embed_fl::fl!(loader, "indication-underline-style"),
        Indication::BulletStyle => i18n_embed_fl::fl!(loader, "indication-bullet-style"),
        Indication::Link => i18n_embed_fl::fl!(loader, "indication-link"),
        Indication::Capital => i18n_embed_fl::fl!(loader, "indication-capital"),
        Indication::Blank => i18n_embed_fl::fl!(loader, "indication-blank"),
        Indication::SkippedLines => i18n_embed_fl::fl!(loader, "indication-skipped-lines"),
        Indication::AppNotResponding => {
            i18n_embed_fl::fl!(loader, "indication-app-not-responding")
        }
        Indication::Start => i18n_embed_fl::fl!(loader, "indication-start"),
        Indication::Exit => i18n_embed_fl::fl!(loader, "indication-exit"),
        Indication::Error => i18n_embed_fl::fl!(loader, "indication-error"),
        Indication::BrowseMode => i18n_embed_fl::fl!(loader, "indication-browse-mode"),
        Indication::FocusMode => i18n_embed_fl::fl!(loader, "indication-focus-mode"),
        Indication::SuggestionsOpened => {
            i18n_embed_fl::fl!(loader, "indication-suggestions-opened")
        }
        Indication::SuggestionsClosed => {
            i18n_embed_fl::fl!(loader, "indication-suggestions-closed")
        }
        Indication::Progress => i18n_embed_fl::fl!(loader, "indication-progress"),
    }
}

/// The localized name of a way of reporting an indication ("speech and
/// sound").
#[must_use]
pub fn presentation_name(presentation: verbatim_config::Presentation) -> String {
    use verbatim_config::Presentation;
    let loader = loader();
    match presentation {
        Presentation::Off => i18n_embed_fl::fl!(loader, "presentation-off"),
        Presentation::Speech => i18n_embed_fl::fl!(loader, "presentation-speech"),
        Presentation::Sound => i18n_embed_fl::fl!(loader, "presentation-sound"),
        Presentation::SpeechAndSound => {
            i18n_embed_fl::fl!(loader, "presentation-speech-and-sound")
        }
    }
}
