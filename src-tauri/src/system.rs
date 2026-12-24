//! Volume, brightness, scrolling and media keys.
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

/// Presses the volume keys, so Windows shows its own volume popup.
pub fn volume(steps: i32) {
    let key = if steps > 0 { VK_VOLUME_UP } else { VK_VOLUME_DOWN };
    for _ in 0..steps.abs() {
        press(key);
    }
}

pub fn skip(next: bool) {
    press(if next { VK_MEDIA_NEXT_TRACK } else { VK_MEDIA_PREV_TRACK });
}

/// Positive steps scroll up, or right when horizontal.
pub fn scroll(steps: i32, horizontal: bool) {
    let flag = if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL };
    unsafe { mouse_event(flag, 0, 0, steps * 60, 0) };
}

fn press(key: VIRTUAL_KEY) {
    unsafe {
        keybd_event(key as u8, 0, 0, 0);
        keybd_event(key as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

static SHELL: Mutex<Option<ChildStdin>> = Mutex::new(None);

/// Called with the new level (0-100) after each brightness change.
pub static ON_BRIGHTNESS: OnceLock<Box<dyn Fn(u32) + Send + Sync>> = OnceLock::new();

/// Changes laptop screen brightness through one long-running hidden PowerShell.
pub fn brightness(delta: i32) {
    let Ok(mut shell) = SHELL.lock() else { return };
    if shell.is_none() {
        *shell = Command::new("powershell")
            .args(["-NoProfile", "-Command", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000) // no console window
            .spawn()
            .ok()
            .and_then(|mut child| {
                let out = child.stdout.take()?;
                std::thread::spawn(move || {
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        if let (Ok(level), Some(show)) = (line.trim().parse(), ON_BRIGHTNESS.get()) {
                            show(level);
                        }
                    }
                });
                child.stdin
            });
    }
    if let Some(stdin) = shell.as_mut() {
        let _ = writeln!(
            stdin,
            "$c=(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness).CurrentBrightness; \
             $n=[math]::Max(0,[math]::Min(100,$c+({delta}))); \
             Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | \
             Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=0;Brightness=[byte]$n}} | Out-Null; [int]$n"
        );
    }
}
/// Presses Right or Left once per step (5 seconds each on YouTube).
pub fn seek(steps: i32) {
    let key = if steps > 0 { VK_RIGHT } else { VK_LEFT };
    for _ in 0..steps.abs() {
        unsafe {
            keybd_event(key as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
            keybd_event(key as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
        }
    }
}