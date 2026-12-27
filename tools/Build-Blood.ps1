<#
.SYNOPSIS
    Builds the Blood version of the app (rewrite in progress) into blood/target/windows/.
.DESCRIPTION
    Runs `blood pkg fetch`, `blood check`, `blood test` and `blood build` in blood/. It never touches
    publish/, which holds the Rust app until the switchover (see docs/blood-rewrite-plan.md).

    The result is the program and vcruntime140.dll, which must stay beside it: Blood links the shared C++ runtime, and
    Windows doesn't come with that.

    Needs Blood 0.0.25, LLVM (clang and lld-link) and the Visual Studio C++ Build Tools with a Windows SDK.
#>
$ErrorActionPreference = 'Stop'

$workspace = Join-Path (Split-Path -Parent $PSScriptRoot) 'blood'

function Invoke-Blood {
    & blood @args
    if ($LASTEXITCODE -ne 0) { throw "blood $args failed with exit code $LASTEXITCODE." }
}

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
    Copy-Item -LiteralPath $runtime.FullName -Destination target/windows/ -Force
}
finally {
    Pop-Location
}

Write-Host 'Built blood/target/windows/InputDeviceInterceptor.exe'
