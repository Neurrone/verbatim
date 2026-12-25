# Verbatim Extensions Development Guide

This guide is for people writing extensions for Verbatim: support for an application, a voice, a braille display, or a change to what Verbatim says, such as translation.

**Nothing in this guide can be tried yet.** Verbatim does not load extensions, and the host that runs their code is not built. The guide describes the design. Where something is not settled, it says so. If the guide and [the design](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md) differ, the design wins.

Application modules, global modules and synthesizers come first. Speech-text stages, recognisers, the network, the data folder and braille drivers follow.

Start with [Rules](reference/rules.md). Most corrections need no code, and a rule is quicker to write and to run. [Hooks](reference/hooks.md) are for what a rule cannot do.

## How this guide is organized

The guide has four parts, each answering one kind of question:

- [Tutorials](tutorials/readme.md) teach by building something from start to finish.
- [How-to guides](how-to/readme.md) give the steps for one task you already understand.
- [Reference](reference/readme.md) states the facts: what each capability gives, every limit.
- [Explanation](explanation/readme.md) gives the reasons: how extensions work and why they work that way.

Within every part, pages are grouped by the same topics, in the same order, so the tutorial, the how-to guides, the reference and the explanation for one topic are found under the same heading in each part. A part lists only the topics it has pages for.

1. Fundamentals: extensions, modules, kinds and where code runs.
2. Application modules.
3. Global modules.
4. Speech-text stages.
5. Synthesizers.
6. Recognisers.
7. Braille drivers.
8. Security and permissions.
9. Reliability and performance.
10. Packaging and distribution.
11. Testing and debugging.

If you are new, read [Extensions, modules and kinds](explanation/concepts.md) and [The security model](explanation/security-model.md) first.
