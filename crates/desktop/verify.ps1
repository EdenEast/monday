# Automated smoke test for monday-desktop on Windows. Drives the app with
# synthetic key presses and window messages, then asserts on its stderr log.
# Adapted from spike S1's verify.ps1. Usage, from the repo root after
# `cargo build -p monday-desktop`:
#   powershell -ExecutionPolicy Bypass -File crates\desktop\verify.ps1 [-Exe path] [-OutDir dir] [-Models dir]
# The app runs on a fresh data folder under -OutDir (MONDAY_DATA_DIR). The
# models are hard-linked in from -Models, which must hold downloaded models
# on the same drive (default: the real data folder's models).
param(
    [string]$Exe = "$PSScriptRoot\..\..\target\debug\monday-desktop.exe",
    [string]$OutDir = "$env:TEMP\monday-desktop-verify",
    [string]$Models = "$env:LOCALAPPDATA\Monday\models"
)
$ErrorActionPreference = 'Stop'
# A stale instance would hold the single-instance lock and the hotkey.
Get-Process monday-desktop -ErrorAction SilentlyContinue | Stop-Process -Force
New-Item -ItemType Directory -Force $OutDir | Out-Null
$log = Join-Path $OutDir 'stderr.log'
$log2 = Join-Path $OutDir 'second-instance.log'

# A fresh data folder with the models linked in, so meeting ids start at 1.
$data = Join-Path $OutDir 'data'
if (Test-Path $data) { Remove-Item -Recurse -Force $data }
if (-not (Test-Path (Join-Path $Models 'asr\encoder-model.int8.onnx'))) {
    Write-Host "FAIL  no models in $Models; run monday-cli models download, or pass -Models"
    exit 1
}
Get-ChildItem $Models -Recurse -File | Where-Object { $_.Extension -ne '.part' } | ForEach-Object {
    $target = Join-Path (Join-Path $data 'models') $_.FullName.Substring($Models.TrimEnd('').Length + 1)
    New-Item -ItemType Directory -Force (Split-Path $target) | Out-Null
    New-Item -ItemType HardLink -Path $target -Target $_.FullName | Out-Null
}
$env:MONDAY_DATA_DIR = $data

Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class Drive {
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    delegate bool EnumProc(IntPtr hwnd, IntPtr lp);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr lp);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder s, int n);

    public static void Key(byte vk) { keybd_event(vk, 0, 0, UIntPtr.Zero); keybd_event(vk, 0, 2, UIntPtr.Zero); }
    // Ctrl+Alt+<letter>, as global-hotkey sees a real key press.
    public static void Chord(char letter) {
        const uint UP = 2; byte ctrl = 0x11, alt = 0x12, key = (byte)letter;
        keybd_event(ctrl, 0, 0, UIntPtr.Zero); keybd_event(alt, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 0, UIntPtr.Zero);  keybd_event(key, 0, UP, UIntPtr.Zero);
        keybd_event(alt, 0, UP, UIntPtr.Zero); keybd_event(ctrl, 0, UP, UIntPtr.Zero);
    }
    public static IntPtr[] VisibleWindows(uint pid) {
        var found = new List<IntPtr>();
        EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) found.Add(h); return true; }, IntPtr.Zero);
        return found.ToArray();
    }
    public static IntPtr FindClass(uint pid, string cls) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p);
            var name = new System.Text.StringBuilder(256); GetClassName(h, name, 256);
            if (p == pid && name.ToString() == cls) { found = h; return false; } return true; }, IntPtr.Zero);
        return found;
    }
    // tray-icon's hidden window gets WM_USER_TRAYICON (6002) with the mouse message in lParam.
    public static void TrayMouse(IntPtr tray, int mouseMsg) { PostMessage(tray, 6002, IntPtr.Zero, (IntPtr)mouseMsg); }
    public static bool IsVisible(IntPtr h) { return IsWindowVisible(h); }
    public static void Close(IntPtr h) { PostMessage(h, 0x0010 /* WM_CLOSE */, IntPtr.Zero, IntPtr.Zero); }
}
'@

$failures = 0
function Check($name, $ok) {
    if ($ok) { Write-Host "PASS  $name" } else { Write-Host "FAIL  $name"; $script:failures++ }
}
function LogText { Get-Content $log -Raw }
function Lines($pattern) { @(Select-String -Path $log -Pattern $pattern).Count }

# Not -WindowStyle Hidden: Windows applies that show-state to the first window
# the process shows, which would hide the GPUI window opened later.
$p = Start-Process $Exe -PassThru -RedirectStandardError $log -NoNewWindow
$null = $p.Handle  # cache the handle, or ExitCode reads back empty after exit
Start-Sleep 3
$p.Refresh()
Check 'process alive after start' (-not $p.HasExited)
Check 'no visible window at start' ((([Drive]::VisibleWindows($p.Id)).Count) -eq 0)
Check 'logged ready' ((LogText) -match 'ready: tray icon only')

# Single-instance guard: a second copy exits at once with a failure code.
$second = Start-Process $Exe -PassThru -RedirectStandardError $log2 -NoNewWindow
$null = $second.Handle
$secondExited = $second.WaitForExit(5000)
Check 'second instance exited' $secondExited
if ($secondExited) { Check "second instance exit code 1 (got $($second.ExitCode))" ($second.ExitCode -eq 1) }
else { Stop-Process -Id $second.Id -Force }
Check 'second instance logged already running' ((Get-Content $log2 -Raw) -match 'already running')

