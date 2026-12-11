# verbatim-i18n

Fluent localization (decision D10). English resources compile into the
binary as the permanent fallback; other locales load at startup from a
`locale` folder next to the executable.

Public API:

- `loader()` — the process-wide `FluentLanguageLoader`; `new_loader()`
  builds an isolated one for tests.
- `load_locale_dir(files, dir, requested)` — reads the locale folder
  through `files`, a `FilesApi`, and negotiates and loads its languages
  over the embedded fallback.
- `t!` — a statically known message, `t!("tray-list-gone", name = name)`,
  expanding to `fl!` over `loader()`, so a message-id typo or a wrong
  argument fails the build. `fl!` reads the `i18n.toml` of the crate it is
  compiled in, so `verbatim-gui` and `verbatim-app`, which use `t!`, each
  have one naming this crate's `i18n` folder and the `verbatim` domain.
- `messages` — the strings made with some logic: `clipboard_copied`,
  `toggle_key_state(key, on)` for a `LockKey`, the Theme and Terminal
  pages' label sets, `theme_indication_summary` and
  `theme_preview_samples`.
- `message(id)` — runtime lookup for ids that arrive as data, such as
  setting-descriptor label keys: `None` when no message has the id, which
  the caller logs.
- `role_name(role)`, `state_name(state)`, `negated_state_name(state)` — the
  localized spoken words for utterance tokens; states that are never spoken
  (focusable, selectable, checkable) return `None`.
- `position_in_set(position, set_size)`, `level(n)`, `cell_row(n)` and
  `cell_column(n)` — the localized "2 of 5", "level 3", "row 3" and
  "column 2" phrases for the corresponding utterance spans.
  Each passes its numbers as pre-rendered strings so no locale applies
  digit grouping to an ordinal position.
- `message_text(message)` and `phrase_text(phrase)` — the wording of the
  reader's fixed messages and of its messages with values ("selected
  hello", "Positioned at 10, 20", "93%, at 608, 516", "speak typed characters only in edit
  controls"), NVDA's English wording; `typing_echo_name(mode)` names a
  typing echo choice.
- Themes: `indication_name(indication)` and
  `indication_category_name(category)`, the catalogue as the theme panel
  lists it (a role's or state's spoken name, "spelling error", "Text
  formatting"); `presentation_name` ("speech and sound");
  `theme_default_name` and `theme_default_description`, since the built-in
  default theme has no name of its own; `format_text` for formatting spans
  ("spelling error", "out of spelling error", NVDA's "bold" and "no bold",
  "italic" and "no italic", "underlined" and "not underlined",
  "strikethrough", "double strikethrough", and "no strikethrough", "link"
  and "out of link", a background color as "light grey background" or,
  after a color, "on light grey", a kind of underline by Microsoft Word's
  name ("double underline", "wave underline"), a bullet as NVDA names its
  character ("bullet", "white bullet", "black square"), and a font or
  color as the application words it); `earcon_text`, an event's words when a theme
  speaks it ("browse mode", "40 percent"); and `theme_problem_text`, a
  problem found loading a theme. `phrase_text` also words "skipped 1 line"
  and "skipped 120 lines".
- `character_name(character, language)` and
  `character_description(character, language)` — the
  character table: the name a character is spoken by on its own ("comma",
  "space", "superscript minus") and its description ("Alfa" for a, a
  capital taking its small letter's, by the language's casing, so in
  Turkish and Azerbaijani I takes the dotless ı's and İ takes i's). A character is looked up in its
  composed form (`verbatim_text::composed`), so a letter written with a
  combining accent is found as the precomposed one. Both are keyed by locale: the table
  is the `character-name-` and `character-description-` messages of each
  locale's Fluent file, one per code point in lowercase hexadecimal
  (`character-name-002c = comma`), so another language's table is data, not
  code. `language` is the text's BCP 47 tag; a language with no table falls
  back to the loaded languages, English last. English is the only table
  shipped: NVDA's English symbol names, with its corrected ones ("three
  eighths", "superscript minus"), and the phonetic alphabet. NVDA's
  translations are never imported (the provenance rule).

Implementation notes: the loader disables Fluent's bidi argument isolation
globally — Fluent wraps interpolated arguments in invisible directional
isolate marks by default, which protects visually rendered mixed-direction
text but would leak invisible characters into spoken text, dictionary and
symbol processing, and braille. Languages loaded from a locale folder
come with isolation on again, so `load_locale_dir_into` turns it off
after loading them. `LocaleDirAssets` exists because
i18n-embed's own filesystem assets type yields bare file names without the
language folder, which breaks language negotiation; this implementation
yields `language/file` paths. It reads every language's files through
the `FilesApi` as the load starts, so a replay whose recording lacks a
read fails the load with `LocaleError::Missed`, and a listed file that
cannot be read is left out: i18n-embed's callbacks return no error, and a
negotiated language with no file left would panic inside it. The pseudo-locale test generates
a bracket-wrapped translation of every English message into a temporary
locale, loads it, and asserts every message id resolves through it to
exactly its English text in brackets — proof no string bypasses the
loader, and that no argument or isolation mark is lost or added. It parses the `.ftl` line by line, which is
why the resource file keeps every message on a single line.
