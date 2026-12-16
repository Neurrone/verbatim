# verbatim-test-temp

`TempFolder`, a folder of one test's own under the system temp folder, for
every test and test tool that writes files; a dev-dependency only, but of
`verbatim-e2e` and `xtask`, which are test tools themselves.

A test that fails leaves its folder for inspection, and a later run can have
the same process id, so no folder is named by the process alone: it is
`verbatim-<name>-<process>-<number>`, its number from one counter of the
process's, so no name is used twice in a process. Reason: Windows can finish
a folder's removal after the call returns, and answers access denied to its
name until then (Claude, 2026-12-16). Creating a folder fails when one is
there, so no two tests or runs share one, and a folder a failed run left is passed over and kept (Claude,
2026-12-07). Reason: a configuration test named its folder by the process
alone and failed when a failed run's folder had its name.

The folder is removed when the value is dropped, and a failure to remove it
fails the test, as the testing standard's cleanup rule asks, unless the
test is already failing, when the folder stays. A test that needs a file
writes it inside its folder. Code that returns its errors rather than
failing a test, such as a test tool's recording, makes its folder with
`TempFolder::create` and removes it with `TempFolder::remove`, each of which
returns its failure.
