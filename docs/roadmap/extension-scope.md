# Extension network and data

The extension scope items that wait for Dickson's scope ruling: the speech-text stage kind, the network imports, and the data folder with its secret store. They are written on the extension design's provisional defaults, and none is built before he rules.

Waiting for Dickson: the extension design's scope question, taken on its default as these three items, with the timer staying in Office's second set.

## The work

### The extension machinery

- [ ] The speech-text stage kind, a step of the speech reducer's pipeline in a host of its own asked only by the speech pipeline; its registration names the utterance kinds it takes; it applies everywhere, Verbatim's own windows included ([security model](../design/security-model.md), section 7; whether that changes waits for Dickson, in [the extension host](extension-host.md)); a stage that fails speaks its declared failure indication, never the original text. What gives speech back from a stage that never answers waits for the ruling on long-running handlers.
- [ ] The network imports (HTTP with every method and streamed bodies, and WebSockets) to named hosts or a host the user enters, in the extension's own host, with loopback reachability from the container measured; re-consent on an update that adds a flow (a new exit, host or device, or a new source in an extension that has an exit).
- [ ] The data folder each extension reads and writes, with its size cap, through a `wasi:filesystem` preopen resolved by `cap-std` once checked from its source; a secret store outside the settings file, shipped with the network imports ([security model](../design/security-model.md), X14).

### Nonstandard sources of accessibility trees

- [ ] Verbatim accepts accessibility trees from sources that use none of the system's accessibility interfaces, such as an extension that describes the screen from a picture, or an application that sends its own tree (Dickson, 2027-01-01). A source says what is there and what changed, and Verbatim alone decides what is said, so that no application writes that logic again. [The redesign](redesign.md) leaves room for it. How a source is added, and how a program inside a terminal fits, is in [the guide to other platforms and sources](other-platforms.md#adding-a-source-of-controls). With the first of them, what Core keeps of a control comes to say which kind of source it came from; until then there is one kind, and no type for it. Its interface is a public contract, and what such a source is trusted with is a trust boundary: both go to Dickson before any of it is built.

## Exit

- Every item checked or ruled once Dickson has ruled the scope, each with its boundary test.

## Progress

Out of scope: 0 rows.
