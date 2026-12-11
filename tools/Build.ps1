<#
.SYNOPSIS
    Builds the app and puts it in publish/.
.DESCRIPTION
    Runs `cargo build --release` in rust/ and copies the executable to publish/InputDeviceInterceptor.exe.
    The fonts and icon are embedded, so the executable is all there is to copy.

    If the app is running from publish/, nothing is built or copied: choose Quit in the app or its tray
    menu first (the process is never killed, because Quit is what restores touch input).
#>
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$publish = Join-Path $repoRoot 'publish'
$target = Join-Path $publish 'InputDeviceInterceptor.exe'

function Assert-NotRunning {
    $running = Get-Process InputDeviceInterceptor -ErrorAction SilentlyContinue |
        Where-Object { -not $_.Path -or $_.Path -eq $target }
    if ($running) {
        throw 'publish/InputDeviceInterceptor.exe is running. Choose Quit in the app or its tray menu, then run this again.'
    }
}

Assert-NotRunning

Push-Location (Join-Path $repoRoot 'rust')
try {
    & cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE." }
}
finally {
    Pop-Location
}

Assert-NotRunning
New-Item -ItemType Directory -Force $publish | Out-Null
Copy-Item -LiteralPath (Join-Path $repoRoot 'rust/target/release/InputDeviceInterceptor.exe') -Destination $target -Force

Write-Host 'Built publish/InputDeviceInterceptor.exe'
