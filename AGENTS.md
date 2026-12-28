# Build and output location

This is an app for Windows and Linux written in [Blood](https://github.com/anomalyco/blood) (workspace in `blood/`). Run
commands from the repository root unless told otherwise.

Workspace: `blood/core` = `idi.core` (pure logic), `blood/platform` = `idi.platform` (everything that talks to the
system), `blood/app` = `idi.app` (UI). Design notes are in `docs/blood-rewrite-plan.md`, and
`docs/blood-rewrite-progress.md` says what is verified and what is missing: keep both up to date. The app replaced one in
Rust, whose history is in `docs/rust-rewrite-plan.md` and `docs/rust-rewrite-progress.md`; its code is in the Git history.

Code for one system lives in `blood/platform/linux_*` or `windows_*` files; everything else must work on both.

## Checks

Run from `blood/`; all must pass with no findings. In a fresh clone, run `blood pkg fetch` first:

```powershell
blood check
blood lint
blood test
```

After changing `blood/platform/win/`, also run `tools/check-windows-shim.sh` (Linux, with MinGW and Wine). After changing
Windows code on Linux, make sure `blood build idi.app.main --emit-ir --target x86_64-pc-windows-msvc -o target/ir-win`
succeeds.

`.github/workflows/blood.yml` builds, tests and starts the app on both systems for each push that touches it. A new Blood
version goes into `blood/workspace.blood` and, with its checksums, into that workflow.

## Always use the same app location

After completing code changes on Windows, build the runnable app into **`publish/` in this repository**:

```powershell
./tools/Build.ps1
```

It checks, tests and builds in `blood/` and copies the exe and `vcruntime140.dll` to `publish/`. The executable the
user runs and links to must always be:

```text
publish/InputDeviceInterceptor.exe
```

All documented paths and shared build links must be relative to the repository root; do not include
machine-specific absolute paths. Ship the exe together with `vcruntime140.dll`.
`publish/` and `blood/target/` are ignored by Git; do not commit build artifacts.

- Do not deliver Windows builds from `blood/target/` or newly named output folders.
- If the executable is locked, quit the running app using **Quit** in the app or tray menu, then rebuild.
  Closing the window only hides it to the tray. Do not work around a lock by changing folders.
- Do not forcibly terminate the app: graceful Quit restores touch input. If you cannot quit it gracefully,
  tell the user to choose Quit and report that the canonical build is blocked until it exits.
- After a successful build, verify `publish/InputDeviceInterceptor.exe` exists and link that exact file in the
  final response. Do not claim it is updated if the build failed.
- On Linux, `tools/build-linux.sh` builds into `blood/target/linux/`. A Windows program can't be made there: the workflow
  makes one for each push, so link its run and say that `publish/` was not updated.
