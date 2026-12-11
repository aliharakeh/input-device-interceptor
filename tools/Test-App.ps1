<#
.SYNOPSIS
    Smoke checks of the built app: tray start, close to tray, single instance, Quit.
.DESCRIPTION
    Runs publish/InputDeviceInterceptor.exe (or -Exe) on the interactive desktop with the real input
    backend, but with APPDATA pointing at an empty temporary folder: your rules and touch-blocking
    preferences are not read or changed, and no administrator prompt can appear.

    Refuses to run while the app is already running. Logic, touch-session and view tests are in
    `cargo test` (run from rust/).
#>
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\publish\InputDeviceInterceptor.exe')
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
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    // The app's main window (not the tray or input helper windows).
    public static IntPtr Find(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            var title = new StringBuilder(256); GetWindowText(h, title, 256);
            var cls = new StringBuilder(256); GetClassName(h, cls, 256);
            if (owner == pid && title.ToString() == "Input Device Interceptor" && !cls.ToString().StartsWith("Rune") && !cls.ToString().StartsWith("InputDevice")) { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@

function Check([bool]$ok, [string]$what) {
    if (-not $ok) { throw "FAIL: $what" }
    Write-Host "PASS: $what"
}
function Wait-For([scriptblock]$condition, [int]$seconds = 15) {
    $until = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $until) {
        if (& $condition) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}
function Visible($process) {
    $h = [AppWindow]::Find($process.Id)
    return $h -ne [IntPtr]::Zero -and [AppWindow]::IsWindowVisible($h)
}

$appData = Join-Path ([System.IO.Path]::GetTempPath()) ('interceptor-test-' + [guid]::NewGuid())
New-Item -ItemType Directory $appData | Out-Null
$realAppData = $env:APPDATA
$env:APPDATA = $appData
try {
    # --quit-after runs the same Quit flow as the Quit button, so no run is ever force-killed.
    $app = Start-Process $Exe -ArgumentList '--quit-after', '20' -PassThru
    Check (Wait-For { Visible $app }) 'The window opens'
    Start-Sleep 2
    $cpu = $app.TotalProcessorTime
    Start-Sleep 5
    $app.Refresh()
    Write-Host ("INFO: CPU while open and idle: {0:n1}% of one core" -f (($app.TotalProcessorTime - $cpu).TotalSeconds / 5 * 100))
    [void][AppWindow]::PostMessage([AppWindow]::Find($app.Id), 0x10, [IntPtr]::Zero, [IntPtr]::Zero) # WM_CLOSE
    Check (Wait-For { -not (Visible $app) }) 'Close hides the window'
    Check (-not $app.HasExited) 'The app keeps running in the tray'
    $second = Start-Process $Exe -PassThru
    Check ($second.WaitForExit(15000) -and $second.ExitCode -eq 0) 'A second launch exits'
    Check (Wait-For { Visible $app }) 'The second launch shows the first window again'
    Check ($app.WaitForExit(40000) -and $app.ExitCode -eq 0) 'Quit exits cleanly'

    $app = Start-Process $Exe -ArgumentList '--startup', '--quit-after', '6' -PassThru
    Start-Sleep 3
    Check (-not $app.HasExited -and -not (Visible $app)) 'Windows startup (--startup) starts hidden in the tray'
    Check ($app.WaitForExit(30000) -and $app.ExitCode -eq 0) 'Quit exits cleanly from the tray'
}
finally {
    $env:APPDATA = $realAppData
    # Every launch above quits by itself; wait rather than kill.
    [void](Wait-For { -not (Get-Process InputDeviceInterceptor -ErrorAction SilentlyContinue) } 40)
    Remove-Item -Recurse -Force $appData -ErrorAction SilentlyContinue
}
