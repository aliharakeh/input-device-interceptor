//! HidHide (<https://github.com/nefarius/HidHide>): a filter driver that hides HID devices from Windows and from
//! every app except the ones on its allowed list. Port of `Mapping/HidHide.cs`.
//!
//! Reading its state ([`cloak_state`], [`hidden_devices`]) runs `HidHideCLI.exe` unelevated. Changing it ([`hide`],
//! [`unhide`]) runs one elevated PowerShell (a single UAC prompt) that calls the CLI and then restarts each
//! collection with `pnputil /restart-device`, so Windows lets go of (or picks up again) the device. The result is
//! verified by re-reading `--dev-list`.

/// Where the "Get HidHide" button points.
pub const DOWNLOAD_URL: &str = "https://github.com/nefarius/HidHide/releases/latest";

/// PowerShell single-quoted literal (safe for the `&` and braces in device instance ids): `'` doubles.
pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// CLI arguments for [`hide`] (each with a leading space, as in C#): `--dev-hide` per id, `--app-reg` for this exe,
/// then `--cloak-on` if asked.
pub fn hide_args(instance_ids: &[String], app_path: &str, turn_cloak_on: bool) -> String {
    let mut args = String::new();
    for id in instance_ids {
        args.push_str(&format!(" --dev-hide {}", quote(id)));
    }
    args.push_str(&format!(" --app-reg {}", quote(app_path)));
    if turn_cloak_on {
        args.push_str(" --cloak-on");
    }
    args
}

/// CLI arguments for [`unhide`]: `--dev-unhide` per id, then `--cloak-off` if asked.
pub fn unhide_args(instance_ids: &[String], turn_cloak_off: bool) -> String {
    let mut args = String::new();
    for id in instance_ids {
        args.push_str(&format!(" --dev-unhide {}", quote(id)));
    }
    if turn_cloak_off {
        args.push_str(" --cloak-off");
    }
    args
}

/// The elevated script: the CLI call, one `pnputil /restart-device` per id, then `exit 0`. CLI exit codes aren't
/// relied on (e.g. re-hiding an already hidden device); the state is verified afterwards.
pub fn elevated_script(cli: &str, cli_args: &str, restart_ids: &[String]) -> String {
    let mut script = format!("& {}{}\n", quote(cli), cli_args);
    for id in restart_ids {
        script.push_str(&format!("pnputil /restart-device {} | Out-Null\n", quote(id)));
    }
    script.push_str("exit 0\n");
    script
}

/// `powershell.exe -EncodedCommand` payload: base64 of the UTF-16LE script.
pub fn encode_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64(&bytes)
}

