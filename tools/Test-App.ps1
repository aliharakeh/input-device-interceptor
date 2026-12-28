<#
.SYNOPSIS
    Smoke checks of the built app: starting hidden, the tray, a second start, and the memory used while hidden.
.DESCRIPTION
    Starts the program with a settings folder of its own and ends it afterwards. Quit the app first.
#>
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\publish\InputDeviceInterceptor.exe'),
    [ValidateRange(3, 100)][int]$Rounds = 8,
    # Turn the ClearType setting on.
    [switch]$ClearType
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (Get-Process InputDeviceInterceptor -ErrorAction SilentlyContinue) {
    throw 'Input Device Interceptor is already running. Quit it first.'
}

Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class AppWindow {
    delegate bool EnumProc(IntPtr hwnd, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, int[] rect);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint flags);
    // The app's visible window, or zero.
    public static IntPtr Window(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            var title = new StringBuilder(256); GetWindowText(h, title, 256);
            if (owner != pid || title.ToString() != "Input Device Interceptor" || !IsWindowVisible(h)) return true;
            found = h; return false;
        }, IntPtr.Zero);
        return found;
    }
    public static string Place(int pid) { var r = new int[4]; GetWindowRect(Window(pid), r); return string.Join(",", r); }
    public static void Move(int pid) { SetWindowPos(Window(pid), IntPtr.Zero, 60, 40, 940, 660, 4); }
    public static void Close(int pid) { PostMessage(Window(pid), 0x10, IntPtr.Zero, IntPtr.Zero); }
    // What the taskbar sends for a click on the icon: WM_TRAY with NIN_SELECT.
    public static void ClickTray() { PostMessage(FindWindow("InputDeviceInterceptor.Shell", null), 0x8001, IntPtr.Zero, (IntPtr)0x400); }
}
'@

function Check([bool]$ok, [string]$what) {
    if (-not $ok) { throw "FAIL: $what" }
    Write-Host "PASS: $what"
}
function Wait-For([scriptblock]$condition, [int]$seconds = 20) {
    $until = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $until) {
        if (& $condition) { return $true }
        Start-Sleep -Milliseconds 100
    }
    return $false
}
function Visible { [AppWindow]::Window($app.Id) -ne [IntPtr]::Zero }
function Memory([string]$when) {
    Start-Sleep 2
    $app.Refresh()
    Write-Host ('MEMORY {0}: {1:n1} MB in use, {2:n1} MB reserved' -f $when, ($app.WorkingSet64 / 1MB), ($app.PrivateMemorySize64 / 1MB))
    return @{ used = $app.WorkingSet64 / 1MB; reserved = $app.PrivateMemorySize64 / 1MB }
}

$appData = Join-Path ([System.IO.Path]::GetTempPath()) ('interceptor-test-' + [guid]::NewGuid())
New-Item -ItemType Directory $appData | Out-Null
if ($ClearType) {
    $folder = New-Item -ItemType Directory (Join-Path $appData 'InputDeviceInterceptor')
    Set-Content (Join-Path $folder 'settings.json') '{ "ClearType": true }'
}
$realAppData = $env:APPDATA
$env:APPDATA = $appData
$app = $null
try {
    $app = Start-Process $Exe -ArgumentList '--startup' -PassThru
    $null = $app.Handle
    $start = Memory 'started hidden'
    Check (-not $app.HasExited -and -not (Visible)) 'Starting at sign-in shows no window'
    [AppWindow]::ClickTray()
    Check (Wait-For { Visible }) 'A click on the tray icon opens the window'
    $open = Memory 'window open'
    Check ($start.reserved -lt $open.reserved / 2) 'Without a window it needs less than half the memory'
    [AppWindow]::Move($app.Id)
    Start-Sleep 1
    $place = [AppWindow]::Place($app.Id)
    $second = $null
    foreach ($i in 1..$Rounds) {
        [AppWindow]::Close($app.Id)
        if (-not (Wait-For { -not (Visible) })) { throw 'FAIL: Closing hides the window' }
        $hidden = Memory "hidden, round $i"
        # The driver keeps a little more from the second window on, once.
        if ($i -eq 2) { $second = $hidden }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        [AppWindow]::ClickTray()
        if (-not (Wait-For { Visible })) { throw 'FAIL: The window comes back' }
        Write-Host "back after $($clock.ElapsedMilliseconds) ms"
        Start-Sleep 1
        $now = [AppWindow]::Place($app.Id)
        if ($now -ne $place) { throw "FAIL: The window was at $place and came back at $now." }
    }
    Check $true 'Closing hides the window, and it comes back where it was'
    [AppWindow]::Close($app.Id)
    if (-not (Wait-For { -not (Visible) })) { throw 'FAIL: Closing hides the window' }
    $other = Start-Process $Exe -PassThru
    $null = $other.Handle
    Check ($other.WaitForExit(15000) -and $other.ExitCode -eq 0) 'A second start leaves again'
    Check (Wait-For { Visible }) 'and shows the window of the first'
    Check ($hidden.reserved -lt $open.reserved * 0.75 -and $hidden.used -lt $open.used / 2) 'Hiding frees memory'
    Check ($hidden.reserved -lt $second.reserved + 2 * ($Rounds - 2)) 'Hiding again and again needs no more memory'
}
finally {
    $env:APPDATA = $realAppData
    # The settings folder has no blocked devices, so nothing is blocked that would have to be given back.
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    Remove-Item -Recurse -Force $appData -ErrorAction SilentlyContinue
}
