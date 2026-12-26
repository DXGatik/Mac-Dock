//! Christmas snow: a few flakes drifting down through the menu bar strip and fading out just under it.
//!
//! Its own thread and window (layered, topmost, click-through, never activates), like the fan, so the menu
//! bar's drawing is untouched. Cheap on purpose: 15 frames a second over a strip ~46 DIP tall, about one
//! flake per 45 DIP of width, and nothing at all (timer killed, window hidden) while paused or off.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::Instant;

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Transform};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::Surface;

/// DIPs: the menu bar's height, and how far under it the flakes fade out
const BAR: f32 = 30.0;
const FADE: f32 = 22.0;
const TIMER: usize = 1;

const WM_SNOW_RUN: u32 = WM_APP + 1; // wparam 1 = run, 0 = pause
const WM_SNOW_QUIT: u32 = WM_APP + 2;
/// re-read the screen once the current borrow is done (a display change can arrive mid-frame)
const WM_SNOW_LAYOUT: u32 = WM_APP + 3;
/// update the snowfall timer interval to match the active performance mode
const WM_SNOW_RATE: u32 = WM_APP + 4;
/// update the active monthly seasonal theme (1..=12, 0 = default Dec)
const WM_SNOW_THEME: u32 = WM_APP + 5;

static FRAME_MS: AtomicU32 = AtomicU32::new(22); // ~45 fps silky balanced default for Intel UHD graphics
static SEASON_ID: AtomicU32 = AtomicU32::new(12);

static HWND_SNOW: AtomicIsize = AtomicIsize::new(0);
/// the thread is up (or on its way): a second set(true) before its window exists must not start another
static ALIVE: AtomicBool = AtomicBool::new(false);
/// what the last set() asked for, so calling it on every dock refresh costs nothing
static WANT: AtomicBool = AtomicBool::new(false);

struct Flake {
    x: f32,
    y: f32,
    r: f32,
    speed: f32,
    sway: f32,
    phase: f32,
    spin: f32,
    alpha: f32,
    crystal: bool,
}

struct Snow {
    hwnd: HWND,
    surface: Option<Surface>,
    /// screen size in px, DIP scale
    w: i32,
    s: f32,
    flakes: Vec<Flake>,
    rng: u64,
    last: Instant,
    born: Instant,
    running: bool,
}

impl Snow {
    fn rand(&mut self) -> f32 {
        // xorshift64*: plenty for snow
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn new_flake(&mut self, anywhere: bool) -> Flake {
        let wd = self.w as f32 / self.s;
        let r = 0.9 + self.rand() * 1.9;
        let crystal = r >= 2.05 && self.rand() > 0.35;
        Flake {
            x: self.rand() * wd,
            y: if anywhere {
                self.rand() * (BAR + FADE)
            } else {
                -r - self.rand() * 12.0
            },
            r,
            // bigger flakes are nearer, so they fall noticeably faster and smoother
            speed: 20.0 + r * 9.0 + self.rand() * 10.0,
            sway: 3.5 + self.rand() * 8.0,
            phase: self.rand() * std::f32::consts::TAU,
            spin: (self.rand() - 0.5) * 1.4,
            alpha: 0.55 + self.rand() * 0.42,
            crystal,
        }
    }

    fn layout(&mut self) {
        let (w, _, s) = screen();
        self.w = w;
        self.s = s;
        let h = ((BAR + FADE) * s).ceil() as u32;
        self.surface = Surface::new(w.max(1) as u32, h.max(1));
        let n = ((w as f32 / s) / 28.0).round().clamp(12.0, 48.0) as usize;
        self.flakes.clear();
        for _ in 0..n {
            let f = self.new_flake(true);
            self.flakes.push(f);
        }
    }

    fn frame(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.2);
        self.last = Instant::now();
        let t = self.born.elapsed().as_secs_f32();
        let bottom = BAR + FADE;
        for i in 0..self.flakes.len() {
            let f = &mut self.flakes[i];
            f.y += f.speed * dt;
            if f.y - f.r > bottom {
                self.flakes[i] = self.new_flake(false);
            }
        }
        let Some(mut surf) = self.surface.take() else {
            return;
        };
        surf.bytes().fill(0);
        self.draw(&mut surf.pixmap(), t);
        surf.present(self.hwnd, 0, 0);
        self.surface = Some(surf);
    }

