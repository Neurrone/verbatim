# How-to guides

Each guide gives the steps for one task. They are written as each topic's tooling exists; until then, this list says what each will cover.

## Finding your way

- Find a control's properties for a matcher, with the focus report on Verbatim+F1.
- Work in the developer folder: turning developer mode on, where the folder is, what reloading says, and overriding your own installed extension while you work on its next version.
- Check what your extension can do before you publish it: install it and read the install dialog's Applications, Commands and Before you install lists.

## Changing how an application is read

- Rename a control, or change its role or states, with a rule.
- Choose UI Automation or MSAA for a window with `read-with`.
- Refuse a repeated or false focus, or keep it silent.
- Hear an application's notification when it is not in front, with `allow-any-source`.
- Take a control's name from the one beside it, with a rule, and join two texts, with `on-node`.
- Provide the status bar.
- Apply a rule only on some versions of Windows or of the program.

## Commands

- Add a command and its gesture, and handle a conflict with a gesture already in use.
- Give a gesture a different command on a double press.
- Show a list and act on the answer.

## Testing and debugging

- Test a module's decisions with a small tree made by hand, then replay a recording of the application with the changed module.
- Find out why a hook failed, from the log viewer.
- See what your extension uses, in developer mode.
