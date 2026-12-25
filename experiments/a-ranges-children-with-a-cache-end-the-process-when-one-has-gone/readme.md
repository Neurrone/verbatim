# Reading a range's children with a cache ends the process when one has gone

What `IUIAutomationTextRange3::GetChildrenBuildCache` does when a child of the range has gone, and that no other call Verbatim makes that fills a cache does so. Cited by the UI Automation bug list ([uia-bugs.md](../../books/dev/src/reference/uia-bugs.md)) and by `children_in_range` in `crates/verbatim-uia/src/element.rs`. Seen on Windows 11 build 26300 (2026-12-25).

## The fault

### Trigger

`GetChildrenBuildCache` on a text range whose text's owner still lists a child that has gone, so that the provider's `GetChildren` names an element every call on which fails as not available.

### Symptoms

The call throws a C++ exception through its caller instead of answering an error. No caller in Rust can catch it, so the process ends with `0xc0000409`: in a reader's process, every read under way in that application would be lost and a new reader started. The same call answers while every child is there.

### Not affected

`GetChildren`, the same call with no cache, fails with an error, and `BuildUpdatedCache` on each child it gave fails for the gone one alone.

Each other call Verbatim makes that fills a cache answers, both for an element that has gone and from one, in mockapp: the steps to a parent, a next and a previous sibling, a first and a last child, and to the nearest ancestor a condition matches; `BuildUpdatedCache`; `GetEnclosingElementBuildCache`; `FindFirstBuildCache`; `ElementFromHandleBuildCache` of a window that has closed and of one whose application was killed; and `GetFocusedElementBuildCache`. `GetRootElementBuildCache` answers the desktop, which does not go. Verbatim calls no `FindAllBuildCache`; with a gone child it [answers an empty list](../one-call-for-the-children-answers-none-when-one-has-gone/readme.md).

### Workarounds that worked

Verbatim calls `GetChildren` and then `BuildUpdatedCache` on each child, one call more for each. It never calls `GetChildrenBuildCache`.

### Workarounds that didn't work

None was tried.

### NVDA

NVDA calls it for each range it reads with fields (`getChildrenWithCacheFromUIATextRange`, `nvda/source/UIAHandler/utils.py` 204). What a gone child then does to NVDA is not known.

### Reproduction test

`a_ranges_children_with_a_cache_end_the_process` in `crates/verbatim-api-matrix/src/uia/facts.rs` has a process of its own make the call, once with every child there and once after one has gone. The tests beside it make each of the other calls.
