# Starts Arc on a Windows machine, does a few things with it and keeps pictures in look\.
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force look, run | Out-Null
Copy-Item ci\arc.exe run\arc.exe
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public class U {
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f,int x,int y,uint d,UIntPtr e);
 [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
}
'@
[U]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
$s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
"screen $($s.Width)x$($s.Height) os $([Environment]::OSVersion.Version)" | Tee-Object look\log.txt
function Shot($n) { $b = New-Object Drawing.Bitmap $s.Width, $s.Height; $g = [Drawing.Graphics]::FromImage($b); try { $g.CopyFromScreen(0,0,0,0,$b.Size); $b.Save("$pwd\look\$n.png") } catch { "shot $n failed: $_" | Add-Content look\log.txt }; $g.Dispose(); $b.Dispose() }
function GoTo($x,$y) { [U]::SetCursorPos($x,$y) | Out-Null; [U]::mouse_event(1,1,0,0,[UIntPtr]::Zero) }

function Grab() { $b = New-Object Drawing.Bitmap $s.Width, $s.Height; $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen(0,0,0,0,$b.Size); $g.Dispose(); $b }
function Film($n, $count) { $l = @(); $t = [Diagnostics.Stopwatch]::StartNew(); foreach ($i in 1..$count) { $l += ,@($t.ElapsedMilliseconds, (Grab)) }; foreach ($x in $l) { $x[1].Save("$pwd\look\$n-$('{0:d4}' -f [int]$x[0]).png"); $x[1].Dispose() } }
function Click($x,$y) { GoTo $x $y; Start-Sleep -Milliseconds 60; [U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 90; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
public class W {
 public delegate bool P(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
 [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint a, uint b, IntPtr c, uint d);
 public static void Anim() { SystemParametersInfo(0x1043, 0, (IntPtr)1, 3); }
 public struct R { public int l,t,r,b; }
 public static string List() { var o = new StringBuilder(); EnumWindows((h,l) => { if (IsWindowVisible(h)) { var c = new StringBuilder(99); GetClassName(h,c,99); R r; GetWindowRect(h, out r); if (c.ToString().StartsWith("Arc") || c.ToString()=="Notepad") o.AppendLine(c+" "+r.l+","+r.t+","+r.r+","+r.b); } return true; }, IntPtr.Zero); return o.ToString(); }
}
'@
function Note($t) { $t | Add-Content look\log.txt }
Get-Process WindowsTerminal, conhost, cmd -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | ForEach-Object { [W]::ShowWindow($_.MainWindowHandle, 6) | Out-Null }
Start-Sleep 1
Shot 00-before
Stop-Service w32time -ErrorAction SilentlyContinue; $now = Get-Date; Set-Date ($now.Date.AddHours($now.Hour).AddMinutes(58).AddSeconds(31)) | Out-Null; [W]::Anim(); $t0 = [Diagnostics.Stopwatch]::StartNew()
Start-Process run\arc.exe
Start-Sleep 8; Shot 01-started; Note ([W]::List())
$y = $s.Height - 45
foreach ($i in 0..4) { GoTo ([int]($s.Width/2 - 220 + 90*$i)) $y; Start-Sleep -Milliseconds 450; Shot "03-dock-$i" }
GoTo 30 300; Start-Sleep 1; Shot 03-dock-rest
$n = Start-Process notepad -PassThru; Start-Sleep 9
$h = (Get-Process notepad | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).MainWindowHandle
[W]::MoveWindow($h, 150, 80, 700, 420, $true) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1
Shot 04-notepad; Note ([W]::List())
# its own minimise button: press, hold a moment, let go
$r = New-Object W+R; [W]::GetWindowRect($h, [ref]$r) | Out-Null
GoTo ($r.r - 120) ($r.t + 16); Start-Sleep -Milliseconds 200; [U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 160; Shot 05-pressed; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
Film 05-genie 18; Start-Sleep 1; Shot 05-gone; Note ([W]::List())


$d = (([W]::List() -split "`n" | Where-Object { $_ -like 'ArcBar*' } | Select-Object -First 1) -replace 'ArcBar ','') -split ','
# at rest: 56 px of room at the end, then a pad and buttons of 58: start, files, edge, terminal, notepad
$x = [int]$d[0] + 56 + 6 + 58*4 + 29
GoTo $x $y; Start-Sleep -Milliseconds 400; Shot 06-before-back
[U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
Film 06-back 16; Start-Sleep 1; Shot 06-isback
# and minimise it from the dock
[U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
Film 06-dockmin 16; Start-Sleep 1
[U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
Film 06-return 20; Start-Sleep 1
GoTo 30 560
[W]::ShowWindow($h, 9) | Out-Null; Start-Sleep 1
[W]::ShowWindow($h, 3) | Out-Null; Start-Sleep 2; GoTo 300 300; Start-Sleep 1; Shot 07-maximized
GoTo 500 ($s.Height - 1); Start-Sleep 2; Shot 07-called; GoTo 300 300; Start-Sleep 1
Stop-Process -Id (Get-Process notepad).Id -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 1900; Shot 08-closed
Start-Sleep 7; GoTo 30 500
while ($t0.Elapsed.TotalSeconds -lt 88) { Start-Sleep 1 }
foreach ($i in 0..13) { Start-Sleep -Milliseconds 900; Shot ("09-visit-{0:d2}" -f $i) }
Start-Sleep 1; GoTo ([int]($s.Width/2)) 12; Start-Sleep 1; Shot 10-word-card
GoTo 30 300; Start-Sleep 11; GoTo ([int]($s.Width/2)) 12; Start-Sleep 2; Shot 11-open; GoTo 30 300; Start-Sleep 2
Get-Process arc -ErrorAction SilentlyContinue | Format-Table Id, CPU, @{n='MB';e={[int]($_.WorkingSet64/1MB)}}, @{n='private';e={[int]($_.PrivateMemorySize64/1MB)}} | Out-String | Add-Content look\log.txt
$a = (Get-Process arc | Measure-Object CPU -Sum).Sum; Start-Sleep 20; $b = (Get-Process arc | Measure-Object CPU -Sum).Sum; Note "idle CPU seconds in 20 s: $($b-$a)"
Get-ChildItem -Recurse run | Select-Object FullName, Length | Out-String -Width 200 | Add-Content look\log.txt
Get-ChildItem -Recurse run -Include *.txt, *.log, *.toml | Where-Object Name -ne words.txt | Copy-Item -Destination look
