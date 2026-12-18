using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

// Throwaway experiment: what happens to an earlier low-level keyboard hook
// when a later one is suspended.
public static class LlExp
{
    delegate IntPtr HookProc(int code, IntPtr wParam, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    struct KBDLLHOOKSTRUCT { public uint vkCode, scanCode, flags, time; public UIntPtr extra; }

    [StructLayout(LayoutKind.Sequential)]
    struct MSG { public IntPtr hwnd; public uint message; public UIntPtr wParam; public IntPtr lParam; public uint time; public int x, y; }

    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Explicit, Size = 40)]
    struct INPUT { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KEYBDINPUT ki; }

    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetWindowsHookExW(int id, HookProc proc, IntPtr hmod, uint thread);
    [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int code, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern int GetMessageW(out MSG m, IntPtr h, uint a, uint b);
    [DllImport("user32.dll")] static extern bool UnhookWindowsHookEx(IntPtr h);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("kernel32.dll")] static extern IntPtr GetModuleHandleW(IntPtr name);
    [DllImport("kernel32.dll")] static extern uint GetTickCount();
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("ntdll.dll")] static extern int NtSuspendProcess(IntPtr h);
    [DllImport("ntdll.dll")] static extern int NtResumeProcess(IntPtr h);

    static HookProc keep;
    static StreamWriter log;
    static bool swallow; static bool slow;

    static string Now() { return DateTime.UtcNow.ToString("HH:mm:ss.ffffff"); }

    static IntPtr Proc(int code, IntPtr w, IntPtr l)
    {
        var k = (KBDLLHOOKSTRUCT)Marshal.PtrToStructure(l, typeof(KBDLLHOOKSTRUCT));
        uint tick = GetTickCount();
        log.WriteLine("{0} call code={1} msg=0x{2:x} vk={3} extra={4} late_ms={5}", Now(), code, w.ToInt64(), k.vkCode, k.extra, tick - k.time);
        log.Flush();
        if (swallow && k.extra.ToUInt64() == 777) return (IntPtr)1;
        if (slow && k.extra.ToUInt64() >= 700) Thread.Sleep(2000);
        return CallNextHookEx(IntPtr.Zero, code, w, l);
    }

    public static int Main(string[] args)
    {
        if (args[0] == "hook")
        {
            log = new StreamWriter(args[1], true);
            swallow = args.Length > 2 && args[2] == "swallow"; slow = args.Length > 2 && args[2] == "slow";
            keep = Proc;
            IntPtr h = SetWindowsHookExW(13, keep, GetModuleHandleW(IntPtr.Zero), 0);
            log.WriteLine("{0} installed {1} pid={2}", Now(), h, Process.GetCurrentProcess().Id); log.Flush();
            var t = new Thread(() => { Thread.Sleep(int.Parse(Environment.GetEnvironmentVariable("LLEXP_SECONDS") ?? "60") * 1000); Environment.Exit(0); });
            t.IsBackground = true; t.Start();
            MSG m;
            while (GetMessageW(out m, IntPtr.Zero, 0, 0) > 0) { }
            return 0;
        }
        if (args[0] == "send")
        {
            IntPtr fg = GetForegroundWindow();
            var sb = new System.Text.StringBuilder(256);
            GetClassNameW(fg, sb, 256);
            uint pid; GetWindowThreadProcessId(fg, out pid);
            if (sb.ToString() != "Notepad" || pid.ToString() != args[1]) { Console.WriteLine("{0} REFUSED foreground {1} pid {2}", Now(), sb, pid); return 2; }
            ushort vk = args.Length > 3 ? ushort.Parse(args[3]) : (ushort)0x25;
            var inputs = new INPUT[2];
            inputs[0].type = 1; inputs[0].ki.wVk = vk; inputs[0].ki.extra = (UIntPtr)ulong.Parse(args[2]);
            inputs[1].type = 1; inputs[1].ki.wVk = vk; inputs[1].ki.dwFlags = 2; inputs[1].ki.extra = (UIntPtr)ulong.Parse(args[2]);
            uint before = GetTickCount();
            uint n = SendInput(2, inputs, Marshal.SizeOf(typeof(INPUT)));
            Console.WriteLine("{0} sent {1} extra={2} took_ms={3}", Now(), n, args[2], GetTickCount() - before);
            return 0;
        }
        if (args[0] == "loop")
        {
            int count = int.Parse(args[2]); int every = int.Parse(args[3]);
            for (int i = 0; i < count; i++)
            {
                IntPtr fg = GetForegroundWindow(); uint pid; GetWindowThreadProcessId(fg, out pid);
                if (pid.ToString() != args[1]) { Console.WriteLine("{0} REFUSED foreground pid {1}", Now(), pid); return 2; }
                var inputs = new INPUT[2];
                inputs[0].type = 1; inputs[0].ki.wVk = 0x87; inputs[0].ki.extra = (UIntPtr)(ulong)(1000 + i);
                inputs[1].type = 1; inputs[1].ki.wVk = 0x87; inputs[1].ki.dwFlags = 2; inputs[1].ki.extra = (UIntPtr)(ulong)(1000 + i);
                uint before = GetTickCount();
                uint n = SendInput(2, inputs, Marshal.SizeOf(typeof(INPUT)));
                uint took = GetTickCount() - before;
                if (took > 30 || n != 2) Console.WriteLine("{0} sent {1} extra={2} took_ms={3}", Now(), n, 1000 + i, took);
                Thread.Sleep(every);
            }
            Console.WriteLine("{0} loop done", Now());
            return 0;
        }
        if (args[0] == "suspend" || args[0] == "resume")
        {
            IntPtr p = OpenProcess(0x0800, false, uint.Parse(args[1]));
            int r = args[0] == "suspend" ? NtSuspendProcess(p) : NtResumeProcess(p);
            Console.WriteLine("{0} {1} {2} -> {3}", Now(), args[0], args[1], r);
            return 0;
        }
        return 1;
    }
}
