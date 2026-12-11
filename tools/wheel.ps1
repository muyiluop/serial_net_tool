param(
    [int]$X,
    [int]$Y,
    [int]$Notches = -3
)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Whel {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
}
"@
[Whel]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$proc = Get-Process serial_net_tool -ErrorAction Stop | Select-Object -First 1
[Whel]::SetForegroundWindow($proc.MainWindowHandle) | Out-Null
Start-Sleep -Milliseconds 200
[Whel]::SetCursorPos($X, $Y) | Out-Null
Start-Sleep -Milliseconds 100
$delta = [int16]($Notches * 120)
[Whel]::mouse_event(0x0800, 0, 0, [uint32]([int]$delta -band 0xFFFF), [UIntPtr]::Zero)
"wheel $Notches at $X,$Y"
