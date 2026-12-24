# ADR 0013: How the helper gets into applications, and its trust

## Status

Accepted. Each decision is Dickson's, 2026-12-24.

## The problem

Some speech needs Verbatim's code inside the application:

- Web pages are too slow to read from outside ([ADR 0012](0012-reading-web-pages.md)).
- The text a live region inserts is only sure to be readable while its event is being raised (`nvda/include/ia2/api/AccessibleText.idl:652`).
- Text being composed with an input method belongs to the application's own thread.

Such code, the helper, is a risk to both sides. A fault or a wait in it harms the application, and an application that has been taken over controls what the helper sends to Verbatim.

## The options weighed

- **A hook in every application, as NVDA sets** (`nvda/nvdaHelper/remote/injection.cpp:322`). The helper is ready earliest, before the application takes its next key. Rejected: it puts code into every application, most of which never need it.
- **Loading only where it is needed, through a hook on one window's thread when that window comes to the front.** Chosen, and what rule X8 of [the security model](https://github.com/Neurrone/verbatim/blob/main/docs/design/security-model.md) requires. In the trials below it loaded at every start of Chrome, Edge and Firefox. Its price is that the helper arrives a little after the window does.

## Decisions

- The helper goes into browsers, and into the application in front while an input method composes text. Any other use is a separate decision. The keyboard hook knows from outside whether such an input method is active, so a user who never uses one has the helper in browsers only.
- It talks only to its application's outpost, over a channel handed to it, and what it sends is untrusted. X8 holds the rules for the channel, the version check and what the outpost does with what arrives.
- Its file has NVDA's file name at first. Reason: Chromium leaves content that is not being drawn out of what it gives a reader it does not know, so "no next heading" could be false. Asking the browser makers to recognise Verbatim comes later and needs Dickson's word.
- The name alone is not enough, because Chromium looks for it only when its accessibility mode changes, or at some actions of a reader. If anything asked the browser for IAccessible2 states or attributes before the helper loaded, the content stays left out, after a reload and in new tabs too. So the helper, once loaded, asks for the document's HTML attributes (`ISimpleDOMNode`), which changes the mode and makes Chromium look, and then checks that a reader was recognised. Each kind of request changes the mode only the first time in a browser session, so until that check has passed, Verbatim never asks a Chromium browser from outside for HTML attributes, nor for the length of a text (Claude, 2026-12-24).
- An application never waits for Verbatim, neither while the helper loads nor when it reports something. NVDA's helper can hold an application for up to 10 seconds as it starts (`nvda/nvdaHelper/remote/injection.cpp:274`).
- If the helper cannot load, Chromium browsers are read through UI Automation. In Firefox the focus still works but browse mode does not, and Verbatim says so.

## Measurements

From the experiment [ADR 0012](0012-reading-web-pages.md) describes, "Measurements". The helper was an unsigned file with a name no browser knows, except where NVDA's name is given. It left each browser within 63 ms, with the window still there.

From setting the hook to the helper being loaded:

- Chrome: median 195 ms, worst 324, over 37 starts.
- Edge: median 176 ms, worst 311, over 53 starts.
- Firefox: median 461 ms, worst 749, over 35 starts.

What the file name changes, in 2 runs of each case in Chrome and 3 in the others:

- Chrome and Edge, a page of 2,001 headings, most of them not being drawn: under the unknown name 11 headings were there, and in Edge waiting 5 seconds did not help. Under NVDA's name all 2,001 were, after 2.6 to 2.9 s in Chrome and 3.3 to 5.5 in Edge.
- Chrome and Edge, the same page, read through IAccessible2 from outside before the file with NVDA's name loaded, in 2 starts of each: 11 headings, still 11 after ten seconds, a reload and in a page opened in a new tab. Once the helper had asked for the text's length, all 2,001 at the next count, about 8 s later. Where that had already been asked from outside, in 1 start of each, it changed nothing, and asking for HTML attributes brought all 2,001. The page's focus, selection, scroll position and height stayed as they were.
- Chrome and Edge, an ordinary page: nothing.
- Firefox: the content is the same, but under the unknown name the first answers were empty, and complete ones came about 120 to 180 ms later. Under NVDA's name they were complete from the first.

## Limits

- If another program has already asked a Chromium browser for both HTML attributes and a text's length, the helper's request cannot make it look again, and undrawn content stays left out. By Chromium's source a reader's action after a page has loaded would; that is not tested.
- A word composed before the helper has loaded may be missed, because the application does not wait for it.
