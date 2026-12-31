//! Window-bound resources exist only while the dashboard is visible.
use std::ffi::c_void;
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
    },
};

pub type Rect = [i32; 4];
fn rect([x, y, w, h]: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x as _,
        top: y as _,
        right: (x + w) as _,
        bottom: (y + h) as _,
    }
}
fn rgb(n: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (n >> 16) as f32 / 255.,
        g: ((n >> 8) & 255) as f32 / 255.,
        b: (n & 255) as f32 / 255.,
        a: 1.,
    }
}
pub struct Canvas {
    rt: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    fonts: Vec<IDWriteTextFormat>,
}
impl Canvas {
    pub unsafe fn new(hwnd: *mut c_void, width: u32, height: u32, scale: f32) -> Result<Self> {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let rt = factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES {
                // A small, mostly static panel needs no persistent GPU device or swap chain.
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                dpiX: 96. * scale,
                dpiY: 96. * scale,
                ..Default::default()
            },
            &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: HWND(hwnd),
                pixelSize: D2D_SIZE_U { width, height },
                ..Default::default()
            },
        )?;
        let brush = rt.CreateSolidColorBrush(&rgb(0), None)?;
        let mut fonts = vec![];
        for (size, bold) in [
            (13., false),
            (15., false),
            (15., true),
            (20., true),
            (28., true),
            (34., true),
        ] {
            let f = dw.CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            fonts.push(f);
        }
        Ok(Self { rt, brush, fonts })
    }
    pub fn begin(&self, color: u32) {
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&rgb(color)));
        }
    }
    pub fn end(&self) -> Result<()> {
        unsafe { self.rt.EndDraw(None, None) }
    }
    pub fn panel(&self, b: Rect, r: f32, c: u32) {
        unsafe {
            self.brush.SetColor(&rgb(c));
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(b),
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        }
    }
    pub fn line(&self, a: (i32, i32), b: (i32, i32), w: f32, c: u32) {
        unsafe {
            self.brush.SetColor(&rgb(c));
            self.rt.DrawLine(
                D2D_POINT_2F {
                    x: a.0 as _,
                    y: a.1 as _,
                },
                D2D_POINT_2F {
                    x: b.0 as _,
                    y: b.1 as _,
                },
                &self.brush,
                w,
                None,
            );
        }
    }
    pub fn text(&self, s: &str, b: Rect, size: usize, c: u32, center: bool) {
        unsafe {
            let f = &self.fonts[size];
            let _ = f.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            self.brush.SetColor(&rgb(c));
            self.rt.DrawText(
                &s.encode_utf16().collect::<Vec<_>>(),
                f,
                &rect(b),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}
