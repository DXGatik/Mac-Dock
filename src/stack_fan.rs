//! macOS-style Accordion / Fan stack for the Downloads folder (and pinned dock folders).
//!
//! Pops upward from the dock icon in a curved fan: newest files near the icon, older ones rising along
//! an arc with frosted rounded filename pills angled alongside each icon/thumbnail, topped by an
//! "N More in Explorer" row with a circular arrow badge. Runs on its own layered, topmost, no-activate
//! thread so it uses 0% CPU when closed and never blocks the dock UI thread while reading thumbnails.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap,
    PixmapPaint, Point, Rect, SpreadMode, Stroke, Transform,
};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::{self, Font, Surface};

pub struct Request {
    pub key: String,
    pub dir: String,
    /// Folder icon rect in screen px.
    pub anchor: RECT,
    /// Monitor bounds in screen px.
    pub monitor: RECT,
    pub scale: f32,
    pub motion: bool,
    pub dark: bool,
    /// 0 = bottom dock, 1 = left dock, -1 = right dock.
    pub side: i8,
    /// Dock HWND notified via `WM_STACK_STATE` when opening/closing so the dock swaps its arrow icon.
    pub dock: isize,
}

pub const WM_STACK_STATE: u32 = WM_APP + 49;

const WM_STACK_SHOW: u32 = WM_APP + 1;
const WM_STACK_HIDE: u32 = WM_APP + 2;

const MAX_FILES: usize = 8;
const ICON_SZ: f32 = 46.0;
const ROW_STEP: f32 = 55.0;
const PILL_H: f32 = 30.0;
const PILL_GAP: f32 = 12.0;
const PILL_PAD_X: f32 = 14.0;
const MAX_PILL_TEXT: f32 = 280.0;
const GAP_ABOVE_ICON: f32 = 18.0;
const MARGIN: f32 = 28.0;
const OPEN_SECS: f32 = 0.40;
const CLOSE_SECS: f32 = 0.22;
/// 2× supersampling factor so rotated pills, typography, badges, and thumbnails render Retina HD sharp.
const SS: f32 = 2.0;

static HWND_STACK: AtomicIsize = AtomicIsize::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);
static KEY: Mutex<String> = Mutex::new(String::new());
static PENDING: Mutex<Option<Request>> = Mutex::new(None);

fn post(msg: u32) {
    let h = HWND_STACK.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), msg, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn show(r: Request) {
    if HWND_STACK.load(Ordering::Relaxed) == 0 {
        return;
    }
    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = r.key.clone();
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    OPEN.store(true, Ordering::Relaxed);
    post(WM_STACK_SHOW);
}