# Hotkey toggles recording through the real engine.
[Drive]::Chord('R'); Start-Sleep 1
Check 'hotkey started meeting 1' ((LogText) -match 'Engine\(RecordingStarted \{ meeting: MeetingId\(1\) \}\)')
[Drive]::Chord('R'); Start-Sleep 1
Check 'hotkey stopped meeting 1' ((LogText) -match 'Engine\(RecordingStopped \{ meeting: MeetingId\(1\) \}\)')
# Transcription drains, then diarization runs with the real models.
$deadline = (Get-Date).AddSeconds(30)
while ((Get-Date) -lt $deadline -and -not ((LogText) -match 'MeetingReady \{ meeting: MeetingId\(1\)')) { Start-Sleep 1 }
Check 'meeting 1 processed and ready' ((LogText) -match 'Engine\(Processing \{ meeting: MeetingId\(1\)')
Check 'meeting 1 ready' ((LogText) -match 'Engine\(MeetingReady \{ meeting: MeetingId\(1\) \}\)')
Check 'no engine errors from hotkey toggling' ((Lines 'engine error') -eq 0)

# Tray left click opens the window, once.
$tray = [Drive]::FindClass($p.Id, 'tray_icon_app')
Check 'found tray-icon hidden window' ($tray -ne [IntPtr]::Zero)
$WM_LBUTTONUP = 0x202; $WM_RBUTTONUP = 0x205
$VK_DOWN = 0x28; $VK_RETURN = 0x0D
[Drive]::TrayMouse($tray, $WM_LBUTTONUP); Start-Sleep 2
$windows = [Drive]::VisibleWindows($p.Id)
Check 'tray click opened one window' ($windows.Count -eq 1)
[Drive]::TrayMouse($tray, $WM_LBUTTONUP); Start-Sleep 1
Check 'second click focused, no new window' ((([Drive]::VisibleWindows($p.Id)).Count) -eq 1)

# Closing the window keeps the app running.
if ($windows.Count -ge 1) { [Drive]::Close($windows[0]) }; Start-Sleep 1
$p.Refresh()
Check 'process alive with zero windows' (-not $p.HasExited)
Check 'logged window closed, 0 left' ((LogText) -match 'closed; 0 window\(s\) left')

# Tray menu items: Open window, Start/Stop recording, Settings, separator, Quit.
function PickMenuItem($downs) {
    [Drive]::TrayMouse($tray, $WM_RBUTTONUP); Start-Sleep -Milliseconds 700
    1..$downs | ForEach-Object { [Drive]::Key($VK_DOWN) }; [Drive]::Key($VK_RETURN); Start-Sleep 1
}
PickMenuItem 3
$settingsWindows = [Drive]::VisibleWindows($p.Id)
Check 'menu "Settings" opened the settings window' (((LogText) -match 'settings window .* opened') -and $settingsWindows.Count -eq 1)
if ($settingsWindows.Count -ge 1) { [Drive]::Close($settingsWindows[0]) }; Start-Sleep 1
PickMenuItem 2
Check 'menu "Start recording" started meeting 2' ((LogText) -match 'Engine\(RecordingStarted \{ meeting: MeetingId\(2\) \}\)')

# Quit from the menu while recording: the engine stops the meeting and is joined.
$sw = [Diagnostics.Stopwatch]::StartNew()
PickMenuItem 4
$exited = $p.WaitForExit(5000)
Check "process exited after menu quit ($($sw.ElapsedMilliseconds) ms incl. 1 s wait)" $exited
$text = LogText
Check 'quit ran the on_app_quit hook' ($text -match 'quitting: stopping engine thread')
Check 'engine thread joined' ($text -match 'engine thread joined')
Check 'run loop returned' ($text -match 'run loop returned')
if ($exited) { Check "exit code 0 (got $($p.ExitCode))" ($p.ExitCode -eq 0) }
else { Stop-Process -Id $p.Id -Force }

# First run: with no models, the app starts the download and shows its
# progress in the window. Quit before it gets far.
$fresh = Join-Path $OutDir 'fresh'
if (Test-Path $fresh) { Remove-Item -Recurse -Force $fresh }
$env:MONDAY_DATA_DIR = $fresh
$log3 = Join-Path $OutDir 'first-run.log'
$p = Start-Process $Exe -PassThru -RedirectStandardError $log3 -NoNewWindow
$null = $p.Handle
Start-Sleep 4
$first = Get-Content $log3 -Raw
Check 'first run starts the model download' ($first -match 'models missing: downloading')
Check 'first run shows download progress' ($first -match 'Engine\(ModelDownload')
Check 'first run opened the window' ((([Drive]::VisibleWindows($p.Id)).Count) -eq 1)
$tray = [Drive]::FindClass($p.Id, 'tray_icon_app')
PickMenuItem 4
$exited = $p.WaitForExit(10000)
Check 'quit during the download exits' $exited
if (-not $exited) { Stop-Process -Id $p.Id -Force }

Write-Host "log: $log"
Write-Host "$failures failure(s)"
exit $failures
