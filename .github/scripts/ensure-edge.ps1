# Makes sure that Microsoft Edge is on the machine, for the scenarios of ci.yml's
# applications job that open a page in it, and prints its version, which is not
# pinned, since Edge updates itself. Where it is missing, it is installed from
# Microsoft's own address of the current x64 installer once its signature is
# Microsoft's. Any failure ends the step with its error.
$ErrorActionPreference = 'Stop'
$edge = 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'
if (-not (Test-Path $edge)) {
  Write-Host "Edge is not on this machine; installing it"
  $installer = Join-Path $env:RUNNER_TEMP 'MicrosoftEdgeEnterpriseX64.msi'
  curl.exe --fail --silent --show-error --location --max-time 180 --output $installer 'https://go.microsoft.com/fwlink/?LinkID=2093437'
  if ($LASTEXITCODE -ne 0) { throw "Edge could not be downloaded: curl exited with $LASTEXITCODE" }
  $signature = Get-AuthenticodeSignature $installer
  if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notlike 'CN=Microsoft Corporation,*') {
    throw "Edge's installer is not signed by Microsoft: $($signature.Status), $($signature.SignerCertificate.Subject)"
  }
  $install = Start-Process msiexec.exe -ArgumentList '/i', "`"$installer`"", '/quiet', '/norestart' -PassThru
  if (-not $install.WaitForExit(180000)) { throw "Edge's installer did not end within 3 minutes" }
  if ($install.ExitCode -ne 0) { throw "Edge's installer exited with $($install.ExitCode)" }
  if (-not (Test-Path $edge)) { throw "Edge's installer ended, and $edge is not there" }
}
Write-Host "Edge $((Get-Item $edge).VersionInfo.ProductVersion)"
