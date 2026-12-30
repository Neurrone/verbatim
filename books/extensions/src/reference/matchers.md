# Matchers

A matcher says which windows, events or controls a [rule](rules.md) or hook is about: a table of facts that must all be true. The ways to test a fact are in [Rules](rules.md), "Matching". Letters' case counts, and there are no regular expressions.

## Facts of a window

Any rule may use these but where a line says otherwise; none costs a call to the application.

- `window-class`, `parent-window-class`, `top-level-window-class`: after any `read-class-as` rule. `raw-window-class` is always the real name.
- `unwrapped-window-class`: only for a rule that gives a class a fixed name.
- `window-control-id`: a whole number, 0 for a window without one. Every control in the window has it.
- `windows-build`: a whole number, as in `windows-build.at-least = 22000`.
- `application-version`: as in `application-version.at-least = "16.0.15000"`, compared part by part. It is read from the program's file, so a rule that is judged as an event arrives cannot use it. An event rule may name it only for an MSAA focus, foreground or menu start, for a `silent`, `silent-in-speech` or `redirect-focus`, and to refuse a change of name, value, state or description; never with `allow-any-source`. Nor can a rule with `read-class-as`.

## Facts of a control

In both backends:

- `role`, `states`, `name`, `value`, `description`.
- `presentation`: `"layout"` or `"content"`.
- `is-window-content = true`: the control that fills its window.
- `child-count`: exactly how many children it has, one whole number from 0 to 999. A control with more matches none.

With `backend = "uia"`: `automation-id`, `uia-class-name`, `framework`, `provider-description`, `control-type`, and `supports`, which takes `value`, `text`, `selection` or `table`.

With `backend = "msaa"`: `attributes`, a table of IAccessible2's attributes, as in `attributes.tag = "blockquote"`. A misspelt attribute cannot be refused; the focus report lists those a control has.

## Facts of an event

- `kind`: always written. With several, or `"any"`, the rule may name only facts that every one of them has.
- With `uia`: `property`, for a change, and `activity`, for a notification.
- With `msaa`: `object-id` and `child-id`, numbers a program chooses.

An event does not carry every fact of its control. A rule that names one it lacks is refused, with the fact named.

## Facts of an MSAA focus before it is accepted

- `current-focus`: a matcher on the control that has the focus now, in the same program.
- `is-current-focus`, `in-current-focus-window`: this control, or its window, has the focus now.
- `focus-inside`: the control says that something inside it has the focus.
- `window-focused`: its window has the keyboard. While another program is in front, it has not.

## Nearby controls

- `parent`, `previous`, `next`, `first-child` and `last-child` each name one control. `ancestor` and `child` match if any one does; `active-child` is the child focused or selected. A rule looks at up to 1,000 other controls; one that would need more does nothing, and the log says so.
- Write them with dots: `parent.role = "list"`, or `first-child.next.role = "list"` for two steps. For several conditions on one control, write a line for each: `child.role = "list-item"` and `child.states = "focused"` are said of one child, and `child.all-of` says the same.
- In different entries they may be two children. `child.role = "list-item"` beside `any-of = [{ child.states = "focused" }, { child.states = "selected" }]` can find a list item, and a focused button beside it. For one child, write `child.states.any-of = ["focused", "selected"]` below the first line.
- A section inside a match is refused, because it takes every line after it.
- At most three steps, since each may cost a call to the program.
- The rule must also say directly which controls it is about, by `role`, `states`, `name`, `value`, `presentation`, `control-type`, `automation-id`, `uia-class-name`, `is-window-content = true` or `attributes`. A test that is only `missing` or `blank` does not count, since it is true of nearly every control; an attribute's `missing = false` does. The same holds for `child-count`, for `focus-inside` and for `supports` with `selection` or `table`, and for `redirect-focus`, wherever it goes. Any other rule on a focus may name `ancestor` without it, and with `silent` or `silent-in-speech` also `parent`.

## Missing, empty and unreadable

- `name.missing = true`: the control has none. In `uia` a name is never missing, only empty.
- `name = ""`: it gives a text of no characters.
- `name.blank = true`: any of these, or only spaces, of any kind. This is what most authors want.
- A control that no longer answers matches no test at all, so a `not` around a test matches.

[The design of the rules](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md) has the names of roles, states and event kinds, and what each event carries.
