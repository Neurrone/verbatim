# Explore porting to other platforms

Whether Verbatim can run on the Mac and on Linux, what a port would take, and what to settle first (Dickson, 2027-01-02). The result is a recommendation for each with its cost; a port itself is approved after that.

This page is also the guide to giving Verbatim controls from anywhere but MSAA and UI Automation: another system's interface, a program that sends its own tree, or [a program inside a terminal](#a-program-inside-a-terminal). [Nonstandard sources](extension-scope.md#nonstandard-sources-of-accessibility-trees) come in an earlier phase and use the same guide.

It was learned on 2027-01-01 from Linda, which is NVDA made to run on Linux, from AccessKit Remote, which sends a program's tree from another machine, from a Neovim plugin that speaks, and from two throwaway branches of Core. Nothing was run on a Mac or on Linux.

## The line between platforms

The line is what Core asks and is told, never the system's calls (Dickson, 2027-01-01). So there is no trait for a platform, a keyboard or a window system, and a fact only one system has stays, with "there is no such thing" as an answer.

On the near side, and carried over whole: the order of Core's work, what is said of a control, settings, rules, recording and replay. Windows' key codes stay as the numbers of keys on every system, as Linda found harmless.

A source is whoever tells Core of controls and answers questions about them. Whether it is a process or a thread is its own matter: a thread in place of a reader's process changed nothing in how a request is numbered, timed, cancelled or answered. The listener and the outposts are how Windows' source is made, since one hung program can hold up all of UI Automation's events.

## Adding a source of controls

### What a source does

- It runs in numbered generations, and every control it names carries its generation. Core starts and ends each, or is told of its end.
- It tells events, each about a control it holds, with the new value where it has it. Verbatim alone chooses the words (Dickson, 2027-01-01).
- It answers each question once. "I have no such thing", "I do not know" and "it failed" are three answers.
- It gives numbers that are never used again, and says itself which control of a new snapshot is the one from before. Without that each snapshot is a new focus and is said again.
- It promises order only within one connection. Core accepts none between two sources.
- It tells no focus until it knows the control, and sends its state again after a gap.
- A wait that cures a fault of one source stays in that source. A wait NVDA makes for the user is Core's.

One source speaks for a place at a time. Nobody matches a control of one source to that of another, and which window is in front comes from the system, never from the source's word. A focus that is only guessed, as by a language model from a picture, is not a focus: it may offer a place to start from and must not cut speech.

### What changes in Core

1. A control's window (`NodeWindow`) becomes a place with private contents, asked by meaning: is it the same top-level window, is it in front, which application. Made alone it touched 42 files and gained nothing, so it is the first step of the first source that has no window of Windows, and not earlier.
2. Three questions are each answered by the source:
   - What is in front? Today it is one window.
   - Is this what the user is using? Today it is the window in front with the one that owns it, and the thread that has the keyboard.
   - Does this respond? Today it is asked of a window.

   Windows answers each at once. Elsewhere an answer may come late or not at all, so "not known" is an answer of its own, and never means that the user left.
