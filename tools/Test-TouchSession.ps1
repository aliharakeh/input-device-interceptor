$ErrorActionPreference = 'Stop'
$testDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('touch-session-test-' + [guid]::NewGuid())
New-Item -ItemType Directory $testDirectory | Out-Null
$env:DOTNET_CLI_HOME = Join-Path ([System.IO.Path]::GetTempPath()) 'input-interceptor-dotnet'
$mappingDirectory = [System.Security.SecurityElement]::Escape((Resolve-Path (Join-Path $PSScriptRoot '../Mapping')).Path)
@"
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>enable</Nullable>
  </PropertyGroup>
  <ItemGroup>
    <Compile Include="$mappingDirectory/TouchBlockSession.cs" Link="TouchBlockSession.cs" />
    <Compile Include="$mappingDirectory/TouchBlockStore.cs" Link="TouchBlockStore.cs" />
  </ItemGroup>
</Project>
"@ | Set-Content (Join-Path $testDirectory 'Checks.csproj')
@'
using InputDeviceInterceptor.Mapping;

static void Check(bool condition, string description)
{
    if (!condition) throw new Exception(description);
    Console.WriteLine("PASS: " + description);
}

var first = new BlockedCollection("first", "First device", "path1", "id1", Guid.NewGuid());
var second = new BlockedCollection("second", "Second device", "path2", "id2", Guid.NewGuid());
var state = new TouchBlockState { Collections = [first, second] };
var calls = new List<(string Operation, string[] Ids, bool Cloak)>();
bool succeed = true;
bool cloak = false;
Task<bool> Change(string operation, IReadOnlyList<string> ids, bool changeCloak)
{
    calls.Add((operation, ids.ToArray(), changeCloak));
    if (succeed && changeCloak) cloak = operation == "hide";
    return Task.FromResult(succeed);
}
TouchBlockSession NewSession() => new(state,
    (ids, toggle) => Change("hide", ids, toggle),
    (ids, toggle) => Change("unhide", ids, toggle), () => cloak);

var session = NewSession();
Check(await session.ApplyAsync([]) && await session.RestoreAsync([]) && calls.Count == 0,
    "Disconnected devices cause no driver operations");
Check(await session.ApplyAsync([first]) && calls[^1].Ids.SequenceEqual(new[] { "id1" }) && calls[^1].Cloak,
    "Startup applies only connected device preferences");
Check(state.CloakEnabledByApp && session.IsApplied(first) && !session.IsApplied(second),
    "Applied state and global hiding ownership are tracked separately from saved preferences");
int count = calls.Count;
Check(await session.ApplyAsync([first]) && calls.Count == count, "Repeated connection notifications do not reapply blocking");
await session.ApplyAsync([]);
Check(!session.IsApplied(first) && calls.Count == count, "Disconnect clears session state without touching the driver");
Check(await session.ApplyAsync([first]) && calls.Count == count + 1, "Reconnect reapplies the saved preference");
Check(await session.RestoreAsync([first]) && calls[^1].Operation == "unhide" && calls[^1].Cloak && calls[^1].Ids.SequenceEqual(new[] { "id1" }),
    "Quit restores only connected devices and releases global hiding owned by the app");
Check(state.Collections.SequenceEqual(new[] { first, second }) && !state.CloakEnabledByApp,
    "Quit preserves every device's saved blocking preference");
session = NewSession();
Check(await session.ApplyAsync([first]) && session.IsApplied(first), "Reopening reapplies the saved preference");
succeed = false;
Check(!await session.RestoreAsync([first]) && session.IsApplied(first) && state.CloakEnabledByApp,
    "Declined restoration reports failure and retains ownership for retry");
succeed = true;
Check(await session.RestoreAsync([first]), "Restoration can be retried successfully");
cloak = true;
session = NewSession();
Check(await session.ApplyAsync([second]) && !calls[^1].Cloak, "Existing global hiding is not claimed by the app");
Check(await session.RestoreAsync([second]) && !calls[^1].Cloak && cloak,
    "Quit leaves another application's global hiding enabled");
succeed = false;
session = NewSession();
Check(!await session.ApplyAsync([first]) && !session.IsApplied(first), "Failed blocking is never reported as applied");
succeed = true;
Check(await session.ApplyAsync([first]), "Failed blocking can be retried");
session.Forget([first]);
state.Collections.Remove(first);
count = calls.Count;
Check(await session.ApplyAsync([]) && calls.Count == count && !session.IsApplied(first),
    "Explicitly allowing a device removes its preference from future refreshes");
'@ | Set-Content (Join-Path $testDirectory 'Program.cs')
dotnet run --project (Join-Path $testDirectory 'Checks.csproj') -p:NuGetAudit=false --ignore-failed-sources
if ($LASTEXITCODE -ne 0) { throw 'Touch session checks failed.' }
