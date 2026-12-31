use crate::wide;
use std::{
    io,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    System::Registry::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE: &str = "CampusAutoLogin";
fn reg_read(key: &str, kind: u32) -> Vec<u16> {
    unsafe {
        let mut buf = vec![0u16; 2048];
        let mut len = (buf.len() * 2) as u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(VALUE).as_ptr(),
            kind,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        ) != 0
        {
            return vec![];
        }
        buf.truncate(len as usize / 2);
        buf
    }
}
fn cmd() -> String {
    format!(
        "\"{}\" --daemon",
        std::env::current_exe().unwrap_or_default().display()
    )
}
pub fn startup() -> bool {
    let v = String::from_utf16_lossy(&reg_read(RUN, RRF_RT_REG_SZ));
    let same = v
        .trim_end_matches('\0')
        .replace('"', "")
        .eq_ignore_ascii_case(&cmd().replace('"', ""));
    same && !matches!(reg_read(APPROVED, RRF_RT_REG_BINARY).first(), Some(3 | 7))
}
pub fn toggle(on: bool) -> io::Result<()> {
    unsafe {
        let key = wide(RUN);
        let name = wide(VALUE);
        let v = wide(&cmd());
        let rc = if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                v.as_ptr().cast(),
                (v.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as _));
        }
        if on && !startup() {
            return Err(io::Error::other(
                "请在任务管理器的启动应用中启用 CampusAutoLogin",
            ));
        }
        Ok(())
    }
}
pub const TRAY: u32 = WM_APP + 1;
pub const RESULT: u32 = WM_APP + 2;
pub const SHOW: u32 = WM_APP + 3;
pub unsafe fn tray(hwnd: HWND, icon: HICON, op: u32, tip: &str) -> bool {
    let mut n = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as _,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY,
        hIcon: icon,
        ..Default::default()
    };
    for (to, from) in n.szTip.iter_mut().take(126).zip(tip.encode_utf16()) {
        *to = from;
    }
    Shell_NotifyIconW(op, &n) != 0
}
pub unsafe fn menu(hwnd: HWND, running: bool) -> u32 {
    let menu = CreatePopupMenu();
    for (id, title) in [
        (1, "打开校园网自动登录"),
        (10, "立即检测"),
        (11, "立即登录"),
        (
            12,
            if running {
                "暂停自动检测"
            } else {
                "启动自动检测"
            },
        ),
        (30, "打开日志"),
        (99, "退出程序"),
    ] {
        if id == 99 {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        }
        AppendMenuW(menu, MF_STRING, id, wide(title).as_ptr());
    }
    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    ) as u32;
    DestroyMenu(menu);
    PostMessageW(hwnd, WM_NULL, 0, 0);
    id
}
pub unsafe fn open_log(path: &std::path::Path) {
    // Always open as text even if a custom log_file has another extension.
    let editor = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("System32\\notepad.exe");
    if let Err(e) = std::process::Command::new(editor).arg(path).spawn() {
        crate::alert(&e.to_string());
    }
}
