# verbatim-names-ids

The two derives by which a type says which reader objects it names.
`#[derive(NamesIds)]` is for Core's records, from which the ids Core still
holds are computed ([verbatim-core-rewrite](verbatim-core-rewrite.md), "Held
views"). `#[derive(NamesPlaces)]` is for messages, from which it is judged
whether one names only ids it brings ([verbatim-model](verbatim-model.md),
"The rewrite's messages"), and for Core's jobs, whose ids are copied as they are
queued. A place in a message's ids has no `NamesIds`, so a
record that stored one would not compile.

Each visits every field, and a field whose type does not implement the trait
does not compile, so a new field cannot be missed. A type that names none says
so with `names_no_ids!`. The derive reads the declaration's
tokens itself, with no parsing crate, and refuses a generic type.
