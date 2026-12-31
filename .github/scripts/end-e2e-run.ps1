# Ends one run of the e2e or applications job of ci.yml that ran scenarios, however it
# ended, so that every scenario that ran leaves its recording: called when
# the test process has ended, and again after the suite's step, whose time
# may have run out. It finds nothing to do the second time.
#
# A test process that ended before its run did leaves its Verbatim running
# under the agent.
# With the guardian ended, Windows ends the rest of that Verbatim, and the
# recording process, which outlives the guardian, finishes the recording by
# itself. Two minutes bound that, the margin the harness's own wait has
# (FINISH_MARGIN, crates/verbatim-e2e/src/run_recording.rs). Every Verbatim
# on the runner is the suite's, so its processes are found by name.
$guardians = Get-Process verbatim-guardian -ErrorAction SilentlyContinue
if ($guardians) {
  Write-Host "ending the Verbatim a run left: guardian $($guardians.Id -join ', ')"
  $guardians | Stop-Process -Force -ErrorAction Continue
}
Get-Process verbatim-recorder -ErrorAction SilentlyContinue | Wait-Process -Timeout 120 -ErrorAction Continue

# Finalizes the recording a run cut short left, and copies it to the
# scenario's folder with a note. The job has built this program, or has it from
# the job that did, and starts it by its path, since cargo could build it again.
target\debug\verbatim-e2e-commands.exe e2e-cut-short
$status = $LASTEXITCODE

# A repeated scenario's folder is cleared by its next run, so each run's gets
# its number, which the suite's step writes before the run.
if ($env:E2E_SCENARIO) {
  $folder = "target\e2e-artifacts\$env:E2E_SCENARIO"
  if (Test-Path $folder) {
    $run = Get-Content target\e2e-run-number.txt
    Move-Item $folder "$folder-run-$run"
  }
}
exit $status
