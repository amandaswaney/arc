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
New-Item -ItemType Directory -Force run\data | Out-Null; Copy-Item ci\old.toml run\data\config.toml
Start-Process run\arc.exe; Start-Sleep 8; $y = $s.Height - 45; GoTo 30 300; Start-Sleep 1; Shot 01-upgraded
$d = (([W]::List() -split "`n" | Where-Object { $_ -like 'ArcBar*' } | Select-Object -First 1) -replace 'ArcBar ','') -split ','
GoTo ([int]$d[0]+56+35) $y; Start-Sleep -Milliseconds 300; [U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep 2; Shot 02-start
[System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1
Start-Process notepad; Start-Sleep 10; $h = (Get-Process notepad | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).MainWindowHandle
GoTo 30 300; Get-Process notepad | ForEach-Object { $_.CloseMainWindow() | Out-Null }; Start-Sleep 2; Shot 03-closed
Click ([int]($s.Width/2)+100) 22; Start-Sleep 3; Shot 04-reopened; Note ([W]::List())
GoTo ([int]$d[0]+56+35) $y; Start-Sleep -Milliseconds 400; [U]::mouse_event(8,0,0,0,[UIntPtr]::Zero); [U]::mouse_event(16,0,0,0,[UIntPtr]::Zero); Start-Sleep 1; Shot 05-menu
Start-Process run\arc.exe -ArgumentList '--settings'; Start-Sleep 4; Shot 06-settings
Get-Process arc -ErrorAction SilentlyContinue | Format-Table Id, CPU, @{n='MB';e={[int]($_.WorkingSet64/1MB)}} | Out-String | Add-Content look\log.txt
Get-ChildItem run\data, run\crash-reports | Select-Object Name, Length | Out-String | Add-Content look\log.txt
Get-ChildItem -Recurse run -Include *.txt, *.log, *.toml | Where-Object Name -ne words.txt | Copy-Item -Destination look
