use crate::{
    canvas::Canvas,
    config::{atomic_write, Config},
    network::{self, Outcome},
    shell::*,
    view::*,
    wide,
};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::*, Shell::*, WindowsAndMessaging::*},
    },
};

pub const CHECK: usize = 1;
pub const CLOCK: usize = 2;
pub const ICON_RETRY: usize = 3;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn retry(interval: u64, base: u64, max: u64, fails: u32) -> u64 {
    base.clamp(5, 86400)
        .saturating_mul(1 << fails.saturating_sub(1).min(16))
        .min(max.clamp(5, 86400))
        .min(interval)
}
fn field(h: HWND) -> String {
    unsafe {
        let mut b = vec![0; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, b.as_mut_ptr(), b.len() as _) as usize;
        String::from_utf16_lossy(&b[..n])
    }
}
fn theme() -> bool {
    std::fs::read("ui_state.json")
        .ok()
        .and_then(|s| serde_json::from_slice::<serde_json::Value>(&s).ok())
        .and_then(|v| v["dark"].as_bool())
        .unwrap_or(false)
}
pub struct App {
    pub hwnd: HWND,
    pub icon: HICON,
    pub scale: f32,
    pub canvas: Option<Canvas>,
    pub page: u32,
    pub hover: u32,
    pub pressed: u32,
    pub dark: bool,
    pub autorun: bool,
    pub show_pw: bool,
    pub suffix: String,
    pub running: bool,
    pub busy: bool,
    pub online: Option<bool>,
    pub ip: String,
    pub checks: u64,
    pub logins: u64,
    pub detail: String,
    pub notice: String,
    pub lines: Vec<String>,
    pub scroll: usize,
    pub edits: [HWND; 3],
    font: HFONT,
    cfg: Config,
    path: PathBuf,
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
    failures: u32,
    next: Option<Instant>,
    start: u64,
    mac: String,
    pub taskbar: u32,
    pub tray_ok: bool,
}
impl App {
    pub unsafe fn new(
        hwnd: HWND,
        icon: HICON,
        scale: f32,
        cfg: Config,
        path: PathBuf,
        daemon: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let configured = !cfg.account().is_empty() && !cfg.get("account", "password").is_empty();
        Self {
            hwnd,
            icon,
            scale,
            canvas: None,
            page: if configured { 1 } else { 2 },
            hover: 0,
            pressed: 0,
            dark: theme(),
            autorun: startup(),
            show_pw: false,
            suffix: cfg.get("account", "suffix").into(),
            running: configured && daemon,
            busy: false,
            online: None,
            ip: "—".into(),
            checks: 0,
            logins: 0,
            detail: "点击立即检测，或启动守护以定时检测网络".into(),
            notice: if configured {
                String::new()
            } else {
                "请填写账号和密码，选择运营商后保存并启动。".into()
            },
            lines: vec![],
            scroll: 0,
            edits: [null_mut(); 3],
            font: null_mut(),
            cfg,
            path,
            tx,
            rx,
            failures: 0,
            next: None,
            start: now(),
            mac: String::new(),
            taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
            tray_ok: false,
        }
    }
    pub fn interval(&self) -> u64 {
        self.cfg.num("check", "interval", 300).clamp(30, 86400)
    }
    pub fn next_label(&self) -> String {
        if self.busy {
            "正在检查网络，请稍候…".into()
        } else if let Some(at) = self.next {
            format!(
                "距离下次检测  {} 秒",
                at.saturating_duration_since(Instant::now()).as_secs()
            )
        } else {
            "自动检测已暂停".into()
        }
    }
    pub unsafe fn repaint(&self) {
        if IsWindowVisible(self.hwnd) != 0 {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    pub unsafe fn add_icon(&mut self) {
        self.tray_ok = tray(self.hwnd, self.icon, NIM_ADD, "校园网自动登录");
        if !self.tray_ok {
            SetTimer(self.hwnd, ICON_RETRY, 5000, None);
        } else {
            KillTimer(self.hwnd, ICON_RETRY);
            self.tip();
        }
    }
    unsafe fn tip(&self) {
        let label = if !self.running {
            "已暂停"
        } else if self.busy {
            "正在检测"
        } else if self.online == Some(true) {
            "已联网"
        } else {
            "等待重试"
        };
        tray(
            self.hwnd,
            self.icon,
            NIM_MODIFY,
            &format!("校园网自动登录 · {label}\n{}", self.detail),
        );
    }
    pub unsafe fn show(&mut self) {
        self.autorun = startup();
        self.page_changed();
        ShowWindow(self.hwnd, SW_RESTORE);
        SetForegroundWindow(self.hwnd);
        SetTimer(self.hwnd, CLOCK, 1000, None);
        self.repaint();
    }
    pub unsafe fn hide(&mut self) {
        if !self.tray_ok {
            self.notice = "托盘暂不可用，请稍后再试".into();
            self.repaint();
            return;
        }
        KillTimer(self.hwnd, CLOCK);
        ShowWindow(self.hwnd, SW_HIDE);
        self.canvas = None;
        self.lines.clear();
        self.hover = 0;
        self.mask(true);
    }
    pub unsafe fn shutdown(&mut self) {
        self.running = false;
        self.next = None;
        self.record("INFO", "程序退出");
        self.status();
        tray(self.hwnd, self.icon, NIM_DELETE, "");
        self.canvas = None;
        for &h in &self.edits {
            if !h.is_null() {
                DestroyWindow(h);
            }
        }
        if !self.font.is_null() {
            DeleteObject(self.font);
        }
        PostQuitMessage(0);
    }
    fn record(&mut self, level: &str, s: &str) {
        if let Err(e) = self.cfg.log(level, s) {
            self.notice = format!("日志写入失败：{e}");
        }
        if self.page == 3 {
            self.logs();
        }
    }
    pub fn status(&mut self) {
        let data = json!({
            "running": self.running, "pid": std::process::id(),
            "started_at": self.start, "updated_at": now(), "online": self.online,
            "interval": self.interval(), "checks": self.checks, "logins": self.logins,
            "last_action": self.detail, "detail": self.detail,
            "local_ip": self.ip, "mac": self.mac, "fail_streak": self.failures,
            "next_check_at": self.next.map(|t|now()+t.saturating_duration_since(Instant::now()).as_secs())
        });
        if let Err(e) = atomic_write(Path::new("status.json"), data.to_string().as_bytes()) {
            self.notice = format!("状态写入失败：{e}");
        }
    }
    pub unsafe fn check(&mut self, force: bool) {
        if self.busy {
            return;
        }
        KillTimer(self.hwnd, CHECK);
        self.next = None;
        self.busy = true;
        self.notice.clear();
        self.tip();
        self.repaint();
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let hwnd = self.hwnd as usize;
        std::thread::spawn(move || {
            let result = network::run(&cfg, force, false);
            if tx.send(result).is_ok() {
                PostMessageW(hwnd as HWND, RESULT, 0, 0);
            }
        });
    }
    pub unsafe fn done(&mut self) {
        let Ok(out) = self.rx.try_recv() else { return };
        self.busy = false;
        self.checks += 1;
        self.online = Some(out.online);
        self.ip = out.ip;
        self.mac = out.mac;
        self.detail = out.detail;
        if out.attempted {
            self.logins += 1;
        }
        if out.online {
            self.failures = 0;
        } else {
            self.failures = self.failures.saturating_add(1);
        }
        self.record(
            if out.online { "INFO" } else { "WARN" },
            &format!(
                "{}{}",
                if out.attempted {
                    "已提交登录 · "
                } else {
                    ""
                },
                self.detail
            ),
        );
        if self.running {
            let delay = if out.online {
                self.interval()
            } else {
                retry(
                    self.interval(),
                    self.cfg.num("daemon", "retry_delay", 30),
                    self.cfg.num("daemon", "max_retry_delay", 600),
                    self.failures,
                )
            };
            self.next = Some(Instant::now() + Duration::from_secs(delay));
            SetTimer(self.hwnd, CHECK, (delay * 1000) as _, None);
        }
        self.status();
        self.tip();
        self.repaint();
    }
    fn logs(&mut self) {
        use std::io::{Read, Seek, SeekFrom};
        self.lines.clear();
        let Ok(mut f) = std::fs::File::open(self.cfg.log_path()) else {
            return;
        };
        let mut buf = Vec::new();
        let len = f.metadata().map_or(0, |m| m.len());
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(131072)));
        if f.read_to_end(&mut buf).is_ok() {
            self.lines = String::from_utf8_lossy(&buf)
                .lines()
                .rev()
                .take(500)
                .map(String::from)
                .collect();
            self.lines.reverse();
        }
        self.scroll = self.scroll.min(self.lines.len().saturating_sub(12));
    }
    unsafe fn page_changed(&mut self) {
        if self.page == 2 && self.edits[0].is_null() {
            let px = |n: i32| (n as f32 * self.scale).round() as i32;
            self.font = CreateFontW(
                -px(16),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Microsoft YaHei UI"),
            );
            let interval = self.interval().to_string();
            for (i, text) in [
                self.cfg.get("account", "username"),
                self.cfg.get("account", "password"),
                &interval,
            ]
            .iter()
            .enumerate()
            {
                let [x, y, w, h] = EDITS[i];
                let style = ES_AUTOHSCROLL
                    | match i {
                        1 => ES_PASSWORD,
                        2 => ES_NUMBER,
                        _ => 0,
                    };
                let h = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    wide(text).as_ptr(),
                    WS_CHILD | WS_TABSTOP | style as u32,
                    px(x),
                    px(y),
                    px(w),
                    px(h),
                    self.hwnd,
                    null_mut(),
                    null_mut(),
                    null(),
                );
                SendMessageW(h, WM_SETFONT, self.font as usize, 0);
                SendMessageW(h, EM_SETLIMITTEXT, if i == 2 { 5 } else { 512 }, 0);
                self.edits[i] = h;
            }
        }
        for &h in &self.edits {
            if !h.is_null() {
                ShowWindow(h, if self.page == 2 { SW_SHOW } else { SW_HIDE });
            }
        }
        if self.page != 2 {
            self.mask(true);
        }
        if self.page == 3 {
            self.logs();
        }
        self.repaint();
    }
    unsafe fn mask(&mut self, hide: bool) {
        self.show_pw = !hide;
        if !self.edits[1].is_null() {
            SendMessageW(
                self.edits[1],
                EM_SETPASSWORDCHAR,
                if hide { 0x25cf } else { 0 },
                0,
            );
            InvalidateRect(self.edits[1], null(), 1);
        }
    }
    unsafe fn save(&mut self, start: bool) {
        if self.busy {
            self.notice = "请等待当前检测完成再保存".into();
            return;
        }
        let [user, pw, iv] = self.edits.map(field);
        if user.trim().is_empty() || pw.trim().is_empty() {
            self.notice = String::from("请填写账号和密码");
            return;
        }
        if !matches!(iv.parse::<u32>(), Ok(30..=86400)) {
            self.notice = "检测间隔应为 30 至 86400 秒".into();
            return;
        }
        let mut cfg = self.cfg.clone();
        for (key, v) in [
            ("username", user.trim()),
            ("password", pw.trim()),
            ("suffix", &self.suffix),
        ] {
            cfg.set("account", key, v);
        }
        cfg.set("check", "interval", &iv);
        if let Err(e) = cfg.save(&self.path) {
            self.notice = format!("保存失败：{e}");
            return;
        }
        self.cfg = cfg;
        self.mask(true);
        self.failures = 0;
        if self.running || start {
            self.running = true;
            self.check(false);
        }
        if start {
            self.page = 1;
            self.page_changed();
        }
        self.notice = "配置已保存".into();
    }
    pub unsafe fn action(&mut self, id: u32) {
        match id {
            1..=4 => {
                self.page = id;
                self.notice.clear();
                self.page_changed();
            }
            5 => {
                self.dark = !self.dark;
                for edit in self.edits {
                    if !edit.is_null() {
                        InvalidateRect(edit, null(), 1);
                    }
                }
                let _ = atomic_write(
                    Path::new("ui_state.json"),
                    json!({"dark":self.dark}).to_string().as_bytes(),
                );
            }
            10 | 11 => self.check(id == 11),
            12 => {
                if self.running {
                    self.running = false;
                    self.next = None;
                    KillTimer(self.hwnd, CHECK);
                    self.record("INFO", "已暂停自动检测");
                    self.status();
                    self.tip();
                } else if self.cfg.account().is_empty()
                    || self.cfg.get("account", "password").is_empty()
                {
                    self.page = 2;
                    self.notice = String::from("请先填写账号和密码");
                    self.show();
                } else {
                    self.running = true;
                    self.failures = 0;
                    self.check(false);
                }
            }
            13 => {
                self.notice = match toggle(!self.autorun) {
                    Ok(()) => "启动设置已更新".into(),
                    Err(e) => e.to_string(),
                };
                self.autorun = startup();
            }
            20 => self.mask(self.show_pw),
            21..=24 => self.suffix = OPS[(id - 21) as usize].1.into(),
            25 | 26 => self.save(id == 25),
            30 => open_log(&self.cfg.log_path()),
            99 => self.shutdown(),
            _ => {}
        }
        self.repaint();
    }
    pub fn init_log(&mut self) {
        self.record("INFO", "校园网自动登录 v2.0.0 已启动");
        self.status();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backoff_is_bounded() {
        assert_eq!(
            [1, 2, 3, 4, 100].map(|n| retry(300, 30, 600, n)),
            [30, 60, 120, 240, 300]
        );
        assert_eq!(retry(300, 30, 90, 30), 90);
    }
    #[test]
    fn hit_whole_row() {
        for x in [32, 65, 168] {
            assert_eq!(hit(1, x, 300), 4);
        }
        assert_eq!(hit(1, 190, 300), 0);
    }
}