pub fn hide() {
    if OPEN.load(Ordering::Relaxed) {
        post(WM_STACK_HIDE);
    }
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

pub fn open_for(key: &str) -> bool {
    is_open() && *KEY.lock().unwrap_or_else(|e| e.into_inner()) == key
}

/// BGRA helper (`tiny-skia` surfaces here are BGRA in memory).
#[inline]
fn col(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(b, g, r, a)
}

fn paint_col(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(col(r, g, b, a));
    p.anti_alias = true;
    p
}

fn ease_out_back(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x >= 1.0 {
        return 1.0;
    }
    let c1 = 1.15;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

struct Entry {
    path: String,
    is_dir: bool,
    icon: Pixmap,
    pill: Pixmap,
    pill_hover: Pixmap,
    /// Center of the icon in window px (at rest).
    ix: f32,
    iy: f32,
    /// Tilt angle in degrees (negative leans gently right/up along arc, matching macOS fan feel).
    angle: f32,
    /// Hover interpolation 0..1.
    hover: f32,
}

#[derive(Clone, Copy)]
struct RowPose {
    ix: f32,
    iy: f32,
    angle: f32,
    scale: f32,
    alpha: f32,
}

struct Stack {
    hwnd: HWND,
    rows: Vec<Entry>,
    s: f32,
    dark: bool,
    /// True when pill labels sit to the left of icons (center/right dock icon).
    labels_left: bool,
    pos: (i32, i32),
    size: (u32, u32),
    anchor: RECT,
    origin_local: (f32, f32),
    open: f32,
    closing: bool,
    motion: bool,
    dock: isize,
    hovered: Option<usize>,
    last: Instant,
    opened_at: Instant,
    lbtn_was_down: bool,
    surface: Option<Surface>,
    drawn: bool,
}

thread_local! {
    static STATE: std::cell::RefCell<Option<Stack>> = const { std::cell::RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Stack) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn is_image_ext(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico"
    )
}

/// Build the 2× supersampled rounded icon/thumbnail card (razor-sharp 256 px shell thumbnails/icons).
fn make_icon_card(path: &str, s: f32) -> Pixmap {
    let s = s * SS;
    let pad = (6.0 * s).ceil() as u32;
    let body = (ICON_SZ * s).round().max(32.0) as u32;
    let total = body + pad * 2;
    let Some(mut pm) = Pixmap::new(total, total) else {
        return Pixmap::new(1, 1).expect("1x1 fallback pixmap");
    };
    let ox = pad as f32;
    let oy = pad as f32;
    let bs = body as f32;
    let r = (9.5 * s).min(bs * 0.25);

    // Subtle drop shadow under the card/icon.
    if let Some(sh) = gfx::rrect_shadow(ox, oy + 2.5 * s, bs, bs, r, 6.0 * s, (0, 0, 0, 0x62)) {
        pm.draw_pixmap(
            0,
            0,
            sh.0.as_ref(),
            &PixmapPaint::default(),
            Transform::from_translate(sh.1, sh.2),
            None,
        );
    }

    let img_thumb = if is_image_ext(path) {
        gfx::image_file(path, 256)
    } else {
        None
    };

    if let (Some(src), Some(mut card)) = (img_thumb, Pixmap::new(body, body)) {
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, bs, bs) {
            card.fill_rect(
                rect,
                &paint_col(255, 255, 255, 246),
                Transform::identity(),
                None,
            );
        }
        let inner_pad = (3.5 * s).round();
        let inner = (bs - inner_pad * 2.0).max(8.0);
        let k = (inner / src.width().max(1) as f32).min(inner / src.height().max(1) as f32);
        let (tw, th) = (src.width() as f32 * k, src.height() as f32 * k);
        let tx = (bs - tw) / 2.0;
        let ty = (bs - th) / 2.0;
        card.draw_pixmap(
            0,
            0,
            src.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..Default::default()
            },
            Transform::from_row(k, 0.0, 0.0, k, tx, ty),
            None,
        );
        if let (Some(clip), Some(mut mask)) =
            (gfx::rrect(0.0, 0.0, bs, bs, r), Mask::new(body, body))
        {
            mask.fill_path(&clip, FillRule::Winding, true, Transform::identity());
            card.apply_mask(&mask);
        }
        pm.draw_pixmap(
            pad as i32,
            pad as i32,
            card.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        if let Some(rim) = gfx::rrect(ox + 0.5, oy + 0.5, bs - 1.0, bs - 1.0, (r - 0.5).max(1.0)) {
            pm.stroke_path(
                &rim,
                &paint_col(255, 255, 255, 210),
                &Stroke {
                    width: 1.5,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    } else if let Some(ic) = crate::shell::thumbnail_or_icon(path, 256) {
        let k = (bs / ic.width().max(1) as f32).min(bs / ic.height().max(1) as f32);
        let (tw, th) = (ic.width() as f32 * k, ic.height() as f32 * k);
        pm.draw_pixmap(
            0,
            0,
            ic.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..Default::default()
            },
            Transform::from_row(k, 0.0, 0.0, k, ox + (bs - tw) / 2.0, oy + (bs - th) / 2.0),
            None,
        );
    } else {
        // Clean folded-corner document fallback with subtle arrow (matches macOS generic file tile).
        let (fx, fy, fw, fh) = (ox + 5.0 * s, oy + 2.0 * s, bs - 10.0 * s, bs - 4.0 * s);
        let fold = 9.0 * s;
        let mut pb = PathBuilder::new();
        pb.move_to(fx + 4.0 * s, fy);
        pb.line_to(fx + fw - fold, fy);
        pb.line_to(fx + fw, fy + fold);
        pb.line_to(fx + fw, fy + fh - 4.0 * s);
        pb.quad_to(fx + fw, fy + fh, fx + fw - 4.0 * s, fy + fh);
        pb.line_to(fx + 4.0 * s, fy + fh);
        pb.quad_to(fx, fy + fh, fx, fy + fh - 4.0 * s);
        pb.line_to(fx, fy + 4.0 * s);
        pb.quad_to(fx, fy, fx + 4.0 * s, fy);
        pb.close();
        if let Some(doc) = pb.finish() {
            pm.fill_path(
                &doc,
                &paint_col(248, 249, 252, 248),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            pm.stroke_path(
                &doc,
                &paint_col(0, 0, 0, 38),
                &Stroke {
                    width: 1.0,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
        let mut fb = PathBuilder::new();
        fb.move_to(fx + fw - fold, fy);
        fb.line_to(fx + fw - fold, fy + fold);
        fb.line_to(fx + fw, fy + fold);
        fb.close();
        if let Some(ear) = fb.finish() {
            pm.fill_path(
                &ear,
                &paint_col(224, 228, 236, 255),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        let cx = fx + fw / 2.0;
        let cy = fy + fh * 0.57;
        let u = fw * 0.24;
        if let Some(ring) = PathBuilder::from_circle(cx, cy, u * 1.15) {
            pm.fill_path(
                &ring,
                &paint_col(220, 226, 236, 210),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        let mut ab = PathBuilder::new();
        ab.move_to(cx, cy - u * 0.65);
        ab.line_to(cx, cy + u * 0.45);
        ab.move_to(cx - u * 0.45, cy + u * 0.08);
        ab.line_to(cx, cy + u * 0.55);
        ab.line_to(cx + u * 0.45, cy + u * 0.08);
        if let Some(ar) = ab.finish() {
            pm.stroke_path(
                &ar,
                &paint_col(122, 128, 140, 240),
                &Stroke {
                    width: (1.8 * s).max(1.2),
                    line_cap: tiny_skia::LineCap::Round,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }
    pm
}

/// 2× supersampled circular frosted glass badge with a curved forward arrow (matches "N More in Finder" icon).
fn make_more_badge(s: f32, dark: bool) -> Pixmap {
    let s = s * SS;
    let pad = (6.0 * s).ceil() as u32;
    let body = (ICON_SZ * s).round().max(32.0) as u32;
    let total = body + pad * 2;
    let Some(mut pm) = Pixmap::new(total, total) else {
        return Pixmap::new(1, 1).expect("1x1 fallback pixmap");
    };
    let cx = total as f32 / 2.0;
    let cy = total as f32 / 2.0;
    let rad = body as f32 * 0.45;

    if let Some(sh) = gfx::rrect_shadow(
        cx - rad,
        cy - rad + 2.5 * s,
        rad * 2.0,
        rad * 2.0,
        rad,
        6.0 * s,
        (0, 0, 0, 0x58),
    ) {
        pm.draw_pixmap(
            0,
            0,
            sh.0.as_ref(),
            &PixmapPaint::default(),
            Transform::from_translate(sh.1, sh.2),
            None,
        );
    }
    if let Some(c) = PathBuilder::from_circle(cx, cy, rad) {
        let top_c = if dark {
            col(76, 80, 92, 232)
        } else {
            col(255, 255, 255, 238)
        };
        let bot_c = if dark {
            col(44, 46, 54, 232)
        } else {
            col(234, 237, 244, 232)
        };
        let mut p = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(lg) = LinearGradient::new(
            Point::from_xy(cx, cy - rad),
            Point::from_xy(cx, cy + rad),
            vec![GradientStop::new(0.0, top_c), GradientStop::new(1.0, bot_c)],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            p.shader = lg;
        }
        pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        let rim_c = if dark {
            paint_col(255, 255, 255, 72)
        } else {
            paint_col(255, 255, 255, 225)
        };
        pm.stroke_path(
            &c,
            &rim_c,
            &Stroke {
                width: 1.2 * s.max(0.8),
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
    // Curved forward arrow glyph drawn cleanly with vector path.
    let mut pb = PathBuilder::new();
    let u = rad * 0.44;
    pb.move_to(cx - u * 0.85, cy + u * 0.55);
    pb.quad_to(cx - u * 0.75, cy - u * 0.25, cx + u * 0.15, cy - u * 0.25);
    pb.line_to(cx + u * 0.15, cy - u * 0.78);
    pb.line_to(cx + u * 0.98, cy + u * 0.02);
    pb.line_to(cx + u * 0.15, cy + u * 0.82);
    pb.line_to(cx + u * 0.15, cy + u * 0.26);
    pb.quad_to(cx - u * 0.35, cy + u * 0.22, cx - u * 0.85, cy + u * 0.55);
    pb.close();
    if let Some(arrow) = pb.finish() {
        let ap = if dark {
            paint_col(245, 246, 250, 245)
        } else {
            paint_col(48, 42, 40, 232)
        };
        pm.fill_path(&arrow, &ap, FillRule::Winding, Transform::identity(), None);
    }
    pm
}

/// Build the 2× supersampled frosted glass rounded pill for a row label (razor-sharp tilted Retina text!).
fn make_pill(label: &str, s: f32, dark: bool, hovered: bool) -> Pixmap {
    let s = s * SS;
    let font = Font {
        face: gfx::ui_face(),
        px: (13.0 * s).round().max(16.0) as i32,
        weight: 500,
    };
    let text = crate::fan::fit(label, font, MAX_PILL_TEXT * s);
    let tw = gfx::measure(&text, font).0 as f32;
    let pw = (tw + PILL_PAD_X * 2.0 * s).round().max(48.0 * s);
    let ph = (PILL_H * s).round();
    let pad = (6.0 * s).ceil();
    let (w, h) = (
        (pw + pad * 2.0).ceil() as u32,
        (ph + pad * 2.0).ceil() as u32,
    );
    let Some(mut pm) = Pixmap::new(w.max(1), h.max(1)) else {
        return Pixmap::new(1, 1).expect("1x1 fallback pixmap");
    };
    let r = ph / 2.0;

    if let Some(sh) = gfx::rrect_shadow(
        pad,
        pad + 2.0 * s,
        pw,
        ph,
        r,
        5.0 * s,
        (0, 0, 0, if hovered { 0x62 } else { 0x42 }),
    ) {
        pm.draw_pixmap(
            0,
            0,
            sh.0.as_ref(),
            &PixmapPaint::default(),
            Transform::from_translate(sh.1, sh.2),
            None,
        );
    }
    if let Some(shape) = gfx::rrect(pad, pad, pw, ph, r) {
        let (c0, c1) = match (dark, hovered) {
            (true, false) => (col(44, 46, 54, 224), col(28, 30, 36, 224)),
            (true, true) => (col(20, 134, 255, 240), col(10, 108, 228, 240)),
            (false, false) => (col(255, 255, 255, 232), col(244, 246, 250, 224)),
            (false, true) => (col(18, 132, 255, 244), col(8, 108, 230, 244)),
        };
        let mut p = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(lg) = LinearGradient::new(
            Point::from_xy(pad, pad),
            Point::from_xy(pad, pad + ph),
            vec![GradientStop::new(0.0, c0), GradientStop::new(1.0, c1)],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            p.shader = lg;
        }
        pm.fill_path(&shape, &p, FillRule::Winding, Transform::identity(), None);
        let rim = if hovered {
            paint_col(255, 255, 255, 130)
        } else if dark {
            paint_col(255, 255, 255, 56)
        } else {
            paint_col(255, 255, 255, 210)
        };
        pm.stroke_path(
            &shape,
            &rim,
            &Stroke {
                width: 1.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        if !dark && !hovered {
            pm.stroke_path(
                &shape,
                &paint_col(0, 0, 0, 24),
                &Stroke {
                    width: 0.75,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }
    let rgb = if hovered || dark {
        (255, 255, 255)
    } else {
        (26, 26, 31)
    };
    if let Some(timg) = gfx::text_ex(&text, font, rgb) {
        let tx = (pad + (pw - timg.width() as f32) / 2.0).round() as i32;
        let ty = (pad + (ph - timg.height() as f32) / 2.0).round() as i32;
        pm.draw_pixmap(
            tx,
            ty,
            timg.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    pm
}

/// Read directory items (newest first), returning `(shown, remaining_count)`.
fn read_stack_dir(dir: &str, max_show: usize) -> (Vec<(String, String)>, usize) {
    let mut files: Vec<(SystemTime, String, String)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
                        return None;
                    }
                    let md = e.metadata().ok()?;
                    let t = md.created().or_else(|_| md.modified()).ok()?;
                    Some((t, name, e.path().to_string_lossy().into_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let total = files.len();
    let shown: Vec<(String, String)> = files
        .into_iter()
        .take(max_show)
        .map(|(_, n, p)| (n, p))
        .collect();
    let rem = total.saturating_sub(shown.len());
    (shown, rem)
}

impl Stack {
    fn row_pose(&self, i: usize, n: usize) -> RowPose {
        let e = &self.rows[i];
        let lag = (i as f32 / n.max(1) as f32) * 0.34;
        let raw_t = if self.closing {
            ((self.open - (1.0 - lag) * 0.18) / 0.82).clamp(0.0, 1.0)
        } else {
            ((self.open - lag) / (1.0 - lag).max(0.2)).clamp(0.0, 1.0)
        };
        let t = if self.closing {
            ease_out_cubic(raw_t)
        } else {
            ease_out_back(raw_t)
        };
        let h_boost = 1.0 + 0.10 * e.hover;
        let lift_y = -3.0 * self.s * e.hover;
        let shift_x = if self.labels_left { -4.0 } else { 4.0 } * self.s * e.hover;
        RowPose {
            ix: lerp(self.origin_local.0, e.ix, t) + shift_x,
            iy: lerp(self.origin_local.1, e.iy, t) + lift_y,
            angle: e.angle * t * (1.0 - 0.35 * e.hover),
            scale: lerp(0.32, 1.0, t.clamp(0.0, 1.12)) * h_boost,
            alpha: (raw_t * 2.2).clamp(0.0, 1.0),
        }
    }

    fn pill_center_local(&self, i: usize, pose: RowPose) -> (f32, f32) {
        let e = &self.rows[i];
        let pad = (6.0 * self.s).ceil();
        let icon_half = ICON_SZ * self.s * 0.5 * pose.scale;
        let pill_w = (e.pill.width() as f32 / SS - pad * 2.0).max(1.0);
        let dist = icon_half + PILL_GAP * self.s + pill_w * 0.5;
        let dir = if self.labels_left { -1.0 } else { 1.0 };
        let a = pose.angle.to_radians();
        (
            pose.ix + dir * dist * a.cos(),
            pose.iy + dir * dist * a.sin(),
        )
    }

    fn hit_test(&self, lx: f32, ly: f32) -> Option<usize> {
        let n = self.rows.len();
        for i in (0..n).rev() {
            let p = self.row_pose(i, n);
            let e = &self.rows[i];
            let iw = ICON_SZ * self.s * p.scale * 0.5 + 8.0 * self.s;
            if (lx - p.ix).abs() <= iw && (ly - p.iy).abs() <= iw {
                return Some(i);
            }
            let (px, py) = self.pill_center_local(i, p);
            let pw = e.pill.width() as f32 / SS * 0.5;
            let ph = e.pill.height() as f32 / SS * 0.5;
            if let Some(inv) = Transform::from_translate(px, py)
                .pre_rotate(p.angle)
                .invert()
            {
                let mut pt = Point::from_xy(lx, ly);
                inv.map_point(&mut pt);
                if pt.x.abs() <= pw && pt.y.abs() <= ph {
                    return Some(i);
                }
            }
        }
        None
    }

    fn build_layout(&mut self, r: Request, items: Vec<(String, String)>, remaining: usize) {
        let s = r.scale.max(0.5);
        self.s = s;
        self.dark = r.dark;
        self.motion = r.motion;
        self.anchor = r.anchor;
        let ax = (r.anchor.left + r.anchor.right) as f32 / 2.0;
        let ay = (r.anchor.top + r.anchor.bottom) as f32 / 2.0;
        let mon_mid_x = (r.monitor.left + r.monitor.right) as f32 / 2.0;
        // Side docks bow inward; bottom dock bows left for center/right icons (like Downloads & Trash) so pills stay on-screen.
        self.labels_left = match r.side {
            1 => false,
            -1 => true,
            _ => ax >= mon_mid_x - 40.0 * s,
        };

        let max_avail_h =
            (r.anchor.top as f32 - r.monitor.top as f32 - GAP_ABOVE_ICON * s - 46.0 * s)
                .max(ROW_STEP * 2.0 * s);
        let fit_rows = ((max_avail_h / (ROW_STEP * s)).floor() as usize).clamp(2, MAX_FILES + 1);
        let step_px = if items.len() + 1 > fit_rows {
            (max_avail_h / (items.len() + 1).max(2) as f32).max(40.0 * s)
        } else {
            ROW_STEP * s
        };

        let mut rows: Vec<Entry> = Vec::new();
        let bow = if self.labels_left { 1.0 } else { -1.0 };
        let base_y = r.anchor.top as f32 - GAP_ABOVE_ICON * s - ICON_SZ * s * 0.5;
        let total_rows = items.len().max(0) + 1;

        for (i, (name, path)) in items.into_iter().enumerate() {
            let t = if total_rows > 1 {
                i as f32 / (total_rows - 1) as f32
            } else {
                0.0
            };
            let dx = bow * 32.0 * s * t * t;
            let angle = -bow * 9.5 * t.powf(1.2);
            rows.push(Entry {
                path: path.clone(),
                is_dir: false,
                icon: make_icon_card(&path, s),
                pill: make_pill(&name, s, r.dark, false),
                pill_hover: make_pill(&name, s, r.dark, true),
                ix: ax + dx,
                iy: base_y - i as f32 * step_px,
                angle,
                hover: 0.0,
            });
        }

        // Top row: "N More in Explorer" (or "Open in Explorer") with circular curved arrow badge.
        let top_i = rows.len();
        let t = if total_rows > 1 {
            top_i as f32 / (total_rows - 1) as f32
        } else {
            0.0
        };
        let top_lbl = if remaining > 0 {
            format!("{remaining} More in Explorer")
        } else {
            "Open in Explorer".to_string()
        };
        rows.push(Entry {
            path: r.dir,
            is_dir: true,
            icon: make_more_badge(s, r.dark),
            pill: make_pill(&top_lbl, s, r.dark, false),
            pill_hover: make_pill(&top_lbl, s, r.dark, true),
            ix: ax + bow * 32.0 * s * t * t,
            iy: base_y - top_i as f32 * step_px,
            angle: -bow * 9.5 * t.powf(1.2),
            hover: 0.0,
        });

        // Compute tight screen bounding box across every row icon + angled pill.
        let (mut l, mut tp, mut rt, mut btm) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let dir = if self.labels_left { -1.0 } else { 1.0 };
        let pad_px = (6.0 * s).ceil();
        for e in &rows {
            let iw = e.icon.width() as f32 / SS * 0.58;
            let ih = e.icon.height() as f32 / SS * 0.58;
            l = l.min(e.ix - iw);
            rt = rt.max(e.ix + iw);
            tp = tp.min(e.iy - ih);
            btm = btm.max(e.iy + ih);

            let pill_w = e.pill.width() as f32 / SS - pad_px * 2.0;
            let dist = ICON_SZ * s * 0.5 + PILL_GAP * s + pill_w * 0.5;
            let a = e.angle.to_radians();
            let px = e.ix + dir * dist * a.cos();
            let py = e.iy + dir * dist * a.sin();
            let (hw, hh) = (
                e.pill.width() as f32 / SS * 0.5,
                e.pill.height() as f32 / SS * 0.5,
            );
            let tf = Transform::from_translate(px, py).pre_rotate(e.angle);
            let mut pts = [
                Point::from_xy(-hw, -hh),
                Point::from_xy(hw, -hh),
                Point::from_xy(-hw, hh),
                Point::from_xy(hw, hh),
            ];
            tf.map_points(&mut pts);
            for pt in pts {
                l = l.min(pt.x);
                rt = rt.max(pt.x);
                tp = tp.min(pt.y);
                btm = btm.max(pt.y);
            }
        }
        let m = MARGIN * s;
        l -= m;
        tp -= m;
        rt += m;
        btm = (btm + m).max(r.anchor.bottom as f32);
        // Clamp cleanly to the monitor.
        let sx = if l < r.monitor.left as f32 {
            r.monitor.left as f32 - l
        } else if rt > r.monitor.right as f32 {
            r.monitor.right as f32 - rt
        } else {
            0.0
        };
        l += sx;
        rt += sx;
        tp = tp.max(r.monitor.top as f32);
        btm = btm.min(r.monitor.bottom as f32);

        self.pos = (l.floor() as i32, tp.floor() as i32);
        self.size = (
            (rt - l).ceil().max(1.0) as u32,
            (btm - tp).ceil().max(1.0) as u32,
        );
        self.origin_local = (ax - self.pos.0 as f32, ay - self.pos.1 as f32);
        for e in &mut rows {
            e.ix = e.ix + sx - self.pos.0 as f32;
            e.iy -= self.pos.1 as f32;
        }
        self.rows = rows;
        self.open = if self.motion { 0.0 } else { 1.0 };
        self.closing = false;
        self.hovered = None;
        self.last = Instant::now();
        self.opened_at = Instant::now();
        self.lbtn_was_down =
            unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        self.surface = Surface::new(self.size.0, self.size.1);
        self.drawn = false;
    }

    fn start(&mut self, r: Request) {
        self.dock = r.dock;
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let (items, remaining) = read_stack_dir(&r.dir, MAX_FILES);
        self.build_layout(r, items, remaining);
        if com {
            unsafe { CoUninitialize() };
        }
        if self.rows.is_empty() {
            self.finish();
            return;
        }
        if self.dock != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(self.dock as *mut _),
                    WM_STACK_STATE,
                    WPARAM(1),
                    LPARAM(0),
                );
            }
        }
        self.render();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    fn close(&mut self) {
        if self.rows.is_empty() {
            self.finish();
            return;
        }
        self.closing = true;
        self.hovered = None;
        if !self.motion {
            self.finish();
        }
    }

    fn finish(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.rows.clear();
        self.surface = None;
        self.closing = false;
        // a newer stack may already be waiting to be shown
        let still = PENDING.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if !still {
            OPEN.store(false, Ordering::Relaxed);
        }
        if self.dock != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(self.dock as *mut _),
                    WM_STACK_STATE,
                    WPARAM(still as usize),
                    LPARAM(0),
                );
            }
        }
    }

    fn paint(&self, pm: &mut tiny_skia::PixmapMut) {
        pm.fill(Color::TRANSPARENT);
        let n = self.rows.len();
        let fade = if self.closing {
            ease_out_cubic(self.open)
        } else {
            1.0
        };
        for i in 0..n {
            let e = &self.rows[i];
            let p = self.row_pose(i, n);
            let a = (p.alpha * fade).clamp(0.0, 1.0);
            if a < 0.01 {
                continue;
            }
            // Draw pill label first (2× supersampled -> Bicubic downscale for crisp tilted Retina text!).
            let (px, py) = self.pill_center_local(i, p);
            let (pw, ph) = (e.pill.width() as f32, e.pill.height() as f32);
            let psc = p.scale.min(1.06) / SS;
            let ptf = Transform::from_translate(px, py)
                .pre_rotate(p.angle)
                .pre_scale(psc, psc)
                .pre_translate(-pw / 2.0, -ph / 2.0);
            if e.hover < 0.99 {
                gfx::draw_pixmap_aa(
                    pm,
                    &e.pill,
                    a * (1.0 - e.hover),
                    FilterQuality::Bicubic,
                    ptf,
                );
            }
            if e.hover > 0.01 {
                gfx::draw_pixmap_aa(pm, &e.pill_hover, a * e.hover, FilterQuality::Bicubic, ptf);
            }
            // Draw icon / thumbnail card along the arc (2× supersampled -> Bicubic HD sharp!).
            let (iw, ih) = (e.icon.width() as f32, e.icon.height() as f32);
            let isc = p.scale / SS;
            let itf = Transform::from_translate(p.ix, p.iy)
                .pre_rotate(p.angle)
                .pre_scale(isc, isc)
                .pre_translate(-iw / 2.0, -ih / 2.0);
            gfx::draw_pixmap_aa(pm, &e.icon, a, FilterQuality::Bicubic, itf);
        }
    }

    fn render(&mut self) {
        let Some(mut sf) = self.surface.take() else {
            return;
        };
        self.paint(&mut sf.pixmap());
        sf.present(self.hwnd, self.pos.0, self.pos.1);
        self.surface = Some(sf);
        self.drawn = true;
    }

    fn tick(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.05);
        self.last = now;
        let mut moving = false;

        if self.closing {
            self.open = (self.open - dt / CLOSE_SECS).max(0.0);
            if self.open <= 0.0 {
                self.finish();
                return;
            }
            moving = true;
        } else if self.open < 1.0 {
            self.open = (self.open + dt / OPEN_SECS).min(1.0);
            moving = true;
        }

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let lx = (pt.x - self.pos.0) as f32;
        let ly = (pt.y - self.pos.1) as f32;

        // Close on Esc or clicking outside without stealing focus from foreground apps.
        if !self.closing && self.opened_at.elapsed().as_millis() > 180 {
            let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            let ldown = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let rdown = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let just_clicked = ldown && !self.lbtn_was_down;
            self.lbtn_was_down = ldown;
            let on_anchor = pt.x >= self.anchor.left
                && pt.x <= self.anchor.right
                && pt.y >= self.anchor.top
                && pt.y <= self.anchor.bottom;
            let on_stack = self.hit_test(lx, ly).is_some();
            if esc || ((just_clicked || rdown) && !on_stack && !on_anchor) {
                self.close();
            }
        }

        let hov = if self.closing || self.open < 0.35 {
            None
        } else {
            self.hit_test(lx, ly)
        };
        if hov != self.hovered {
            self.hovered = hov;
            moving = true;
        }
        let k = if self.motion {
            1.0 - (-dt * 18.0).exp()
        } else {
            1.0
        };
        for (i, e) in self.rows.iter_mut().enumerate() {
            let want = if Some(i) == hov { 1.0 } else { 0.0 };
            let next = if (e.hover - want).abs() < 0.006 {
                want
            } else {
                e.hover + (want - e.hover) * k
            };
            if next != e.hover {
                e.hover = next;
                moving = true;
            }
        }
        if moving || !self.drawn {
            self.render();
        }
    }

    fn click(&mut self, lx: f32, ly: f32) {
        if self.closing || self.rows.is_empty() {
            return;
        }
        if let Some(i) = self.hit_test(lx, ly) {
            let target = self.rows[i].path.clone();
            let _ = self.rows[i].is_dir;
            self.close();
            crate::shell::launch(&target);
        } else {
            self.close();
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_STACK_SHOW => {
            if let Some(r) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() {
                with(|s| s.start(r));
            }
            return LRESULT(0);
        }
        WM_STACK_HIDE => {
            with(|s| s.close());
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let on_item = with(|s| {
                s.hit_test((pt.x - s.pos.0) as f32, (pt.y - s.pos.1) as f32)
                    .is_some()
            })
            .unwrap_or(false);
            let cur =
                LoadCursorW(None, if on_item { IDC_HAND } else { IDC_ARROW }).unwrap_or_default();
            SetCursor(cur);
            return LRESULT(1);
        }
        WM_LBUTTONUP => {
            let (x, y) = (
                (lp.0 & 0xFFFF) as i16 as f32,
                ((lp.0 >> 16) & 0xFFFF) as i16 as f32,
            );
            with(|s| s.click(x, y));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub fn start() {
    let _ = std::thread::Builder::new()
        .name("stack-fan".into())
        .spawn(|| unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                return;
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: w!("MacDockStackFan"),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("MacDockStackFan"),
                w!("MacDock Downloads Fan"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                HWND::default(),
                HMENU::default(),
                hinst,
                None,
            ) else {
                return;
            };
            STATE.with(|st| {
                *st.borrow_mut() = Some(Stack {
                    hwnd,
                    rows: Vec::new(),
                    s: 1.0,
                    dark: false,
                    labels_left: true,
                    pos: (0, 0),
                    size: (1, 1),
                    anchor: RECT::default(),
                    origin_local: (0.0, 0.0),
                    open: 0.0,
                    closing: false,
                    motion: true,
                    dock: 0,
                    hovered: None,
                    last: Instant::now(),
                    opened_at: Instant::now(),
                    lbtn_was_down: false,
                    surface: None,
                    drawn: false,
                })
            });
            HWND_STACK.store(hwnd.0 as isize, Ordering::Relaxed);
            let open = || with(|s| !s.rows.is_empty()).unwrap_or(false);
            let mut msg = MSG::default();
            loop {
                if !open() {
                    if !GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                        return;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if open() {
                    let t = Instant::now();
                    if with(|s| t.duration_since(s.last).as_millis() >= 10).unwrap_or(false) {
                        with(|s| s.tick());
                    }
                    let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                    if let Some(rest) = std::time::Duration::from_millis(4).checked_sub(t.elapsed())
                    {
                        std::thread::sleep(rest);
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_and_stays_monotonic_near_end() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_back(0.75) > 0.9);
        assert_eq!(ease_out_back(1.0), 1.0);
    }

    #[test]
    #[ignore]
    fn stack_fan_snapshot() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let items = vec![
            (
                "opencode-desktop-mac-arm64.dmg".into(),
                "opencode.dmg".into(),
            ),
            (
                "SparkPC-Tuneup_0.1.8_aarch64.dmg".into(),
                "spark.dmg".into(),
            ),
            ("gingerbread.png".into(), "gingerbread.png".into()),
            ("heart-69-128.png".into(), "heart128.png".into()),
            ("heart-69-32.png".into(), "heart32.png".into()),
            ("repository-open-graph-template.png".into(), "og.png".into()),
            ("AbacusAI-arm64-2.5.5.pkg".into(), "abacus.pkg".into()),
        ];
        let mut st = Stack {
            hwnd: HWND::default(),
            rows: Vec::new(),
            s: 1.25,
            dark: false,
            labels_left: true,
            pos: (0, 0),
            size: (1, 1),
            anchor: RECT {
                left: 1320,
                top: 820,
                right: 1390,
                bottom: 890,
            },
            origin_local: (0.0, 0.0),
            open: 1.0,
            closing: false,
            motion: true,
            dock: 0,
            hovered: None,
            last: Instant::now(),
            opened_at: Instant::now(),
            lbtn_was_down: false,
            surface: None,
            drawn: false,
        };
        let req = Request {
            key: "downloads".into(),
            dir: "C:\\Downloads".into(),
            anchor: st.anchor,
            monitor: RECT {
                left: 0,
                top: 0,
                right: 1600,
                bottom: 900,
            },
            scale: 1.25,
            motion: true,
            dark: false,
            side: 0,
            dock: 0,
        };
        st.build_layout(req, items, 47);
        st.open = 1.0;
        st.rows[2].hover = 1.0;
        let mut out = Pixmap::new(st.size.0, st.size.1).unwrap();
        let bg = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(st.size.0 as f32, st.size.1 as f32),
            vec![
                GradientStop::new(0.0, col(40, 56, 86, 255)),
                GradientStop::new(1.0, col(118, 86, 68, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        out.fill_rect(
            Rect::from_xywh(0.0, 0.0, st.size.0 as f32, st.size.1 as f32).unwrap(),
            &Paint {
                shader: bg,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        let mut layer = Pixmap::new(st.size.0, st.size.1).unwrap();
        st.paint(&mut layer.as_mut());
        out.draw_pixmap(
            0,
            0,
            layer.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        let path = format!(r"{}\target\stack_fan.png", env!("CARGO_MANIFEST_DIR"));
        assert!(gfx::save_png(&path, out.width(), out.height(), out.data()));
    }
}
