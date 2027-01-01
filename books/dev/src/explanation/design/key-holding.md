# Holding caret keys as NVDA does

A caret key, such as an arrow, Home or Page Down in a text field, is held: the keyboard hook swallows it, and Core sends it to the application again once it has read the caret, as NVDA's caret scripts read the caret, send the key and wait for the caret to move from that read. Without holding, the key's effect is judged from a caret read before the application handled the key, or compared with a caret older than the one the key started from. The decisions are in [ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "Keys and commands"; NVDA's behaviour for each key is in `docs/parity/text.md`.

Terms used here:

- A held key is a caret key that the keyboard hook swallows and Core sends again.
- The starting read is the read of the caret the focus's outpost makes at the key's turn in Core's event queue, before the key is sent.
- The caret wait is Core's loop after the key is sent, NVDA's `_hasCaretMoved` ([Core's pump, drain and waits](pump.md), "The caret wait").

## The rules

- Keys that are not held never overtake a held key ("Keys behind a held key"). This goes one step beyond NVDA, where a character typed while a held Backspace's caret is read reaches the application first.
- A held key is sent 150 ms after its press whatever waits ahead of it in Core's event queue (`RELEASE_AFTER` in `crates/deterministic/verbatim-core/src/machinery/commands_and_events/keys.rs`), and a key so sent says nothing, so a stuck or slow read never holds the user's typing.
- A caret key takes its starting read at its own turn, with no wait for the effect of the key ahead, as NVDA's next script reads the caret as soon as the one ahead returns.
- Nothing is held while an elevated window is in front, until Verbatim has uiAccess ("Elevated windows").
- The lock keys are never held back behind a held key.

## How it works

### The hook

The keys held are those of the commands that state they are (`KeyPasses::Held`, in `crates/deterministic/verbatim-core/src/features/editable_text.rs`): the arrows, Control with Left and Right Arrow, Home, End, Page Up and Down, Control+Home and Control+End. The hook learns them from the table of keys Core makes from its commands (`crates/verbatim-input-windows/src/lib.rs`, "The table of keys"). The selection keys, the Shift forms of NVDA's caret moves and Control+A, are observed and pass at once, deferred only behind a held key as every key is: NVDA binds them only in controls that do not report their own selection changes, none of which Verbatim reads (`docs/parity/text.md`, "Selecting with Shift"). Every other key passes unheld, among them those of NVDA's caret scripts that Core has no command for yet: Control and Alt with Up and Down Arrow, Backspace, Delete and Enter. Two rules for them are decided and not built ([the text phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/text.md)):

- Enter is held only while the focus is a text field other than a terminal and nothing composes in the window in front (`KeyUse::HeldOnly`), and says the new line's text before the caret when the caret moved. NVDA's new-line script reads the caret before sending Enter, and a read after an unheld Enter comes after the move.
- Backspace and Control+Backspace with a focus pending say the text they delete before the focus, as NVDA does.

The keyboard decision machine decides which keys are held, from a permit the hook gathers from Core's view of the window in front, read with one lock-free load per key, so the hook never waits. Core keeps no copy of the view: `Reducer::hook_view` derives it from Core's records, and Core's shell reads it after every step, before that step's effects, and stores it only when it changed ([ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "Keys and commands"). The view names the top-level window of NVDA's foreground object, which the commit's foreground steps write after the focus is committed; whether keys may be held there ("Elevated windows"); whether the committed focus is a text field whose node is watched, the condition a caret key's job needs to find its node; and how many switches away from the user's desktop Core has handled, which rises in the same call that drops Core's unsent keys, so the hook forgets its keys down at its first key after one. The hook holds or defers a key only while the window the view names is in front. Keys are held while the view says the focus has text, and the press names the focus record it was bound to. A key held for a focus that turns out to have no text is passed on at once by Core and says nothing. A held key's release is swallowed too, so the application never sees a release without its press; once a later press of the key has reached the application, its release is delivered, so no key is left down (`crates/deterministic/verbatim-input/src/lib.rs`).

### Keys behind a held key

While any key held back has not yet reached the application, the machine defers every later key transition it would pass, typed characters, Enter, clearing keys, modifiers and releases included, so that nothing overtakes the held key; a later caret key is held in its own turn. A deferred key is never read: the hook reports each deferred transition to Core, which appends it to its unsent keys behind the held stroke, and Core sends a held stroke with every deferred transition behind it up to the next unsent held stroke, in one `SendInput`, which Windows never interleaves with other input.

Verbatim's own commands never reach the application, so the hook reports them at once, and they join Core's event queue in order with the keys, as NVDA runs scripts in the order queued. A key or command joining the queue behind a caret key marks that key silent: a key not yet at its turn is sent with no read, and a key whose caret wait runs has its pass's request withdrawn and the wait ended, and says nothing, as NVDA's caret script stops waiting and says nothing once another script is queued (`nvda/source/editableText.py` 94 to 95 and 166 to 167). The guard for elevated windows and the lock keys are the exceptions to the deferral. Caps Lock, Num Lock and Scroll Lock pass at once, because Verbatim announces a lock key's new state from Windows' own state 30 ms after the press, which a deferred key would not yet have changed, and Windows turns a numpad key into an arrow or a digit by Num Lock's state before the hook sees it, so numpad 4 pressed behind a deferred Num Lock would arrive as Left Arrow. The consequence is in "Limitations".

### Keys held as the rules change

Core can give the hook other rules while a key is down: other Verbatim keys, another layout's gestures, another setting of typing's (`HookRules`, `crates/deterministic/verbatim-input/src/map.rs`). The hook decides each transition by the one table it loaded as the key arrived, and:

- **A key's part is fixed as it goes down** (`Part`, `crates/deterministic/verbatim-input/src/state/key_down.rs`): whether it is a Verbatim key is asked of the table only for a key that is not down, and of the key's own record till it comes up. So no key is a Verbatim key for its press and an ordinary one for its release or for a key pressed with it. NVDA asks again at each key ([the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/input.md), "A Verbatim key held as the keyboard settings change").
- **What a gesture does is the table's at each press**, repeats included, and so are sharing the Verbatim key, the time of a double tap and what typing does to speech.
- **A release reads no table.** It goes where the key's presses went.
- **Keys held or deferred wait by place**, and nothing about them is judged again.
- **A tap hands over only a key that is a Verbatim key as it goes down again.**

What each key that was down before a change does after it:

| Key, down before the change | Change | Repeat | Release | Next press |
|---|---|---|---|---|
| Caps Lock acting as the Verbatim key | It stops being one | Swallowed, still the Verbatim key | Swallowed | Passes and toggles |
| Down Arrow pressed with that Caps Lock | The same | `verbatim+downarrow` in the new table: its command runs, or it passes as an unbound chord | Goes where its presses went | Down Arrow alone, once Caps Lock is up |
| Caps Lock as an ordinary key, already toggled | It becomes a Verbatim key | Passes, still ordinary | Passes | Swallowed: the Verbatim key |
| Caps Lock, down after a double tap | It stops being a Verbatim key | Passes | Passes | Passes, ordinary |
| Caps Lock, tapped once and up | It stops being a Verbatim key | None | None | Passes, ordinary, and hands nothing over |
| Caps Lock, tapped once and up | The multi-press time | None | None | Judged by the new time from the old release, as in NVDA |
| The Verbatim key | Sharing it is turned on | Passes down the hook chain | Swallowed; after such a repeat, passes | Passes down the chain |
| The Verbatim key, shared | Sharing it is turned off | Swallowed | Passes, since its press did | Swallowed |
| A held caret key | Any that leaves its command | Held again, with a place of its own | Swallowed, since Core sends it with the stroke | Held |
| A held caret key | Its command is gone | Passes, deferred while a key waits | Swallowed; after such a repeat, deferred or passed | Passes |
| A deferred key | Any | Deferred again while a key waits | Deferred while a key waits | By the new table |
| A bound gesture's key, still bound | Any | Raised again | Swallowed | Raised |
| A bound gesture's key, bound no more | The layout | Passes bare, as in NVDA | Swallowed; after such a repeat, passes | By the new table |
| A key bound only by the new table | The layout | Swallowed, and raised | Passes, since its first press did | Swallowed, and raised |
| A typed character | Typing's interrupt | Cuts speech or not by the new setting | Nothing | By the new setting |
| Shift | Typing's interrupt | Never pauses again while held | Nothing | By the new setting |

A key around a stuck Core has its part taken the same way. A switch of desktop forgets every key down, their parts among them, since their releases never come.

### Elevated windows

Verbatim runs without the uiAccess privilege, and Windows drops input it sends to a window of higher integrity without an error, so a key held for such a window would be lost. While the foreground window's process has higher integrity than Verbatim's, or its integrity cannot be read, the hook therefore holds and defers nothing. Core's shell reads a program's integrity as it opens the program's outpost, and Core's own once at its start; after every step it publishes whether keys may be held for the window of NVDA's foreground object, judged from the level of the program serving that window, kept while the program's outpost ends and runs again, in a lock-free view the hook applies only while the window it names is still in front (`crates/verbatim-input-windows/src/lib.rs`). This is a temporary guard, removed when uiAccess is built ([the installed copy phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/installed-copy.md)). What Windows does there is held by the matrix's test `system::keyboard_hook::with_a_window_of_higher_integrity_in_front_the_hook_is_given_nothing`, whose hook runs at Low integrity, the same difference of level with no UAC prompt: the hook is given no key at all, and `SendInput` says it sent keys that nobody is given. So a key pressed before such a window came to the front and let go there stays recorded as down until it is pressed again ([the keys phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/keys.md)).

### Core

A caret key joins Core's event queue behind every event, key and command that arrived before it, as NVDA's caret scripts wait in its queue. At its turn:

- A key the hook did not hold, or one its 150 ms timer already sent, says nothing and asks nothing.
- A key with a key or command behind it is sent with no read and says nothing, as NVDA's caret script says nothing once another script is queued (`nvda/source/editableText.py` 94 to 95 and 166 to 167).
- A key whose node has no text is sent at once and says nothing. A key whose node is no longer the committed focus still runs on the node it was bound to at its press, as NVDA's script bound at the press runs on the earlier object.
- A key the rewrite has a caret job for asks its starting read, sends the stroke and runs the caret wait, then speaks by NVDA's caret script from the wait's last read (`crates/deterministic/verbatim-core/src/features/editable_text.rs`). Any other held key is sent at once and says nothing until its feature is ported.

A key is never lost while Verbatim runs: a starting read that fails, or that Core stops waiting for, sends the key at once, and the key's 150 ms timer sends it whatever its turn.

### The shell

The shell keeps no unsent keys: it sends the strokes Core names, with `SendInput`, pressing before a stroke the gesture's Shift, Control or Alt that Windows does not have down and releasing them after, as NVDA's `KeyboardInputGesture.send` does. Since later transitions are deferred behind a held key, its modifiers are as they were when it was pressed, and none is sent, unless Windows no longer has one down: its release went around a stuck Core ([containment](containment.md), "Keys around a stuck Core"), or passed after the permit fell to `None` ("Limitations"), or was that of Verbatim's own Control tap, which is never deferred, or never reached the hook. A modifier's press or release ahead in the same `SendInput` counts as made, so a Control the user pressed behind one held key and still holds for the next is neither pressed again nor released. No gesture held today has the Windows key, which NVDA's `send` would press too. Each input carries its place among the hook's unsent keys (`passed_on_info`), so the hook lets it through and clears that place; of a held stroke's inputs only the last carries the stroke's place, and the others carry 0, which names none, so the hook takes the key as gone only once all of it has come through. Verbatim is not idle while any stroke waits among Core's unsent keys, since that key has not reached its application.

At exit, once the hook is gone, the strokes still unsent are dropped, since they would reach the application after keys pressed since, but none is left down: Core names each key whose last unsent transition is a release, a held stroke counting as one, and the shell releases those Windows has down because a press of them reached the application first. Without this, Shift pressed before a held Down Arrow and released behind it would stay down in Windows after Verbatim exits, since the hook swallowed its release; and so would a key whose first press passed and whose auto-repeat was held, since the hook swallows a held press's release.

If Core ends by a panic on any of its threads but the keyboard hook's, or by a failed wait, its end gives Windows the unsent keys, every held stroke and deferred transition in order, in one `SendInput` before the process ends, so that a release deferred behind a held key is sent rather than lost (`books/dev/src/reference/adr/0010-the-guardian.md`, "Decisions"). A panic inside a change of the unsent keys leaves them torn, and then none is sent.

## Limitations

- A caret key released by its 150 ms timer says nothing. In an application whose caret reads take longer than 150 ms, the last line of a burst may not be spoken: with reads of about 180 ms and Down Arrow pressed three times 60 ms apart, none is spoken, where NVDA speaks the last line (derived, no capture).
- A stalled Core thread holds back every key held or deferred in the window in front until its step ends, since the 150 ms release is Core's own timer: a held caret key and every key typed behind it, and a gesture masked behind Alt, a Windows key, or Control with Shift, with every key typed behind the mask. Keys in other windows pass. A stall that ends sends them late, in order, the caret keys saying nothing. One that does not end holds them until the guardian ends Core 3 to 4 seconds into the stuck turn ([the guardian](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md)), and the keys are lost with it. Once the turn has run past the Core activity limit, 1 second, the hook passes every key that has nothing among the unsent keys around Core, the gesture map unread, while a key with a transition among them still waits behind them ([containment](containment.md), "Keys around a stuck Core"). If Verbatim quits while keys are held, those keys and the transitions deferred behind them are lost, and only the keys Windows has down whose last unsent transition is a release are released ("The shell"). A panic sends them all, unless it struck inside a change of the unsent keys, when none is sent and a key whose press was sent stays down. Keys a step has already taken from the unsent keys to send, but that the panic stopped before the shell sent them, are lost the same way. A key can also be left down by a release that passes ahead of its own deferred press ("The hook's hold decision", below).
- A modifier's release that passes around a stuck Core also goes ahead of the keys deferred behind a held key, which name no modifiers. So Control+X pressed behind a held Control+Left, or that key's repeats after the limit, can reach the application without Control. NVDA passes such keys at once.
- The foreground changing between a key's press and its pass-on sends the key, and the keys deferred behind it, to the new foreground window, as NVDA's would; accepted. If the new window is elevated, Windows drops them.
- A key auto-repeating is held press by press, so the application receives separate presses rather than repeats.
- Verbatim's own commands pressed behind a caret key mark it silent and run at their turn, at once, so a reading command may read the line before the key's move, as NVDA's capture does.
- The lock keys pass at once while keys are held back, so a letter typed before Caps Lock and deferred behind a held key reaches the application after Caps Lock and is typed in the other case; a numpad key pressed behind a held key and before Num Lock likewise arrives as Windows translated it when it was pressed.
- A Verbatim key whose release the hook never sees, as numpad Insert's when Num Lock changes while it is down, keeps its part until it is next released, also after a change that takes the part from it.
- A repeat of a command's key that the new layout has no command for reaches the application, as in NVDA.
- The view lags Core's records by up to one step, and its window and its focus can come from different moments: while the commit's read of the window in front is out, the view names the old window with the new focus, and when the user switches back before that read answers, the window then in front with the focus committed before. Keys are then held and judged by a focus of another window, as NVDA's script, bound to its committed focus, runs while the key goes to the window really in front; none is lost.
- Where the window in front and the focus are served by different processes, a UWP frame or Start's search results, the program serving the window decides whether keys are held, not the focus's.
- A switch away before Core's first foreground write is taken by the hook only at its first key after the first view is published, since until then it reads no count.
- Nothing is held for a console until terminals give the focus a terminal's text, and a console's typed text uses Windows' answer for its keyboard layout until the console's own thread is published ([the terminals' re-add](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/terminals.md)).
- The hook's hold decision: the permit is gathered before the machine decides, so the window in front is read for keys that end neither held nor deferred; and when the permit falls to `None` while a deferred press or a mask waits to be sent, a release passes at once, ahead of that press or mask: a key's release can reach the application before the shell sends its press, leaving the key down in Windows, and a modifier's release before the mask, so the modifier can act alone, as Alt opening a menu. The permit falls to `None` when the window in front changes, and when Core's view stops letting keys be held in the window it names, as when the program serving it is found gone or cannot be opened again, which drops its level.
