use crate::{
    app::App,
    canvas::{Canvas, Rect},
};

pub const W: i32 = 880;
pub const H: i32 = 560;
pub const OPS: [(&str, &str); 4] = [
    ("校园网", ""),
    ("中国联通", "@cucc"),
    ("中国电信", "@ctc"),
    ("中国移动", "@zgyd"),
];
pub const EDITS: [Rect; 3] = [
    [362, 131, 422, 30],
    [362, 193, 340, 30],
    [362, 311, 145, 30],
];
const NAV: [&str; 4] = ["网络总览", "账号设置", "运行日志", "关于"];
const BTNS: &[(u32, Rect)] = &[
    (1, [16, 120, 164, 46]),
    (2, [16, 174, 164, 46]),
    (3, [16, 228, 164, 46]),
    (4, [16, 282, 164, 46]),
    (5, [16, 448, 164, 42]),
];
const DASH: &[(u32, Rect)] = &[
    (10, [248, 243, 126, 40]),
    (11, [386, 243, 126, 40]),
    (12, [524, 243, 126, 40]),
    (13, [713, 447, 104, 36]),
];
const ACCOUNT: &[(u32, Rect)] = &[
    (20, [719, 187, 85, 42]),
    (21, [350, 249, 99, 38]),
    (22, [457, 249, 99, 38]),
    (23, [564, 249, 99, 38]),
    (24, [671, 249, 99, 38]),
    (25, [250, 399, 151, 42]),
    (26, [413, 399, 151, 42]),
];
const LOG: &[(u32, Rect)] = &[(30, [690, 32, 150, 40])];
fn actions(page: u32) -> &'static [(u32, Rect)] {
    match page {
        1 => DASH,
        2 => ACCOUNT,
        3 => LOG,
        _ => &[],
    }
}
pub fn hit(page: u32, x: i32, y: i32) -> u32 {
    BTNS.iter()
        .chain(actions(page))
        .find(|(_, [l, t, w, h])| x >= *l && x < l + w && y >= *t && y < t + h)
        .map_or(0, |p| p.0)
}
fn bounds(page: u32, id: u32) -> Rect {
    BTNS.iter()
        .chain(actions(page))
        .find(|p| p.0 == id)
        .unwrap()
        .1
}
impl App {
    pub fn draw(&self, c: &Canvas) {
        let (bg, card, text, sub, hover, soft, accent, divider) = if self.dark {
            (
                0x101a23, 0x192733, 0xe9f1f6, 0x9baeba, 0x263947, 0x183f40, 0x5ee0c2, 0x2c404f,
            )
        } else {
            (
                0xf2f6f9, 0xffffff, 0x162d3c, 0x5d7181, 0xeff3f7, 0xdef5ee, 0x007761, 0xe3ebef,
            )
        };
        c.begin(bg);
        let label = |s: &str, x, y, w, h, f, col| c.text(s, [x, y, w, h], f, col, false);
        let button = |id: u32, s: &str, primary: bool| {
            let b = bounds(self.page, id);
            let hot = id == self.hover;
            let color = match (primary, hot) {
                (true, true) => 0x006555,
                (true, false) => 0x00816d,
                (false, true) => soft,
                _ => {
                    if id == 30 {
                        card
                    } else {
                        hover
                    }
                }
            };
            c.panel(b, 8., color);
            c.text(
                s,
                b,
                2,
                if primary {
                    0xffffff
                } else if hot {
                    accent
                } else {
                    text
                },
                true,
            );
        };
        c.panel([0, 0, 196, H], 0., card);
        c.panel([26, 34, 40, 40], 12., 0x00816d);
        for i in 0..3 {
            c.panel([36 + i * 8, 55 - i * 5, 5, 10 + i * 5], 2., 0xffffff);
        }
        label("校园网", 77, 27, 110, 31, 3, text);
        label("自动登录", 78, 56, 105, 22, 0, sub);
        for (i, (id, b)) in BTNS.iter().enumerate() {
            let current = *id == self.page;
            if current || self.hover == *id {
                c.panel(*b, 9., if current { soft } else { hover });
            }
            let color = if current { accent } else { sub };
            let y = b[1] + 23;
            match id {
                1 => {
                    for j in 0..3 {
                        c.panel([34 + j * 6, y + 1 - j * 4, 4, 7 + j * 4], 1., color);
                    }
                }
                2 => {
                    c.panel([38, y - 9, 9, 9], 5., color);
                    c.panel([34, y + 2, 17, 7], 4., color);
                }
                3 => {
                    for j in 0..3 {
                        c.panel(
                            [34, y - 6 + j * 6, if j == 2 { 11 } else { 17 }, 2],
                            1.,
                            color,
                        );
                    }
                }
                4 => {
                    c.panel([34, y - 8, 17, 17], 9., color);
                    c.text("i", [34, y - 10, 17, 19], 0, card, true);
                }
                _ => {
                    c.panel([34, y - 8, 17, 17], 9., color);
                    c.panel(
                        [39, y - 9, 13, 13],
                        7.,
                        if self.hover == *id { hover } else { card },
                    );
                }
            }
            label(
                if i < 4 {
                    NAV[i]
                } else if self.dark {
                    "浅色模式"
                } else {
                    "深色模式"
                },
                65,
                b[1],
                110,
                b[3],
                if current { 2 } else { 1 },
                if current { accent } else { text },
            );
        }
        label("v2.0.0", 35, 501, 135, 29, 0, sub);
        label(NAV[(self.page - 1) as usize], 230, 27, 400, 48, 4, text);
        if self.page != 3 {
            label(
                if self.running {
                    "自动检测已启用"
                } else {
                    "自动检测已暂停"
                },
                720,
                35,
                150,
                34,
                0,
                sub,
            );
        }
        match self.page {
            1 => {
                c.panel([228, 96, 620, 214], 16., card);
                let (status, color) = if self.busy {
                    ("正在检测", accent)
                } else {
                    match self.online {
                        Some(true) => ("已联网", accent),
                        Some(false) => ("未联网", 0xe18443),
                        None => ("等待检测", sub),
                    }
                };
                c.panel([252, 126, 14, 14], 7., color);
                label(status, 278, 109, 320, 48, 4, text);
                label(&self.detail, 251, 162, 560, 30, 1, sub);
                label(&self.next_label(), 251, 195, 560, 23, 0, sub);
                button(10, "立即检测", true);
                button(11, "立即登录", false);
                button(
                    12,
                    if self.running {
                        "暂停守护"
                    } else {
                        "启动守护"
                    },
                    false,
                );
                c.panel([228, 328, 620, 86], 13., card);
                for (i, (k, v)) in [
                    ("检测次数", self.checks.to_string()),
                    ("登录请求", self.logins.to_string()),
                    ("本机 IPv4", self.ip.clone()),
                    ("检测间隔", format!("{} 秒", self.interval())),
                ]
                .iter()
                .enumerate()
                {
                    let x = [251, 374, 507, 717][i];
                    label(k, x, 340, 120, 24, 0, sub);
                    label(
                        v,
                        x,
                        366,
                        if i == 2 { 205 } else { 112 },
                        34,
                        if i == 2 { 2 } else { 3 },
                        text,
                    );
                }
                c.panel([228, 432, 620, 66], 12., card);
                label("登录 Windows 后自动启动", 251, 447, 350, 34, 2, text);
                button(
                    13,
                    if self.autorun {
                        "已开启"
                    } else {
                        "已关闭"
                    },
                    self.autorun,
                );
            }
            2 => {
                c.panel([228, 96, 620, 402], 16., card);
                for (i, (name, y)) in [
                    ("账号", 131),
                    ("密码", 193),
                    ("运营商", 253),
                    ("检测间隔", 311),
                ]
                .iter()
                .enumerate()
                {
                    label(name, 251, *y, 96, 30, 1, sub);
                    if i != 2 {
                        let [x, y, w, h] = EDITS[if i == 3 { 2 } else { i }];
                        c.panel([x - 10, y - 6, w + 20, h + 12], 7., divider);
                    }
                }
                button(20, if self.show_pw { "隐藏" } else { "显示" }, false);
                for (i, (name, suffix)) in OPS.iter().enumerate() {
                    button(21 + i as u32, name, self.suffix == *suffix);
                }
                label("秒   ·   最少 30 秒", 538, 311, 240, 30, 0, sub);
                button(25, "保存并启动", true);
                button(26, "保存设置", false);
                label(
                    "密码保存在本机 config.ini，认证请求使用校园网门户的 HTTP 协议。",
                    251,
                    451,
                    580,
                    28,
                    0,
                    sub,
                );
            }
            3 => {
                button(30, "打开完整日志", false);
                c.panel([228, 96, 620, 402], 16., card);
                label("最近记录   /   滚动查看更多", 249, 108, 555, 30, 0, sub);
                for (i, line) in self
                    .lines
                    .iter()
                    .rev()
                    .skip(self.scroll)
                    .take(12)
                    .enumerate()
                {
                    let y = 145 + i as i32 * 28;
                    label(
                        line,
                        249,
                        y,
                        580,
                        27,
                        0,
                        if line.contains("WARN") || line.contains("ERROR") {
                            0xe18443
                        } else {
                            text
                        },
                    );
                }
            }
            _ => {
                c.panel([228, 96, 620, 402], 16., card);
                label("苏州大学校园网自动登录", 255, 126, 550, 48, 4, text);
                label(
                    "版本 2.0.0    /    Windows x64",
                    255,
                    181,
                    540,
                    30,
                    1,
                    accent,
                );
                c.line((255, 236), (817, 236), 1., divider);
                for (i, s) in [
                    "最小化或关闭窗口后，程序会留在系统托盘。",
                    "右键托盘图标可以检测、登录、暂停或退出程序。",
                    "运行日志和账号配置保存在数据目录。",
                    "Rust   ·   Win32   ·   Direct2D   ·   DirectWrite",
                ]
                .iter()
                .enumerate()
                {
                    label(s, 255, 258 + 42 * i as i32, 550, 34, 1, sub);
                }
            }
        }
        label(&self.notice, 231, 507, 614, 38, 0, sub);
    }
}
