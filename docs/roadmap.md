# Verbatim Roadmap

The rewrite is the plan: Verbatim is rebuilt on main, today's product kept on the `legacy` branch with a `pre-rewrite` tag, and every outstanding milestone is absorbed into the rewrite's phases (Dickson, 2026-11-28 and 2026-12-03). The decisions it rests on are in [the rewrite's agreed scope](design/rewrite/scope.md) and [ADR 0007, the rewrite](../books/dev/src/reference/adr/0007-the-rewrite.md); the design is [design.md](design/rewrite/design.md), with [the extensions design](design/rewrite/extensions-design.md). Every port of NVDA behaviour is written as [the porting guide](porting/readme.md) says: how each NVDA pattern is expressed in Verbatim, the planned records, and the rules every porter follows. What each completed milestone delivered is in [Completed milestones](roadmap-done.md).

Each phase has a file of its own, with the designs it needs, the decisions waiting for Dickson, the work as checklists (every NVDA behaviour from the port list, with its source, its disposition and where Verbatim has it today, and Verbatim's own work), its verification, its exit and its parity as one number. The phases, in Dickson's order (2026-12-03): skeleton, product, extensions, browse, configurability, installation, office, remote, OCR, screen curtain and focus highlight, positional sound, maths, Java Access Bridge, display model, extension console, braille and magnifier.

The published site's homepage, `books/index.html`, carries one line of status for the rewrite and its phases, and changes with this page.

## Skeleton

The rewrite's foundation: the processes and their transport, Core's queue, async driver and records with their decided and observed halves, the trace and world capture, the simulator, the scenario format with recordings of live NVDA beside Verbatim's own snapshot, the real-API matrix with its build check and the remote-program contract suite, and the porting tooling. It carries containment, the guardian, and the lints and unsafe rules from its first commit, and lists every tool and crate the rewrite replaces with when it goes. It is proved on the prototype slice: a focus, a caret key, a review key, say-all and terminal output.

- Depends on: the decisions of record.
- Exit: every item checked or ruled and the questions about replaced tools answered; the slice's scenarios pass live on every push, with calls, wakes and latency per focus within today's budgets.
- [The skeleton phase](roadmap/skeleton.md).

## Product

Today's Verbatim rebuilt on the skeleton, area by area against NVDA: focus and announcements; text and editing over the text interface; terminals, with terminal reading in Core on NVDA's loop; keys, with the outpost sending the held caret key; the speech and audio process as one root; hung and flooding applications; outpost retirement; the settings everyday use needs; the small parity items; and the security fixes that need no phase of their own.

- Depends on: the skeleton, and the text interface's design.
- Exit: every item checked or ruled, so that Verbatim does everything today's product does; each area's NVDA recordings retired once every NVDA item in it is implemented, and mockapp's tests that drive Core in it removed; wake-ups and processor time within today's budgets.
- [The product phase](roadmap/product.md).

## Extensions

The extension API and its host, the built-in extensions that port NVDA's application modules, window-class overlays and the global commands that need only the API, and the synthesizers as extensions (eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4 and Eloquence), all passing one contract suite. It audits the extension design against what each built-in needs and sends the interface additions to Dickson as one list, and settles which borderline commands leave Core.

- Depends on: the skeleton and product phases.
- Exit: an app module edited and hot-reloaded without restarting Verbatim; a host function a module did not import unreachable from it; every synthesizer passing the contract suite, Eloquence speaking under the sandbox; the inbox built-ins' scenarios green.
- [The extensions phase](roadmap/extensions.md).

## Browse

Browse mode over web documents and every other document NVDA reads in browse mode: quick navigation, the elements list, find, table navigation, browse and focus mode switching, and the browseable message. It brings IAccessible2 and the in-process injection helper for Firefox and Chromium, UI Automation in browsers, MSAA live-region events, MSHTML hosts, the EdgeHTML check, wxWidgets web views, Adobe Acrobat and the application modules over web documents.

- Depends on: the skeleton and product phases, the text interface's design, and the extensions phase for its built-ins.
- Exit: real browsing works day to day in Firefox, Chrome and Edge; the large-page scenario passes; the corpus report against NVDA is written.
- [The browse phase](roadmap/browse.md).

## Configurability

What users set and how they control Verbatim beyond the defaults: symbol levels, speech dictionaries, automatic language switching and speech modes; document formatting and navigation options; configuration profiles and their triggers; localization; input help, gesture remapping and layered commands, Sticky Keys, mouse and touch, input composition and IME candidates; and audio themes with an earcon theme.

- Depends on: the skeleton and product phases, browse for the injection helper that composed text needs, and extensions for layers and themes declared by extensions; audio ducking needs the installation phase's UIAccess.
- Exit: every item checked or ruled; the earcon theme ships beside the default theme, whose output is unchanged; Verbatim ships in at least two languages.
- [The configurability phase](roadmap/configurability.md).

## Installation

Verbatim as an installed product: UIAccess, so that elevated windows and UAC prompts are read and receive the keys Verbatim sends; the installer, the installed copy's folders, a portable copy and the updater; first run and help; logging, the log viewer and the support tools beside it, the speech viewer among them; and the secure-screen security rules. The lock and logon screens are listed here, their placement waiting for Dickson.

- Depends on: the skeleton and product phases, and the extensions phase for the extension file type it registers.
- Exit: a UAC prompt, an elevated console and, once placed, the sign-in screen are read in the VM; a user can reproduce a bug, open the log viewer and read what happened without developer tooling.
- [The installation phase](roadmap/installation.md).

## Office

The extension interface's second set (acting in the application, text providers, timers, the mouse, clipboard events and the rest) and the applications that need it: Word, Excel, PowerPoint and Outlook with their charts and Office's shared controls, LibreOffice, Visual Studio, Notepad++, Kindle and Adobe Digital Editions. Its designs are the Office object-model bridge, the text provider hook and browse documents supplied by a module.

- Depends on: the extensions and browse phases; Kindle's maths waits for maths, and the parts read through the display model for the display model.
- Exit: every item checked or ruled, every item of the second set used by at least one ported built-in or add-on, each boundary rule tested, and no cost in the call ledger for a module that imports none of them.
- [The office phase](roadmap/office.md).

## Remote

One Verbatim controlling another across a network: keys go one way, speech, sounds and braille come back. It also carries Verbatim inside a Remote Desktop or Citrix session through a channel plug-in, as NVDA's rdAccess add-on does. The Remote protocol, a public contract, and whether Verbatim speaks NVDA's are Dickson's.

- Depends on: the skeleton's keyboard hook, Core's queue and the speech process; its braille forwarding waits for braille.
- Exit: one Verbatim controls a second instance between the VM and the host end to end.
- [The remote phase](roadmap/remote.md).

## OCR

Windows OCR over the navigator object, its result a focus Core commits itself and reviewed with the cursor keys; OCR as screen review's second text source; and the recogniser provider module kind, through which extensions recognise images Core captures.

- Depends on: the extensions phase's recogniser kind and screen review in Core.
- Exit: every item checked or ruled, with each difference from NVDA's speech explained by a parity entry.
- [The OCR phase](roadmap/ocr.md).

## Screen curtain and focus highlight

The screen curtain, built to be trustworthy to someone who cannot see it, and the focus highlight around the focus, the navigator object and browse mode's caret, both on one overlay component that also hosts the magnifier.

- Depends on: location reads in the readers, and browse for the browse caret's rectangle.
- Exit: every item checked or ruled, with each difference from NVDA explained by a parity entry.
- [The screen curtain and focus highlight phase](roadmap/curtain.md).

## Positional sound

Sounds placed in space: NVDA's sound split and mouse audio coordinates, and Verbatim's own positioned earcons, which say where an object is on the screen or in a list.

- Depends on: the mixer in the speech and audio process, and mouse tracking.
- Exit: an earcon theme with positions ships, and a scripted scenario hears an object's sound panned by its place on the screen.
- [The positional sound phase](roadmap/positional-sound.md).

## Maths

MathML in documents spoken and navigable by subexpression through MathCAT, adopted (Dickson, 2026-12-03), with NVDA's interaction gestures and settings; LaTeX input; wording in other languages as rule sets.

- Depends on: browse, and the office phase's Word support for Word's native maths.
- Exit: MathML in a browser document is spoken and navigable by subexpression.
- [The maths phase](roadmap/maths.md).

## Java Access Bridge

The Java Access Bridge as a reader of its own, mapped into the same model as UI Automation and MSAA, with a Swing fixture application as its matrix target; it unblocks the javaw and Eclipse application modules.

- Depends on: the skeleton's readers and the extensions phase's module host.
- Exit: a mainstream Swing application is readable and navigable end to end.
- [The Java Access Bridge phase](roadmap/java.md).

## Display model

A GDI display model, delivered by the browse phase's in-process helper, for applications with no text API: PuTTY, SecureCRT, Tera Term, mIRC, and window classes NVDA reads through it in other applications. It is built, tentatively, with no re-triage gate (Dickson, 2026-12-03), and gives screen review its third text source.

- Depends on: the browse phase's helper.
- Exit: a PuTTY session readable with live output announcement and the screen review commands.
- [The display model phase](roadmap/display-model.md).

## Extension console

The equivalent of NVDA's Python console: an interpreter compiled to Wasm that is itself an extension, evaluating against exactly the extension API, with NVDA-style convenience aliases; and scripted modules, the same interpreter loaded with a module's script.

- Depends on: the extensions phase.
- Exit: from the console, a user inspects the focused object, walks its tree, speaks and binds a gesture against a live Verbatim, without restarting anything.
- [The extension console phase](roadmap/console.md).

## Braille

Braille output and input: liblouis translation, display drivers as extensions in their own hosts with Core opening their devices, the braille viewer so tests need no hardware, routing keys, tethering, and speech and braille kept in step through index marks; it completes Remote's braille forwarding.

- Depends on: the extensions phase's hosts, Core's focus, caret and review, and the text interface.
- Exit: the braille viewer's end-to-end scenarios pass, and at least one hardware display is verified when hardware is available.
- [The braille phase](roadmap/braille.md).

## Magnifier

NVDA's magnifier (Dickson, 2026-12-03): full-screen, docked, lens and fixed views, zoom, panning, colour filters, and tracking of the focus, the mouse, the review cursor and the navigator object.

- Depends on: the curtain phase's overlay component and location reads.
- Exit: every item checked or ruled, with a live scenario that follows the focus through a dialog.
- [The magnifier phase](roadmap/magnifier.md).

## Standing tracks

These apply to every phase.

- **Latency**: the end-to-end suite records each step's response time. Enforcing the response-time budgets is decided (Dickson, 2026-10-08, reaffirmed 2026-10-09): enforced by default in local runs, recorded but not enforced on GitHub's runners, and with them a failure when `verbatim.exe`'s relay takes over 2 ms. The budgets are today's (scope, "Goals").
- **Memory growth** (Dickson, 2026-10-08): a scenario of about 25 seconds in every suite, ten iterations of a Windows Forms text box window opened, edited, reviewed and closed, and the settings dialog Tabbed through. After two warm-up iterations, the counts Verbatim reports through the control plane return to exactly the same values after every iteration, and each process's private memory grows from iteration 3 to 10 by no more than a small bound, enforced in local runs and recorded on GitHub's runners.
- **MSAA behaviour** (Dickson, 2026-10-08): a matrix of standard controls recorded with live NVDA and with Verbatim, each difference explained by a parity entry.
- **Medium integrity on GitHub's runner** (Dickson, 2026-10-10): the end-to-end job tries running Verbatim and the test applications at medium integrity, as users run them, after measuring that it behaves with the runner's UAC disabled. The runner is elevated (`runneradmin`), which is what puts "Administrator: " in console titles.
- **Localization**: no hardcoded user-visible strings, ever, and a pseudo-locale test.
- **Trace dumps into regression tests**: every reproduced field or VM bug lands as a replay test.
- **Extension API growth**: only through porting real application modules and add-ons; each addition needs a consumer.
- **Continuous integration** (D3): GitHub-hosted Windows runners run the end-to-end suite runner-direct and silently, with recordings from the audio tee (D16), and every scenario runs live on every push.
- **Housekeeping**: Cargo warns that `proc-macro-error2` 2.0.1, which `i18n-embed-fl` depends on, will be rejected by a future Rust (`cargo report future-incompatibilities`: it re-exports the private `proc_macro` crate, E0365); move off it before the pinned toolchain reaches a Rust that rejects it.
