# A module with code: Calculator's result

When Calculator shows a result, it sends a notification. If you paste a number, the text of that notification can be cut short: "Display is 1" for 12.34. In this tutorial you write a module that speaks the number on the display instead.

You cannot build or run it yet: neither the extension host nor its SDK exists. The code is a sketch ([Reading the examples](../reference/hooks.md#reading-the-examples)).

## Why not a rule

A rule can silence the notification, but it cannot make Verbatim speak another control. So this needs a hook, and Calculator's speech waits for it.

## Say when to call you

Make a folder `calculator` in the developer folder, with this `module.toml`:

```toml
applications = ["calculatorapp", "calculator"]
component = "calculator.wasm"

[[hooks]]
hook = "on-event"
backend = "uia"
on-cancel = "handled"
[hooks.match]
kind = "notification"
activity = "DisplayUpdated"
```

- `applications` has both names that Calculator's program has had.
- The `match` asks for one kind of notification, so nothing else waits for your code.
- `on-cancel` says what happens if the user presses a key before you have answered. With `"handled"`, the text that may be cut short is never spoken in place of the result.

## Write the hook

```rust
const RESULT: &str =
    "automation-id = ['CalculatorResults', 'CalculatorAlwaysOnTopResults']";

fn on_event(&mut self, cx: &mut Cx, control: &mut Control, _event: &Event) -> Result<Answer, Error> {
    // The controls above, up to the one that fills Calculator's window.
    let above = cx.ancestors(control, "is-window-content = true")?;
    let Some(window) = above.last() else {
        return Ok(Answer::Pass);
    };
    let results = cx.find(window, RESULT)?;
    let Some(result) = results.first() else {
        return Ok(Answer::Pass);
    };
    let Some(number) = cx.read::<Name>(result)? else {
        return Ok(Answer::Pass);
    };
    cx.cancel_speech();
    cx.message(number);
    Ok(Answer::Handled)
}
```

- `find` takes a match, written as a rule's is. The list means either of two ids: the second is the small window that stays on top.
- Where something is missing, `Pass` lets Verbatim speak the notification as it would without you.
- `cancel_speech` is for pasting, which sends two notifications. The second result replaces the first.
- `Handled` keeps Verbatim from speaking the notification too.
- The hook makes three reads. Speech waits for each, so ask for the control you want and not for every child on the way.

## Build and try it

You will build the crate for `wasm32-wasip2` and copy `calculator.wasm` beside `module.toml`. Verbatim then says "Loaded" and the module's name. In Calculator, paste 12.34: you hear the whole number.

## What you learned

- A hook is called only for what its `match` names.
- A read can find nothing or fail, and `Pass` is the safe answer.
- `Pass` or `Handled` says whether Verbatim goes on by itself.

Next, [a global module](global-module.md) works in every program.