3. Three facts about an application are kept apart (Claude's proposal, 2027-01-01):
   - Which application it is: its name, which rules and profiles go by. Core has this apart already.
   - Which running copy it is: a process today, perhaps a connection. Another machine's process number is never one of ours.
   - Where it is shown: a window today, perhaps a tab in it.
4. The control's identity gains a kind (`Identity` in `verbatim-protocol`), and with it the events, rules and control protocol that name one. Each is a change of messages, which Dickson decides.
5. The rules name an interface by a type of their own (Dickson, 2027-01-02). Today `Backend` is both the interface a rule names and the way a window is read, so a third interface for rules would be one that a window could be said to be read by.
6. The start waits for each source and the keyboard to answer or to say that they cannot, in place of the hook, the listener and the outposts.

The trial of a source that sends whole trees, with no window, touched 59 files, tests included: focus, moving between it and Windows, a changed name, its loss and a rule by application name, with the recordings still replaying alike.

### Where the compiler does not help

A new kind of control leads the compiler to most places. These compiled and would have been wrong in silence, so each needs a test:

- A changed name of the focus is never said, since what was last said is compared through the reader's node (`presented_after`).
- The foreground object is asked of Windows, and is then another application's window.
- "Nobody said what is in use" is read as "the user left", and ends work that waits (`InUse`).
- A focus that does not write the last queued focus lets the return to a Windows control be dropped as a repeat. Inside a terminal it is the other way round: it must not write it.
- The keyboard hook has no view of the focus (`hook_view`), so no caret key is held.
- A return to the same control of the source says nothing.
- An event with no window is accepted whatever is in front, which is right only where a window could not be found.

### Rules

A rule that names no interface covers MSAA and UI Automation alone, and a new one is reached only by its name ([the rules' design](../design/extension-rules.md)). So a rule for Notepad does not reach a Notepad on another machine by accident.

## A program inside a terminal

The scenario: an editor such as Neovim runs in one tab of a terminal and sends Verbatim its own controls, so that its buffer is an edit field and not lines of a screen. Built on a throwaway branch in 14 files, and it fitted.

How it works:

- The source names the Windows window that shows it. Core puts its control below that window's focused control, if that one is for text, at the one place every focus passes through. So the terminal is never said first and then replaced.
- Core alone decides from the window in front whether the control has the focus. A claim of the source to have it is ignored.
- While the source speaks for the terminal, the terminal's own text and events are not spoken. Core stops following the terminal's control.
- The program's own rules and profile come before the terminal's.
- Keys go to the terminal's window as before.
- When the program ends, the focus is the terminal's again. Coming back from another window says the program's control again.

What the program must send: the window that shows it, its name, its controls with their roles, names and focus, the line at the caret as it arrives, and each move of the caret with the text there and its unit: a character, a word or a line. For a move with no unit it sends the old and the new position, and Core chooses. Useful besides: the selection, folded lines as collapsed, mistakes as marks on a range, a completion list as a list, and a short notice no control holds.

Not solved:

- **Two tabs.** A window does not say which tab is shown, so with two sources in one window neither speaks. It takes one fact, which terminal control shows which source. Whether Windows Terminal gives a pane an identity that the program inside can know is not checked.
- **New output while the program speaks.** Shown only as the following that stops, since Verbatim did not read terminal output yet.
- **How the program connects.** An extension makes only outgoing connections ([security model](../design/security-model.md), X15); incoming ones come after the first extensions phase (Dickson, 2027-01-01).
- **A terminal made an edit field only by a rule** would hold the program as it starts and not on a return. **The terminal's reader** is not spared when it seems hung, and **a repeated focus event** on the terminal would be said again. Read in the trial's code, not tested.
- **Many caret moves** are each said in order until a key cuts them.

## Porting to a system

Written for each: the source of controls, the keyboard, sound output, Verbatim's windows, starting and watching processes, the guardian and secure screens. Most stand behind Core's shell already, which Core asks by sending data. Verbatim goes on reading its own windows from another process: Linda reads them from its own, and its exit can hang. Rules for applications are specific to a system, and native parts of extensions may stay Windows only at first. Recording needs nothing new: each system has its own list of recorded calls.

Also different on each: a mark on keys sent again, which is Windows' number on each key today; more modifiers than Shift, Control and Alt; a child process's end; where settings are kept; and a secure screen.

### Linux

- One thread with calls that do not block can serve events and requests: a time limit on each call, a queue for each application, and nothing slow on the thread that empties the connection. The usual library, libatspi, blocks as it calls, so it does not serve.
- AT-SPI, Linux's accessibility interface, has no question for what has the focus, and a change of window arrives in parts. Its source settles both before it tells Core, and sends its state again after a gap. Core needs nothing new for it.
- Window events come scattered as the user switches, and under Wayland no program is told which window is active, so what is in front has to come from AT-SPI's own events.
- Text is counted in characters by one toolkit and in UTF-16 units by another, and positions under Wayland are each window's own.
- Keys are the hard part. GNOME and KDE offer a reader only keys named beforehand, where Verbatim decides at each key. Taking keys from the kernel allows that, and would call for a process of its own.

### The Mac

- A call waits for its answer, with a limit that one setting gives for the whole process. So each application has its own worker thread, and one thread receives all events. Registering for events can block too, and belongs on the worker.
- Elements have no number, only a comparison, so the source numbers them.
- A part of a program, such as a web page, can be silent while the program answers, so the source says what does not respond.
- The user must first give the reader permission to read other programs.
- A crash inside Apple's library would end the whole reader. Only a separate process contains that.

## The work

- [ ] The crates that use nothing of Windows built and tested on Linux, and what stops each. `cargo check` passed there for `verbatim-input`, `verbatim-rule-matcher` and `verbatim-extension-rules`; the others are unknown.
- [ ] On a Mac: whether an application waits for the reader as it sends an event, whether events are lost under load, and whether calls from several threads are safe. Apple's documentation does not settle the last.
- [ ] On Linux: what a reader can take of the keyboard under GNOME and KDE on Wayland, and what is lost where it gets only keys named beforehand.
- [ ] One small trial on each: the focus of a plain application read, judged by Core and spoken. It counts what Core had to change.
- [ ] For each platform, which process runs what, and what a crash or a hung program takes with it.
- [ ] The report: what each port costs, what it leaves out at first, and whether to go on.

## Waiting for Dickson

- After the report: whether to port, which platform first, and with what scope.
- A source that claims a window as its own is a trust boundary. Claude recommends that Core's shell checks the claim against the process that connects.

## Exit

- Each question under "The work" is answered by something that ran on the platform, and Dickson has decided whether a port is planned.
