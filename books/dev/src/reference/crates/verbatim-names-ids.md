# verbatim-names-ids

`#[derive(NamesIds)]`, the one way a type says which reader objects it
names. Two things are computed with it: whether a message names only ids it
brings ([verbatim-model](verbatim-model.md), "The rewrite's messages"), and
which ids Core still holds ([verbatim-core-rewrite](verbatim-core-rewrite.md),
"Held views").

The derive visits every field, and a field whose type does not implement
`NamesIds` does not compile, so a new field cannot be missed. A type that
names none says so with `names_no_ids!`. The derive reads the declaration's
tokens itself, with no parsing crate, and refuses a generic type.
