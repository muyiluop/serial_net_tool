param(
    [int]$Width = 1520,
    [int]$Height = 980,
    [string]$OutFile = "shot.png",
    [string]$Profile = "$env:TEMP\snt_docs",
    [int]$WaitSeconds = 4
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class ResizeCap {
  public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lp);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

  public static IntPtr FindBiggest(uint target) {
    IntPtr best = IntPtr.Zero; long bestArea = 0;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid == target && IsWindowVisible(h)) {
        var sb = new StringBuilder(256); GetWindowTextW(h, sb, 256);
        if (sb.Length == 0) return true;
        RECT r; GetWindowRect(h, out r);
        long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
        if (area > bestArea) { bestArea = area; best = h; }
      }
      return true;
    }, IntPtr.Zero);
    return best;
  }
}
"@

[ResizeCap]::SetProcessDpiAwarenessContext([IntPtr]-4) | Out-Null

$proc = Get-Process serial_net_tool -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $proc) {
    $env:USERPROFILE = $Profile
    $exe = Join-Path (Split-Path $PSScriptRoot -Parent) "target\debug\serial_net_tool.exe"
    $proc = Start-Process -FilePath $exe -PassThru
    Start-Sleep -Seconds $WaitSeconds
}

$h = [ResizeCap]::FindBiggest([uint32]$proc.Id)
if ($h -eq [IntPtr]::Zero) { throw "window not found" }
# 移动到 0,0 并调整外框尺寸（含标题栏/边框，约 16x31 的余量）
[ResizeCap]::SetWindowPos($h, [IntPtr](-1), 0, 0, $Width, $Height, 0x0040) | Out-Null
[ResizeCap]::SetWindowPos($h, [IntPtr](-2), 0, 0, 0, 0, 0x0003) | Out-Null
Start-Sleep -Milliseconds 1200

$r = New-Object ResizeCap+RECT
[ResizeCap]::GetWindowRect($h, [ref]$r) | Out-Null
$w = $r.Right - $r.Left
$ht = $r.Bottom - $r.Top
$bmp = New-Object System.Drawing.Bitmap $w, $ht
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
[ResizeCap]::PrintWindow($h, $hdc, 2) | Out-Null
$g.ReleaseHdc($hdc)
$g.Dispose()
$bmp.Save($OutFile, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "captured ${w}x${ht} -> $OutFile (pid $($proc.Id))"
