# Starts the test agent for a job of ci.yml that runs scenarios, and returns
# once it listens.
# Start-Process's own redirection would give it the step's handles.
Start-Process cmd.exe '/c target\debug\verbatim-agent.exe --bind-address 127.0.0.1 --port 44001 > verbatim-agent-stdout.log 2> verbatim-agent-stderr.log'
$ready = $false
for ($attempt = 0; $attempt -lt 40; $attempt++) {
  $probe = Test-NetConnection -ComputerName 127.0.0.1 -Port 44001 -WarningAction SilentlyContinue
  if ($probe.TcpTestSucceeded) {
    $ready = $true
    break
  }
  Start-Sleep -Milliseconds 500
}
if (-not $ready) {
  Write-Error "verbatim-agent never started listening on 127.0.0.1:44001"
  exit 1
}
exit 0