    fn draw(&self, pm: &mut tiny_skia::PixmapMut, t: f32) {
        use crate::config::{ParticleKind, Season};
        let s = self.s;
        let season = Season::from_month(SEASON_ID.load(Ordering::Relaxed).clamp(1, 12) as u16);
        let kind = season.particle();
        let pal = season.palette();
        let wind = if kind == ParticleKind::Rain {
            14.0
        } else {
            (t * 0.45).sin() * 8.5
        };
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        for (idx, f) in self.flakes.iter().enumerate() {
            let x = f.x + (t * 1.15 + f.phase).sin() * f.sway + wind * (f.r / 2.8);
            // full strength in the bar, fading out smoothly below it
            let fade = if f.y <= BAR {
                1.0
            } else {
                (1.0 - (f.y - BAR) / FADE).max(0.0)
            };
            let twinkle = 0.80 + 0.20 * (t * 2.4 + f.phase * 3.0).sin();
            let a = (f.alpha * fade * twinkle).clamp(0.0, 1.0);
            if a < 0.02 {
                continue;
            }
            let (px, py, pr) = (x * s, f.y * s, f.r * s);
            let (pr_c, pg_c, pb_c) = pal[idx % 3];
            match kind {
                ParticleKind::Snow => {
                    if let Some(c) = PathBuilder::from_circle(px, py + 0.5 * s, pr + 0.65 * s) {
                        paint.set_color(Color::from_rgba8(0, 0, 0, (a * 38.0) as u8));
                        pm.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                    if f.r >= 1.5 {
                        if let Some(halo) = PathBuilder::from_circle(px, py, pr * 1.9) {
                            paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (a * 42.0) as u8));
                            pm.fill_path(
                                &halo,
                                &paint,
                                FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                    if f.crystal {
                        let mut pb = PathBuilder::new();
                        let arm = pr * 1.35;
                        let rot = t * f.spin + f.phase;
                        for k in 0..3 {
                            let ang = rot + k as f32 * (std::f32::consts::PI / 3.0);
                            let (dx, dy) = (ang.cos() * arm, ang.sin() * arm);
                            pb.move_to(px - dx, py - dy);
                            pb.line_to(px + dx, py + dy);
                        }
                        if let Some(star) = pb.finish() {
                            paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (a * 245.0) as u8));
                            let st = tiny_skia::Stroke {
                                width: (0.75 * s).max(0.7),
                                line_cap: tiny_skia::LineCap::Round,
                                ..Default::default()
                            };
                            pm.stroke_path(&star, &paint, &st, Transform::identity(), None);
                        }
                        if let Some(core) = PathBuilder::from_circle(px, py, (pr * 0.45).max(0.8)) {
                            paint.set_color(Color::from_rgba8(0xFF, 0xFF, 0xFF, (a * 255.0) as u8));
                            pm.fill_path(
                                &core,
                                &paint,
                                FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    } else if let Some(c) = PathBuilder::from_circle(px, py, pr) {
                        paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (a * 255.0) as u8));
                        pm.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                }
                ParticleKind::SakuraPetal | ParticleKind::HeartPetal => {
                    let rot = t * (f.spin.abs() + 0.9) + f.phase;
                    let (ux, uy) = (rot.cos() * pr * 2.0, rot.sin() * pr * 2.0);
                    let (nx, ny) = (-rot.sin() * pr * 1.1, rot.cos() * pr * 1.1);
                    let mut p = PathBuilder::new();
                    p.move_to(px - ux, py - uy);
                    p.quad_to(px + nx, py + ny, px + ux, py + uy);
                    p.quad_to(px - nx, py - ny, px - ux, py - uy);
                    p.close();
                    if let Some(petal) = p.finish() {
                        paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (a * 238.0) as u8));
                        pm.fill_path(
                            &petal,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
                ParticleKind::MapleLeaf => {
                    let rot = t * (f.spin.abs() + 1.2) + f.phase;
                    let sz = pr * 2.3;
                    let (ux, uy) = (rot.cos() * sz, rot.sin() * sz);
                    let (nx, ny) = (-rot.sin() * sz * 0.65, rot.cos() * sz * 0.65);
                    let mut p = PathBuilder::new();
                    p.move_to(px + ux, py + uy);
                    p.line_to(px + nx, py + ny);
                    p.line_to(px - ux * 0.85, py - uy * 0.85);
                    p.line_to(px - nx, py - ny);
                    p.close();
                    if let Some(leaf) = p.finish() {
                        paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (a * 235.0) as u8));
                        pm.fill_path(
                            &leaf,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
                ParticleKind::Rain => {
                    let len = (pr * 4.5).max(6.0 * s);
                    let mut p = PathBuilder::new();
                    p.move_to(px - len * 0.25, py - len);
                    p.line_to(px, py);
                    if let Some(drop_s) = p.finish() {
                        paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (a * 195.0) as u8));
                        let st = tiny_skia::Stroke {
                            width: (0.85 * s).max(0.75),
                            line_cap: tiny_skia::LineCap::Round,
                            ..Default::default()
                        };
                        pm.stroke_path(&drop_s, &paint, &st, Transform::identity(), None);
                    }
                }
                ParticleKind::Firefly | ParticleKind::Ember => {
                    let pulse = ((t * 2.2 + f.phase * 2.5).sin() * 0.5 + 0.5).powi(2);
                    let ga = a * (0.35 + 0.65 * pulse);
                    if let Some(halo) = PathBuilder::from_circle(px, py, pr * (2.2 + pulse * 1.1)) {
                        paint.set_color(Color::from_rgba8(pb_c, pg_c, pr_c, (ga * 88.0) as u8));
                        pm.fill_path(
                            &halo,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                    if let Some(core) = PathBuilder::from_circle(px, py, pr.max(0.9 * s)) {
                        paint.set_color(Color::from_rgba8(0xFF, 0xFA, 0xEC, (ga * 245.0) as u8));
                        pm.fill_path(
                            &core,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }
    }

    fn set_running(&mut self, on: bool) {
        if on == self.running {
            return;
        }
        self.running = on;
        unsafe {
            if on {
                if self.surface.is_none() {
                    self.layout();
                }
                self.last = Instant::now();
                SetTimer(self.hwnd, TIMER, FRAME_MS.load(Ordering::Relaxed), None);
                self.frame();
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                // above the menu bar, which is topmost too
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            } else {
                let _ = KillTimer(self.hwnd, TIMER);
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
}

fn screen() -> (i32, i32, f32) {
    let (w, h, dpi) = crate::dock::primary_screen();
    (
        (w * dpi).round() as i32,
        (h * dpi).round() as i32,
        dpi as f32,
    )
}

thread_local! {
    static SNOW: std::cell::RefCell<Option<Snow>> = const { std::cell::RefCell::new(None) };
}

/// Run f on the snow state. Win32 calls made while it is borrowed (ShowWindow, SetWindowPos,
/// UpdateLayeredWindow) can deliver sent messages such as WM_DISPLAYCHANGE straight back into wndproc;
/// a second borrow_mut there panicked and, inside an extern "system" callback, aborted the whole app.
/// So a re-entrant call returns false instead of borrowing.
fn with_snow(f: impl FnOnce(&mut Snow)) -> bool {
    SNOW.with(|s| match s.try_borrow_mut() {
        Ok(mut g) => {
            if let Some(s) = g.as_mut() {
                f(s);
            }
            true
        }
        Err(_) => false,
    })
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            with_snow(|s| s.frame());
        }
        WM_SNOW_RUN => {
            if !with_snow(|s| s.set_running(wp.0 != 0)) {
                let _ = PostMessageW(h, WM_SNOW_RUN, wp, lp);
            }
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SNOW_LAYOUT => {
            if !with_snow(|s| s.layout()) {
                let _ = PostMessageW(h, WM_SNOW_LAYOUT, WPARAM(0), LPARAM(0));
            }
        }
        WM_SNOW_RATE => {
            with_snow(|s| {
                if s.running {
                    unsafe {
                        SetTimer(h, TIMER, FRAME_MS.load(Ordering::Relaxed), None);
                    }
                }
            });
        }
        WM_SNOW_THEME => {
            with_snow(|s| {
                if s.running {
                    s.frame();
                }
            });
        }
        WM_SNOW_QUIT => {
            let _ = DestroyWindow(h);
        }
        WM_DESTROY => {
            HWND_SNOW.store(0, Ordering::SeqCst);
            ALIVE.store(false, Ordering::SeqCst);
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(0)
}

/// Start or stop the snow. Cheap to call again with the same value.
pub fn set(on: bool) {
    if WANT.swap(on, Ordering::SeqCst) == on {
        return;
    }
    let h = HWND_SNOW.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(h as *mut _),
                if on { WM_SNOW_RUN } else { WM_SNOW_QUIT },
                WPARAM(1),
                LPARAM(0),
            );
        }
        return;
    }
    if !on || ALIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("snow".into())
        .spawn(|| unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                ALIVE.store(false, Ordering::SeqCst);
                return;
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: w!("MacDockSnow"),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let ex = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;
            let Ok(hwnd) = CreateWindowExW(
                ex,
                w!("MacDockSnow"),
                w!(""),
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
                ALIVE.store(false, Ordering::SeqCst);
                return;
            };
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E37)
                | 1;
            SNOW.with(|s| {
                *s.borrow_mut() = Some(Snow {
                    hwnd,
                    surface: None,
                    w: 0,
                    s: 1.0,
                    flakes: Vec::new(),
                    rng: seed,
                    last: Instant::now(),
                    born: Instant::now(),
                    running: false,
                })
            });
            HWND_SNOW.store(hwnd.0 as isize, Ordering::SeqCst);
            SNOW.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut() {
                    s.set_running(true);
                }
            });
            let mut m = MSG::default();
            while GetMessageW(&mut m, HWND::default(), 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            SNOW.with(|s| *s.borrow_mut() = None);
        });
}

/// Adjust the menu-bar snowfall frame interval (ms) to match the active performance mode.
pub fn set_frame_ms(ms: u32) {
    let clamped = ms.clamp(16, 250);
    if FRAME_MS.swap(clamped, Ordering::Relaxed) != clamped {
        let h = HWND_SNOW.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(h as *mut _),
                    WM_SNOW_RATE,
                    WPARAM(clamped as usize),
                    LPARAM(0),
                );
            }
        }
    }
}

/// Switch the menu-bar particle strip live to match the selected monthly season theme.
pub fn set_season(season: Option<crate::config::Season>) {
    let id = season.map_or(12, |s| s as u32);
    if SEASON_ID.swap(id, Ordering::Relaxed) != id {
        let h = HWND_SNOW.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(h as *mut _),
                    WM_SNOW_THEME,
                    WPARAM(id as usize),
                    LPARAM(0),
                );
            }
        }
    }
}

