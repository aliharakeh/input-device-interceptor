# Blood rewrite progress

Each phase of [`blood-rewrite-plan.md`](blood-rewrite-plan.md) adds a short report here: what was done, what was
verified and how, and open issues.

| Phase | State |
|---|---|
| 0 Toolchain and spike | Works on Linux; **Windows gate open** |
| 1 Scaffold | Done except the first Windows build |
| 2 Core | Done |
| 3 to 9 | Not started |

## Phase 0: toolchain and spike

- Installed Blood 0.0.25 on Linux. A Windows build of the same version is published.
- A `ui` window with a Win32 import (`GetTickCount`) passes `blood check` and generates Windows x86-64 code.
- **Open:** nothing has been linked or run on Windows. Run `tools/Build-Blood.ps1` there, start
  `blood/target/InputDeviceInterceptor.exe`, and answer the questions listed under Phase 0 in the plan.
- Blood's packages have no tray icon support, so the tray will be our own Win32 code.

## Phase 1: scaffold

- `blood/` workspace with `idi.core` and `idi.app`, compiler version and dependencies pinned.
- `idi.app` opens one window showing a key description from the core and a dark theme switch. It is the program for the
  Phase 0 gate, not the start of the real UI. It has the app's icon and version info.
- `tools/Build-Blood.ps1` checks, tests and builds into `blood/target/`. **Not run yet** (it needs Windows).

## Phase 2: core

Ported from `rust/crates/core`: `tables`, `text`, `triggers`, `model`, `naming`, `decode`, `mapping`, `key_block`,
`touch`, `volume` and `store`, plus `guid`.

**Verified on Linux:** `blood check` passes, `blood lint` has no findings, 76 tests pass. The tests are the Rust ones
rewritten, including the JSON files written by the C# app. Windows code generation for the whole workspace succeeds.

Differences from the Rust core, all internal:

- `HidParser` and `TouchDriver` are services instead of trait objects. `HidParser` gets the device id, because one
  provider serves every device.
- Matching rules returns the rules themselves; the caller asks each one for its `action()`.
- Loading a file returns the value together with the problem, if any, so the app decides how to report it.
- A shortcut's modifiers are grouped in `Modifiers`. The JSON is unchanged.

**For later phases:** as in the Rust app, an invalid JSON file loads as defaults and the next save replaces it.
`Loaded.problem` makes it possible to warn or keep a copy first; decide in Phase 8.
