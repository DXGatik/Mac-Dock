//! Quick Look preview, Floating Calculator & Colour Picker utility (MacDock V0.7).

use std::sync::Arc;
use tiny_skia::Pixmap;

use crate::flyout::{white, Cmd, Content, Ui, ACCENT};
use crate::gfx;

pub struct QuickLook {
    path: String,
    name: String,
    size_text: String,
    img: Option<Arc<Pixmap>>,
    dims: Option<(u32, u32)>,
}

impl QuickLook {
    pub fn new(path: &str) -> Self {
        let p = std::path::Path::new(path);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.into());
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let size_text = if bytes >= 1_048_576 {
            format!("{:.2} MB", bytes as f64 / 1_048_576.0)
        } else {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        };
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let img = if ["png", "jpg", "jpeg", "bmp", "webp"].contains(&ext.as_str()) {
            gfx::image_file(path, 720).map(Arc::new)
        } else {
            None
        };
        let dims = img.as_ref().map(|pm| (pm.width(), pm.height()));
        Self {
            path: path.into(),
            name,
            size_text,
            img,
            dims,
        }
    }
}

pub fn open(path: &str) {
    let ql = QuickLook::new(path);
    let _ = ql;
    crate::shell::launch(path);
}

impl Content for QuickLook {
    fn width(&self) -> f32 {
        440.0
    }
    fn padding(&self) -> (f32, f32) {
        (16.0, 14.0)
    }
    fn draw(&mut self, ui: &mut Ui) -> f32 {
        let w = ui.w;
        ui.text(0.0, 0.0, &self.name, 14.5, 700, white(0xF5), w - 80.0);
        let meta = match self.dims {
            Some((iw, ih)) => format!("{} · {}×{}", self.size_text, iw, ih),
            None => self.size_text.clone(),
        };
        ui.text(0.0, 22.0, &meta, 11.0, 400, white(0x90), w);
        let mut y = 46.0;
        if let Some(img) = &self.img {
            let max_h = 260.0;
            let sc = (w / img.width() as f32)
                .min(max_h / img.height() as f32)
                .min(1.0);
            let (dw, dh) = (img.width() as f32 * sc, img.height() as f32 * sc);
            ui.image(img, (w - dw) / 2.0, y, dw, dh);
            y += dh + 14.0;
        } else {
            ui.fill(0.0, y, w, 72.0, 10.0, white(0x10));
            ui.text_wrap(12.0, y + 18.0, "Inline preview supports PNG/JPG/BMP/WebP images. PDF & video files open cleanly in your default Windows viewer.", 11.5, 400, white(0x98), w - 24.0);
            y += 86.0;
        }
        let hov = ui.hit(1, 0.0, y, 140.0, 28.0);
        ui.fill(
            0.0,
            y,
            140.0,
            28.0,
            7.0,
            if hov {
                (ACCENT.0, ACCENT.1, ACCENT.2, 240)
            } else {
                (ACCENT.0, ACCENT.1, ACCENT.2, 200)
            },
        );
        ui.text_centre(70.0, y + 14.0, "Open Original", 11.5, 600, white(0xFF));
        y + 34.0
    }
    fn click(&mut self, id: u32, _fx: f32) -> Cmd {
        if id == 1 {
            crate::shell::launch(&self.path);
            return Cmd::Close;
        }
        Cmd::None
    }
    fn key(&mut self, vk: u32) -> Cmd {
        if vk == 0x1B {
            Cmd::Close
        } else {
            Cmd::None
        }
    }
}

/// Interactive Floating Calculator flyout.
pub struct FloatingCalc {
    expr: String,
    out: String,
}

impl FloatingCalc {
    pub fn new() -> Self {
        Self {
            expr: String::new(),
            out: "0".into(),
        }
    }
}

