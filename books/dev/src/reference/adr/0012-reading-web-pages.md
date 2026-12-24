# ADR 0012: How web pages are read

## Status

Accepted. Each decision is Dickson's, 2026-12-24, unless marked as Claude's.

## The problem

Reading a web page from outside the browser is slow, because every question crosses to the browser's process. A copy of the page is fast to read and search, but it can be out of date, and then Verbatim says something false: a button's old name, a box still checked. Browse mode needs both speed and the truth, on pages of any size and while they change.

Verbatim's in-process helper ([the architecture](../../explanation/architecture.md), D2) can ask the browser from inside, where a question is an ordinary function call. What is weighed here is what it reads for each command and what it keeps.

## The options weighed

- **A full copy of the page, as NVDA keeps** (`nvda/nvdaHelper/vbufBase/storage.cpp`). Proven in years of use, and one place answers everything. Rejected: every name, state and position is spoken from the copy, so each change that is missed can cause wrong speech.
- **Only the live page, with nothing kept.** Always right. Rejected: Find, and quick navigation to something the page does not have, walk the whole page at every press.
- **Both.** Chosen: the live page gives everything that is spoken, and a cache only says where to look. Each find is checked on the live page before it is spoken. A change that is missed can then hide something from a search, but never puts old text or an old state into speech.

## Decisions

- The cache is always maintained while the page is open, not made when a search asks. It is built and updated in short slices that give way to the user, so the browser is not held for the whole page, and only a search that finds nothing waits for it.
- "Not found" is said only when everything the browser had reported when the key's command began has been searched. Later changes do not reopen the search.
- One walk and one set of rules serve reading and the cache. Reason: two would disagree about what is on the page, and a search would find what reading does not say.
- A line read live does not ask its ancestors for their text or formatting; the line's own formatting is asked. Reason: on a large container those are the costly questions, and the line does not need the answers.
- In Chrome and Edge, formatting is never asked of a huge container, not even for text held directly in one: the run of text is asked instead, which gives its own formatting. In Firefox such a run has no formatting of its own, so the container has to be asked (Claude, 2026-12-24).
- The user's place on the page is held in the helper, inside the browser. Reason: moving and reading are then one step, with no change of the page between them. NVDA keeps its place beside its copy there too (`nvda/source/virtualBuffers/__init__.py:256`).
- If the part of the page holding the place is rebuilt, the place is repaired much as NVDA does, which goes back to the deepest surviving ancestor and as far into it as before (`replaceSubtrees`, `nvda/nvdaHelper/vbufBase/storage.cpp:650`). The differences go to the parity ledger when it is built.
- Firefox is read through IAccessible2 first, and through UI Automation later.

## Measurements

An experiment ran a helper inside Chrome, Edge and Firefox on 2026-12-24, on one computer, over local pages: generated ones, and saved copies of four real ones.

"Lean" asks a line as decided above; "in full" also asks every ancestor for its text and formatting, as NVDA's `fillVBuf` does. "First" is with nothing asked before. Other times are medians, of 8 to 44 runs for a line and 4 to 20 for a search; each cache was built once.

### Generated pages, Chrome and Edge

The two agreed closely, so each range covers both. The pages have 100,000 elements. On the flat page they are paragraphs, all directly in one container.

- A line of the flat page, still: lean, first 0.17 to 0.20 ms, then 0.03; in full, first 187 to 201, then 0.11 to 0.16.
- The same after a paragraph is added: lean, 29 to 34 ms, worst 43; in full, 180 to 207. In Chrome's lean line, 33 of 33.6 ms were one question, for the container's own attributes.
- Formatting of text held directly in a container of 100,000 children: first 217 to 220 ms asked of the container, 0.07 asked of the run.
- The next heading, nothing cached: 0.04 to 0.09 ms when it is 50 elements away, 0.5 to 1.2 at 500, 7.1 to 9.3 at 5,000. By UI Automation from outside the browser: 1.9 to 2.0, 14.5 to 17, and 135 to 163.
- Something the page does not have, nothing cached: a heading 175 to 184 ms, a landmark 580 to 659. By UI Automation from outside, the heading took 2,694 in Edge.
- The cache: built in 490 to 610 ms, the longest slice 8, or 30 to 33 on the flat page. Finding words the page does not have then took 2.3 to 3.5 ms.

### Generated pages, Firefox

- A line of the flat page, still: lean, first 0.63 ms, then 0.11; in full, first 9.6 to 10.2, then 4.5 to 7.1.
- The same after a paragraph is added: lean, 0.31 to 0.56 ms, worst 0.75; in full, 9.3 to 9.9.
- Text asked of a container of 100,000 children after a change to it: 10.3 ms, worst 11.8.
- The next heading, nothing cached: 0.04 ms at 50 elements, 0.28 at 500, 2.9 at 5,000.
- Something the page does not have, nothing cached: a heading 85 to 92 ms, a landmark 329 to 358.
- The cache: built in 314 to 336 ms, the longest slice 8. Finding words the page does not have then took 2.8 ms.
- By UI Automation from outside the browser, on by default in Firefox 162: the next heading by its role, 1.5, 7.3 and 70 ms at the three distances, against 2.4, 14 and 135 in Edge for the same question. Firefox gives no heading's level that way.

### Real pages

