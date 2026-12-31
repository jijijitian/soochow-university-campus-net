use crate::{app::*, canvas::Canvas, config::Config, shell::*, view::*, wide};
use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    mem::size_of,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::GetDpiForSystem, Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
const MINIMIZE: u32 = WM_APP + 4;
unsafe fn paint(a: &mut App) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(a.hwnd, &mut ps);
    let mut r = RECT::default();
    GetClientRect(a.hwnd, &mut r);
    if r.right > 0 && r.bottom > 0 && IsWindowVisible(a.hwnd) != 0 {
        if a.canvas.is_none() {
            a.canvas = Canvas::new(a.hwnd, r.right as _, r.bottom as _, a.scale).ok();
        }
        if let Some(c) = &a.canvas {
            a.draw(c);
            if c.end().is_err() {
                a.canvas = None;
                InvalidateRect(a.hwnd, null(), 0);
            }
        } else {
            let text = wide("Direct2D 初始化失败，请检查显示驱动后重新打开窗口。");
            TextOutW(dc, 20, 20, text.as_ptr(), (text.len() - 1) as _);
        }
    }
    EndPaint(a.hwnd, &ps);
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_CTLCOLOREDIT {
        let dark = APP
            .with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|s| s.as_ref().map(|a| a.dark))
            })
            .unwrap_or(false);
        let dc = wp as HDC;
        let color = if dark { 0x4f402c } else { 0xefebe3 };
        SetTextColor(dc, if dark { 0xf6f1e9 } else { 0x3c2d16 });
        SetBkColor(dc, color);
        SetDCBrushColor(dc, color);
        return GetStockObject(DC_BRUSH) as isize;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    if msg == WM_SIZE && wp == SIZE_MINIMIZED as usize {
        PostMessageW(hwnd, MINIMIZE, 0, 0);
        return 0;
    }
    if msg == WM_CLOSE {
        PostMessageW(hwnd, MINIMIZE, 0, 0);
        return 0;
    }
    if msg == WM_SYSCOMMAND && wp & 0xfff0 == SC_MINIMIZE as usize {
        PostMessageW(hwnd, MINIMIZE, 0, 0);
        return 0;
    }
    // TrackPopupMenu pumps messages, including worker completions, while open.
    if msg == TRAY && lp as u32 == WM_RBUTTONUP {
        let running = APP.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|s| s.as_ref().map(|a| a.running))
        });
        if let Some(running) = running {
            let id = menu(hwnd, running);
            if id != 0 {
                PostMessageW(hwnd, WM_APP + 5, id as usize, 0);
            }
        }
        return 0;
    }
    // Win32 dispatches nested messages during ShowWindow, menus and edit control creation.
    // Never alias a mutable App borrow across those callbacks.
    let handled = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(a) = slot.as_mut() else { return false };
        if a.taskbar != 0 && msg == a.taskbar {
            a.add_icon();
            return true;
        }
        let hit_test = || {
            hit(
                a.page,
                (lp as i16 as f32 / a.scale) as i32,
                ((lp >> 16) as i16 as f32 / a.scale) as i32,
            )
        };
        match msg {
            WM_PAINT => paint(a),
            SHOW => a.show(),
            MINIMIZE => a.hide(),
            RESULT => a.done(),
            WM_ENDSESSION if wp != 0 => a.shutdown(),
            WM_POWERBROADCAST if wp == PBT_APMRESUMEAUTOMATIC as usize && a.running => {
                a.check(false)
            }
            WM_TIMER => match wp {
                CHECK if a.running => a.check(false),
                ICON_RETRY => a.add_icon(),
                CLOCK if a.page == 1 && a.running => a.repaint(),
                _ => {}
            },
            TRAY if lp as u32 == WM_LBUTTONUP => a.show(),
            x if x == WM_APP + 5 => match wp {
                1 => a.show(),
                10 | 11 | 12 | 30 | 99 => a.action(wp as _),
                _ => {}
            },
            WM_MOUSEMOVE => {
                let id = hit_test();
                if id != 0 {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
                if a.hover != id {
                    a.hover = id;
                    a.repaint();
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut t);
                }
            }
            WM_MOUSELEAVE => {
                a.hover = 0;
                a.pressed = 0;
                a.repaint();
            }
            WM_LBUTTONDOWN => {
                a.pressed = hit_test();
                SetFocus(hwnd);
            }
            WM_LBUTTONUP => {
                let id = hit_test();
                if id != 0 && a.pressed == id {
                    a.action(id);
                }
                a.pressed = 0;
            }
            WM_MOUSEWHEEL if a.page == 3 => {
                a.scroll = if ((wp >> 16) as i16) > 0 {
                    (a.scroll + 3).min(a.lines.len().saturating_sub(12))
                } else {
                    a.scroll.saturating_sub(3)
                };
                a.repaint();
            }
            WM_KEYDOWN if wp == VK_ESCAPE as usize => a.hide(),
            _ => return false,
        }
        true
    });
    if handled {
        0
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub fn run(cfg: Config, path: PathBuf, daemon: bool) -> io::Result<u8> {
    unsafe {
        let mut hasher = DefaultHasher::new();
        path.canonicalize()?
            .to_string_lossy()
            .to_lowercase()
            .hash(&mut hasher);
        let name = format!("SoochowAutoLoginV2_{:x}", hasher.finish());
        let class = wide(&name);
        let mutex = CreateMutexW(null(), 0, wide(&format!("Local\\{name}")).as_ptr());
        if mutex.is_null() {
            return Err(io::Error::last_os_error());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            if !daemon {
                for _ in 0..40 {
                    let existing = FindWindowW(class.as_ptr(), null());
                    if !existing.is_null() {
                        PostMessageW(existing, SHOW, 0, 0);
                        return Ok(0);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            return Ok(0);
        }
        SetProcessDPIAware();
        let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let instance = GetModuleHandleW(null());
        let mut icon = LoadIconW(instance, 1usize as _);
        if icon.is_null() {
            icon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(io::Error::last_os_error());
        }
        let scale = (GetDpiForSystem() as f32 / 96.)
            .min((GetSystemMetrics(SM_CXSCREEN) - 32) as f32 / W as f32)
            .min((GetSystemMetrics(SM_CYSCREEN) - 100) as f32 / H as f32)
            .max(0.75);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: (W as f32 * scale).round() as _,
            bottom: (H as f32 * scale).round() as _,
        };
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        AdjustWindowRect(&mut r, style, 0);
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            w!("校园网自动登录"),
            style,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut a = App::new(hwnd, icon, scale, cfg, path, daemon);
        a.add_icon();
        a.init_log();
        if a.running {
            a.check(false);
        }
        APP.with(|c| *c.borrow_mut() = Some(a));
        if !daemon {
            PostMessageW(hwnd, SHOW, 0, 0);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN
                && msg.wParam == VK_TAB as usize
                && IsDialogMessageW(hwnd, &msg) != 0
            {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|c| c.borrow_mut().take());
        DestroyWindow(hwnd);
        CloseHandle(mutex);
        if com >= 0 {
            CoUninitialize();
        }
        Ok(0)
    }
}
