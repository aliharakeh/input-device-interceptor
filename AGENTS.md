# Build and output location

This is a Windows WPF app. Build on Windows with the .NET 10 SDK.
Run commands from the repository root.

## Always use the same app location

After completing code changes, build the runnable app into **`publish/` in this repository**:

```powershell
dotnet build .\InputDeviceInterceptor.csproj -c Release -o .\publish
```

The executable the user runs and links to must always be:

```text
publish/InputDeviceInterceptor.exe
```

All documented paths and shared build links must be relative to the repository root; do not include
machine-specific absolute paths.
Keep all accompanying DLLs and runtime files in `publish/` alongside the executable.
The folder is already ignored by Git; do not commit build artifacts.

- Do not deliver builds from `bin/Debug`, `bin/Release`, temporary directories, or newly named output folders.
- Tests may build their own intermediates, but finish by building the app into `publish/` again.
- If the executable is locked, quit the running app using **Quit** in the app or tray menu, then rebuild into
  `publish/`. Closing the window may only hide it to the tray. Do not work around a lock by changing folders.
- Do not forcibly terminate the app: graceful Quit restores touch input. If you cannot quit it gracefully,
  tell the user to choose Quit and report that the canonical build is blocked until it exits.
- After a successful build, verify `publish/InputDeviceInterceptor.exe` exists and link that exact file in the
  final response. Do not claim it is updated if the build failed.

## Optional self-contained distribution

When a self-contained single-file build is explicitly needed, use the **same output folder and executable path**:

```powershell
dotnet publish .\InputDeviceInterceptor.csproj -c Release -r win-x64 --self-contained -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o .\publish
```

If the sandbox blocks .NET's first-run files under the user profile, set `DOTNET_CLI_HOME` to a temporary
directory rather than changing the app output location. Reuse the existing NuGet package cache if restoring.