/// Hold the snow while a fullscreen app is in front (the window and its timer go away; set(true) resumes).
pub fn pause(on: bool) {
    let h = HWND_SNOW.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(h as *mut _),
                WM_SNOW_RUN,
                WPARAM(!on as usize),
                LPARAM(0),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Snow over a dark and a pale strip, 3x, to target/snow.png (cargo test snow_snapshot -- --ignored).
    #[test]
    #[ignore]
    fn snow_snapshot() {
        let mut s = Snow {
            hwnd: HWND::default(),
            surface: None,
            w: 600,
            s: 3.0,
            flakes: Vec::new(),
            rng: 99,
            last: Instant::now(),
            born: Instant::now(),
            running: false,
        };
        for _ in 0..30 {
            let f = s.new_flake(true);
            s.flakes.push(f);
        }
        let h = ((BAR + FADE) * 3.0) as u32;
        let mut out = tiny_skia::Pixmap::new(600, h * 2).unwrap();
        out.fill_rect(
            tiny_skia::Rect::from_xywh(0.0, 0.0, 600.0, h as f32).unwrap(),
            &tiny_skia::Paint {
                shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(0x50, 0x38, 0x2A, 255)),
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        out.fill_rect(
            tiny_skia::Rect::from_xywh(0.0, h as f32, 600.0, h as f32).unwrap(),
            &tiny_skia::Paint {
                shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(0xE8, 0xE4, 0xE0, 255)),
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        for half in 0..2 {
            let mut layer = tiny_skia::Pixmap::new(600, h).unwrap();
            s.draw(&mut layer.as_mut(), half as f32 * 3.0);
            out.draw_pixmap(
                0,
                (half * h) as i32,
                layer.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let path = format!(r"{}/target/snow.png", env!("CARGO_MANIFEST_DIR"));
        assert!(crate::gfx::save_png(
            &path,
            out.width(),
            out.height(),
            out.data()
        ));
    }

    /// Flakes stay inside the strip and come back from the top once they fade out at the bottom.
    #[test]
    fn flakes_recycle() {
        let mut s = Snow {
            hwnd: HWND::default(),
            surface: None,
            w: 2560,
            s: 1.25,
            flakes: Vec::new(),
            rng: 12345,
            last: Instant::now(),
            born: Instant::now(),
            running: false,
        };
        for _ in 0..200 {
            let f = s.new_flake(true);
            assert!(f.y >= 0.0 && f.y <= BAR + FADE);
            assert!(f.x >= 0.0 && f.x <= 2560.0 / 1.25);
            let g = s.new_flake(false);
            assert!(g.y < 0.0);
        }
    }
}
