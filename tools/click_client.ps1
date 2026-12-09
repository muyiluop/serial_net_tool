param(
    [int]$X,
    [int]$Y
)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class ClientClick {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
}
"@
[ClientClick]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null
$proc = Get-Process serial_net_tool -ErrorAction Stop | Select-Object -First 1
$h = $proc.MainWindowHandle
[ClientClick]::SetWindowPos($h, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
[ClientClick]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 150
[ClientClick]::SetWindowPos($h, [IntPtr](-2), 0, 0, 0, 0, 0x0003) | Out-Null
$pt = New-Object ClientClick+POINT
$pt.X = 0; $pt.Y = 0
[ClientClick]::ClientToScreen($h, [ref]$pt) | Out-Null
$scale = ([ClientClick]::GetDpiForWindow($h)) / 96.0
$sx = [int]($pt.X + $X * $scale)
$sy = [int]($pt.Y + $Y * $scale)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Mouse2 {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
}
"@
[Mouse2]::SetCursorPos($sx, $sy) | Out-Null
Start-Sleep -Milliseconds 120
[Mouse2]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[Mouse2]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Write-Output "clicked client($X,$Y) -> screen($sx,$sy) scale=$scale"
