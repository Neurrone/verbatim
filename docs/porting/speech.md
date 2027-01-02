# Speech and phrases

Part of [the porting guide](readme.md). How a ported behaviour composes what is said, and what the speech reducer owns.

## Composing speech

- Speech is composed in Core, by a job, as a `Say` effect; the reducer stamps each `Say` with its job's `latest_key`, and an utterance whose `latest_key` is older than the newest key is dropped. Nothing else speaks: not a reader, not a worker, not a record's answer. A record whose answer produces speech queues a job that says it, so the speech takes its place in Core's order.
- A job says text, or parts that the speech reducer puts into words: `cx.say([Span::label(name), Span::lacks(State::Selected), Span::position(1, Some(4))])`.
- Silence is the absence of a `Say`. There is no speech-mode flag, and nothing is switched off and on around an action.
- Core emits semantic segments (text with its language and formatting runs, spelling, marks) and never reads the synthesizer: the speech reducer renders the segments with its driver, as NVDA's composition reads the synthesizer only to render (`speech/speech.py:597`).
- A last reported value (tree level, table, language, formatting) is a `LastReported<T>` in the consumer's record, written at composition where NVDA writes it, never at delivery.
- What was last said of a control of the focus ancestry, NVDA's `_speakObjectPropertiesCache`, is its ancestry entry's `Reported`, written only by the announcement's speaking functions (`features/announcement.rs`, `speak` and `remember`, NVDA's `ONLYCACHE`). A change's handlers see it only through the event's diff, which Core makes before the list runs and again after a hook changed the control: a state change's `gained` and `lost`, and whether a name, value or description was already heard. A control never reported counts as changed. Each announcement names its `Reason`, NVDA's output reason, and speaks a `Presented`, what was read of the control with what rules and behaviours override.
- The priority of a `Say` is chosen by the job from a parsed enum (a notification's processing, a live region's politeness), never from a raw value. Not built: every utterance is queued behind the last until [the review phase](../roadmap/review.md)'s "An interrupting priority that resumes".
- Focus speech is tagged with its subject, its had-focus mark and its ancestors. When a focus commit overtakes it (the foreground object's speech kept once Core has a foreground record, NVDA's `isForegroundObject`), Core sends the speech reducer a `DropStaleSpeech` of those utterances; the speech reducer keeps no focus fact.
- A mark in an utterance is given the job it becomes, with `cx.say_marked`, and the job acts in turn, as say-all's line reached does. The record keeps the utterance's ticket until the job of its last mark, and whatever cuts the speech drops it ([the state plan](state.md)).
- A key's speech cut is a queued job, as NVDA queues it (`inputCore.py` 594 to 603), and say-all stops inside that job.

## Phrases

A phrase is a message of `verbatim-i18n`'s English Fluent file, and code names it by its key alone: translators then have one place with every text, its comments and its plural forms. It is said with `Span::message`, or with `Span::phrase` where it holds a value. A new phrase is its text there and a row of `fixed_messages!`, or of `worded_phrases!` where it holds plain values, in `crates/deterministic/verbatim-model/src/speech.rs`. One whose words depend on its values is a variant beside them and an arm in `verbatim-i18n`'s `phrases.rs`. The one file, `verbatim.ftl`, is to be split by area ([the events and objects phase](../roadmap/events-objects.md), "Moved from the skeleton").

- A mistyped key or a wrong argument fails the build, and a text with a variable whose row has no values fails a test.
- A key is kebab case, names the phrase rather than its place, and is unique across Verbatim.
- A ported phrase uses NVDA's English text word for word, so the comparison with NVDA's speech matches and users hear familiar words. NVDA's non-English translations are never imported (CLAUDE.md, "NVDA provenance and tiers"); other languages are Verbatim's own Fluent files, kept by translators and checked against the English keys by the build.
- A built-in extension keeps its strings in its own `locale/` folder, as an installed extension does ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "What lives in Core and what in extensions"), not in `crates/verbatim-i18n`.
- Text read from the application is spoken as read, never looked up as a phrase.

## What the speech reducer owns

- The speech reducer runs on its own thread in Core's process, with its own audio thread and no shared locks ([the state plan](state.md#the-speech-reducer)): the queue, what is handed on, and the running synthesizer with the values it runs ([Speech](../../books/dev/src/explanation/design/speech.md)). The speech settings, the settings ring and the per-profile values are Core's.
- The active profile stack is derived in Core from the records that decide it; Core stores no stack and pairs no enter with an exit. The speech reducer knows no profile: Core gives it the synthesizers to try, each with its final settings.
- The speech-text stage, for translation and rewriting add-ons, is a step of the speech reducer's pipeline in a host of its own; Core's queue never waits on it.
- Synthesizers, built-in ones included, are extensions that pass one contract suite.
