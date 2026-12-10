Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Probe {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
    [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] public static extern IntPtr GetProcessWindowStation();
    [DllImport("user32.dll")] public static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool GetUserObjectInformationW(IntPtr obj, int index, StringBuilder info, int length, out int needed);
    public static string Name(IntPtr obj) { var b = new StringBuilder(256); int n; return GetUserObjectInformationW(obj, 2, b, 512, out n) ? b.ToString() : ("error " + Marshal.GetLastWin32Error()); }
}
'@
$me = Get-Process -Id $PID
Write-Host "probe: session $($me.SessionId), interactive $([Environment]::UserInteractive), user $env:USERDOMAIN\$env:USERNAME"
Write-Host "probe: station $([Probe]::Name([Probe]::GetProcessWindowStation())), desktop $([Probe]::Name([Probe]::GetThreadDesktop([Probe]::GetCurrentThreadId())))"
Write-Host "probe: Shell_TrayWnd $([Probe]::FindWindowW('Shell_TrayWnd', $null)), shell window $([Probe]::GetShellWindow())"
Write-Host "probe: explorer processes:"
Get-Process explorer -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "  pid $($_.Id) session $($_.SessionId) started $($_.StartTime)" }
Write-Host "probe: runner processes:"
Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'Runner|winlogon|userinit|sihost|ShellExperienceHost|StartMenuExperienceHost' } | ForEach-Object { Write-Host "  $($_.Name) pid $($_.ProcessId) session $($_.SessionId) parent $($_.ParentProcessId)" }
Write-Host "probe: runner services:"
Get-CimInstance Win32_Service | Where-Object { $_.Name -match 'actions|runner' } | ForEach-Object { Write-Host "  $($_.Name) $($_.State) as $($_.StartName)" }
Write-Host "probe: sessions:"
query session 2>&1 | ForEach-Object { Write-Host "  $_" }
Write-Host "probe: Winlogon Shell and AutoAdminLogon:"
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon' -ErrorAction SilentlyContinue | Select-Object Shell, AutoAdminLogon, DefaultUserName | Format-List | Out-String | Write-Host
Write-Host "probe: OS $((Get-CimInstance Win32_OperatingSystem).Caption) $((Get-CimInstance Win32_OperatingSystem).Version)"
exit 0