Three figures in a row are Chrome, Edge and Firefox. A search for something absent walks the whole page, so it is given as that walk, with nothing cached. In the cache, the next heading or link was found in under 0.01 ms on every page.

- **The World War I article** (Wikipedia): 10,342 elements, 7,497 in Firefox.
  - A lean line: at most 2.4 ms first and 2.2 after a change.
  - The whole page searched: 14, 20 and 8 ms for a heading; 73, 81 and 43 for a landmark.
- **The ARIA specification:** 23,030 elements.
  - A lean line: as in the World War I article.
  - The whole page searched: 41, 47 and 24 ms for a heading; 148, 162 and 104 for a landmark.
- **The list of Tatort episodes** (German Wikipedia): 22,913 elements, most of them in one table of 1,351 rows.
  - A lean line in the table, first: 11.7, 11.6 and 5.6 ms. After a change to the table: 13.1 to 14.7, 10.2 to 13.8 and 0.7 to 6.3, worst 21.9, 14.7 and 7.5. Almost all of it is one question for attributes, of whichever part of the table is asked first. The next line then took under 0.5 ms.
  - The whole page searched: 43, 37 and 25 ms for a heading; 149, 158 and 120 for a landmark.
  - A preview box added at the end of the page and removed, with the user on a link: a lean line took 0.21 to 0.43 ms in Chrome and Edge and 1.2 to 1.6 in Firefox. The cache followed ten such changes with 20 to 24 ms of work in all, the longest slice 3.4.
- **The HTML standard on one page:** 192,677 elements as the browser gives them; the page's own count is 342,642.
  - The browser itself needed 12.2 to 13.1 s in Chrome and Edge, and 5.3 to 5.4 in Firefox, to provide the page.
  - A lean line: as in the World War I article.
  - The whole page searched: 499, 524 and 283 ms for a heading; 1,739, 1,792 and 1,133 for a landmark.
  - The cache: built in 1.4 to 1.6 s of work in Chrome and Edge and 0.9 to 1.0 in Firefox, the longest slice up to 21 ms.

For the three smaller pages the cache took 40 to 190 ms of work, the longest slice 8 to 9, or 11 to 17 for the Tatort list in Chrome and Edge.

### The browsers' own stops

The longest time the browser's window thread did not answer, on the HTML standard, with nothing of Verbatim's loaded and one start for each figure. "The tree" is the accessibility tree a browser keeps for a screen reader, switched on here from the command line.

- Opening the page, then reloading it, with the tree: 11.6 and 10.0 s in Edge, 10.7 and 9.2 in Chrome. The page was shown after 28 s in Edge and 29 in Chrome.
- The same with 232,630 elements added to the file: with the tree, 20.0 and 17.7 s in Edge, 18.3 and 17.8 in Chrome; without it, at most 0.22 and 1.8.
- One change adding 98,815 elements to the open page, with the tree: 17.0 s in Edge and 16.6 in Chrome; in Edge without it, 36 ms.
- Firefox: held at most 0.6 s, but whether its tree was on is not confirmed.

### Whether changes are reported

After 150 changes of 15 kinds to a generated page, the cache kept from the browser's events equalled a fresh reading in all three browsers, and so it did in all 14 comparisons on the real pages. In Firefox this holds for a cache begun once the page's text had arrived: one begun earlier stayed without text, and no event corrected it.

### What they decide

- A line can be read live. Asked lean, it took under 3 ms on every page, with two exceptions: in Chrome and Edge after a change to a container of 100,000 children, and in a table of over 1,000 rows, the first time and after each change to it.
- The cache is for what is far away or absent: a search of the live page grows with the page, to 1.8 s on the HTML standard.
- A line asked in full is too slow in Chrome and Edge, so ancestors are not asked for text or formatting.
- What is left after a change is the attributes of that one container, or of the table. Asking a huge container for them only when it has itself changed should remove the first; this has not been built or run, and it would not help in the table.

## Limits

- An element that changes its kind, such as a paragraph that becomes a heading, without the browser reporting it can be missed by quick navigation. Reading by line still finds it.
- In Chrome and Edge, a line takes about 30 ms to read after a change in a container of 100,000 direct children.
- A line in Tatort's table took 10 to 22 ms in Chrome and Edge, both the first time and after a change to the table, and up to 7.5 in Firefox.
- In Firefox, formatting of text held directly in a huge container costs about 10 ms after each change to it.
- Chrome and Edge stall by themselves while a page changes, while they keep the accessibility tree a screen reader reads. With nothing of Verbatim's loaded, their window's thread stopped for up to 492 ms in Chrome and 378 in Edge on a page of 10,000 elements; without the tree, for 13 and 11.
- While the browser's thread is stopped, a line cannot be read, because every reading asks the live page. NVDA fares little better. An arrow or quick navigation key speaks one line from its copy and then sets the selection, which asks the stopped browser for the object and scrolls to it (`nvda/source/cursorManager.py:286`, `nvda/source/browseMode.py:1966`), so its next key waits too; only say-all goes on. While a page loads NVDA has no copy at all. A copy read on another thread would gain that one line a stop, and would be behind just then, since a stop is often the browser applying a change. How often a key meets a stop on real pages is not measured.
- Chrome and Edge reported no spelling error in a field, even with their window in front and the field focused. Those were new profiles, and the cause is not known. Firefox reports them once a field has had the focus.
