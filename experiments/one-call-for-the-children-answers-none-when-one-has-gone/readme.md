# One call for the children answers none when one has gone

What `FindAllBuildCache` over an element's children does when one of them has gone but its parent still lists it. Cited by the UI Automation bug list ([uia-bugs.md](../../books/dev/src/reference/uia-bugs.md)). Seen in mockapp on Windows 11 build 26300 (2026-12-25).

## The fault

### Trigger

`FindAllBuildCache` with the scope `TreeScope_Children` on an element of five children, the second of which has gone.

### Symptoms

It answers an empty list and no error, so the four children that are there are lost silently.

### Not affected

With every child there, it answered the same children as a step to each, in all 56 lists compared in mockapp, a Windows Forms window, a WPF window and Character Map. With one gone, a step to each child finds those before it, and then fails with "not available".

### Workarounds that worked

A step to each child.

### Workarounds that didn't work

None was tried.

### NVDA

Whether NVDA meets it was not looked at.

### Reproduction test

`one_call_for_the_children_answers_none_when_one_has_gone` in `crates/verbatim-api-matrix/src/contract/facts/walks.rs`.
