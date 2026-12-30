// A drag made with Windows' own mouse. Playwright's drags are made inside the page, so they pass even where a real
// drag, which goes through Windows, would not. It moves the computer's pointer, so the journey uses it only on
// GitHub's machines (journey.mjs).

import { execFileSync } from "node:child_process";

// realDrag drags between two points of the app's page (CSS pixels, scale = devicePixelRatio) in the window of process pid.
export function realDrag(pid, from, to, scale) {
  const px = (p) => `${Math.round(p.x * scale)}, ${Math.round(p.y * scale)}`;
  const script = `
Add-Type -Namespace W -Name M -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct P { public int X; public int Y; }
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint f);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
'@
[void][W.M]::SetProcessDPIAware()
$h = (Get-Process -Id ${pid}).MainWindowHandle
[void][W.M]::SetWindowPos($h, [IntPtr](-1), 0, 0, 0, 0, 3)
[void][W.M]::SetForegroundWindow($h)
$o = New-Object 'W.M+P'
[void][W.M]::ClientToScreen($h, [ref]$o)
function Go($x, $y) { [void][W.M]::SetCursorPos($o.X + $x, $o.Y + $y); [W.M]::mouse_event(1, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
$a = @(${px(from)}); $b = @(${px(to)})
Go $a[0] $a[1]; Start-Sleep -Milliseconds 200
[W.M]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
foreach ($i in 1..25) { Go ([int]($a[0] + ($b[0] - $a[0]) * $i / 25)) ([int]($a[1] + ($b[1] - $a[1]) * $i / 25)) }
Start-Sleep -Milliseconds 300
[W.M]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
[void][W.M]::SetWindowPos($h, [IntPtr](-2), 0, 0, 0, 0, 3)
`;
  execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-EncodedCommand", Buffer.from(script, "utf16le").toString("base64")], { stdio: ["ignore", "ignore", "inherit"], timeout: 60000 });
}