/// The arguments given to `powershell.exe`.
pub fn powershell_parameters(script: &str) -> String {
    format!(
        "-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {}",
        encode_command(script)
    )
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `--cloak-state` output → whether hiding is on (C#: `output.Contains("--cloak-on")`).
pub fn parse_cloak_state(output: &str) -> bool {
    output.contains("--cloak-on")
}

/// `--dev-list` output → hidden instance ids: lines (trimmed, non-empty) starting with `--dev-hide`, the rest
/// trimmed and stripped of surrounding `"`.
pub fn parse_dev_list(output: &str) -> Vec<String> {
    output
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty() && line.starts_with("--dev-hide"))
        .map(|line| line["--dev-hide".len()..].trim().trim_matches('"').to_owned())
        .collect()
}

/// Decodes CLI output: UTF-16LE if it has a BOM or NUL bytes, otherwise UTF-8 (lossy).
pub fn decode_output(bytes: &[u8]) -> String {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 2 && bytes.contains(&0));
    if utf16 {
        let body = bytes.strip_prefix(&[0xFF, 0xFE][..]).unwrap_or(bytes);
        let units: Vec<u16> = body.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn contains_ignore_case(list: &[String], id: &str) -> bool {
    let id = id.to_uppercase();
    list.iter().any(|h| h.to_uppercase() == id)
}

/// After [`hide`]: every id is on the hidden list (case-insensitive).
pub fn all_hidden(hidden: &[String], instance_ids: &[String]) -> bool {
    instance_ids.iter().all(|id| contains_ignore_case(hidden, id))
}

/// After [`unhide`]: no id is on the hidden list (case-insensitive).
pub fn none_hidden(hidden: &[String], instance_ids: &[String]) -> bool {
    !instance_ids.iter().any(|id| contains_ignore_case(hidden, id))
}

/// [`idi_core::touch::TouchDriver`] over the real HidHide (UAC prompt on each change).
#[derive(Debug, Default, Clone, Copy)]
pub struct HidHideDriver;

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use idi_core::touch::TouchDriver;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, PCWSTR, w};

    use super::{
        HidHideDriver, all_hidden, decode_output, elevated_script, hide_args, none_hidden, parse_cloak_state,
        parse_dev_list, powershell_parameters, unhide_args,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CLI_TIMEOUT: Duration = Duration::from_secs(5);

    /// `%ProgramFiles%\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe` if it exists.
    pub fn cli_path() -> Option<PathBuf> {
        let program_files = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        let path = program_files
            .join("Nefarius Software Solutions")
            .join("HidHide")
            .join("x64")
            .join("HidHideCLI.exe");
        path.is_file().then_some(path)
    }

    /// Whether HidHide's CLI is installed.
    pub fn is_installed() -> bool {
        cli_path().is_some()
    }

    /// Whether hiding is globally active; `None` if HidHide isn't installed or can't be queried.
    pub fn cloak_state() -> Option<bool> {
        run_cli("--cloak-state").map(|o| parse_cloak_state(&o))
    }

    /// Device instance ids currently on HidHide's hidden list; `None` if it can't be queried.
    pub fn hidden_devices() -> Option<Vec<String>> {
        run_cli("--dev-list").map(|o| parse_dev_list(&o))
    }

    /// Hides the collections, registers this exe as allowed to open them, optionally turns hiding on, then
    /// restarts the collections. False if the UAC prompt was declined or the ids aren't hidden afterwards.
    /// **Blocks** until the elevated process exits (the user may take minutes to answer the prompt).
    pub fn hide(instance_ids: &[String], turn_cloak_on: bool) -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let args = hide_args(instance_ids, &exe.to_string_lossy(), turn_cloak_on);
        if !run_elevated(&args, instance_ids) {
            return false;
        }
        hidden_devices().is_some_and(|hidden| all_hidden(&hidden, instance_ids))
    }

    /// Unhides the collections (optionally turning hiding off) and restarts them so Windows picks them up
    /// again. False if the prompt was declined or an id is still hidden. **Blocks** like [`hide`].
    pub fn unhide(instance_ids: &[String], turn_cloak_off: bool) -> bool {
        let args = unhide_args(instance_ids, turn_cloak_off);
        if !run_elevated(&args, instance_ids) {
            return false;
        }
        hidden_devices().is_some_and(|hidden| none_hidden(&hidden, instance_ids))
    }

    impl TouchDriver for HidHideDriver {
        fn hide(&mut self, instance_ids: &[String], enable_cloak: bool) -> bool {
            hide(instance_ids, enable_cloak)
        }
        fn unhide(&mut self, instance_ids: &[String], disable_cloak: bool) -> bool {
            unhide(instance_ids, disable_cloak)
        }
        fn cloak_state(&mut self) -> Option<bool> {
            cloak_state()
        }
    }

    /// Runs the CLI unelevated without a window; its stdout if it exits with 0 within 5 s.
    fn run_cli(args: &str) -> Option<String> {
        let cli = cli_path()?;
        let mut child = Command::new(cli)
            .arg(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            bytes
        });
        let deadline = Instant::now() + CLI_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let bytes = reader.join().ok()?;
        status.filter(|s| s.success()).map(|_| decode_output(&bytes))
    }

    /// One elevated, hidden PowerShell running the CLI then `pnputil /restart-device` per id. False if the UAC
    /// prompt was declined (`ERROR_CANCELLED`), the process couldn't start or it exited non-zero.
    fn run_elevated(cli_args: &str, restart_ids: &[String]) -> bool {
        let Some(cli) = cli_path() else {
            return false;
        };
        let parameters = powershell_parameters(&elevated_script(&cli.to_string_lossy(), cli_args, restart_ids));
        // ShellExecuteEx wants COM initialized (STA); keep that off the caller's thread.
        std::thread::Builder::new()
            .name("hidhide-elevated".into())
            .spawn(move || shell_execute_runas_and_wait(&parameters))
            .ok()
            .and_then(|t| t.join().ok())
            .unwrap_or(false)
    }

    fn shell_execute_runas_and_wait(parameters: &str) -> bool {
        // SAFETY: initializes COM for this short-lived thread; balanced below when it succeeded.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let parameters = HSTRING::from(parameters);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: w!("powershell.exe"),
            lpParameters: PCWSTR(parameters.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: `info` is fully initialized and its strings outlive the call.
        let started = unsafe { ShellExecuteExW(&mut info) };
        let ok = match started {
            // Declined UAC prompt = ERROR_CANCELLED; any failure means "not changed".
            Err(e) => {
                tracing::info!("elevated HidHide call not started: {e}");
                false
            }
            Ok(()) if info.hProcess.is_invalid() || info.hProcess.0.is_null() => false,
            Ok(()) => {
                let process = info.hProcess;
                // SAFETY: `process` is a valid process handle owned by us (SEE_MASK_NOCLOSEPROCESS).
                let waited = unsafe { WaitForSingleObject(process, INFINITE) } == WAIT_OBJECT_0;
                let mut code = 1u32;
                // SAFETY: valid handle and out pointer.
                let have_code = unsafe { GetExitCodeProcess(process, &mut code) }.is_ok();
                // SAFETY: closed exactly once.
                unsafe {
                    let _ = CloseHandle(process);
                }
                waited && have_code && code == 0
            }
        };
        if com.is_ok() {
            // SAFETY: balances the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn quotes_like_powershell_single_quoted_literals() {
        assert_eq!(quote("abc"), "'abc'");
        assert_eq!(quote("it's"), "'it''s'");
        assert_eq!(quote("''"), "''''''");
        assert_eq!(quote(r"HID\{0000}_VID&01\9&1&0"), r"'HID\{0000}_VID&01\9&1&0'");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn builds_cli_arguments_as_csharp() {
        assert_eq!(
            hide_args(&ids(&["a&1", "b"]), r"C:\x\App.exe", true),
            r" --dev-hide 'a&1' --dev-hide 'b' --app-reg 'C:\x\App.exe' --cloak-on"
        );
        assert_eq!(hide_args(&ids(&["a"]), "p", false), " --dev-hide 'a' --app-reg 'p'");
        assert_eq!(
            unhide_args(&ids(&["a", "o'b"]), true),
            " --dev-unhide 'a' --dev-unhide 'o''b' --cloak-off"
        );
        assert_eq!(unhide_args(&ids(&["a"]), false), " --dev-unhide 'a'");
    }

    #[test]
    fn builds_the_elevated_script() {
        let script = elevated_script(r"C:\P F\HidHideCLI.exe", " --dev-unhide 'a'", &ids(&["a", "b'c"]));
        assert_eq!(
            script,
            "& 'C:\\P F\\HidHideCLI.exe' --dev-unhide 'a'\n\
             pnputil /restart-device 'a' | Out-Null\n\
             pnputil /restart-device 'b''c' | Out-Null\n\
             exit 0\n"
        );
    }

    #[test]
    fn encodes_utf16le_base64() {
        // [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes(...)) values.
        assert_eq!(encode_command(""), "");
        assert_eq!(encode_command("a"), "YQA=");
        assert_eq!(encode_command("ab"), "YQBiAA==");
        assert_eq!(encode_command("abc"), "YQBiAGMA");
        assert_eq!(encode_command("exit 0\n"), "ZQB4AGkAdAAgADAACgA=");
        assert_eq!(encode_command("é…"), "6QAmIA==");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert!(powershell_parameters("a").ends_with("-WindowStyle Hidden -EncodedCommand YQA="));
    }

    #[test]
    fn parses_cli_output() {
        assert!(parse_cloak_state("--cloak-on\r\n"));
        assert!(!parse_cloak_state("--cloak-off\r\n"));
        let list = "--dev-hide \"HID\\{1812}_Dev&Col02\\9&10&0&0001\"\r\n\r\n  --dev-hide \"b\"  \r\n--app-reg \"C:\\x.exe\"\r\n--dev-hidex";
        assert_eq!(parse_dev_list(list), ["HID\\{1812}_Dev&Col02\\9&10&0&0001", "b", "x"]);
        assert!(parse_dev_list("").is_empty());
        assert_eq!(decode_output(b"--cloak-on\r\n"), "--cloak-on\r\n");
        assert_eq!(decode_output(&[0xFF, 0xFE, b'o', 0, b'k', 0]), "ok");
        assert_eq!(decode_output(&[b'o', 0, b'k', 0]), "ok");
    }

    #[test]
    fn verifies_hidden_state_case_insensitively() {
        let hidden = ids(&["HID\\DEV&COL02\\1"]);
        assert!(all_hidden(&hidden, &ids(&["hid\\dev&col02\\1"])));
        assert!(!all_hidden(&hidden, &ids(&["hid\\dev&col02\\1", "other"])));
        assert!(none_hidden(&hidden, &ids(&["other"])));
        assert!(!none_hidden(&hidden, &ids(&["Hid\\Dev&Col02\\1"])));
        assert!(all_hidden(&hidden, &[]) && none_hidden(&hidden, &[]));
    }

    #[cfg(windows)]
    #[test]
    fn read_only_queries_are_consistent_with_installation() {
        // Read-only: never hides, unhides or prompts.
        if is_installed() {
            assert!(cloak_state().is_some());
            assert!(hidden_devices().is_some());
        } else {
            assert_eq!(cloak_state(), None);
            assert_eq!(hidden_devices(), None);
        }
    }
}
