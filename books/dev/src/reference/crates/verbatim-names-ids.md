# verbatim-names-ids

`#[derive(NamesIds)]`, by which a message is visited for its references to
readers' objects ([verbatim-protocol](verbatim-protocol.md)).

It visits every field, and a field whose type does not implement the trait
does not compile, so a new field cannot be missed. A type that has none says
so with `names_no_ids!`. The derive reads the declaration's
tokens itself, with no parsing crate, and takes one type parameter, bound by
`Slot`, the message form of a reference type, and refuses any other generic
type.
