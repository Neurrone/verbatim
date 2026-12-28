# Events

An event is something that happened in a program, such as a new focus. A rule on an event and an `on-event` [hook](hooks.md) name it by its `kind`. Refusing an event, or keeping it silent, is [a rule's](rules.md#actions) job. Use a hook to do something else when it happens.

[A rule for a text view that reports changes every second](rules.md#a-correction-for-every-program) shows an event refused.

## Kinds a hook can have first

- `focus`: the keyboard focus moved to the control. Your hook runs after Verbatim has taken the focus. Only a rule can act before that.
- `selection`: an item was selected, such as a tab.
- `name-change`: the control's name changed. In UI Automation, a change of name, value, state, description or item status is heard only of the control that has the focus, or of a progress bar's value.
- `notification`: the program sent a UI Automation notification. A `match` tells one from another by its `activity`. How your code reads the notification's text is not settled.

Next come `window-open`, `show`, `item-status-change`, and three that only a hook has:

- `focus-entered`: the focus came into this container.
- `application-gained` and `application-lost`: the focus came to your application, or left it. These run before the focus they come with is taken.

Others are added as modules need them. A rule may name more kinds than these. [The design of the rules](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md) lists them under "What each kind of event carries", with the facts that a `match` may name for each. A kind that this Verbatim does not hear is refused when the file loads.

## `caret-moved`

`caret-moved` tells an application module that the caret moved, and in which control. It comes later than the kinds above. Only a hook has it.

- You are told after Verbatim has done its own work for the move. Nothing waits for you, and your answer means nothing.
- You cannot change what is said for the move.
- Read the text yourself.
- Moves that come while you are busy become one, the newest. So never count them.
- Each call and read takes time in the program where the user is typing.

## What your code is not called for

- Terminal and console output, which can come faster than any call.
- Typed characters.
- An event that a rule refuses, or that Verbatim leaves out for where it comes from. A rule with `allow-any-source` lets such an event in.
