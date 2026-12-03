# Builds the UIA facts workspace (uia-facts/readme.md), locally and in
# .github/workflows/uia-facts.yml, in three steps:
# 1. Derives Cargo.lock from the main root's: copies it and lets
#    `cargo metadata` resolve, which keeps every locked version and drops
#    the entries this workspace does not use. Every later step is --locked,
#    so a re-resolution fails the build instead of adding a second version.
# 2. Builds check-copies alone and runs it: the copied tables, the locks
#    and the workflows' env. It runs before the full build, so a drifted
#    copy fails before a second `windows` is built; it depends on
#    workspace-hack, so its toml is the one the full build reuses.
# 3. Builds the provider program, every fact binary and check-copies.
# The build reaches the main target directory through a short junction at the
# drive's root, because Cargo's build layout names a package twice in a path
# and the linker opens no path past 260 characters.
# Each native command's exit code is checked; Windows PowerShell would
# otherwise stop on the progress cargo writes to standard error.
$target = Join-Path (Split-Path $PSScriptRoot -Parent) 'target'
$short = Join-Path (Split-Path $PSScriptRoot -Qualifier) 'verbatim-target'
New-Item -ItemType Directory -Force -Path $target -ErrorAction Stop > $null
if (-not (Test-Path $short)) { New-Item -ItemType Junction -Path $short -Target $target -ErrorAction Stop > $null }
if ((Get-Item $short).Target -ne $target) { throw "$short is not a junction to $target" }
$env:CARGO_BUILD_BUILD_DIR = $short
Push-Location $PSScriptRoot
try {
    Copy-Item -Path ..\Cargo.lock -Destination Cargo.lock -Force -ErrorAction Stop
    cargo metadata --format-version 1 > $null
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }

    cargo build --locked -p check-copies
    if ($LASTEXITCODE -ne 0) { throw "check-copies does not build" }
    & ..\target\debug\check-copies.exe
    if ($LASTEXITCODE -ne 0) { throw "check-copies failed" }

    cargo build --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}
