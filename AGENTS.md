# Build and output location

This is a Windows app written in Rust (Cargo workspace in `rust/`, UI on Rune). Build on Windows with the MSVC
Rust toolchain. Run commands from the repository root.

Workspace: `rust/crates/core` = `idi-core` (pure logic), `rust/crates/platform` = `idi-platform` (Win32/WinRT),
`rust/app` = `input-device-interceptor` (UI, binary `InputDeviceInterceptor`). Design notes and the history of
the rewrite from C# are in `docs/rust-rewrite-plan.md` and `docs/rust-rewrite-progress.md`.

## Blood rewrite (in progress)

`blood/` is a rewrite of the app in [Blood](https://github.com/anomalyco/blood). Follow `docs/blood-rewrite-plan.md` and
report in `docs/blood-rewrite-progress.md`. The Rust app is still the one that ships: until the switchover phase,
leave `rust/` alone and never put a Blood build in `publish/`. `tools/Build-Blood.ps1` builds into `blood/target/`,
which is ignored by Git and not a deliverable.

Run from `blood/`; all must pass with no findings:

```powershell
blood check
blood lint
blood test
```

## Checks

Run from `rust/`; all must pass for the crates you touch:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Always use the same app location

After completing code changes, build the runnable app into **`publish/` in this repository**:

```powershell
./tools/Build.ps1
```

It runs `cargo build --release` in `rust/` and copies the exe to `publish/`. The executable the user runs and
links to must always be:

```text
publish/InputDeviceInterceptor.exe
```

All documented paths and shared build links must be relative to the repository root; do not include
machine-specific absolute paths. The fonts and icon are embedded, so the exe is the only file needed.
`publish/` and `rust/target/` are ignored by Git; do not commit build artifacts.

- Do not deliver builds from `rust/target/` or newly named output folders.
- If the executable is locked, quit the running app using **Quit** in the app or tray menu, then rebuild.
  Closing the window only hides it to the tray. Do not work around a lock by changing folders.
- Do not forcibly terminate the app: graceful Quit restores touch input. If you cannot quit it gracefully,
  tell the user to choose Quit and report that the canonical build is blocked until it exits.
- After a successful build, verify `publish/InputDeviceInterceptor.exe` exists and link that exact file in the
  final response. Do not claim it is updated if the build failed.
