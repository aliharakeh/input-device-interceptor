<#
.SYNOPSIS
    Builds the Blood version of the app (rewrite in progress) into blood/target/.
.DESCRIPTION
    Runs `blood pkg fetch`, `blood check`, `blood test` and `blood build` in blood/. It never touches
    publish/, which holds the Rust app until the switchover (see docs/blood-rewrite-plan.md).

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
    New-Item -ItemType Directory -Force target | Out-Null
    Invoke-Blood pkg fetch
    Invoke-Blood check
    Invoke-Blood test
    Invoke-Blood build idi.app.main -o target/InputDeviceInterceptor.exe
}
finally {
    Pop-Location
}

Write-Host 'Built blood/target/InputDeviceInterceptor.exe'
