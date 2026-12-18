#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    use std::{
        env,
        os::windows::process::CommandExt,
        path::PathBuf,
        process::{Command, Stdio},
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Some(script) = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("Global-Toolin.ps1")))
        .filter(|path| path.is_file())
    else {
        return ExitCode::FAILURE;
    };
    let Some(windows) = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
    else {
        return ExitCode::FAILURE;
    };
    let status = Command::new(windows.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "RemoteSigned",
            "-File",
        ])
        .arg(script)
        .args(["-Mode", "Watch", "-HostProcessId"])
        .arg(std::process::id().to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.is_ok_and(|status| status.success()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
