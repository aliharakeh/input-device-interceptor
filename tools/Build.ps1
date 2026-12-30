<#
.SYNOPSIS
    Checks, tests and builds the app and puts it in publish/.
.DESCRIPTION
    Runs `blood pkg fetch`, `blood check`, `blood test` and `blood build` in blood/, then copies the program to
    publish/InputDeviceInterceptor.exe with vcruntime140.dll, which must stay beside it: Blood links the shared C++
    runtime, and Windows doesn't come with that.

    If the app is running from publish/, nothing is built or copied: choose Quit in the app or its tray menu first (it
    is never killed, because Quit is what restores touch input).

    Needs Blood 0.0.27, LLVM (clang and lld-link) and the Visual Studio C++ Build Tools with a Windows SDK.
#>
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$workspace = Join-Path $repoRoot 'blood'
$publish = Join-Path $repoRoot 'publish'
$target = Join-Path $publish 'InputDeviceInterceptor.exe'

function Assert-NotRunning {
    $running = Get-Process InputDeviceInterceptor -ErrorAction SilentlyContinue |
        Where-Object { -not $_.Path -or $_.Path -eq $target }
    if ($running) {
        throw 'publish/InputDeviceInterceptor.exe is running. Choose Quit in the app or its tray menu, then run this again.'
    }
}

function Invoke-Blood {
    & blood @args
    if ($LASTEXITCODE -ne 0) { throw "blood $args failed with exit code $LASTEXITCODE." }
}

Assert-NotRunning
Push-Location $workspace
try {
    New-Item -ItemType Directory -Force target/windows | Out-Null
    Invoke-Blood pkg fetch
    Invoke-Blood check
    Invoke-Blood test
    Invoke-Blood build idi.app.main -o target/windows/InputDeviceInterceptor.exe

    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    $runtime = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\vcruntime140.dll" |
        Sort-Object { $_.VersionInfo.FileVersionRaw } | Select-Object -Last 1
    if (-not $runtime) { throw 'Visual Studio has no vcruntime140.dll to ship (VC\Redist\MSVC).' }

    Assert-NotRunning
    New-Item -ItemType Directory -Force $publish | Out-Null
    Copy-Item -LiteralPath target/windows/InputDeviceInterceptor.exe -Destination $target -Force
    Copy-Item -LiteralPath $runtime.FullName -Destination $publish -Force
}
finally {
    Pop-Location
}

Write-Host 'Built publish/InputDeviceInterceptor.exe'
