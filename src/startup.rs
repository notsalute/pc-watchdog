use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::process::Command;

use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

use crate::util::{exe_path, system_dir, wide};

const TASK: &str = "PC Watchdog";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks() -> Command {
    let mut cmd = Command::new(system_dir().join("schtasks.exe"));
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn console_text(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let len = MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, std::ptr::null_mut(), 0);
        let mut buf = vec![0u16; len.max(0) as usize];
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, buf.as_mut_ptr(), len);
        String::from_utf16_lossy(&buf).trim().to_string()
    }
}

fn run(cmd: &mut Command) -> Result<(), String> {
    match cmd.output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(console_text(&[out.stdout, out.stderr].concat())),
        Err(e) => Err(format!("could not start schtasks ({e})")),
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn task_xml(user: &str) -> String {
    let user = escape_xml(user);
    let exe = escape_xml(&exe_path().display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>PC Watchdog - lag monitor</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT10S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command><Arguments>--tray</Arguments></Exec></Actions>
</Task>
"#
    )
}

pub fn current_user() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    }
}

pub fn is_installed() -> bool {
    schtasks()
        .args(["/Query", "/TN", TASK])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn install(user: &str) -> Result<(), String> {
    let file = std::env::temp_dir().join("pcwatchdog_task.xml");
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(task_xml(user).encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;

    let first = run(schtasks().args(["/Create", "/TN", TASK, "/XML"]).arg(&file).arg("/F"));
    let _ = std::fs::remove_file(&file);
    let Err(first) = first else { return Ok(()) };

    let command = format!("\"{}\" --tray", exe_path().display());
    run(schtasks().args([
        "/Create", "/TN", TASK, "/TR", &command, "/SC", "ONLOGON", "/RL", "HIGHEST", "/RU", user, "/IT", "/F",
    ]))
    .map_err(|second| format!("Method 1: {first}\n\nMethod 2: {second}"))
}

pub fn remove() -> Result<(), String> {
    run(schtasks().args(["/Delete", "/TN", TASK, "/F"]))
}

fn shell_runas(owner: HWND, args: &str, wait: bool) -> bool {
    let exe = wide(&exe_path().display().to_string());
    let verb = wide("runas");
    let params = wide(args);
    let mut info: SHELLEXECUTEINFOW = unsafe { zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = if wait { SEE_MASK_NOCLOSEPROCESS } else { 0 };
    info.hwnd = owner;
    info.lpVerb = verb.as_ptr();
    info.lpFile = exe.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = if wait { SW_HIDE } else { SW_SHOWNORMAL };
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return false;
        }
        if !wait {
            return true;
        }
        if info.hProcess.is_null() {
            return false;
        }
        WaitForSingleObject(info.hProcess, 30_000);
        let mut code = 1;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        code == 0
    }
}

pub fn change_as_admin(owner: HWND, enable: bool) -> bool {
    let args = if enable {
        format!("--install-startup \"{}\"", current_user())
    } else {
        "--remove-startup".to_string()
    };
    shell_runas(owner, &args, true)
}

pub fn relaunch_as_admin(owner: HWND) -> bool {
    shell_runas(owner, "--takeover", false)
}
