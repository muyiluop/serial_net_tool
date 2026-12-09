param(
    [int]$X,
    [int]$Y
)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Clicker2 {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
}
"@
[Clicker2]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$proc = Get-Process serial_net_tool -ErrorAction Stop | Select-Object -First 1
$h = $proc.MainWindowHandle
# 置顶再取消置顶：避免窗口被终端遮挡，且不长期占用 topmost
[Clicker2]::SetWindowPos($h, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
[Clicker2]::SetForegroundWindow($h) | Out-Null
[Clicker2]::ShowWindow($h, 9) | Out-Null
Start-Sleep -Milliseconds 250
[Clicker2]::SetWindowPos($h, [IntPtr](-2), 0, 0, 0, 0, 0x0003) | Out-Null
[Clicker2]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 200
[Clicker2]::SetCursorPos($X, $Y) | Out-Null
Start-Sleep -Milliseconds 150
[Clicker2]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[Clicker2]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Write-Output "clicked $X,$Y"