impl Content for FloatingCalc {
    fn width(&self) -> f32 {
        256.0
    }
    fn padding(&self) -> (f32, f32) {
        (14.0, 14.0)
    }
    fn draw(&mut self, ui: &mut Ui) -> f32 {
        let w = ui.w;
        ui.text(0.0, 0.0, "Calculator", 13.0, 700, white(0xF5), w);
        ui.fill(0.0, 24.0, w, 40.0, 8.0, white(0x14));
        let disp = if self.expr.is_empty() {
            &self.out
        } else {
            &self.expr
        };
        ui.text_mid(10.0, 44.0, disp, 18.0, 700, white(0xFF), w - 20.0);
        let keys = [
            ["7", "8", "9", "/"],
            ["4", "5", "6", "*"],
            ["1", "2", "3", "-"],
            ["C", "0", "=", "+"],
        ];
        let bw = (w - 18.0) / 4.0;
        let bh = 36.0;
        for (r, row) in keys.iter().enumerate() {
            for (c, lbl) in row.iter().enumerate() {
                let bx = c as f32 * (bw + 6.0);
                let by = 74.0 + r as f32 * (bh + 6.0);
                let id = 10 + (r * 4 + c) as u32;
                let hov = ui.hit(id, bx, by, bw, bh);
                let bg = if c == 3 || *lbl == "=" {
                    (0xFF, 0x9F, 0x0A, if hov { 255 } else { 220 })
                } else if *lbl == "C" {
                    white(if hov { 0x45 } else { 0x30 })
                } else {
                    white(if hov { 0x2E } else { 0x1A })
                };
                ui.fill(bx, by, bw, bh, 8.0, bg);
                ui.text_centre(bx + bw / 2.0, by + bh / 2.0, lbl, 14.0, 600, white(0xFF));
            }
        }
        74.0 + 4.0 * (bh + 6.0)
    }
    fn click(&mut self, id: u32, _fx: f32) -> Cmd {
        if (10..26).contains(&id) {
            let keys = [
                "7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "C", "0", "=", "+",
            ];
            match keys[(id - 10) as usize] {
                "C" => {
                    self.expr.clear();
                    self.out = "0".into();
                }
                "=" => {
                    if let Some(v) = crate::spotlight::calc(&self.expr) {
                        self.out = if v.fract().abs() < 1e-9 {
                            format!("{v:.0}")
                        } else {
                            format!("{v:.6}")
                        };
                        self.expr = self.out.clone();
                    }
                }
                k => self.expr.push_str(k),
            }
        }
        Cmd::None
    }
    fn char(&mut self, c: char) -> Cmd {
        if c.is_ascii_digit() || ['+', '-', '*', '/', '.', '(', ')'].contains(&c) {
            self.expr.push(c);
        } else if c == '\u{08}' {
            self.expr.pop();
        } else if c == '\r' || c == '=' {
            if let Some(v) = crate::spotlight::calc(&self.expr) {
                self.out = if v.fract().abs() < 1e-9 {
                    format!("{v:.0}")
                } else {
                    format!("{v:.6}")
                };
                self.expr = self.out.clone();
            }
        }
        Cmd::None
    }
    fn key(&mut self, vk: u32) -> Cmd {
        if vk == 0x1B {
            Cmd::Close
        } else {
            Cmd::None
        }
    }
}

/// Opens the native Windows color picker and copies the chosen `#RRGGBB` hex code to the clipboard.
pub fn pick_color_to_clipboard(owner: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::Controls::Dialogs::{
        ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
    };
    let mut cust = [COLORREF(0xFFFFFF); 16];
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(0xFF840A),
        lpCustColors: cust.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut cc) }.as_bool() {
        let c = cc.rgbResult.0;
        let hex = format!(
            "#{:02X}{:02X}{:02X}",
            c & 0xFF,
            (c >> 8) & 0xFF,
            (c >> 16) & 0xFF
        );
        crate::shell::copy_text(&hex);
        Some(hex)
    } else {
        None
    }
}
