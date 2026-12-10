Add-Type -ReferencedAssemblies System.Windows.Forms @'
using System;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public static class TrayProbe {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct NOTIFYICONDATAW {
        public int cbSize; public IntPtr hWnd; public uint uID; public uint uFlags; public uint uCallbackMessage; public IntPtr hIcon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string szTip;
        public uint dwState; public uint dwStateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string szInfo;
        public uint uVersion;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string szInfoTitle;
        public uint dwInfoFlags; public Guid guidItem; public IntPtr hBalloonIcon;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct ICONINFO { public bool fIcon; public int xHotspot; public int yHotspot; public IntPtr hbmMask; public IntPtr hbmColor; }
    [DllImport("shell32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern bool Shell_NotifyIconW(uint message, ref NOTIFYICONDATAW data);
    [DllImport("user32.dll", SetLastError = true)] public static extern IntPtr LoadIconW(IntPtr instance, IntPtr name);
    [DllImport("user32.dll", SetLastError = true)] public static extern IntPtr CreateIconIndirect(ref ICONINFO info);
    [DllImport("gdi32.dll", SetLastError = true)] public static extern IntPtr CreateBitmap(int w, int h, uint planes, uint bits, byte[] data);
    [DllImport("kernel32.dll")] public static extern void SetLastError(uint code);

    class Window : NativeWindow { public Window() { CreateHandle(new CreateParams()); } }

    static string Try(Window window, uint id, IntPtr icon, string what) {
        var data = new NOTIFYICONDATAW();
        data.cbSize = Marshal.SizeOf(typeof(NOTIFYICONDATAW));
        data.hWnd = window.Handle; data.uID = id; data.uFlags = 0x1 | 0x4; data.uCallbackMessage = 0x8001; data.szTip = "probe";
        if (icon != IntPtr.Zero) { data.uFlags |= 0x2; data.hIcon = icon; }
        SetLastError(0);
        bool added = Shell_NotifyIconW(0, ref data);
        int error = Marshal.GetLastWin32Error();
        if (added) { Shell_NotifyIconW(2, ref data); }
        return String.Format("{0}: added {1}, last error 0x{2:X8}", what, added, error);
    }

    public static string[] Run() {
        var window = new Window();
        var application = LoadIconW(IntPtr.Zero, new IntPtr(32512));
        var info = new ICONINFO();
        info.fIcon = true;
        info.hbmMask = CreateBitmap(16, 16, 1, 1, new byte[32]);
        info.hbmColor = CreateBitmap(16, 16, 1, 32, new byte[16 * 16 * 4]);
        var transparent = CreateIconIndirect(ref info);
        return new string[] {
            Try(window, 1, application, "the application icon"),
            Try(window, 2, transparent, "a fully transparent 32-bit icon"),
            Try(window, 3, IntPtr.Zero, "no icon"),
        };
    }
}
'@
foreach ($line in [TrayProbe]::Run()) { Write-Host "tray probe: $line" }
exit 0
