//! Desktop widgets (macOS Sonoma / Tahoe style): tiles of three sizes (small, wide, large) packed into a grid of
//! 1 to 4 columns on the desktop. Kinds: analog and digital clock, date, month calendar, battery, system,
//! countdown, now playing, AI usage, notes, daily tasks and weather (widget_cfg.rs has the list and the layout).
//! One layered window kept at the bottom of the z-order, so it sits on the wallpaper under every app.
//! The tiles are glass over the wallpaper in one of four styles (built once, rebuilt when the wallpaper, the
//! display or the layout changes); only the contents redraw, every 5 s and only when something shown changed,
//! or at once when a worker (widget_data.rs) brings news. Nothing is read for a kind that is not on the desktop,
//! and nothing at all while a game is fullscreen.
//! Left-click opens the matching app (or ticks a task, or works the media buttons), left-drag moves the
//! widgets with corner snapping, right-click has the tile's size, order and removal and opens Edit Widgets.

use std::cell::RefCell;
use std::f32::consts::PI;
use std::sync::Arc;

use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap,
    PixmapPaint, Point, RadialGradient, SpreadMode, Stroke, Transform,
};
use windows::core::w;
use windows::Win32::Foundation::{
    FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, SYSTEMTIME, WPARAM,
};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetSystemTime, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::{self, Font, Surface};
use crate::i18n::t as tr;
use crate::menu::Entry;
use crate::widget_cfg::{Size, WidgetCfg};
use crate::widget_data::{self, Media, Weather, WM_WIDGET_DATA};

const TILE: f32 = 164.0; // DIPs at scale 1
const RADIUS: f32 = 26.0;
const MARGIN: f32 = 22.0; // shadow room
const TIMER_TICK: usize = 1;
/// a new wallpaper has faded in: cut the glass again
const TIMER_WALLPAPER: usize = 2;
const TIMER_HOVER: usize = 3;
const TICK_MS: u32 = 5000;

type Rgb = (u8, u8, u8);
const WHITE: Rgb = (255, 255, 255);
const RED: Rgb = (0xFF, 0x45, 0x3A);
const GREEN: Rgb = (0x30, 0xD1, 0x58);
const YELLOW: Rgb = (0xFF, 0xD6, 0x0A);
const BLUE: Rgb = (0x0A, 0x84, 0xFF);
const PURPLE: Rgb = (0xBF, 0x5A, 0xF2);
const ORANGE: Rgb = (0xFF, 0x9F, 0x0A);

const DAYS: [&str; 7] = [
    "SUNDAY",
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

thread_local! {
    static STATE: RefCell<Option<Widgets>> = const { RefCell::new(None) };
    /// show desktop is on: the desktop window sits in the topmost band, so we must too to stay visible
    static RAISED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut Widgets) -> R) -> Option<R> {
    STATE.with(|st| st.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

/// Follow the desktop up while show desktop is on, back to the bottom when it ends.
pub fn set_raised(on: bool) {
    if RAISED.with(|r| r.replace(on)) == on {
        return;
    }
    with(|w| unsafe {
        let after = if on { HWND_TOPMOST } else { HWND_BOTTOM };
        for tw in &w.tiles {
            if !tw.hwnd.0.is_null() {
                let _ = SetWindowPos(
                    tw.hwnd,
                    after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    });
}

/// Re-clamp all desktop widget tiles into the current work area and refresh their glass.
pub fn rescue_offscreen() {
    with(|w| {
        w.place();
        w.render();
    });
}

/// Read the layout again from config.json (Edit Widgets changed it) and redraw.
pub fn reload() {
    with(|w| {
        let old_glass = w.cfg.glass.clone();
        let old_scale = w.cfg.scale;
        w.cfg = WidgetCfg::load();
        let restyle = old_glass != w.cfg.glass || (old_scale - w.cfg.scale).abs() > 0.001;
        w.sync_windows();
        w.place();
        for tw in &mut w.tiles {
            if restyle {
                tw.glass = None;
            }
            tw.shown.clear();
        }
        if restyle {
            w.faces.clear();
        }
        w.render();
    });
}

/// A game is fullscreen: no ticks, no reads, until it ends.
pub fn pause(on: bool) {
    widget_data::set_paused(on);
    with(|w| {
        if w.paused == on {
            return;
        }
        w.paused = on;
        unsafe {
            if on {
                let _ = KillTimer(w.hwnd, TIMER_TICK);
                for tw in &mut w.tiles {
                    if tw.hover_anim && !tw.hwnd.0.is_null() {
                        let _ = KillTimer(tw.hwnd, TIMER_HOVER);
                        tw.hover_anim = false;
                    }
                }
            } else {
                SetTimer(w.hwnd, TIMER_TICK, TICK_MS, None);
            }
        }
        if !on {
            for tw in &mut w.tiles {
                tw.shown.clear();
            }
            w.render();
        }
    });
}

#[derive(Clone, Copy, Debug)]
enum Hit {
    Task(usize),
    Media(u8),
    Stopwatch(bool), // false = toggle start/pause, true = reset
    Focus(bool),     // false = toggle start/pause, true = reset
    Water(i32),      // +1 or -1 cup
}

struct Spot {
    tile: usize,
    hit: Hit,
    r: (f32, f32, f32, f32),
}

/// Everything the tiles show, read once per render.
struct Data {
    t: SYSTEMTIME,
    power: Option<(u8, bool, bool)>,
    cpu: f32,
    mem: f32,
    dsk: f32,
    media: Option<Media>,
    ai: Option<Arc<crate::ai_usage::Summary>>,
    notes: Arc<String>,
    tasks: Vec<(bool, String)>,
    /// per tile, for weather tiles
    weather: Vec<Option<Result<Weather, String>>>,
    uptime_secs: u64,
    drives: Vec<(char, f32, f32)>, // (letter, used_ratio, free_gb)
    utc: SYSTEMTIME,
    water_cups: u32,
}

/// One independent desktop window holding a single widget tile.
struct TileWin {
    hwnd: HWND,
    pos: (i32, i32), // window top-left, screen px
    size: (u32, u32),
    /// tile body rect in this window's client px (inside the transparent shadow margin)
    local_rect: (f32, f32, f32, f32),
    glass: Option<Pixmap>,      // shadow + glass tile, no content
    base_frame: Option<Pixmap>, // glass + rendered content, without hover sheen
    surface: Option<Surface>,
    shown: String,    // cache key of last rendered frame
    spots: Vec<Spot>, // click spots in this window's client px
    dragging: bool,
    drag_moved: bool,
    drag_start: (i32, i32),
    initial_pos: (i32, i32),
    hover_in: bool,
    hover_ptr: (f32, f32),
    /// smoothed cursor position for liquid-glass specular inertia
    hover_sptr: (f32, f32),
    hover_mix: f32,
    hover_tracking: bool,
    hover_anim: bool,
    last_hover_paint: Option<std::time::Instant>,
}

impl TileWin {
    fn empty(hwnd: HWND) -> TileWin {
        TileWin {
            hwnd,
            pos: (0, 0),
            size: (1, 1),
            local_rect: (0.0, 0.0, 1.0, 1.0),
            glass: None,
            base_frame: None,
            surface: None,
            shown: String::new(),
            spots: Vec::new(),
            dragging: false,
            drag_moved: false,
            drag_start: (0, 0),
            initial_pos: (0, 0),
            hover_in: false,
            hover_ptr: (0.0, 0.0),
            hover_sptr: (0.0, 0.0),
            hover_mix: 0.0,
            hover_tracking: false,
            hover_anim: false,
            last_hover_paint: None,
        }
    }

    fn hit_body(&self, px: f32, py: f32) -> bool {
        let (x, y, w, h) = self.local_rect;
        px >= x && px < x + w && py >= y && py < y + h
    }

    fn spot_at(&self, px: f32, py: f32) -> Option<(usize, Hit)> {
        self.spots
            .iter()
            .find(|s| px >= s.r.0 && px < s.r.0 + s.r.2 && py >= s.r.1 && py < s.r.1 + s.r.3)
            .map(|s| (s.tile, s.hit))
    }
}

struct Widgets {
    /// hidden coordinator window owning shared timers, WM_WIDGET_DATA, and display/wallpaper events
    hwnd: HWND,
    s: f32, // device px per DIP
    cfg: WidgetCfg,
    tiles: Vec<TileWin>,
    wp_sig: u64,                  // gfx::wallpaper_sig() when glass was built (#22)
    faces: Vec<(u32, Pixmap)>,    // clock dials by diameter, without hands
    cpu_prev: Option<(u64, u64)>, // (idle, total) 100 ns units
    cpu: f32,
    /// scratch click spots collected while drawing one tile
    spots: Vec<Spot>,
    festive: bool,
    paused: bool,
    // interactive stopwatch: (elapsed accumulated ms, running since)
    sw_elapsed_ms: u64,
    sw_started: Option<std::time::Instant>,
    // interactive focus timer: (elapsed accumulated ms, running since)
    fc_elapsed_ms: u64,
    fc_started: Option<std::time::Instant>,
    tick_fast: bool,
    cpu_hist: Vec<f32>,
    mem_hist: Vec<f32>,
    sp_tick: u64,
    last_day: u16,
}

fn col(c: Rgb, a: u8) -> Color {
    // surfaces are BGRA
    Color::from_rgba8(c.2, c.1, c.0, a)
}

fn paint(c: Rgb, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(col(c, a));
    p.anti_alias = true;
    p
}

fn fill_rr(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, a: u8) {
    if let Some(p) = gfx::rrect(x, y, w.max(0.5), h.max(0.5), r.min(w / 2.0).min(h / 2.0)) {
        pm.fill_path(
            &p,
            &paint(c, a),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn dot(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgb, a: u8) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
        pm.fill_path(
            &p,
            &paint(c, a),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn ring(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, width: f32, c: Rgb, a: u8) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
        pm.stroke_path(
            &p,
            &paint(c, a),
            &Stroke {
                width,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
}

fn line(pm: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgb, a: u8) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(p) = pb.finish() {
        pm.stroke_path(
            &p,
            &paint(c, a),
            &Stroke {
                width,
                line_cap: LineCap::Round,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
}

fn ft(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

/// (percent, plugged in, charging); None without a battery.
fn power() -> Option<(u8, bool, bool)> {
    let mut ps = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut ps).ok()? };
    if ps.BatteryFlag == 128 || ps.BatteryLifePercent > 100 {
        return None;
    }
    let ac = ps.ACLineStatus == 1;
    Some((ps.BatteryLifePercent, ac, ac && ps.BatteryFlag & 8 != 0))
}

fn memory() -> f32 {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            return m.dwMemoryLoad as f32 / 100.0;
        }
    }
    0.0
}

fn disk() -> f32 {
    let (mut free, mut total) = (0u64, 0u64);
    unsafe {
        if GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut total), Some(&mut free)).is_ok()
            && total > 0
        {
            return 1.0 - free as f32 / total as f32;
        }
    }
    0.0
}

fn drives_list() -> Vec<(char, f32, f32)> {
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let path: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
        let p = windows::core::PCWSTR(path.as_ptr());
        if unsafe { GetDriveTypeW(p) } != DRIVE_FIXED {
            continue;
        }
        let (mut free, mut total) = (0u64, 0u64);
        unsafe {
            if GetDiskFreeSpaceExW(p, None, Some(&mut total), Some(&mut free)).is_ok() && total > 0
            {
                let used = 1.0 - free as f32 / total as f32;
                let free_gb = free as f32 / (1024.0 * 1024.0 * 1024.0);
                out.push((letter, used.clamp(0.0, 1.0), free_gb));
                if out.len() >= 4 {
                    break;
                }
            }
        }
    }
    out
}

/// Format elapsed seconds as "MM:SS" or "H:MM:SS" for stopwatch / focus timers.
pub fn format_timer(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn play_pause_icon(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, playing: bool) {
    let p = paint(WHITE, 0xFF);
    if playing {
        let bw = (r * 0.55).max(2.0);
        let bh = r * 1.9;
        let gap = (r * 0.48).max(1.5);
        fill_rr(
            pm,
            cx - gap / 2.0 - bw,
            cy - bh / 2.0,
            bw,
            bh,
            bw * 0.35,
            WHITE,
            0xFF,
        );
        fill_rr(
            pm,
            cx + gap / 2.0,
            cy - bh / 2.0,
            bw,
            bh,
            bw * 0.35,
            WHITE,
            0xFF,
        );
    } else {
        let mut pb = PathBuilder::new();
        pb.move_to(cx - r * 0.65, cy - r * 0.95);
        pb.line_to(cx + r * 0.95, cy);
        pb.line_to(cx - r * 0.65, cy + r * 0.95);
        pb.close();
        if let Some(path) = pb.finish() {
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// Focus timer duration in seconds parsed from `tile.date` (minutes, clamped 1..=180; defaults to 25).
pub fn parse_focus_secs(s: &str) -> u64 {
    let mins: u64 = s.trim().parse().unwrap_or(25);
    mins.clamp(1, 180) * 60
}

/// Parse a UTC offset string like "+9", "-5", "+5.5", "UTC-4" into minutes. Defaults to 0 (UTC).
pub fn parse_utc_offset(s: &str) -> i32 {
    let s = s.trim();
    let s = s
        .strip_prefix("UTC")
        .or_else(|| s.strip_prefix("utc"))
        .unwrap_or(s)
        .trim();
    if s.is_empty() {
        return 0;
    }
    let val: f32 = s.parse().unwrap_or(0.0);
    (val.clamp(-12.0, 14.0) * 60.0).round() as i32
}

/// Format an uptime in seconds as concise macOS-style text ("2d 5h", "4h 12m", "18m").
pub fn format_uptime(secs: u64) -> String {
    let mins = secs / 60;
    let days = mins / (60 * 24);
    let hours = (mins / 60) % 24;
    let m = mins % 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// Work area (screen px): the menu bar and dock reserve their strips.
fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    r
}

// ------------------------------------------------------------------ dates

/// Days since 1970-01-01 (Howard Hinnant's days_from_civil).
pub fn civil(y: i32, m: i32, d: i32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn weekday(y: i32, m: i32, d: i32) -> usize {
    (civil(y, m, d) + 4).rem_euclid(7) as usize // 1970-01-01 was a Thursday
}

fn days_in(y: i32, m: i32) -> i32 {
    (civil(
        if m == 12 { y + 1 } else { y },
        if m == 12 { 1 } else { m + 1 },
        1,
    ) - civil(y, m, 1)) as i32
}

/// A countdown's target from its date setting: "YYYY-MM-DD" once, "MM-DD" every year (the next one), and
/// Christmas when empty. Returns (y, m, d) or None if it doesn't parse.
pub fn countdown_target(date: &str, today: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
    let date = date.trim();
    let p: Vec<i32> = if date.is_empty() {
        Vec::new()
    } else {
        match date
            .split(['-', '/', '.'])
            .map(|x| x.trim().parse())
            .collect::<Result<_, _>>()
        {
            Ok(p) => p,
            Err(_) => return None,
        }
    };
    let (y, m, d) = match p.as_slice() {
        [] => (None, 12, 25),
        [m, d] => (None, *m, *d),
        [y, m, d] if *y > 31 => (Some(*y), *m, *d),
        [d, m, y] if *y > 31 => (Some(*y), *m, *d),
        _ => return None,
    };
    if !(1..=12).contains(&m) || d < 1 || d > days_in(y.unwrap_or(2000), m) {
        return None;
    }
    Some(match y {
        Some(y) => (y, m, d),
        None if civil(today.0, m, d) >= civil(today.0, today.1, today.2) => (today.0, m, d),
        None => (today.0 + 1, m, d),
    })
}

impl Widgets {
    fn u(&self) -> f32 {
        self.s * self.cfg.scale
    }

    fn sync_windows(&mut self) {
        if self.hwnd.0.is_null() {
            self.tiles
                .resize_with(self.cfg.tiles.len(), || TileWin::empty(HWND::default()));
            return;
        }
        while self.tiles.len() > self.cfg.tiles.len() {
            if let Some(tw) = self.tiles.pop() {
                unsafe {
                    if !tw.hwnd.0.is_null() {
                        let _ = DestroyWindow(tw.hwnd);
                    }
                }
            }
        }
        while self.tiles.len() < self.cfg.tiles.len() {
            let hwnd = create_tile_hwnd();
            self.tiles.push(TileWin::empty(hwnd));
        }
        for (i, tw) in self.tiles.iter().enumerate() {
            if !tw.hwnd.0.is_null() {
                unsafe {
                    SetWindowLongPtrW(tw.hwnd, GWLP_USERDATA, i as isize);
                }
            }
        }
    }

    fn place(&mut self) {
        let old_u = self.u();
        self.s = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let u = self.u();
        if (old_u - u).abs() > 0.001 {
            self.faces.clear();
        }
        let (cells, cols, rows) = self.cfg.pack();
        let (tl, g, m) = (TILE * u, self.cfg.gap * u, MARGIN * u);
        let span = |n: usize| (2.0 * m + n as f32 * tl + (n.max(1) - 1) as f32 * g).ceil() as u32;
        let (gw, gh) = if self.cfg.tiles.is_empty() {
            (1, 1)
        } else {
            (span(cols) as i32, span(rows) as i32)
        };
        let wa = work_area();
        // the tiles' edge 20 DIP in from the side, 16 from the top (the window's shadow margin hangs past it)
        let side = ((20.0 - MARGIN) * self.s) as i32 - (m - MARGIN * self.s) as i32;
        let top = ((16.0 - MARGIN) * self.s) as i32 - (m - MARGIN * self.s) as i32;
        let corner = |p: &str| match p {
            "top-left" => (wa.left + side, wa.top + top),
            "bottom-right" => (wa.right - side - gw, wa.bottom - side - gh),
            "bottom-left" => (wa.left + side, wa.bottom - side - gh),
            _ => (wa.right - side - gw, wa.top + top),
        };
        let grid_pos = match (self.cfg.position.as_str(), self.cfg.offset) {
            ("custom", Some(off)) => {
                // clamped so the widgets come back after a monitor or DPI change
                let max_x = (wa.right - gw).max(wa.left);
                let max_y = (wa.bottom - gh).max(wa.top);
                (off.0.clamp(wa.left, max_x), off.1.clamp(wa.top, max_y))
            }
            (p, _) => corner(p),
        };
        let m_i = m.round() as i32;
        let after = if RAISED.with(|r| r.get()) {
            HWND_TOPMOST
        } else {
            HWND_BOTTOM
        };
        for i in 0..self.cfg.tiles.len() {
            let (c, r, cw, ch) = cells[i];
            let tw_f = cw as f32 * tl + (cw - 1) as f32 * g;
            let th_f = ch as f32 * tl + (ch - 1) as f32 * g;
            let win_w = (2.0 * m + tw_f).ceil() as u32;
            let win_h = (2.0 * m + th_f).ceil() as u32;
            let default_pos = (
                (grid_pos.0 as f32 + c as f32 * (tl + g)).round() as i32,
                (grid_pos.1 as f32 + r as f32 * (tl + g)).round() as i32,
            );
            let raw_pos = self.cfg.tiles[i].pos.unwrap_or(default_pos);
            let min_x = wa.left - m_i;
            let max_x = (wa.right - win_w as i32 + m_i).max(min_x);
            let min_y = wa.top - m_i;
            let max_y = (wa.bottom - win_h as i32 + m_i).max(min_y);
            let clamped = (raw_pos.0.clamp(min_x, max_x), raw_pos.1.clamp(min_y, max_y));
            let tw = &mut self.tiles[i];
            let moved_or_resized = tw.pos != clamped || tw.size != (win_w, win_h);
            tw.pos = clamped;
            tw.size = (win_w, win_h);
            tw.local_rect = (m, m, tw_f, th_f);
            if moved_or_resized {
                tw.glass = None;
                tw.shown.clear();
            }
            if !tw.hwnd.0.is_null() {
                unsafe {
                    let _ = SetWindowPos(
                        tw.hwnd,
                        after,
                        tw.pos.0,
                        tw.pos.1,
                        win_w as i32,
                        win_h as i32,
                        SWP_NOACTIVATE,
                    );
                }
            }
        }
        self.festive = crate::config::Config::load().festive();
    }

    /// Build the shadow and glass backing for one tile, cutting the wallpaper right behind its screen position.
    fn build_tile_glass(&mut self, i: usize) {
        let (sw, sh) = unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN) as u32,
                GetSystemMetrics(SM_CYSCREEN) as u32,
            )
        };
        let (pos, (n, m), (x, y, w, h)) = (
            self.tiles[i].pos,
            self.tiles[i].size,
            self.tiles[i].local_rect,
        );
        let Some(mut pm) = Pixmap::new(n, m) else {
            return;
        };
        let u = self.u();
        let style = self.cfg.glass.as_str();
        // pad before blurring so tile edges refract surrounding wallpaper identically to the old full-grid canvas
        let blur_r = if style == "clear" { 7.0 } else { 26.0 } * self.s;
        let pad = blur_r.ceil().max(0.0) as i32;
        let (pw, ph) = ((n as i32 + 2 * pad) as u32, (m as i32 + 2 * pad) as u32);
        let Some(mut padded) = Pixmap::new(pw, ph) else {
            return;
        };
        match gfx::wallpaper(sw, sh) {
            Some(full) => padded.draw_pixmap(
                -pos.0 + pad,
                -pos.1 + pad,
                full.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            ),
            None => padded.fill(Color::from_rgba8(0x40, 0x30, 0x28, 0xFF)),
        }
        gfx::blur_clamp(&mut padded, blur_r);
        let Some(mut under) = Pixmap::new(n, m) else {
            return;
        };
        under.draw_pixmap(
            -pad,
            -pad,
            padded.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        let r = RADIUS * u;
        if let Some(path) = gfx::rrect(x, y + 4.0 * u, w, h, r) {
            if let Some((sh_pm, ox, oy)) = gfx::shadow(
                &path,
                14.0 * u,
                (0, 0, 0, if style == "clear" { 0x38 } else { 0x50 }),
            ) {
                pm.draw_pixmap(
                    ox as i32,
                    oy as i32,
                    sh_pm.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
        if let Some((mut g, gx, gy)) =
            gfx::liquid_glass(&under, x, y, w, h, r, 14.0 * u, (0.0, 0.0), (0.0, 0.0))
        {
            // a veil keeps white text readable on any wallpaper
            let (vc, va) = match style {
                "clear" => ((0, 0, 0), 0x2A),
                "dark" => ((0x16, 0x16, 0x18), 0xC8),
                "tinted" => {
                    let c = self.cfg.tiles[i].color();
                    ((c.0 / 2, c.1 / 2, c.2 / 2), 0xA8)
                }
                _ => ((0, 0, 0), 0x46),
            };
            if let (Some(p), Some(mut veil)) = (
                gfx::rrect(x - gx as f32, y - gy as f32, w, h, r),
                Pixmap::new(g.width(), g.height()),
            ) {
                veil.fill_path(
                    &p,
                    &paint(vc, va),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                g.draw_pixmap(
                    0,
                    0,
                    veil.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            pm.draw_pixmap(
                gx,
                gy,
                g.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        self.tiles[i].glass = Some(pm);
    }

    fn font(&self, dip: f32, weight: i32) -> Font {
        Font {
            face: gfx::ui_face(),
            px: (dip * self.u()).round().max(1.0) as i32,
            weight,
        }
    }

    fn text_w(&self, s: &str, dip: f32, weight: i32) -> f32 {
        gfx::measure(s, self.font(dip, weight)).0 as f32
    }

    /// Text at its top-left (anchor 0), top-centre (1) or top-right (2); returns its width in px.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        pm: &mut Pixmap,
        s: &str,
        dip: f32,
        weight: i32,
        c: Rgb,
        a: u8,
        x: f32,
        y: f32,
        anchor: u8,
    ) -> f32 {
        let Some(t) = gfx::smooth_text_ex(s, self.font(dip, weight), c) else {
            return 0.0;
        };
        let w = t.width() as f32;
        let x = match anchor {
            1 => x - w / 2.0,
            2 => x - w,
            _ => x,
        };
        let p = PixmapPaint {
            opacity: a as f32 / 255.0,
            ..Default::default()
        };
        pm.draw_pixmap(
            x.round() as i32,
            y.round() as i32,
            t.as_ref(),
            &p,
            Transform::identity(),
            None,
        );
        w
    }

    /// The same, cut with an ellipsis to fit max_w px.
    #[allow(clippy::too_many_arguments)]
    fn text_fit(
        &self,
        pm: &mut Pixmap,
        s: &str,
        dip: f32,
        weight: i32,
        c: Rgb,
        a: u8,
        x: f32,
        y: f32,
        anchor: u8,
        max_w: f32,
    ) -> f32 {
        let s = self.fit(s, dip, weight, max_w);
        self.text(pm, &s, dip, weight, c, a, x, y, anchor)
    }

    fn fit(&self, s: &str, dip: f32, weight: i32, max_w: f32) -> String {
        if self.text_w(s, dip, weight) <= max_w {
            return s.to_string();
        }
        let chars: Vec<char> = s.chars().collect();
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let t: String = chars[..mid].iter().collect::<String>() + "…";
            if self.text_w(&t, dip, weight) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo]
            .iter()
            .collect::<String>()
            .trim_end()
            .to_string()
            + "…"
    }

    /// Word-wrapped lines of at most max_w px, at most max lines (the last cut with an ellipsis).
    fn wrap(&self, s: &str, dip: f32, weight: i32, max_w: f32, max: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        'all: for para in s.lines() {
            let mut cur = String::new();
            for word in para.split_whitespace() {
                let next = if cur.is_empty() {
                    word.to_string()
                } else {
                    format!("{cur} {word}")
                };
                if self.text_w(&next, dip, weight) <= max_w {
                    cur = next;
                    continue;
                }
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    if out.len() > max {
                        break 'all;
                    }
                }
                cur = word.to_string();
                while self.text_w(&cur, dip, weight) > max_w && cur.chars().count() > 1 {
                    // a word wider than the line: break it
                    let cut = self.fit(&cur, dip, weight, max_w);
                    let keep = cut.trim_end_matches('…').chars().count().max(1);
                    out.push(cur.chars().take(keep).collect());
                    cur = cur.chars().skip(keep).collect();
                    if out.len() > max {
                        break 'all;
                    }
                }
            }
            out.push(cur);
            if out.len() > max {
                break;
            }
        }
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        if out.len() > max {
            out.truncate(max);
            if let Some(l) = out.last_mut() {
                *l = self.fit(&format!("{l} …"), dip, weight, max_w);
            }
        }
        out
    }

    fn glyph(&self, pm: &mut Pixmap, g: char, dip: f32, c: Rgb, a: u8, cx: f32, cy: f32) {
        let f = Font {
            face: gfx::ICONS,
            px: (dip * self.u()).round() as i32,
            weight: 400,
        };
        let Some(t) = gfx::smooth_text_ex(&g.to_string(), f, c) else {
            return;
        };
        let p = PixmapPaint {
            opacity: a as f32 / 255.0,
            ..Default::default()
        };
        let (x, y) = (cx - t.width() as f32 / 2.0, cy - t.height() as f32 / 2.0);
        pm.draw_pixmap(
            x.round() as i32,
            y.round() as i32,
            t.as_ref(),
            &p,
            Transform::identity(),
            None,
        );
    }

    /// The text's cell height in px, to centre it on a line.
    fn line_h(&self, dip: f32, weight: i32) -> f32 {
        gfx::measure("8", self.font(dip, weight)).1 as f32
    }

    // ------------------------------------------------------------------ clock

    /// The white dial with its 12 numbers at a diameter, cached (hands are drawn per tick).
    fn face(&mut self, d: u32) -> Option<usize> {
        if let Some(i) = self.faces.iter().position(|f| f.0 == d) {
            return Some(i);
        }
        let mut pm = Pixmap::new(d, d)?;
        let c = d as f32 / 2.0;
        let k = d as f32 / (140.0 * self.u());
        let dial = PathBuilder::from_circle(c, c, c)?;
        pm.fill_path(
            &dial,
            &paint((0xF5, 0xF5, 0xF7), 0xFF),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let fh = self.line_h(13.0 * k, 600);
        for h in 1..=12 {
            let a = h as f32 / 12.0 * 2.0 * PI;
            let rr = c - 15.0 * self.u() * k;
            let (x, y) = (c + a.sin() * rr, c - a.cos() * rr);
            self.text(
                &mut pm,
                &h.to_string(),
                13.0 * k,
                600,
                (0x1C, 0x1C, 0x1E),
                0xFF,
                x,
                y - fh / 2.0,
                1,
            );
        }
        if self.faces.len() >= 3 {
            self.faces.remove(0);
        }
        self.faces.push((d, pm));
        Some(self.faces.len() - 1)
    }

    fn hand(pm: &mut Pixmap, c: (f32, f32), angle: f32, len: f32, width: f32, color: Rgb) {
        let (dx, dy) = (angle.sin(), -angle.cos());
        line(
            pm,
            c.0,
            c.1,
            c.0 + dx * len,
            c.1 + dy * len,
            width,
            color,
            0xFF,
        );
    }

    fn arc(pm: &mut Pixmap, c: (f32, f32), r: f32, from: f32, to: f32, width: f32, p: &Paint) {
        let steps = (((to - from).abs() / (2.0 * PI)) * 96.0).ceil().max(2.0) as i32;
        let mut pb = PathBuilder::new();
        for i in 0..=steps {
            let a = from + (to - from) * i as f32 / steps as f32;
            let (x, y) = (c.0 + a.sin() * r, c.1 - a.cos() * r);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(path) = pb.finish() {
            pm.stroke_path(
                &path,
                p,
                &Stroke {
                    width,
                    line_cap: LineCap::Round,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }

    /// A ring gauge: a faint track and an arc for fraction v.
    fn gauge(pm: &mut Pixmap, c: (f32, f32), r: f32, width: f32, v: f32, colr: Rgb) {
        Self::arc(pm, c, r, 0.0, 2.0 * PI, width, &paint(WHITE, 0x2C));
        if v > 0.0 {
            Self::arc(
                pm,
                c,
                r,
                0.0,
                v.clamp(0.0, 1.0) * 2.0 * PI,
                width,
                &paint(colr, 0xFF),
            );
        }
    }

    fn sample_cpu(&mut self) {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
            return;
        }
        let (i, t) = (ft(idle), ft(kernel) + ft(user)); // kernel time includes idle
        if let Some((pi, pt)) = self.cpu_prev {
            let dt = t.saturating_sub(pt);
            if dt > 0 {
                self.cpu = 1.0 - i.saturating_sub(pi) as f32 / dt as f32;
            }
        }
        self.cpu_prev = Some((i, t));
    }

    fn render(&mut self) {
        if self.paused || self.cfg.tiles.is_empty() {
            return;
        }
        let cur_sig = gfx::wallpaper_sig();
        if self.tiles.iter().any(|tw| tw.glass.is_some()) && cur_sig != self.wp_sig {
            // A live wallpaper or theme switcher updated the wallpaper without SPI_SETDESKWALLPAPER (#22).
            gfx::forget_desktop();
            for tw in &mut self.tiles {
                tw.glass = None;
                tw.shown.clear();
            }
        }
        // one snapshot of everything the tiles show; each tile is redrawn only when it changes
        let need = |k: &str| self.cfg.tiles.iter().any(|t| t.kind == k);
        let (n_bat, n_sys, n_media, n_ai, n_notes, n_tasks, n_up, n_stor, n_wc, n_sp, n_wt) = (
            need("battery"),
            need("system"),
            need("now_playing"),
            need("ai_usage"),
            need("notes"),
            need("tasks"),
            need("uptime"),
            need("storage"),
            need("world_clock"),
            need("sparkline"),
            need("water"),
        );
        let t = unsafe { GetLocalTime() };
        let today = (t.wYear as i32, t.wMonth as i32, t.wDay as i32);
        let water_cups = if n_wt {
            widget_data::water_count(today)
        } else {
            0
        };
        let utc = if n_wc { unsafe { GetSystemTime() } } else { t };
        let uptime_secs = if n_up {
            unsafe { GetTickCount64() / 1000 }
        } else {
            0
        };
        let drives = if n_stor { drives_list() } else { Vec::new() };
        let mut key = format!("{}:{} {}", t.wHour, t.wMinute, t.wDay);
        key += &format!(" {:?} {}", crate::i18n::lang(), gfx::ui_face());
        if n_wt {
            key += &format!(" wt{water_cups}");
        }
        if n_up {
            key += &format!(" up{}", uptime_secs / 60);
        }
        if n_stor {
            for &(l, u, _) in &drives {
                key += &format!(" {l}{:.0}", u * 100.0);
            }
        }
        if n_wc {
            key += &format!(" u{}:{}", utc.wHour, utc.wMinute);
        }
        if widget_data::take_timer_toggle() {
            // Toggle Pause/Resume on the active Focus Timer or Stopwatch when clicked from the menu bar Dynamic Island.
            if self.cfg.tiles.iter().any(|x| x.kind == "focus")
                && (self.fc_started.is_some() || self.fc_elapsed_ms > 0)
            {
                match self.fc_started.take() {
                    Some(st) => self.fc_elapsed_ms += st.elapsed().as_millis() as u64,
                    None => self.fc_started = Some(std::time::Instant::now()),
                }
            } else if self.cfg.tiles.iter().any(|x| x.kind == "stopwatch") {
                match self.sw_started.take() {
                    Some(st) => self.sw_elapsed_ms += st.elapsed().as_millis() as u64,
                    None => self.sw_started = Some(std::time::Instant::now()),
                }
            }
        }
        let n_sw = need("stopwatch");
        let n_fc = need("focus");
        let sw_ms = self.sw_elapsed_ms
            + self
                .sw_started
                .map_or(0, |st| st.elapsed().as_millis() as u64);
        let fc_ms = self.fc_elapsed_ms
            + self
                .fc_started
                .map_or(0, |st| st.elapsed().as_millis() as u64);
        if n_sw {
            key += &format!(" sw{}:{}", sw_ms / 1000, self.sw_started.is_some() as u8);
        }
        if n_fc {
            key += &format!(" fc{}:{}", fc_ms / 1000, self.fc_started.is_some() as u8);
        }
        // Share the active Focus Timer or Stopwatch with the menu bar's Dynamic Island pill.
        let live_t = if n_fc && self.fc_started.is_some() {
            let tile = self.cfg.tiles.iter().find(|x| x.kind == "focus");
            let total_s = parse_focus_secs(tile.map(|x| x.date.as_str()).unwrap_or(""));
            let left_s = total_s.saturating_sub(fc_ms / 1000);
            let label = tile
                .map(|x| x.text.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("Focus");
            let prog = (1.0 - (fc_ms as f32 / 1000.0) / total_s.max(1) as f32).clamp(0.0, 1.0);
            Some(widget_data::LiveTimer {
                label: label.to_string(),
                text: format_timer(left_s),
                progress: Some(prog),
                accent: (0xFF, 0x45, 0x3A),
            })
        } else if n_sw && self.sw_started.is_some() {
            Some(widget_data::LiveTimer {
                label: tr("Stopwatch").to_string(),
                text: format_timer(sw_ms / 1000),
                progress: None,
                accent: (0xFF, 0xD6, 0x0A),
            })
        } else {
            None
        };
        widget_data::set_live_timer(live_t);
        // Switch the timer to 1 s cadence only while an interactive timer is actively ticking.
        let want_fast = (n_sw && self.sw_started.is_some()) || (n_fc && self.fc_started.is_some());
        if want_fast != self.tick_fast && !self.hwnd.0.is_null() {
            self.tick_fast = want_fast;
            unsafe {
                SetTimer(
                    self.hwnd,
                    TIMER_TICK,
                    if want_fast { 1000 } else { TICK_MS },
                    None,
                );
            }
        }
        let power = if n_bat { power() } else { None };
        key += &format!(" {power:?}");
        let (mut mem, mut dsk) = (0.0, 0.0);
        if n_sys || n_sp {
            self.sample_cpu();
            (mem, dsk) = (memory(), disk());
            key += &format!(
                " {:.0} {:.0} {:.0}",
                self.cpu * 100.0,
                mem * 100.0,
                dsk * 100.0
            );
            if n_sp {
                self.cpu_hist.push(self.cpu.clamp(0.0, 1.0));
                self.mem_hist.push(mem.clamp(0.0, 1.0));
                if self.cpu_hist.len() > 30 {
                    self.cpu_hist.remove(0);
                }
                if self.mem_hist.len() > 30 {
                    self.mem_hist.remove(0);
                }
                self.sp_tick = self.sp_tick.wrapping_add(1);
                key += &format!(" sp{}", self.sp_tick);
            }
        }
        let (media, mgen) = widget_data::media(n_media);
        key += &format!(" m{mgen}");
        let ai = if n_ai {
            crate::ai_usage::summary()
        } else {
            None
        };
        if n_ai {
            key += &format!(" a{}", crate::ai_usage::generation());
        }
        let (notes, nstamp) = if n_notes {
            widget_data::notes()
        } else {
            (Arc::new(String::new()), 0)
        };
        let (tasks, tstamp) = if n_tasks {
            widget_data::tasks()
        } else {
            (Vec::new(), 0)
        };
        key += &format!(" n{nstamp} t{tstamp}");
        let mut weather = Vec::with_capacity(self.cfg.tiles.len());
        for tile in &self.cfg.tiles {
            if tile.kind == "weather" {
                let (w, g) = widget_data::weather(&tile.text);
                key += &format!(" w{g}");
                weather.push(w);
            } else {
                weather.push(None);
            }
        }
        if t.wDay != self.last_day {
            self.last_day = t.wDay;
            self.festive = crate::config::Config::load().festive(); // a new day
        }
        let d = Data {
            t,
            power,
            cpu: self.cpu,
            mem,
            dsk,
            media,
            ai,
            notes,
            tasks,
            weather,
            uptime_secs,
            drives,
            utc,
            water_cups,
        };
        let mut rebuilt_any = false;
        for i in 0..self.cfg.tiles.len() {
            if self.tiles[i].glass.is_none() {
                self.build_tile_glass(i);
                rebuilt_any = true;
            }
            let tile = &self.cfg.tiles[i];
            let tkey = format!(
                "{} {key} {} {} {} {} {}",
                self.tiles[i].glass.is_some(),
                tile.kind,
                tile.size.code(),
                tile.accent,
                tile.text,
                tile.date
            );
            if tkey == self.tiles[i].shown {
                continue;
            }
            self.tiles[i].shown = tkey;
            if let Some(pm) = self.draw_tile(i, &d) {
                self.tiles[i].base_frame = Some(pm);
                self.present_tile(i, true);
            }
        }
        if rebuilt_any {
            self.wp_sig = cur_sig;
        }
    }

    fn present_tile(&mut self, i: usize, ensure_z: bool) {
        let u = self.u();
        let Some(tw) = self.tiles.get_mut(i) else {
            return;
        };
        let Some(base) = tw.base_frame.as_ref() else {
            return;
        };
        let mut pm = base.clone();
        // Smooth cursor-following Liquid Glass specular glow + Fresnel rim over the hovered tile.
        if tw.hover_mix > 0.01 {
            let (rx, ry, rw, rh) = tw.local_rect;
            let rad = 24.0 * u;
            let he = 1.0 - (1.0 - tw.hover_mix.clamp(0.0, 1.0)).powi(3);
            if let Some(tile_p) = gfx::rrect(rx, ry, rw, rh, rad) {
                let gr = rw.max(rh) * 0.68;
                let (px, py) = (
                    tw.hover_sptr.0.clamp(rx, rx + rw),
                    tw.hover_sptr.1.clamp(ry, ry + rh),
                );
                let ga = (62.0 * he).round() as u8;
                if let Some(rg) = RadialGradient::new(
                    Point::from_xy(px, py),
                    Point::from_xy(px, py),
                    gr,
                    vec![
                        GradientStop::new(0.0, col(WHITE, ga)),
                        GradientStop::new(0.45, col(WHITE, (ga as f32 * 0.42) as u8)),
                        GradientStop::new(1.0, col(WHITE, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    pm.fill_path(
                        &tile_p,
                        &Paint {
                            anti_alias: true,
                            shader: rg,
                            ..Default::default()
                        },
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                let rim_a = (135.0 * he).round().min(200.0) as u8;
                if let Some(rim_g) = LinearGradient::new(
                    Point::from_xy(rx, ry),
                    Point::from_xy(rx, ry + rh),
                    vec![
                        GradientStop::new(0.0, col(WHITE, rim_a)),
                        GradientStop::new(1.0, col(WHITE, rim_a / 4)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    pm.stroke_path(
                        &tile_p,
                        &Paint {
                            anti_alias: true,
                            shader: rim_g,
                            ..Default::default()
                        },
                        &Stroke {
                            width: (1.4 * u).max(1.0),
                            ..Default::default()
                        },
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        if tw.hwnd.0.is_null() {
            return;
        }
        if tw.surface.as_ref().is_none_or(|sf| (sf.w, sf.h) != tw.size) {
            tw.surface = Surface::new(tw.size.0, tw.size.1);
        }
        if let Some(sf) = tw.surface.as_mut() {
            sf.bytes().copy_from_slice(pm.data());
            sf.present(tw.hwnd, tw.pos.0, tw.pos.1);
        }
        if ensure_z {
            unsafe {
                let after = if RAISED.with(|r| r.get()) {
                    HWND_TOPMOST
                } else {
                    HWND_BOTTOM
                };
                let _ = SetWindowPos(
                    tw.hwnd,
                    after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn sync_hover_timer(&mut self, i: usize) {
        let Some(tw) = self.tiles.get_mut(i) else {
            return;
        };
        let target = if tw.hover_in { 1.0 } else { 0.0 };
        let ptr_moving = tw.hover_in
            && ((tw.hover_sptr.0 - tw.hover_ptr.0).abs() > 0.4
                || (tw.hover_sptr.1 - tw.hover_ptr.1).abs() > 0.4);
        let want = (tw.hover_mix - target).abs() > 0.008 || ptr_moving;
        if want == tw.hover_anim {
            return;
        }
        tw.hover_anim = want;
        if !tw.hwnd.0.is_null() {
            unsafe {
                if want {
                    SetTimer(tw.hwnd, TIMER_HOVER, 16, None);
                } else {
                    let _ = KillTimer(tw.hwnd, TIMER_HOVER);
                }
            }
        }
    }

    /// One tile drawn on its own glass backing, with its click spots saved in client coordinates.
    fn draw_tile(&mut self, i: usize, d: &Data) -> Option<Pixmap> {
        let mut pm = self.tiles[i].glass.clone()?;
        let r = self.tiles[i].local_rect;
        self.spots.clear();
        self.draw_tile_on(&mut pm, i, r, d);
        self.tiles[i].spots = std::mem::take(&mut self.spots);
        Some(pm)
    }

    /// Draw tile `i` onto `pm` inside rect `r` (device px).
    fn draw_tile_on(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let vivid = self.cfg.glass == "vivid";
        if vivid && self.cfg.tiles[i].kind != "weather" {
            // Vivid: every tile is a card of its own colour (weather picks the sky's)
            let (c0, c1) = Self::vivid_ends(self.cfg.tiles[i].color());
            let _ = self.scene_card(pm, r, c0, c1);
        }
        match self.cfg.tiles[i].kind.as_str() {
            "clock" => self.draw_clock(pm, i, r, d),
            "digital_clock" => self.draw_digital(pm, i, r, d),
            "world_clock" => self.draw_world_clock(pm, i, r, d),
            "date" => self.draw_date(pm, i, r, d),
            "month" => {
                let pad = 14.0 * self.u();
                self.month_grid(
                    pm,
                    i,
                    (r.0 + pad, r.1 + pad, r.2 - 2.0 * pad, r.3 - 2.0 * pad),
                    d,
                    true,
                );
            }
            "battery" => self.draw_battery(pm, i, r, d),
            "system" => self.draw_system(pm, i, r, d),
            "sparkline" => self.draw_sparkline(pm, r, d),
            "storage" => self.draw_storage(pm, i, r, d),
            "uptime" => self.draw_uptime(pm, i, r, d),
            "stopwatch" => self.draw_stopwatch(pm, i, r),
            "focus" => self.draw_focus(pm, i, r),
            "water" => self.draw_water(pm, i, r, d),
            "countdown" => self.draw_countdown(pm, i, r, d),
            "now_playing" => self.draw_media(pm, i, r, d),
            "ai_usage" => self.draw_ai(pm, i, r, d),
            "notes" => self.draw_notes(pm, i, r, d),
            "tasks" => self.draw_tasks(pm, i, r, d),
            "weather" => self.draw_weather(pm, i, r, d),
            _ => {}
        }
    }

    /// How much bigger than a small tile this one is (2.1 for a large tile; wide tiles keep 1).
    fn k(&self, r: (f32, f32, f32, f32)) -> f32 {
        r.2.min(r.3) / (TILE * self.u())
    }

    fn wide(r: (f32, f32, f32, f32)) -> bool {
        r.2 > r.3 * 1.5
    }

    /// The tile's accent for text and marks; white on a Vivid card, which is that colour already.
    fn accent(&self, i: usize) -> Rgb {
        if self.cfg.glass == "vivid" {
            WHITE
        } else {
            self.cfg.tiles[i].color()
        }
    }

    /// A Vivid card's two gradient ends for a tile colour, darker for light colours so white type reads.
    fn vivid_ends(c: Rgb) -> (Rgb, Rgb) {
        let lum = (0.2126 * c.0 as f32 + 0.7152 * c.1 as f32 + 0.0722 * c.2 as f32) / 255.0;
        let k = if lum > 0.55 { -0.3 } else { 0.0 };
        (
            Self::shade(c, if k < 0.0 { k * 0.5 } else { 0.16 }),
            Self::shade(c, -0.45 + k * 0.5),
        )
    }

    fn draw_clock(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let side = w.min(h);
        let dia = side * 140.0 / 164.0;
        let c = if Self::wide(r) {
            (x + h / 2.0, y + h / 2.0)
        } else {
            (x + w / 2.0, y + h / 2.0)
        };
        if let Some(fi) = self.face(dia.round() as u32) {
            let face = &self.faces[fi].1;
            pm.draw_pixmap(
                (c.0 - dia / 2.0).round() as i32,
                (c.1 - dia / 2.0).round() as i32,
                face.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let rr = dia / 2.0;
        let k = dia / (140.0 * u);
        let t = d.t;
        let mins = t.wMinute as f32 + t.wSecond as f32 / 60.0;
        let hours = (t.wHour % 12) as f32 + mins / 60.0;
        let dark = (0x1C, 0x1C, 0x1E);
        Self::hand(pm, c, hours / 12.0 * 2.0 * PI, rr * 0.5, 4.5 * u * k, dark);
        Self::hand(pm, c, mins / 60.0 * 2.0 * PI, rr * 0.78, 3.0 * u * k, dark);
        dot(pm, c.0, c.1, 3.6 * u * k, self.accent(i), 0xFF);
        if Self::wide(r) {
            // beside the dial: the day, the time and the date
            let tx = x + h + 4.0 * u;
            let tw = w - h - 20.0 * u;
            self.text(
                pm,
                tr(DAYS[t.wDayOfWeek as usize % 7]),
                12.0,
                700,
                self.accent(i),
                0xFF,
                tx,
                y + 34.0 * u,
                0,
            );
            self.text_fit(
                pm,
                &crate::i18n::hm(t.wHour, t.wMinute),
                44.0,
                300,
                WHITE,
                0xFF,
                tx - 2.0 * u,
                y + 52.0 * u,
                0,
                tw,
            );
            let date = if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
                format!("{}月{}日", t.wMonth, t.wDay)
            } else {
                format!("{} {}", t.wDay, tr(MONTHS[(t.wMonth as usize + 11) % 12]))
            };
            self.text_fit(
                pm,
                &date,
                13.0,
                600,
                WHITE,
                0xB0,
                tx,
                y + h - 48.0 * u,
                0,
                tw,
            );
        }
    }

    fn draw_digital(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let pad = 16.0 * u * k.sqrt();
        let t = d.t;
        let big = if Self::wide(r) { 64.0 } else { 46.0 * k };
        self.text(
            pm,
            tr(DAYS[t.wDayOfWeek as usize % 7]),
            12.0 * k.sqrt(),
            700,
            self.accent(i),
            0xFF,
            x + pad,
            y + pad,
            0,
        );
        let time = crate::i18n::hm(t.wHour, t.wMinute);
        let ty = if Self::wide(r) {
            y + (h - self.line_h(big, 300)) / 2.0
        } else {
            y + pad + 24.0 * u * k
        };
        self.text_fit(
            pm,
            &time,
            big,
            300,
            WHITE,
            0xFF,
            x + pad - 2.0 * u,
            ty,
            0,
            w - 2.0 * pad,
        );
        let date = if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
            format!("{}月{}日", t.wMonth, t.wDay)
        } else {
            format!("{} {}", t.wDay, tr(MONTHS[(t.wMonth as usize + 11) % 12]))
        };
        self.text(
            pm,
            &date,
            13.0 * k.sqrt(),
            600,
            WHITE,
            0xB0,
            x + pad,
            y + h - pad - 18.0 * u * k.sqrt(),
            0,
        );
    }

    fn draw_date(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let pad = 16.0 * u;
        let t = d.t;
        let acc = self.accent(i);
        let month = if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
            format!("{}年{}月", t.wYear, t.wMonth)
        } else {
            format!("{} {}", tr(MONTHS[(t.wMonth as usize + 11) % 12]), t.wYear)
        };
        if Self::wide(r) || self.k(r) > 1.5 {
            // the day on the left (or on top), the month beside (or under) it
            let wide = Self::wide(r);
            let (lw, lh) = if wide { (h, h) } else { (w, h * 0.34) };
            self.text(
                pm,
                tr(DAYS[t.wDayOfWeek as usize % 7]),
                12.0,
                700,
                acc,
                0xFF,
                x + pad,
                y + pad,
                0,
            );
            self.text(
                pm,
                &t.wDay.to_string(),
                58.0,
                300,
                WHITE,
                0xFF,
                x + pad - 3.0 * u,
                y + pad + 12.0 * u,
                0,
            );
            if wide {
                self.text_fit(
                    pm,
                    &month,
                    13.0,
                    600,
                    WHITE,
                    0xB0,
                    x + pad,
                    y + lh - pad - 18.0 * u,
                    0,
                    lw - 2.0 * pad,
                );
                self.month_grid(
                    pm,
                    i,
                    (
                        x + lw - 4.0 * u,
                        y + 12.0 * u,
                        w - lw - 8.0 * u,
                        h - 24.0 * u,
                    ),
                    d,
                    false,
                );
            } else {
                self.text(
                    pm,
                    &month,
                    13.0,
                    600,
                    WHITE,
                    0xB0,
                    x + w - pad,
                    y + pad + 2.0 * u,
                    2,
                );
                self.month_grid(
                    pm,
                    i,
                    (x + pad, y + lh, w - 2.0 * pad, h - lh - pad),
                    d,
                    false,
                );
            }
            return;
        }
        self.text(
            pm,
            tr(DAYS[t.wDayOfWeek as usize % 7]),
            12.0,
            700,
            acc,
            0xFF,
            x + pad,
            y + pad,
            0,
        );
        self.text(
            pm,
            &t.wDay.to_string(),
            58.0,
            300,
            WHITE,
            0xFF,
            x + pad - 3.0 * u,
            y + pad + 12.0 * u,
            0,
        );
        self.text_fit(
            pm,
            &month,
            13.0,
            600,
            WHITE,
            0xB0,
            x + pad,
            y + h - pad - 18.0 * u,
            0,
            w - 2.0 * pad,
        );
    }

    /// This month as a grid in a rect (px), today ringed in the accent; with a title row when asked.
    fn month_grid(
        &mut self,
        pm: &mut Pixmap,
        i: usize,
        r: (f32, f32, f32, f32),
        d: &Data,
        title: bool,
    ) {
        let (x, mut y, w, mut h) = r;
        let u = self.u();
        let (yy, mm, dd) = (d.t.wYear as i32, d.t.wMonth as i32, d.t.wDay as i32);
        let acc = self.accent(i);
        let cw = w / 7.0;
        let rows = 7.0; // weekday heads + up to 6 weeks
        let rh = (h - if title { 20.0 * u } else { 0.0 }) / rows;
        let fs = ((rh.min(cw) * 0.52) / u).clamp(7.5, 20.0);
        if title {
            self.text(
                pm,
                &tr(MONTHS[(mm - 1) as usize]).to_uppercase(),
                (fs * 1.05).max(11.0),
                700,
                acc,
                0xFF,
                x + 2.0 * u,
                y,
                0,
            );
            y += 20.0 * u;
            h -= 20.0 * u;
        }
        let _ = h;
        let fh = self.line_h(fs, 600);
        let heads = if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
            ["日", "一", "二", "三", "四", "五", "六"]
        } else {
            ["S", "M", "T", "W", "T", "F", "S"]
        };
        for (c, l) in heads.iter().enumerate() {
            self.text(
                pm,
                l,
                fs * 0.9,
                600,
                WHITE,
                0x70,
                x + cw * (c as f32 + 0.5),
                y + (rh - fh) / 2.0,
                1,
            );
        }
        let first = weekday(yy, mm, 1);
        let n = days_in(yy, mm);
        for day in 1..=n {
            let cell = first + day as usize - 1;
            let (c, row) = (cell % 7, cell / 7 + 1);
            let (cx, cy) = (x + cw * (c as f32 + 0.5), y + rh * (row as f32 + 0.5));
            let today = day == dd;
            let xmas = self.festive && mm == 12 && day == 25;
            if today {
                dot(pm, cx, cy, rh.min(cw) * 0.46, acc, 0xFF);
            } else if xmas {
                ring(pm, cx, cy, rh.min(cw) * 0.44, 1.5 * u, RED, 0xFF);
            }
            let a = if today {
                0xFF
            } else if c == 0 || c == 6 {
                0x98
            } else {
                0xE6
            };
            self.text(
                pm,
                &day.to_string(),
                fs,
                if today { 700 } else { 500 },
                WHITE,
                a,
                cx,
                cy - fh / 2.0,
                1,
            );
        }
    }

    fn draw_battery(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let pad = 16.0 * u;
        let (label, pct, v, colr) = match d.power {
            Some((p, ac, charging)) => {
                let colr = if charging || ac {
                    self.accent(i)
                } else if p <= 20 {
                    RED
                } else if p <= 40 {
                    YELLOW
                } else {
                    self.accent(i)
                };
                (
                    if charging {
                        "Charging"
                    } else if ac {
                        "Plugged In"
                    } else {
                        "Battery"
                    },
                    format!("{p}%"),
                    p as f32 / 100.0,
                    colr,
                )
            }
            None => ("AC Power", "—".to_string(), 0.0, GREEN),
        };
        if Self::wide(r) {
            let c = (x + h / 2.0, y + h / 2.0);
            Self::gauge(pm, c, 48.0 * u, 10.0 * u, v, colr);
            dot(
                pm,
                c.0,
                c.1,
                4.0 * u,
                colr,
                if d.power.is_some_and(|p| p.1) {
                    0xFF
                } else {
                    0
                },
            );
            let tx = x + h + 4.0 * u;
            self.text(pm, &pct, 40.0, 300, WHITE, 0xFF, tx, y + 40.0 * u, 0);
            self.text_fit(
                pm,
                tr(label),
                14.0,
                600,
                WHITE,
                0xB8,
                tx,
                y + 96.0 * u,
                0,
                w - h - pad,
            );
            return;
        }
        let c = (x + w / 2.0, y + h / 2.0 - 10.0 * u * k);
        Self::gauge(pm, c, 44.0 * u * k, 9.0 * u * k, v, colr);
        let fh = self.line_h(24.0 * k, 600);
        self.text(pm, &pct, 24.0 * k, 600, WHITE, 0xFF, c.0, c.1 - fh / 2.0, 1);
        self.text(
            pm,
            tr(label),
            12.5 * k.sqrt(),
            600,
            WHITE,
            0xB0,
            c.0,
            y + h - pad * k.sqrt() - 16.0 * u * k.sqrt(),
            1,
        );
    }

    fn draw_system(&mut self, pm: &mut Pixmap, _i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let pad = 16.0 * u;
        let rows = [
            ("CPU", d.cpu, BLUE),
            ("Memory", d.mem, PURPLE),
            ("Disk C:", d.dsk, ORANGE),
        ];
        if Self::wide(r) {
            // three rings side by side
            let cw = (w - 2.0 * pad) / 3.0;
            let rr = ((h - 64.0 * u) / 2.0).min(cw / 2.0 - 8.0 * u);
            for (n, (name, v, colr)) in rows.iter().enumerate() {
                let c = (x + pad + cw * (n as f32 + 0.5), y + pad + 8.0 * u + rr);
                Self::gauge(pm, c, rr, 8.0 * u, *v, *colr);
                let fh = self.line_h(17.0, 600);
                self.text(
                    pm,
                    &format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0),
                    17.0,
                    600,
                    WHITE,
                    0xFF,
                    c.0,
                    c.1 - fh / 2.0,
                    1,
                );
                self.text(
                    pm,
                    tr(name),
                    12.0,
                    600,
                    WHITE,
                    0xB8,
                    c.0,
                    y + h - pad - 16.0 * u,
                    1,
                );
            }
            return;
        }
        let k = self.k(r).sqrt();
        self.text(
            pm,
            tr("System"),
            13.0 * k,
            700,
            WHITE,
            0xF0,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        let bw = w - 2.0 * pad;
        let step = (h - 2.0 * pad - 26.0 * u * k) / 3.0;
        let mut ry = y + pad + 26.0 * u * k;
        for (name, v, colr) in rows {
            let v = v.clamp(0.0, 1.0);
            self.text(pm, tr(name), 11.5 * k, 600, WHITE, 0xC0, x + pad, ry, 0);
            self.text(
                pm,
                &format!("{:.0}%", v * 100.0),
                11.5 * k,
                600,
                WHITE,
                0xF0,
                x + w - pad,
                ry,
                2,
            );
            let by = ry + 18.0 * u * k;
            let bh = 6.0 * u * k;
            fill_rr(pm, x + pad, by, bw, bh, bh / 2.0, WHITE, 0x2C);
            fill_rr(pm, x + pad, by, (bw * v).max(bh), bh, bh / 2.0, colr, 0xFF);
            ry += step;
        }
    }

    fn draw_uptime(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let pad = 16.0 * u * k.sqrt();
        let accent = self.accent(i);
        self.text(
            pm,
            tr("Uptime"),
            13.0 * k.sqrt(),
            700,
            Self::mix(accent, WHITE, 0.35),
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        let up = format_uptime(d.uptime_secs);
        let tx = x + w / 2.0;
        let fh = self.line_h(34.0 * k, 600);
        self.text_fit(
            pm,
            &up,
            34.0 * k,
            600,
            WHITE,
            0xFF,
            tx,
            y + h / 2.0 - fh * 0.45,
            1,
            w - 2.0 * pad,
        );
        let days = d.uptime_secs / 86_400;
        let sub = if days == 0 {
            tr("Started today")
        } else if days == 1 {
            tr("Running 1 day")
        } else {
            tr("Active session")
        };
        self.text(
            pm,
            sub,
            12.0 * k.sqrt(),
            500,
            WHITE,
            0xB8,
            tx,
            y + h - pad - 15.0 * u * k.sqrt(),
            1,
        );
    }

    fn draw_storage(&mut self, pm: &mut Pixmap, _i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r).sqrt();
        let pad = 16.0 * u;
        self.text(
            pm,
            tr("Storage"),
            13.0 * k,
            700,
            WHITE,
            0xF0,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        if d.drives.is_empty() {
            self.text(
                pm,
                "—",
                16.0,
                500,
                WHITE,
                0xB0,
                x + w / 2.0,
                y + h / 2.0 - 8.0 * u,
                1,
            );
            return;
        }
        let palette = [BLUE, PURPLE, ORANGE, GREEN];
        if Self::wide(r) && d.drives.len() <= 3 {
            let n = d.drives.len();
            let cw = (w - 2.0 * pad) / n as f32;
            let rr = ((h - 80.0 * u) / 2.0)
                .min(cw / 2.0 - 10.0 * u)
                .max(20.0 * u);
            for (idx, &(letter, used, free_gb)) in d.drives.iter().enumerate() {
                let v = used.clamp(0.0, 1.0);
                let c = (x + pad + cw * (idx as f32 + 0.5), y + pad + 24.0 * u + rr);
                Self::gauge(pm, c, rr, 7.5 * u, v, palette[idx % palette.len()]);
                let fh = self.line_h(17.0, 600);
                self.text(
                    pm,
                    &format!("{:.0}%", v * 100.0),
                    17.0,
                    600,
                    WHITE,
                    0xFF,
                    c.0,
                    c.1 - fh / 2.0,
                    1,
                );
                self.text(
                    pm,
                    &format!("{letter}:  ·  {free_gb:.0} GB free"),
                    11.5,
                    600,
                    WHITE,
                    0xC4,
                    c.0,
                    y + h - pad - 15.0 * u,
                    1,
                );
            }
            return;
        }
        let count = d.drives.len().min(if Self::wide(r) { 4 } else { 3 });
        let bw = w - 2.0 * pad;
        let top = y + pad + 26.0 * u * k;
        let step = ((h - 2.0 * pad - 26.0 * u * k) / count.max(1) as f32).min(36.0 * u * k);
        let mut ry = top;
        for (idx, &(letter, used, free_gb)) in d.drives.iter().take(count).enumerate() {
            let v = used.clamp(0.0, 1.0);
            let bar_col = palette[idx % palette.len()];
            let left_lbl = format!("{letter}:");
            let right_lbl = format!("{free_gb:.0} GB free · {:.0}%", v * 100.0);
            self.text(pm, &left_lbl, 11.5 * k, 700, WHITE, 0xF0, x + pad, ry, 0);
            self.text(
                pm,
                &right_lbl,
                11.0 * k,
                500,
                WHITE,
                0xC0,
                x + w - pad,
                ry,
                2,
            );
            let by = ry + 17.0 * u * k;
            let bh = 6.0 * u * k;
            fill_rr(pm, x + pad, by, bw, bh, bh / 2.0, WHITE, 0x2C);
            fill_rr(
                pm,
                x + pad,
                by,
                (bw * v).max(bh),
                bh,
                bh / 2.0,
                bar_col,
                0xFF,
            );
            ry += step;
        }
    }

    fn draw_world_clock(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let pad = 16.0 * u * k.sqrt();
        let tile = &self.cfg.tiles[i];
        let city = tile.text.trim();
        let city = if city.is_empty() { "UTC" } else { city };
        let off_min = parse_utc_offset(&tile.date);
        let utc_min = d.utc.wHour as i32 * 60 + d.utc.wMinute as i32;
        let target_min = (utc_min + off_min).rem_euclid(24 * 60);
        let th = (target_min / 60) as u16;
        let tm = (target_min % 60) as u16;
        let time = crate::i18n::hm(th, tm);
        let accent = Self::mix(self.accent(i), WHITE, 0.48);
        let tx = x + w / 2.0;
        self.text_fit(
            pm,
            city,
            13.0 * k.sqrt(),
            700,
            accent,
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
            w - 2.0 * pad,
        );
        let fh = self.line_h(34.0 * k, 300);
        self.text_fit(
            pm,
            &time,
            34.0 * k,
            300,
            WHITE,
            0xFF,
            tx,
            y + h / 2.0 - fh * 0.45,
            1,
            w - 2.0 * pad,
        );
        let off_h = off_min as f32 / 60.0;
        let tag = if off_min == 0 {
            "UTC".to_string()
        } else if off_min % 60 == 0 {
            format!("UTC{:+.0}", off_h)
        } else {
            format!("UTC{off_h:+.1}")
        };
        self.text(
            pm,
            &tag,
            12.0 * k.sqrt(),
            500,
            WHITE,
            0xB0,
            tx,
            y + h - pad - 15.0 * u * k.sqrt(),
            1,
        );
    }

    fn draw_stopwatch(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32)) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let ks = k.sqrt();
        let pad = 16.0 * u * ks;
        let running = self.sw_started.is_some();
        let secs = (self.sw_elapsed_ms
            + self
                .sw_started
                .map_or(0, |st| st.elapsed().as_millis() as u64))
            / 1000;
        let accent = self.accent(i);
        self.text(
            pm,
            tr("Stopwatch"),
            13.0 * ks,
            700,
            accent,
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        let status = if running {
            tr("Running")
        } else if secs > 0 {
            tr("Paused")
        } else {
            tr("Ready")
        };
        self.text(
            pm,
            status,
            11.0 * ks,
            500,
            WHITE,
            0xA8,
            x + w - pad,
            y + pad - 1.0 * u,
            2,
        );
        let tx = x + w / 2.0;
        let time = format_timer(secs);
        let fh = self.line_h(32.0 * k, 400);
        self.text_fit(
            pm,
            &time,
            32.0 * k,
            400,
            WHITE,
            0xFF,
            tx,
            y + h * 0.44 - fh * 0.45,
            1,
            w - 2.0 * pad,
        );
        // Bottom pills: Start/Pause (left) and Reset (right).
        let bh = 24.0 * u * ks;
        let by = y + h - pad - bh;
        let gap = 8.0 * u * ks;
        let bw = (w - 2.0 * pad - gap) / 2.0;
        fill_rr(
            pm,
            x + pad,
            by,
            bw,
            bh,
            bh / 2.0,
            if running { ORANGE } else { GREEN },
            0xD8,
        );
        play_pause_icon(pm, x + pad + bw / 2.0, by + bh / 2.0, bh * 0.24, running);
        let lfh = self.line_h(11.0 * ks, 700);
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Stopwatch(false),
            r: (x + pad, by, bw, bh),
        });
        let rx = x + pad + bw + gap;
        fill_rr(pm, rx, by, bw, bh, bh / 2.0, WHITE, 0x28);
        self.text(
            pm,
            tr("Reset"),
            11.0 * ks,
            600,
            WHITE,
            0xF0,
            rx + bw / 2.0,
            by + (bh - lfh) / 2.0,
            1,
        );
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Stopwatch(true),
            r: (rx, by, bw, bh),
        });
    }

    fn draw_focus(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32)) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let ks = k.sqrt();
        let pad = 16.0 * u * ks;
        let tile = &self.cfg.tiles[i];
        let total_s = parse_focus_secs(&tile.date);
        let elapsed_ms = self.fc_elapsed_ms
            + self
                .fc_started
                .map_or(0, |st| st.elapsed().as_millis() as u64);
        let elapsed_s = elapsed_ms / 1000;
        let done = elapsed_s >= total_s;
        if done && self.fc_started.is_some() {
            self.fc_elapsed_ms = total_s * 1000;
            self.fc_started = None;
        }
        let running = self.fc_started.is_some() && !done;
        let left_s = total_s.saturating_sub(elapsed_s);
        let progress = (elapsed_s as f32 / total_s.max(1) as f32).clamp(0.0, 1.0);
        let label = if tile.text.trim().is_empty() {
            tr("Focus Timer")
        } else {
            tile.text.trim()
        };
        let ring_col = if done { GREEN } else { self.accent(i) };
        let title_col = Self::mix(ring_col, WHITE, 0.35);
        self.text_fit(
            pm,
            label,
            12.5 * ks,
            700,
            title_col,
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
            w - 2.0 * pad,
        );
        let tx = x + w / 2.0;
        let c = (tx, y + h * 0.485);
        let rr =
            ((h - 2.0 * pad - 60.0 * u * ks).min(w - 2.0 * pad - 8.0 * u * ks) / 2.0).max(20.0 * u);
        Self::gauge(pm, c, rr, 5.5 * u * ks, 1.0 - progress, ring_col);
        let mid = if done {
            tr("Done").to_string()
        } else {
            format_timer(left_s)
        };
        let fh = self.line_h(17.5 * ks, 600);
        self.text_fit(
            pm,
            &mid,
            17.5 * ks,
            600,
            WHITE,
            0xFF,
            c.0,
            c.1 - fh / 2.0,
            1,
            rr * 1.65,
        );
        // Bottom pills: Start/Pause (left) and Reset (right).
        let bh = 22.0 * u * ks;
        let by = y + h - pad - bh;
        let gap = 8.0 * u * ks;
        let bw = (w - 2.0 * pad - gap) / 2.0;
        fill_rr(
            pm,
            x + pad,
            by,
            bw,
            bh,
            bh / 2.0,
            if running { ORANGE } else { ring_col },
            0xD8,
        );
        play_pause_icon(pm, x + pad + bw / 2.0, by + bh / 2.0, bh * 0.24, running);
        let lfh = self.line_h(10.5 * ks, 700);
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Focus(false),
            r: (x + pad, by, bw, bh),
        });
        let rx = x + pad + bw + gap;
        fill_rr(pm, rx, by, bw, bh, bh / 2.0, WHITE, 0x28);
        self.text(
            pm,
            tr("Reset"),
            10.5 * ks,
            600,
            WHITE,
            0xF0,
            rx + bw / 2.0,
            by + (bh - lfh) / 2.0,
            1,
        );
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Focus(true),
            r: (rx, by, bw, bh),
        });
    }

    fn draw_sparkline(&mut self, pm: &mut Pixmap, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r).sqrt();
        let pad = 16.0 * u;
        self.text(
            pm,
            tr("CPU & RAM"),
            13.0 * k,
            700,
            WHITE,
            0xF0,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        let right_lbl = format!("CPU {:.0}%  ·  RAM {:.0}%", d.cpu * 100.0, d.mem * 100.0);
        self.text(
            pm,
            &right_lbl,
            11.0 * k,
            600,
            WHITE,
            0xD0,
            x + w - pad,
            y + pad - 1.0 * u,
            2,
        );
        let gx = x + pad;
        let gy = y + pad + 26.0 * u * k;
        let gw = (w - 2.0 * pad).max(16.0);
        let gh = (h - 2.0 * pad - 30.0 * u * k).max(24.0);
        fill_rr(pm, gx, gy, gw, gh, 8.0 * u, WHITE, 0x16);
        let draw_series = |pm: &mut Pixmap, pts: &[f32], color: Rgb| {
            if pts.is_empty() {
                return;
            }
            let n = pts.len();
            let mut line = PathBuilder::new();
            let mut area = PathBuilder::new();
            for (idx, &v) in pts.iter().enumerate() {
                let px = if n == 1 {
                    gx + gw
                } else {
                    gx + (idx as f32 / (n - 1) as f32) * gw
                };
                let py = gy + gh - (v.clamp(0.0, 1.0) * (gh - 6.0 * u) + 3.0 * u);
                if idx == 0 {
                    line.move_to(px, py);
                    area.move_to(px, gy + gh);
                    area.line_to(px, py);
                } else {
                    line.line_to(px, py);
                    area.line_to(px, py);
                }
            }
            if n == 1 {
                let py = gy + gh - (pts[0].clamp(0.0, 1.0) * (gh - 6.0 * u) + 3.0 * u);
                line.line_to(gx, py);
                area.line_to(gx, py);
            }
            area.line_to(gx + gw, gy + gh);
            area.close();
            if let Some(ap) = area.finish() {
                pm.fill_path(
                    &ap,
                    &paint(color, 0x36),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if let Some(lp) = line.finish() {
                let st = Stroke {
                    width: 2.0 * u,
                    line_cap: LineCap::Round,
                    ..Default::default()
                };
                pm.stroke_path(&lp, &paint(color, 0xF0), &st, Transform::identity(), None);
            }
        };
        let cpu_s: Vec<f32> = if self.cpu_hist.is_empty() {
            vec![d.cpu]
        } else {
            self.cpu_hist.clone()
        };
        let mem_s: Vec<f32> = if self.mem_hist.is_empty() {
            vec![d.mem]
        } else {
            self.mem_hist.clone()
        };
        draw_series(pm, &mem_s, PURPLE);
        draw_series(pm, &cpu_s, BLUE);
    }

    fn draw_water(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let ks = k.sqrt();
        let pad = 16.0 * u * ks;
        let tile = &self.cfg.tiles[i];
        let goal: u32 = tile.date.trim().parse::<u32>().unwrap_or(8).clamp(1, 32);
        let label = if tile.text.trim().is_empty() {
            tr("Hydration")
        } else {
            tile.text.trim()
        };
        let ring_col = if d.water_cups >= goal {
            GREEN
        } else {
            self.accent(i)
        };
        let title_col = Self::mix(ring_col, WHITE, 0.35);
        self.text_fit(
            pm,
            label,
            12.5 * ks,
            700,
            title_col,
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
            w - 2.0 * pad,
        );
        let tx = x + w / 2.0;
        let c = (tx, y + h * 0.485);
        let rr =
            ((h - 2.0 * pad - 60.0 * u * ks).min(w - 2.0 * pad - 8.0 * u * ks) / 2.0).max(20.0 * u);
        let prog = (d.water_cups as f32 / goal as f32).clamp(0.0, 1.0);
        Self::gauge(pm, c, rr, 5.5 * u * ks, prog, ring_col);
        let mid = format!("{}/{goal}", d.water_cups);
        let fh = self.line_h(17.0 * ks, 700);
        self.text_fit(
            pm,
            &mid,
            17.0 * ks,
            700,
            WHITE,
            0xFF,
            c.0,
            c.1 - fh / 2.0,
            1,
            rr * 1.65,
        );
        let bh = 22.0 * u * ks;
        let by = y + h - pad - bh;
        let gap = 8.0 * u * ks;
        let bw = (w - 2.0 * pad - gap) / 2.0;
        let lfh = self.line_h(13.0 * ks, 700);
        // Left: -1 cup, Right: +1 cup
        fill_rr(pm, x + pad, by, bw, bh, bh / 2.0, WHITE, 0x28);
        self.text(
            pm,
            "−",
            13.0 * ks,
            700,
            WHITE,
            0xF0,
            x + pad + bw / 2.0,
            by + (bh - lfh) / 2.0,
            1,
        );
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Water(-1),
            r: (x + pad, by, bw, bh),
        });
        let px = x + pad + bw + gap;
        fill_rr(pm, px, by, bw, bh, bh / 2.0, ring_col, 0xE0);
        self.text(
            pm,
            "+",
            13.0 * ks,
            700,
            WHITE,
            0xFF,
            px + bw / 2.0,
            by + (bh - lfh) / 2.0,
            1,
        );
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Water(1),
            r: (px, by, bw, bh),
        });
    }

    fn draw_countdown(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let pad = 16.0 * u * k.sqrt();
        let tile = &self.cfg.tiles[i];
        let today = (d.t.wYear as i32, d.t.wMonth as i32, d.t.wDay as i32);
        let label = if tile.text.trim().is_empty() {
            if tile.date.trim().is_empty() {
                tr("Christmas").to_string()
            } else {
                tr("Countdown").to_string()
            }
        } else {
            tile.text.trim().to_string()
        };
        let acc = self.accent(i);
        let Some((ty, tm, td)) = countdown_target(&tile.date, today) else {
            self.text_fit(
                pm,
                &label.to_uppercase(),
                12.0,
                700,
                acc,
                0xFF,
                x + pad,
                y + pad,
                0,
                w - 2.0 * pad,
            );
            for (n, l) in self
                .wrap(
                    tr("Set a date in Edit Widgets"),
                    13.0,
                    500,
                    w - 2.0 * pad,
                    3,
                )
                .iter()
                .enumerate()
            {
                self.text(
                    pm,
                    l,
                    13.0,
                    500,
                    WHITE,
                    0xC0,
                    x + pad,
                    y + pad + (26.0 + 18.0 * n as f32) * u,
                    0,
                );
            }
            return;
        };
        let days = civil(ty, tm, td) - civil(today.0, today.1, today.2);
        let (num, unit) = match days {
            0 => (tr("Today").to_string(), String::new()),
            1 => ("1".into(), tr("day to go").to_string()),
            -1 => ("1".into(), tr("day ago").to_string()),
            n if n > 0 => (n.to_string(), tr("days to go").to_string()),
            n => ((-n).to_string(), tr("days ago").to_string()),
        };
        let when = if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
            format!("{ty}年{tm}月{td}日")
        } else {
            format!("{td} {} {ty}", tr(MONTHS[(tm - 1) as usize]))
        };
        if Self::wide(r) {
            let nw = self.text(
                pm,
                &num,
                64.0,
                300,
                WHITE,
                0xFF,
                x + pad - 2.0 * u,
                y + (h - self.line_h(64.0, 300)) / 2.0 - 6.0 * u,
                0,
            );
            let tx = x + pad + nw + 16.0 * u;
            let tw = w - (tx - x) - pad;
            self.text_fit(
                pm,
                &label.to_uppercase(),
                12.0,
                700,
                acc,
                0xFF,
                tx,
                y + 44.0 * u,
                0,
                tw,
            );
            self.text_fit(pm, &unit, 15.0, 600, WHITE, 0xF0, tx, y + 64.0 * u, 0, tw);
            self.text_fit(pm, &when, 12.5, 500, WHITE, 0xA0, tx, y + 88.0 * u, 0, tw);
            return;
        }
        self.text_fit(
            pm,
            &label.to_uppercase(),
            12.0 * k.sqrt(),
            700,
            acc,
            0xFF,
            x + pad,
            y + pad,
            0,
            w - 2.0 * pad,
        );
        let big = if days == 0 { 34.0 } else { 58.0 } * k;
        self.text_fit(
            pm,
            &num,
            big,
            300,
            WHITE,
            0xFF,
            x + pad - 3.0 * u,
            y + pad + 12.0 * u * k,
            0,
            w - 2.0 * pad,
        );
        let fk = k.sqrt();
        self.text_fit(
            pm,
            &unit,
            13.0 * fk,
            600,
            WHITE,
            0xD8,
            x + pad,
            y + h - pad - 36.0 * u * fk,
            0,
            w - 2.0 * pad,
        );
        self.text_fit(
            pm,
            &when,
            12.0 * fk,
            500,
            WHITE,
            0x90,
            x + pad,
            y + h - pad - 17.0 * u * fk,
            0,
            w - 2.0 * pad,
        );
    }

    /// An image rendered into `(w, h)` with rounded corners: cover-fills square art, fits wide thumbnails cleanly.
    fn art_box(pm: &mut Pixmap, img: &Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let (pw, ph) = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
        if let Some(rounded) = gfx::round_media_art(img, pw, ph, r) {
            pm.draw_pixmap(
                x.round() as i32,
                y.round() as i32,
                rounded.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }

    fn media_button(
        &mut self,
        pm: &mut Pixmap,
        i: usize,
        which: u8,
        cx: f32,
        cy: f32,
        dip: f32,
        playing: bool,
    ) {
        let g = match which {
            0 => '\u{E892}',
            2 => '\u{E893}',
            _ if playing => '\u{E769}',
            _ => '\u{E768}',
        };
        let nudge = if which == 1 && !playing {
            1.0 * self.u()
        } else {
            0.0
        };
        self.glyph(pm, g, dip, WHITE, 0xF5, cx + nudge, cy);
        let hs = 19.0 * self.u();
        self.spots.push(Spot {
            tile: i,
            hit: Hit::Media(which),
            r: (cx - hs, cy - hs, 2.0 * hs, 2.0 * hs),
        });
    }

    fn draw_media(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let pad = 16.0 * u;
        let acc = self.accent(i);
        let Some(m) = &d.media else {
            self.text(
                pm,
                &tr("Now Playing").to_uppercase(),
                12.0,
                700,
                WHITE,
                0xA8,
                x + pad,
                y + pad,
                0,
            );
            self.glyph(
                pm,
                '\u{E8D6}',
                34.0 * self.k(r).sqrt(),
                WHITE,
                0x60,
                x + w / 2.0,
                y + h / 2.0 + 4.0 * u,
            );
            self.text(
                pm,
                tr("Not Playing"),
                13.0,
                600,
                WHITE,
                0x90,
                x + w / 2.0,
                y + h - pad - 18.0 * u,
                1,
            );
            return;
        };
        let _ = acc;
        // Adaptive ambient glass tint matched to extracted artwork colours (neutral when missing).
        if m.has_art_color && self.cfg.glass != "vivid" {
            let rad = 24.0 * u;
            if let (Some(card_p), Some(lg)) = (
                gfx::rrect(x, y, w, h, rad),
                LinearGradient::new(
                    Point::from_xy(x, y),
                    Point::from_xy(x + w, y + h),
                    vec![
                        GradientStop::new(0.0, col(m.accent, 0x42)),
                        GradientStop::new(1.0, col(m.accent2, 0x2C)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ),
            ) {
                pm.fill_path(
                    &card_p,
                    &Paint {
                        anti_alias: true,
                        shader: lg,
                        ..Default::default()
                    },
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        let wide_thumb = m
            .art
            .as_ref()
            .is_some_and(|img| img.width() as f32 / img.height().max(1) as f32 > 1.25);
        let art_or_note = |me: &Self, pm: &mut Pixmap, ax: f32, ay: f32, aw: f32, ah: f32| {
            let rad = ah.min(aw) * 0.14;
            match &m.art {
                Some(img) => Self::art_box(pm, img, ax, ay, aw, ah, rad),
                None => {
                    // Neutral placeholder when artwork/thumbnail is unavailable (never show an app logo).
                    fill_rr(pm, ax, ay, aw, ah, rad, (0x4C, 0x50, 0x5C), 0xD0);
                    me.glyph(
                        pm,
                        '\u{E8D6}',
                        ah / u * 0.42,
                        WHITE,
                        0xE0,
                        ax + aw / 2.0,
                        ay + ah / 2.0,
                    );
                }
            }
            if let Some(p) = gfx::rrect(
                ax + 0.5 * u,
                ay + 0.5 * u,
                aw - u,
                ah - u,
                (rad - 0.5 * u).max(0.0),
            ) {
                let c = if m.has_art_color { m.accent } else { WHITE };
                let a = if m.has_art_color { 0x58 } else { 0x2E };
                let mut sp = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                sp.set_color(col(c, a));
                pm.stroke_path(
                    &p,
                    &sp,
                    &Stroke {
                        width: u.max(0.8),
                        ..Default::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        };
        let glass_btn = |pm: &mut Pixmap, cx: f32, cy: f32, br: f32, primary: bool| {
            if primary {
                let base = if m.has_art_color { m.accent } else { WHITE };
                let a = if m.has_art_color { 0xD4 } else { 0x3A };
                dot(pm, cx, cy, br, base, a);
                if let Some(p) = gfx::rrect(
                    cx - br + 0.5 * u,
                    cy - br + 0.5 * u,
                    2.0 * br - u,
                    2.0 * br - u,
                    br - 0.5 * u,
                ) {
                    let mut sp = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    sp.set_color(col(WHITE, 0x52));
                    pm.stroke_path(
                        &p,
                        &sp,
                        &Stroke {
                            width: u.max(0.8),
                            ..Default::default()
                        },
                        Transform::identity(),
                        None,
                    );
                }
            } else {
                dot(pm, cx, cy, br, WHITE, 0x22);
                if let Some(p) = gfx::rrect(
                    cx - br + 0.5 * u,
                    cy - br + 0.5 * u,
                    2.0 * br - u,
                    2.0 * br - u,
                    br - 0.5 * u,
                ) {
                    let mut sp = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    sp.set_color(col(WHITE, 0x34));
                    pm.stroke_path(
                        &p,
                        &sp,
                        &Stroke {
                            width: (0.8 * u).max(0.6),
                            ..Default::default()
                        },
                        Transform::identity(),
                        None,
                    );
                }
            }
        };
        if Self::wide(r) {
            let ah = h - 2.0 * pad;
            let aw = if wide_thumb {
                (ah * 1.38).min((w - 2.0 * pad - 14.0 * u - 128.0 * u).max(ah))
            } else {
                ah
            };
            art_or_note(self, pm, x + pad, y + pad, aw, ah);
            let tx = x + pad + aw + 14.0 * u;
            let tw = x + w - pad - tx;
            self.text_fit(
                pm,
                &m.title,
                14.5,
                700,
                WHITE,
                0xFF,
                tx,
                y + pad + 6.0 * u,
                0,
                tw,
            );
            self.text_fit(
                pm,
                &m.artist,
                12.5,
                500,
                WHITE,
                0xB8,
                tx,
                y + pad + 28.0 * u,
                0,
                tw,
            );
            let cy = y + h - pad - 20.0 * u;
            let (x0, x1, x2) = (tx + 17.0 * u, tx + 62.0 * u, tx + 107.0 * u);
            glass_btn(pm, x0, cy, 16.0 * u, false);
            glass_btn(pm, x1, cy, 20.0 * u, true);
            glass_btn(pm, x2, cy, 16.0 * u, false);
            self.media_button(pm, i, 0, x0, cy, 14.5, m.playing);
            self.media_button(pm, i, 1, x1, cy, 17.5, m.playing);
            self.media_button(pm, i, 2, x2, cy, 14.5, m.playing);
            return;
        }
        if self.k(r) > 1.5 {
            let max_s = (w - 2.0 * pad).min(h - 2.0 * pad - 96.0 * u);
            let (aw, ah) = if wide_thumb {
                let aw = (w - 2.0 * pad).min(max_s * 1.48);
                (aw, (aw / 1.48).min(max_s))
            } else {
                (max_s, max_s)
            };
            let ay = y + pad + (max_s - ah) / 2.0;
            art_or_note(self, pm, x + (w - aw) / 2.0, ay, aw, ah);
            let ty = y + pad + max_s + 12.0 * u;
            self.text_fit(
                pm,
                &m.title,
                16.0,
                700,
                WHITE,
                0xFF,
                x + w / 2.0,
                ty,
                1,
                w - 2.0 * pad,
            );
            self.text_fit(
                pm,
                &m.artist,
                13.0,
                500,
                WHITE,
                0xB8,
                x + w / 2.0,
                ty + 22.0 * u,
                1,
                w - 2.0 * pad,
            );
            let cy = y + h - pad - 20.0 * u;
            let (x0, x1, x2) = (x + w / 2.0 - 54.0 * u, x + w / 2.0, x + w / 2.0 + 54.0 * u);
            glass_btn(pm, x0, cy, 17.0 * u, false);
            glass_btn(pm, x1, cy, 21.5 * u, true);
            glass_btn(pm, x2, cy, 17.0 * u, false);
            self.media_button(pm, i, 0, x0, cy, 15.0, m.playing);
            self.media_button(pm, i, 1, x1, cy, 19.0, m.playing);
            self.media_button(pm, i, 2, x2, cy, 15.0, m.playing);
            return;
        }
        let side = 58.0 * u;
        art_or_note(self, pm, x + pad, y + pad, side, side);
        let (bx, by) = (x + w - pad - 18.0 * u, y + pad + 18.0 * u);
        glass_btn(pm, bx, by, 18.0 * u, true);
        self.media_button(pm, i, 1, bx, by, 14.5, m.playing);
        self.text_fit(
            pm,
            &m.title,
            13.0,
            700,
            WHITE,
            0xFF,
            x + pad,
            y + h - pad - 38.0 * u,
            0,
            w - 2.0 * pad,
        );
        self.text_fit(
            pm,
            &m.artist,
            12.0,
            500,
            WHITE,
            0xB0,
            x + pad,
            y + h - pad - 19.0 * u,
            0,
            w - 2.0 * pad,
        );
    }

    fn draw_ai(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let pad = 16.0 * u;
        let acc = self.accent(i);
        self.text(
            pm,
            &tr("AI Usage").to_uppercase(),
            12.0,
            700,
            acc,
            0xFF,
            x + pad,
            y + pad,
            0,
        );
        let Some(s) = &d.ai else {
            let msg = tr("Turn on AI usage in the menu bar settings");
            for (n, l) in self
                .wrap(msg, 13.0, 500, w - 2.0 * pad, 4)
                .iter()
                .enumerate()
            {
                self.text(
                    pm,
                    l,
                    13.0,
                    500,
                    WHITE,
                    0xC0,
                    x + pad,
                    y + pad + (26.0 + 18.0 * n as f32) * u,
                    0,
                );
            }
            return;
        };
        // every known limit, the fullest first
        let mut limits: Vec<(String, f64)> = s
            .providers()
            .flat_map(|p| {
                p.limits
                    .iter()
                    .map(move |l| (format!("{} {}", p.name, tr(&l.label)), l.used))
            })
            .collect();
        limits.sort_by(|a, b| b.1.total_cmp(&a.1));
        let level = |v: f64| {
            if v >= 90.0 {
                RED
            } else if v >= 70.0 {
                YELLOW
            } else {
                acc
            }
        };
        let today: u64 = s.providers().map(|p| p.today).sum();
        let ring_at = |me: &mut Self, pm: &mut Pixmap, c: (f32, f32), rr: f32| match limits.first()
        {
            Some((_, v)) => {
                Self::gauge(pm, c, rr, 9.0 * u, (*v / 100.0) as f32, level(*v));
                let fh = me.line_h(22.0, 600);
                me.text(
                    pm,
                    &format!("{v:.0}%"),
                    22.0,
                    600,
                    WHITE,
                    0xFF,
                    c.0,
                    c.1 - fh / 2.0,
                    1,
                );
            }
            None => {
                Self::gauge(pm, c, rr, 9.0 * u, 0.0, acc);
                let fh = me.line_h(18.0, 600);
                me.text(
                    pm,
                    &crate::ai_usage::compact(today as f64),
                    18.0,
                    600,
                    WHITE,
                    0xFF,
                    c.0,
                    c.1 - fh / 2.0,
                    1,
                );
            }
        };
        if Self::wide(r) || self.k(r) > 1.5 {
            let wide = Self::wide(r);
            let rr = 40.0 * u;
            let c = if wide {
                (x + pad + rr + 4.0 * u, y + h / 2.0 + 8.0 * u)
            } else {
                (x + w / 2.0, y + pad + 30.0 * u + rr)
            };
            ring_at(self, pm, c, rr);
            let (lx, mut ly, lw) = if wide {
                (
                    c.0 + rr + 22.0 * u,
                    y + pad + 26.0 * u,
                    x + w - pad - (c.0 + rr + 22.0 * u),
                )
            } else {
                (x + pad, c.1 + rr + 24.0 * u, w - 2.0 * pad)
            };
            let max = ((y + h - pad - ly) / (30.0 * u)).floor().max(0.0) as usize;
            if limits.is_empty() {
                self.text_fit(
                    pm,
                    &crate::i18n::fmt!(
                        "{0} {1}",
                        "{1}：{0}",
                        crate::ai_usage::compact(today as f64),
                        tr("tokens today")
                    ),
                    13.0,
                    600,
                    WHITE,
                    0xD0,
                    lx,
                    ly,
                    0,
                    lw,
                );
            }
            for (name, v) in limits.iter().take(max) {
                self.text_fit(pm, name, 11.5, 600, WHITE, 0xC0, lx, ly, 0, lw - 40.0 * u);
                self.text(
                    pm,
                    &format!("{v:.0}%"),
                    11.5,
                    600,
                    WHITE,
                    0xF0,
                    lx + lw,
                    ly,
                    2,
                );
                let bh = 5.0 * u;
                fill_rr(pm, lx, ly + 18.0 * u, lw, bh, bh / 2.0, WHITE, 0x2C);
                fill_rr(
                    pm,
                    lx,
                    ly + 18.0 * u,
                    (lw * (*v / 100.0).clamp(0.0, 1.0) as f32).max(bh),
                    bh,
                    bh / 2.0,
                    level(*v),
                    0xFF,
                );
                ly += 30.0 * u;
            }
            return;
        }
        let c = (x + w / 2.0, y + h / 2.0 + 2.0 * u);
        ring_at(self, pm, c, 38.0 * u);
        let label = match limits.first() {
            Some((n, _)) => n.clone(),
            None => tr("tokens today").to_string(),
        };
        self.text_fit(
            pm,
            &label,
            12.0,
            600,
            WHITE,
            0xB0,
            x + w / 2.0,
            y + h - pad - 15.0 * u,
            1,
            w - 2.0 * pad,
        );
    }

    fn draw_notes(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let pad = 16.0 * u;
        self.text(
            pm,
            tr("Notes"),
            13.0,
            700,
            self.accent(i),
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        let body = d.notes.trim();
        let lh = 18.5 * u;
        let top = y + pad + 24.0 * u;
        if body.is_empty() {
            self.text(
                pm,
                tr("Click to write a note"),
                13.0,
                500,
                WHITE,
                0x80,
                x + pad,
                top,
                0,
            );
            return;
        }
        let max = ((y + h - pad - top) / lh).floor().max(1.0) as usize;
        for (n, l) in self
            .wrap(body, 13.0, 500, w - 2.0 * pad, max)
            .iter()
            .enumerate()
        {
            self.text(
                pm,
                l,
                13.0,
                500,
                WHITE,
                0xE6,
                x + pad,
                top + n as f32 * lh,
                0,
            );
        }
    }

    fn draw_tasks(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let pad = 16.0 * u;
        let acc = self.accent(i);
        self.text(
            pm,
            tr("Tasks"),
            13.0,
            700,
            acc,
            0xFF,
            x + pad,
            y + pad - 2.0 * u,
            0,
        );
        let done = d.tasks.iter().filter(|t| t.0).count();
        if !d.tasks.is_empty() {
            self.text(
                pm,
                &format!("{done}/{}", d.tasks.len()),
                12.0,
                600,
                WHITE,
                0x90,
                x + w - pad,
                y + pad - 1.0 * u,
                2,
            );
        }
        let rh = 25.0 * u;
        let top = y + pad + 24.0 * u;
        if d.tasks.is_empty() {
            for (n, l) in self
                .wrap(tr("Click to add tasks"), 13.0, 500, w - 2.0 * pad, 3)
                .iter()
                .enumerate()
            {
                self.text(
                    pm,
                    l,
                    13.0,
                    500,
                    WHITE,
                    0x80,
                    x + pad,
                    top + n as f32 * 18.0 * u,
                    0,
                );
            }
            return;
        }
        let fit = ((y + h - pad * 0.6 - top) / rh).floor().max(1.0) as usize;
        let show = if d.tasks.len() > fit {
            fit - 1
        } else {
            d.tasks.len()
        };
        let fh = self.line_h(13.0, 500);
        for (n, (ok, text)) in d.tasks.iter().take(show).enumerate() {
            let ry = top + n as f32 * rh;
            let (cx, cy) = (x + pad + 8.0 * u, ry + rh / 2.0 - 2.0 * u);
            if *ok {
                dot(pm, cx, cy, 8.0 * u, acc, 0xFF);
                line(
                    pm,
                    cx - 3.6 * u,
                    cy + 0.2 * u,
                    cx - 1.0 * u,
                    cy + 2.8 * u,
                    1.8 * u,
                    WHITE,
                    0xFF,
                );
                line(
                    pm,
                    cx - 1.0 * u,
                    cy + 2.8 * u,
                    cx + 3.8 * u,
                    cy - 2.6 * u,
                    1.8 * u,
                    WHITE,
                    0xFF,
                );
            } else {
                ring(pm, cx, cy, 7.4 * u, 1.5 * u, WHITE, 0x90);
            }
            let tx = x + pad + 24.0 * u;
            let tw = self.text_fit(
                pm,
                text,
                13.0,
                500,
                WHITE,
                if *ok { 0x78 } else { 0xEE },
                tx,
                cy - fh / 2.0,
                0,
                x + w - pad - tx,
            );
            if *ok {
                line(
                    pm,
                    tx,
                    cy + 0.5 * u,
                    tx + tw,
                    cy + 0.5 * u,
                    1.0 * u,
                    WHITE,
                    0x78,
                );
            }
            self.spots.push(Spot {
                tile: i,
                hit: Hit::Task(n),
                r: (x + pad * 0.5, ry, w - pad, rh),
            });
        }
        if show < d.tasks.len() {
            let ry = top + show as f32 * rh;
            self.text(
                pm,
                &if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
                    format!("还有 {} 项", d.tasks.len() - show)
                } else {
                    format!("+{} {}", d.tasks.len() - show, tr("more"))
                },
                12.0,
                600,
                WHITE,
                0x90,
                x + pad + 24.0 * u,
                ry + rh / 2.0 - 2.0 * u - fh / 2.0,
                0,
            );
        }
    }

    /// A small weather picture centred at (cx, cy), about sz px across.
    // ------------------------------------------------------------------ the design kit
    // Shared by the remade widgets: a scene card (its own colour instead of glass, for widgets that are a
    // picture of something, like the sky), gloss, soft light, and art with volume rather than flat shapes.

    /// A vertical-ish gradient paint from c0 (top-left) to c1 (bottom-right) over a rect.
    fn grad(r: (f32, f32, f32, f32), c0: Rgb, c1: Rgb) -> Option<Paint<'static>> {
        let mut p = Paint {
            anti_alias: true,
            ..Default::default()
        };
        p.shader = LinearGradient::new(
            Point::from_xy(r.0, r.1),
            Point::from_xy(r.0 + r.2 * 0.35, r.1 + r.3),
            vec![
                GradientStop::new(0.0, col(c0, 0xFF)),
                GradientStop::new(1.0, col(c1, 0xFF)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )?;
        Some(p)
    }

    /// Soft round light: \`c\` at \`a\` in the centre, gone at radius \`rad\`.
    fn glow(pm: &mut Pixmap, clip: &tiny_skia::Path, cx: f32, cy: f32, rad: f32, c: Rgb, a: u8) {
        let mut p = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(sh) = RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            rad,
            vec![
                GradientStop::new(0.0, col(c, a)),
                GradientStop::new(0.45, col(c, a / 3)),
                GradientStop::new(1.0, col(c, 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            p.shader = sh;
            pm.fill_path(clip, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    /// A scene card over the tile's glass: gradient body, light from the top, a fine top-lit rim.
    fn scene_card(
        &self,
        pm: &mut Pixmap,
        r: (f32, f32, f32, f32),
        c0: Rgb,
        c1: Rgb,
    ) -> Option<tiny_skia::Path> {
        let u = self.u();
        let body = gfx::rrect(r.0, r.1, r.2, r.3, RADIUS * u)?;
        pm.fill_path(
            &body,
            &Self::grad(r, c0, c1)?,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let mut gloss = Paint {
            anti_alias: true,
            ..Default::default()
        };
        gloss.shader = LinearGradient::new(
            Point::from_xy(0.0, r.1),
            Point::from_xy(0.0, r.1 + r.3),
            vec![
                GradientStop::new(0.0, col(WHITE, 0x2A)),
                GradientStop::new(0.38, col(WHITE, 0x00)),
                GradientStop::new(0.8, col((0, 0, 0), 0x00)),
                GradientStop::new(1.0, col((0, 0, 0), 0x22)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )?;
        pm.fill_path(
            &body,
            &gloss,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let mut rim = Paint {
            anti_alias: true,
            ..Default::default()
        };
        rim.shader = LinearGradient::new(
            Point::from_xy(0.0, r.1),
            Point::from_xy(0.0, r.1 + r.3),
            vec![
                GradientStop::new(0.0, col(WHITE, 0x70)),
                GradientStop::new(0.35, col(WHITE, 0x14)),
                GradientStop::new(1.0, col(WHITE, 0x26)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )?;
        pm.stroke_path(
            &body,
            &rim,
            &Stroke {
                width: (u * 0.9).max(1.0),
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        Some(body)
    }

    /// `c` lighter (k > 0, towards white) or darker (k < 0, towards black).
    fn shade(c: Rgb, k: f32) -> Rgb {
        let f = |v: u8| {
            if k >= 0.0 {
                v as f32 + (255.0 - v as f32) * k
            } else {
                v as f32 * (1.0 + k)
            }
        };
        (
            f(c.0).round() as u8,
            f(c.1).round() as u8,
            f(c.2).round() as u8,
        )
    }

    fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
        let l = |x: u8, y: u8| {
            (x as f32 * (1.0 - t) + y as f32 * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        (l(a.0, b.0), l(a.1, b.1), l(a.2, b.2))
    }

    /// The sky for a weather code: (top-left, bottom-right, light colour).
    fn sky(pic: u8, day: bool) -> (Rgb, Rgb, Rgb) {
        match (pic, day) {
            (0, true) => ((0x5C, 0xB4, 0xFF), (0x1F, 0x67, 0xE0), (0xFF, 0xE2, 0x8A)),
            (1, true) => ((0x6A, 0xAE, 0xF2), (0x2C, 0x6A, 0xCB), (0xFF, 0xE2, 0x8A)),
            (2, true) | (3, true) => ((0x92, 0xA6, 0xBE), (0x4E, 0x62, 0x7E), (0xE8, 0xEE, 0xF6)),
            (4, true) => ((0x6A, 0x82, 0xA2), (0x2C, 0x3D, 0x5A), (0xA8, 0xC8, 0xF0)),
            (5, true) => ((0xA9, 0xC6, 0xE6), (0x5E, 0x80, 0xB0), (0xFF, 0xFF, 0xFF)),
            (6, _) => ((0x52, 0x4A, 0x74), (0x1E, 0x1A, 0x36), (0xB8, 0x9C, 0xFF)),
            (0, false) | (1, false) => ((0x2A, 0x3A, 0x78), (0x0A, 0x10, 0x30), (0x9C, 0xB4, 0xFF)),
            _ => ((0x3A, 0x45, 0x5E), (0x12, 0x18, 0x28), (0x8C, 0xA0, 0xC8)),
        }
    }

    /// Weather art with volume: a glowing sun or moon, clouds lit from above with a soft shadow, rounded drops.
    fn weather_art(pm: &mut Pixmap, pic: u8, day: bool, cx: f32, cy: f32, sz: f32) {
        let sun = |pm: &mut Pixmap, cx: f32, cy: f32, r: f32| {
            if let Some(halo) = PathBuilder::from_circle(cx, cy, r * 2.4) {
                Self::glow(pm, &halo, cx, cy, r * 2.4, (0xFF, 0xC8, 0x3A), 0x70);
            }
            if let Some(disc) = PathBuilder::from_circle(cx, cy, r) {
                let mut p = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                if let Some(sh) = RadialGradient::new(
                    Point::from_xy(cx - r * 0.35, cy - r * 0.4),
                    Point::from_xy(cx, cy),
                    r * 1.1,
                    vec![
                        GradientStop::new(0.0, col((0xFF, 0xF4, 0xB0), 0xFF)),
                        GradientStop::new(0.6, col((0xFF, 0xC6, 0x2E), 0xFF)),
                        GradientStop::new(1.0, col((0xFF, 0x9A, 0x12), 0xFF)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    p.shader = sh;
                }
                pm.fill_path(&disc, &p, FillRule::Winding, Transform::identity(), None);
            }
        };
        let moon = |pm: &mut Pixmap, cx: f32, cy: f32, r: f32| {
            if let Some(halo) = PathBuilder::from_circle(cx, cy, r * 2.2) {
                Self::glow(pm, &halo, cx, cy, r * 2.2, (0xC8, 0xD4, 0xFF), 0x50);
            }
            let n = (r * 2.0 + 4.0).ceil() as u32;
            let Some(mut m) = Pixmap::new(n, n) else {
                return;
            };
            let c = n as f32 / 2.0;
            if let Some(disc) = PathBuilder::from_circle(c, c, r) {
                let mut p = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                if let Some(sh) = LinearGradient::new(
                    Point::from_xy(c - r, c - r),
                    Point::from_xy(c + r, c + r),
                    vec![
                        GradientStop::new(0.0, col((0xFF, 0xFC, 0xF0), 0xFF)),
                        GradientStop::new(1.0, col((0xD8, 0xDC, 0xF0), 0xFF)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    p.shader = sh;
                }
                m.fill_path(&disc, &p, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(p) = PathBuilder::from_circle(c + r * 0.55, c - r * 0.4, r * 0.85) {
                let mut cut = Paint {
                    blend_mode: BlendMode::Clear,
                    anti_alias: true,
                    ..Default::default()
                };
                cut.set_color(Color::BLACK);
                m.fill_path(&p, &cut, FillRule::Winding, Transform::identity(), None);
            }
            pm.draw_pixmap(
                (cx - c).round() as i32,
                (cy - c).round() as i32,
                m.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        };
        // a cloud is three puffs and a base, drawn as one shape so the light runs over it as a whole
        let cloud = |pm: &mut Pixmap, cx: f32, cy: f32, w: f32, dark: bool| {
            let mut pb = PathBuilder::new();
            pb.push_circle(cx - w * 0.2, cy + w * 0.02, w * 0.2);
            pb.push_circle(cx + w * 0.04, cy - w * 0.1, w * 0.27);
            pb.push_circle(cx + w * 0.27, cy + w * 0.05, w * 0.17);
            if let Some(rr) =
                tiny_skia::Rect::from_xywh(cx - w * 0.4, cy + w * 0.02, w * 0.84, w * 0.2)
            {
                pb.push_rect(rr);
            }
            let Some(shape) = pb.finish() else { return };
            if let Some((sh, ox, oy)) = gfx::shadow(&shape, w * 0.06, (0, 0, 0, 0x40)) {
                pm.draw_pixmap(
                    ox as i32,
                    (oy + w * 0.05) as i32,
                    sh.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            let (top, bottom) = if dark {
                ((0xC6, 0xCC, 0xD8), (0x84, 0x8C, 0xA0))
            } else {
                ((0xFF, 0xFF, 0xFF), (0xC8, 0xD4, 0xE6))
            };
            let mut p = Paint {
                anti_alias: true,
                ..Default::default()
            };
            if let Some(sh) = LinearGradient::new(
                Point::from_xy(0.0, cy - w * 0.37),
                Point::from_xy(0.0, cy + w * 0.22),
                vec![
                    GradientStop::new(0.0, col(top, 0xFF)),
                    GradientStop::new(1.0, col(bottom, 0xFF)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                p.shader = sh;
            }
            pm.fill_path(&shape, &p, FillRule::Winding, Transform::identity(), None);
        };
        let drop = |pm: &mut Pixmap, x: f32, y: f32, len: f32, wdt: f32| {
            line(
                pm,
                x + len * 0.25,
                y,
                x - len * 0.25,
                y + len,
                wdt,
                (0x6C, 0xC4, 0xFF),
                0xFF,
            );
        };
        let r = sz * 0.24;
        match pic {
            0 if day => sun(pm, cx, cy, r),
            0 => moon(pm, cx, cy, r * 1.2),
            1 => {
                if day {
                    sun(pm, cx - sz * 0.13, cy - sz * 0.13, r * 0.85);
                } else {
                    moon(pm, cx - sz * 0.13, cy - sz * 0.13, r);
                }
                cloud(pm, cx + sz * 0.06, cy + sz * 0.1, sz * 0.8, false);
            }
            3 => {
                cloud(pm, cx, cy - sz * 0.1, sz * 0.8, false);
                for k in 0..2 {
                    let ly = cy + sz * (0.2 + 0.13 * k as f32);
                    line(
                        pm,
                        cx - sz * 0.32,
                        ly,
                        cx + sz * 0.32,
                        ly,
                        sz * 0.055,
                        WHITE,
                        0xB0,
                    );
                }
            }
            4 | 5 | 6 => {
                if pic == 4 || pic == 5 {
                    for k in 0..3 {
                        let dx = cx + sz * (-0.2 + 0.2 * k as f32);
                        let dy = cy + sz * 0.2;
                        if pic == 4 {
                            drop(pm, dx, dy, sz * 0.14, sz * 0.055);
                        } else {
                            dot(pm, dx, dy + sz * 0.07, sz * 0.045, WHITE, 0xFF);
                        }
                    }
                }
                cloud(pm, cx, cy - sz * 0.12, sz * 0.84, pic == 6);
                if pic == 6 {
                    let mut pb = PathBuilder::new();
                    let (bx, by) = (cx + sz * 0.02, cy + sz * 0.06);
                    pb.move_to(bx + sz * 0.06, by);
                    pb.line_to(bx - sz * 0.1, by + sz * 0.2);
                    pb.line_to(bx, by + sz * 0.2);
                    pb.line_to(bx - sz * 0.06, by + sz * 0.38);
                    pb.line_to(bx + sz * 0.12, by + sz * 0.14);
                    pb.line_to(bx + sz * 0.02, by + sz * 0.14);
                    pb.close();
                    if let Some(p) = pb.finish() {
                        pm.fill_path(
                            &p,
                            &paint(YELLOW, 0xFF),
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
            _ => cloud(pm, cx, cy, sz * 0.92, false),
        }
    }

    fn draw_weather(&mut self, pm: &mut Pixmap, i: usize, r: (f32, f32, f32, f32), d: &Data) {
        let (x, y, w, h) = r;
        let u = self.u();
        let k = self.k(r);
        let pad = 16.0 * u * k.sqrt();
        let city = self.cfg.tiles[i].text.trim().to_string();
        let say = |me: &Self, pm: &mut Pixmap, head: &str, msg: &str| {
            me.text_fit(
                pm,
                head,
                13.0,
                700,
                WHITE,
                0xF0,
                x + pad,
                y + pad - 2.0 * u,
                0,
                w - 2.0 * pad,
            );
            for (n, l) in me.wrap(msg, 13.0, 500, w - 2.0 * pad, 4).iter().enumerate() {
                me.text(
                    pm,
                    l,
                    13.0,
                    500,
                    WHITE,
                    0xB0,
                    x + pad,
                    y + pad + (24.0 + 18.0 * n as f32) * u,
                    0,
                );
            }
        };
        if city.is_empty() {
            return say(self, pm, tr("Weather"), tr("Set a city in Edit Widgets"));
        }
        let wx = match &d.weather[i] {
            None => return say(self, pm, &city, tr("Loading…")),
            Some(Err(e)) => {
                return say(
                    self,
                    pm,
                    &city,
                    &format!("{} ({})", tr("Can't get the weather"), tr(e)),
                )
            }
            Some(Ok(wx)) => wx.clone(),
        };
        let (cond, pic) = widget_data::describe(wx.code);
        let condition = if cond == "Clear" && crate::i18n::lang() == crate::i18n::Lang::ZhCn {
            "晴"
        } else {
            tr(cond)
        };
        let (c0, c1, light) = Self::sky(pic, wx.day);
        let body = if self.cfg.glass == "vivid" {
            self.scene_card(pm, r, c0, c1)
        } else {
            gfx::rrect(x, y, w, h, RADIUS * u)
        };
        let Some(body) = body else { return };
        let deg = |v: f64| {
            if v.is_nan() {
                "–".to_string()
            } else {
                format!("{:.0}°", v)
            }
        };
        let hl = crate::i18n::fmt!("H:{}  L:{}", "高 {}  低 {}", deg(wx.hi), deg(wx.lo));
        // what comes next, so a drizzle icon at 32° explains itself: "Rain likely at 17:00"
        let next = match wx.rain_at {
            Some((hr, _)) if crate::i18n::lang() == crate::i18n::Lang::ZhCn => {
                format!("预计 {hr:02}:00 有雨")
            }
            Some((hr, _)) => format!("{} {hr:02}:00", tr("Rain likely at")),
            None if pic == 4 => tr("Clearing up soon").to_string(),
            None => hl.clone(),
        };
        if Self::wide(r) {
            // like a weather status card: the words on the left, the temperature and the sky on the right
            let ax = x + w - pad - h * 0.3;
            Self::glow(pm, &body, ax, y + h * 0.4, h * 0.95, light, 0x50);
            Self::weather_art(pm, pic, wx.day, ax, y + h * 0.42, h * 0.62);
            let lw = w * 0.5 - pad;
            self.text_fit(
                pm,
                condition,
                18.0,
                700,
                WHITE,
                0xFF,
                x + pad,
                y + pad,
                0,
                lw,
            );
            self.text_fit(
                pm,
                &wx.place,
                14.0,
                500,
                WHITE,
                0xD8,
                x + pad,
                y + pad + 25.0 * u,
                0,
                lw,
            );
            self.text(
                pm,
                &deg(wx.temp),
                52.0,
                250,
                WHITE,
                0xFF,
                x + w * 0.57,
                y + h * 0.5 - 38.0 * u,
                2,
            );
            self.text_fit(
                pm,
                &next,
                12.0,
                600,
                WHITE,
                0xD0,
                x + pad,
                y + h - pad - 30.0 * u,
                0,
                w - 2.0 * pad,
            );
            let hl_txt = if wx.rain_at.is_some() || pic == 4 {
                hl.clone()
            } else {
                String::new()
            };
            if !hl_txt.is_empty() {
                self.text(
                    pm,
                    &hl_txt,
                    12.0,
                    600,
                    WHITE,
                    0xA8,
                    x + pad,
                    y + h - pad - 13.0 * u,
                    0,
                );
            }
            return;
        }
        let fk = k.sqrt();
        let art = 54.0 * u * k;
        let (ax, ay) = (x + w - pad - art * 0.42, y + pad + art * 0.42);
        Self::glow(pm, &body, ax, ay, art * 1.5, light, 0x48);
        Self::weather_art(pm, pic, wx.day, ax, ay, art);
        self.text_fit(
            pm,
            &wx.place,
            13.0 * fk,
            700,
            WHITE,
            0xF4,
            x + pad,
            y + pad - 2.0 * u,
            0,
            w - 2.0 * pad - art * 0.9,
        );
        self.text(
            pm,
            &deg(wx.temp),
            44.0 * k,
            250,
            WHITE,
            0xFF,
            x + pad - 2.0 * u,
            y + pad + 15.0 * u * k,
            0,
        );
        self.text_fit(
            pm,
            condition,
            12.5 * fk,
            700,
            WHITE,
            0xF0,
            x + pad,
            y + h - pad - 35.0 * u * fk,
            0,
            w - 2.0 * pad,
        );
        self.text_fit(
            pm,
            &next,
            11.5 * fk,
            600,
            WHITE,
            0xB8,
            x + pad,
            y + h - pad - 17.0 * u * fk,
            0,
            w - 2.0 * pad,
        );
    }

    // ------------------------------------------------------------------ input

    /// A click (not a drag) at a tile window's client point.
    fn click(&mut self, i: usize, px: f32, py: f32) {
        if let Some(tw) = self.tiles.get(i) {
            if let Some((ti, hit)) = tw.spot_at(px, py) {
                match hit {
                    Hit::Task(n) => {
                        widget_data::toggle_task(n);
                        self.render();
                    }
                    Hit::Media(b) => widget_data::media_cmd(b),
                    Hit::Stopwatch(false) => {
                        match self.sw_started.take() {
                            Some(st) => self.sw_elapsed_ms += st.elapsed().as_millis() as u64,
                            None => self.sw_started = Some(std::time::Instant::now()),
                        }
                        self.render();
                    }
                    Hit::Stopwatch(true) => {
                        self.sw_elapsed_ms = 0;
                        self.sw_started = None;
                        self.render();
                    }
                    Hit::Focus(false) => {
                        match self.fc_started.take() {
                            Some(st) => self.fc_elapsed_ms += st.elapsed().as_millis() as u64,
                            None => {
                                let d = self
                                    .cfg
                                    .tiles
                                    .get(ti)
                                    .map(|t| t.date.as_str())
                                    .unwrap_or("");
                                let total_ms = parse_focus_secs(d) * 1000;
                                if self.fc_elapsed_ms >= total_ms {
                                    self.fc_elapsed_ms = 0;
                                }
                                self.fc_started = Some(std::time::Instant::now());
                            }
                        }
                        self.render();
                    }
                    Hit::Focus(true) => {
                        self.fc_elapsed_ms = 0;
                        self.fc_started = None;
                        self.render();
                    }
                    Hit::Water(delta) => {
                        let t = unsafe { GetLocalTime() };
                        widget_data::water_add(
                            (t.wYear as i32, t.wMonth as i32, t.wDay as i32),
                            delta,
                        );
                        self.render();
                    }
                }
                return;
            }
            if !tw.hit_body(px, py) {
                return;
            }
        }
        let Some(tile) = self.cfg.tiles.get(i) else {
            return;
        };
        match tile.kind.as_str() {
            "clock" | "digital_clock" | "world_clock" => crate::shell::launch("ms-clock:"),
            "date" | "month" => crate::shell::launch("outlookcal:"),
            "battery" => crate::shell::launch("ms-settings:batterysaver"),
            "system" | "uptime" => crate::shell::launch("taskmgr.exe"),
            "storage" => crate::shell::launch("explorer.exe"),
            "notes" => widget_data::edit_file(&widget_data::notes_path(), ""),
            "tasks" => {
                widget_data::edit_file(&widget_data::tasks_path(), widget_data::tasks_header())
            }
            "weather" if !tile.text.trim().is_empty() => crate::shell::launch("bingweather:"),
            _ => {}
        }
    }

    /// Move one tile to follow the cursor once it has moved past a 4 px click slop.
    fn drag_to_cursor(&mut self, i: usize) {
        let Some(tw) = self.tiles.get_mut(i) else {
            return;
        };
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        let (dx, dy) = (p.x - tw.drag_start.0, p.y - tw.drag_start.1);
        if !tw.drag_moved && dx.abs() <= 4 && dy.abs() <= 4 {
            return;
        }
        tw.drag_moved = true;
        tw.pos = (tw.initial_pos.0 + dx, tw.initial_pos.1 + dy);
        unsafe {
            let after = if RAISED.with(|r| r.get()) {
                HWND_TOPMOST
            } else {
                HWND_BOTTOM
            };
            let _ = SetWindowPos(
                tw.hwnd,
                after,
                tw.pos.0,
                tw.pos.1,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        if let Some(sf) = tw.surface.as_mut() {
            sf.present(tw.hwnd, tw.pos.0, tw.pos.1);
        }
    }

    /// End a press on tile `i`: None if none was in progress, else whether it was a drag.
    fn end_drag(&mut self, i: usize) -> Option<bool> {
        if !self.tiles.get(i)?.dragging {
            return None;
        }
        self.tiles[i].dragging = false;
        self.drag_to_cursor(i); // the drop point is where the button came up, not the last move
        unsafe {
            let _ = ReleaseCapture();
        }
        let moved = std::mem::take(&mut self.tiles[i].drag_moved);
        if moved {
            self.save_tile_drop(i);
        }
        Some(moved)
    }

    fn save_tile_drop(&mut self, i: usize) {
        let Some(tw) = self.tiles.get(i) else { return };
        let wa = work_area();
        let m_i = (MARGIN * self.u()).round() as i32;
        let min_x = wa.left - m_i;
        let max_x = (wa.right - tw.size.0 as i32 + m_i).max(min_x);
        let min_y = wa.top - m_i;
        let max_y = (wa.bottom - tw.size.1 as i32 + m_i).max(min_y);
        let clamped = (tw.pos.0.clamp(min_x, max_x), tw.pos.1.clamp(min_y, max_y));
        self.cfg.tiles[i].pos = Some(clamped);
        let tw = &mut self.tiles[i];
        tw.pos = clamped;
        tw.glass = None;
        tw.shown.clear();
        if !tw.hwnd.0.is_null() {
            unsafe {
                let after = if RAISED.with(|r| r.get()) {
                    HWND_TOPMOST
                } else {
                    HWND_BOTTOM
                };
                let _ = SetWindowPos(
                    tw.hwnd,
                    after,
                    clamped.0,
                    clamped.1,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        self.save();
        self.render();
    }

    /// Write the layout, keeping what Edit Widgets may have changed meanwhile apart from what we own here.
    fn save(&self) {
        self.cfg.save();
    }

    fn build_context_menu(&self, i: usize) -> (Vec<Entry>, Vec<Option<Act>>) {
        let mut entries = Vec::new();
        let mut acts = Vec::new();
        let mut add = |e: Entry, a: Option<Act>| {
            entries.push(e);
            acts.push(a);
        };
        let n = self.cfg.tiles.len();
        if let Some(tile) = self.cfg.tiles.get(i) {
            add(
                Entry::item(crate::widget_cfg::kind_name(&tile.kind)).enabled(false),
                None,
            );
            for sz in Size::ALL {
                add(
                    Entry::item(sz.name()).checked(tile.size == sz),
                    Some(Act::Size(i, sz)),
                );
            }
            add(Entry::Sep, None);
            add(
                Entry::item("Move Earlier").enabled(i > 0),
                (i > 0).then_some(Act::Move(i, -1)),
            );
            add(
                Entry::item("Move Later").enabled(i + 1 < n),
                (i + 1 < n).then_some(Act::Move(i, 1)),
            );
            add(
                Entry::item("Reset Tile Position").enabled(tile.pos.is_some()),
                tile.pos.is_some().then_some(Act::ResetTilePos(i)),
            );
            add(Entry::item("Remove Widget"), Some(Act::Remove(i)));
            add(Entry::Sep, None);
        }
        add(Entry::item("Edit Widgets…"), Some(Act::Edit(i)));
        add(Entry::Sep, None);
        let cur = self.cfg.position.as_str();
        let any_free = self.cfg.tiles.iter().any(|t| t.pos.is_some());
        for (p, name) in crate::widget_cfg::POSITIONS.iter().zip([
            "Snap: Top Left",
            "Snap: Top Right",
            "Snap: Bottom Left",
            "Snap: Bottom Right",
        ]) {
            add(
                Entry::item(name).checked(!any_free && cur == *p),
                Some(Act::SetPos(p)),
            );
        }
        add(Entry::Sep, None);
        add(Entry::item("Reset Widgets Layout"), Some(Act::Reset));
        add(Entry::item("MacDock Settings…"), Some(Act::OpenSettings));
        (entries, acts)
    }

    fn apply_act(&mut self, act: Act) {
        match act {
            Act::Size(i, sz) => {
                if let Some(t) = self.cfg.tiles.get_mut(i) {
                    t.size = sz;
                }
                if let Some(tw) = self.tiles.get_mut(i) {
                    tw.glass = None;
                    tw.shown.clear();
                }
            }
            Act::Move(i, by) => {
                let j = (i as isize + by) as usize;
                if i < self.cfg.tiles.len() && j < self.cfg.tiles.len() {
                    let (pi, pj) = (self.cfg.tiles[i].pos, self.cfg.tiles[j].pos);
                    self.cfg.tiles.swap(i, j);
                    self.cfg.tiles[i].pos = pi;
                    self.cfg.tiles[j].pos = pj;
                    for k in [i, j] {
                        if let Some(tw) = self.tiles.get_mut(k) {
                            tw.glass = None;
                            tw.shown.clear();
                        }
                    }
                }
            }
            Act::ResetTilePos(i) => {
                if let Some(t) = self.cfg.tiles.get_mut(i) {
                    t.pos = None;
                }
                if let Some(tw) = self.tiles.get_mut(i) {
                    tw.glass = None;
                    tw.shown.clear();
                }
            }
            Act::Remove(i) => {
                if i < self.cfg.tiles.len() {
                    self.cfg.tiles.remove(i);
                }
                if i < self.tiles.len() {
                    let removed = self.tiles.remove(i);
                    if !removed.hwnd.0.is_null() {
                        unsafe {
                            let _ = DestroyWindow(removed.hwnd);
                        }
                    }
                    for (idx, tw) in self.tiles.iter().enumerate() {
                        if !tw.hwnd.0.is_null() {
                            unsafe {
                                SetWindowLongPtrW(tw.hwnd, GWLP_USERDATA, idx as isize);
                            }
                        }
                    }
                }
            }
            Act::SetPos(p) => {
                self.cfg.position = p.into();
                self.cfg.offset = None;
                for t in &mut self.cfg.tiles {
                    t.pos = None;
                }
                for tw in &mut self.tiles {
                    tw.glass = None;
                    tw.shown.clear();
                }
            }
            Act::Reset => {
                self.cfg = WidgetCfg::default();
                self.sync_windows();
                for tw in &mut self.tiles {
                    tw.glass = None;
                    tw.shown.clear();
                }
            }
            Act::Edit(i) => {
                return crate::push(crate::Ev::Settings(
                    crate::fly_settings::Change::EditWidgets(i),
                ))
            }
            Act::OpenSettings => {
                return crate::push(crate::Ev::Settings(crate::fly_settings::Change::Open))
            }
        }
        self.save();
        self.place();
        self.render();
        if self.cfg.tiles.is_empty() {
            // nothing left to right-click: show the editor so one can be added back
            crate::push(crate::Ev::Settings(
                crate::fly_settings::Change::EditWidgets(usize::MAX),
            ));
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Size(usize, Size),
    Move(usize, isize),
    ResetTilePos(usize),
    Remove(usize),
    Edit(usize),
    SetPos(&'static str),
    Reset,
    OpenSettings,
}

fn client_xy(lp: LPARAM) -> (f32, f32) {
    (
        (lp.0 & 0xFFFF) as i16 as f32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as f32,
    )
}

fn tile_idx(h: HWND) -> usize {
    unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) as usize }
}

/// Hidden coordinator window: shared timers, worker notifications, and display/wallpaper events.
unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp.0 == TIMER_TICK => {
            with(|w| w.render());
            return LRESULT(0);
        }
        WM_WIDGET_DATA => {
            with(|w| w.render());
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_WALLPAPER => {
            let _ = KillTimer(h, TIMER_WALLPAPER);
            // the render shared with the dock may be from the middle of the fade (#22): take a fresh one
            gfx::forget_desktop();
            with(|w| {
                for tw in &mut w.tiles {
                    tw.glass = None;
                    tw.shown.clear();
                }
                w.place();
                w.render();
            });
            return LRESULT(0);
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => {
            if msg == WM_SETTINGCHANGE && wp.0 == 0x14
            /* SPI_SETDESKWALLPAPER */
            {
                gfx::forget_desktop();
                SetTimer(h, TIMER_WALLPAPER, 3500, None);
            }
            // wallpaper, work area (menu bar / dock reserve), resolution or scale changed
            with(|w| {
                for tw in &mut w.tiles {
                    tw.glass = None;
                    tw.shown.clear();
                }
                w.place();
                w.render();
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Independent desktop window procedure for a single widget tile.
unsafe extern "system" fn tile_wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp.0 == TIMER_HOVER => {
            let i = tile_idx(h);
            with(|w| {
                if let Some(tw) = w.tiles.get_mut(i) {
                    let target = if tw.hover_in { 1.0 } else { 0.0 };
                    let diff = target - tw.hover_mix;
                    if diff.abs() <= 0.012 {
                        tw.hover_mix = target;
                    } else {
                        tw.hover_mix += diff * 0.22;
                    }
                    let dx = tw.hover_ptr.0 - tw.hover_sptr.0;
                    let dy = tw.hover_ptr.1 - tw.hover_sptr.1;
                    if dx.abs() <= 0.4 {
                        tw.hover_sptr.0 = tw.hover_ptr.0;
                    } else {
                        tw.hover_sptr.0 += dx * 0.28;
                    }
                    if dy.abs() <= 0.4 {
                        tw.hover_sptr.1 = tw.hover_ptr.1;
                    } else {
                        tw.hover_sptr.1 += dy * 0.28;
                    }
                }
                w.present_tile(i, false);
                w.sync_hover_timer(i);
            });
            return LRESULT(0);
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            let i = tile_idx(h);
            with(|w| {
                if let Some(tw) = w.tiles.get_mut(i) {
                    tw.hover_tracking = false;
                    tw.hover_in = false;
                }
                w.sync_hover_timer(i);
                w.present_tile(i, false);
            });
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING => {
            // stay on the desktop: never above another window (with show desktop on, above the desktop window)
            let p = &mut *(lp.0 as *mut WINDOWPOS);
            p.hwndInsertAfter = if RAISED.with(|r| r.get()) { HWND_TOPMOST } else { HWND_BOTTOM };
            p.flags &= !SWP_NOZORDER;
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            let i = tile_idx(h);
            let (x, y) = client_xy(lp);
            let hit = with(|w| w.tiles.get(i).is_some_and(|tw| tw.hit_body(x, y))).unwrap_or(false);
            if hit {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetCapture(h);
                with(|w| {
                    if let Some(tw) = w.tiles.get_mut(i) {
                        tw.dragging = true;
                        tw.drag_moved = false;
                        tw.drag_start = (p.x, p.y);
                        tw.initial_pos = tw.pos;
                    }
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let i = tile_idx(h);
            let (lx, ly) = client_xy(lp);
            with(|w| {
                let mut dragging = false;
                let mut want_paint = false;
                if let Some(tw) = w.tiles.get_mut(i) {
                    if !tw.hover_tracking {
                        use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        tw.hover_tracking = true;
                        if tw.hover_mix < 0.05 {
                            tw.hover_sptr = (lx, ly);
                        }
                    }
                    dragging = tw.dragging;
                    if !dragging {
                        tw.hover_ptr = (lx, ly);
                        let inside = tw.hit_body(lx, ly);
                        let changed = inside != tw.hover_in;
                        tw.hover_in = inside;
                        let due = tw.last_hover_paint.is_none_or(|t| t.elapsed().as_millis() >= 16);
                        if changed || (inside && !tw.hover_anim && due) {
                            tw.last_hover_paint = Some(std::time::Instant::now());
                            want_paint = true;
                        }
                    }
                }
                if dragging {
                    // the button came up where we never heard of it: end the drag here
                    if wp.0 & 0x0001 == 0 {
                        w.end_drag(i);
                    } else {
                        w.drag_to_cursor(i);
                    }
                } else {
                    w.sync_hover_timer(i);
                    if want_paint {
                        w.present_tile(i, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            let i = tile_idx(h);
            // a menu or Alt+Tab took the mouse mid-drag: drop the tile where it is
            with(|w| w.end_drag(i));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let i = tile_idx(h);
            let dragged = with(|w| w.end_drag(i)).flatten().unwrap_or(false);
            if !dragged {
                let (x, y) = client_xy(lp);
                with(|w| w.click(i, x, y));
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let i = tile_idx(h);
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let menu = with(|w| (h, w.s as f64, w.build_context_menu(i)));
            if let Some((hwnd, dpi, (entries, acts))) = menu {
                let chosen = crate::menu::popup(hwnd, &entries, crate::menu::Anchor::Point(p.x, p.y), dpi);
                if let Some(act) = chosen.and_then(|k| acts.get(k).copied()).flatten() {
                    with(|w| w.apply_act(act));
                }
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            // tile body takes clicks; the transparent shadow margin falls through to the desktop / neighbor tile
            let i = tile_idx(h);
            let (sx, sy) = client_xy(lp);
            let hit = STATE.with(|st| {
                let Ok(b) = st.try_borrow() else { return false };
                let Some(w) = b.as_ref() else { return false };
                w.tiles.get(i).is_some_and(|tw| tw.hit_body(sx - tw.pos.0 as f32, sy - tw.pos.1 as f32))
            });
            return LRESULT(if hit { HTCLIENT as isize } else { HTTRANSPARENT as isize });
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn create_tile_hwnd() -> HWND {
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return HWND::default();
        };
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("MacDockWidgetTile"),
            w!("MacDock Widget"),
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
            return HWND::default();
        };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let after = if RAISED.with(|r| r.get()) {
            HWND_TOPMOST
        } else {
            HWND_BOTTOM
        };
        let _ = SetWindowPos(
            hwnd,
            after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        hwnd
    }
}

/// Create the hidden coordinator, spawn one independent desktop window per tile, and start the 5 s tick.
pub fn start() {
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("MacDockWidgets"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let twc = WNDCLASSW {
            lpfnWndProc: Some(tile_wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("MacDockWidgetTile"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&twc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("MacDockWidgets"),
            w!("MacDock Widgets"),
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
        widget_data::set_notify(hwnd);
        let mut wd = Widgets {
            hwnd,
            s: 1.0,
            cfg: WidgetCfg::load(),
            tiles: Vec::new(),
            wp_sig: 0,
            faces: Vec::new(),
            cpu_prev: None,
            cpu: 0.0,
            spots: Vec::new(),
            festive: false,
            paused: false,
            sw_elapsed_ms: 0,
            sw_started: None,
            fc_elapsed_ms: 0,
            fc_started: None,
            tick_fast: false,
            cpu_hist: Vec::new(),
            mem_hist: Vec::new(),
            sp_tick: 0,
            last_day: 0,
        };
        wd.sync_windows();
        wd.place();
        wd.render();
        STATE.with(|st| *st.borrow_mut() = Some(wd));
        SetTimer(hwnd, TIMER_TICK, TICK_MS, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil(1970, 1, 1), 0);
        assert_eq!(weekday(2026, 11, 30), 1); // a Monday
        assert_eq!(days_in(2028, 2), 29);
        assert_eq!(days_in(2026, 12), 31);
        let today = (2026, 11, 30);
        assert_eq!(countdown_target("", today), Some((2026, 12, 25)));
        assert_eq!(countdown_target("03-01", today), Some((2027, 3, 1)));
        assert_eq!(countdown_target("2027-07-14", today), Some((2027, 7, 14)));
        assert_eq!(countdown_target("14/07/2027", today), Some((2027, 7, 14)));
        assert_eq!(countdown_target("2027-02-30", today), None);
        assert_eq!(countdown_target("soon", today), None);
    }

    fn fake(cfg: WidgetCfg) -> Widgets {
        Widgets {
            hwnd: HWND::default(),
            s: 1.5,
            cfg,
            tiles: Vec::new(),
            wp_sig: 0,
            faces: Vec::new(),
            cpu_prev: None,
            cpu: 0.0,
            spots: Vec::new(),
            festive: true,
            paused: false,
            sw_elapsed_ms: 0,
            sw_started: None,
            fc_elapsed_ms: 0,
            fc_started: None,
            tick_fast: false,
            cpu_hist: Vec::new(),
            mem_hist: Vec::new(),
            sp_tick: 0,
            last_day: 0,
        }
    }

    fn data(n: usize, weather: Option<Result<Weather, String>>) -> Data {
        let mut t = SYSTEMTIME::default();
        (t.wYear, t.wMonth, t.wDay, t.wDayOfWeek, t.wHour, t.wMinute) = (2026, 12, 3, 4, 10, 9);
        let tasks = vec![
            (true, "Stretch".to_string()),
            (false, "Reply to Dina about the slides".to_string()),
            (false, "Buy milk".to_string()),
            (false, "Gym".to_string()),
            (false, "Read".to_string()),
        ];
        let media = Some(Media {
            title: "Last Christmas".into(),
            artist: "Wham!".into(),
            playing: true,
            art: None,
            app_id: String::new(),
            accent: (0xD6, 0xDA, 0xE4),
            accent2: (0x7E, 0x86, 0x98),
            has_art_color: false,
            progress: Some(0.42),
            pos_secs: Some((108, 257)),
            can_seek: true,
            tl_base_ticks: 108 * 10_000_000,
            tl_total_ticks: 257 * 10_000_000,
            tl_anchor_utc: 0,
            tl_rate: 0.0,
        });
        let notes = Arc::new("Pick up the parcel before 5.\nCall the bank about the card, and ask about the yearly fee too.".to_string());
        Data {
            t,
            power: Some((64, false, false)),
            cpu: 0.23,
            mem: 0.58,
            dsk: 0.71,
            media,
            ai: None,
            notes,
            tasks,
            weather: vec![weather; n],
            uptime_secs: 9_300,
            drives: vec![('C', 0.62, 180.0), ('D', 0.38, 620.0)],
            utc: t,
            water_cups: 5,
        }
    }

    #[test]
    fn uptime_and_offset() {
        assert_eq!(format_uptime(0), "0m");
        assert_eq!(format_uptime(18 * 60), "18m");
        assert_eq!(format_uptime(4 * 3600 + 12 * 60), "4h 12m");
        assert_eq!(format_uptime(2 * 86_400 + 5 * 3600), "2d 5h");
        assert_eq!(parse_utc_offset(""), 0);
        assert_eq!(parse_utc_offset("+9"), 540);
        assert_eq!(parse_utc_offset("-5"), -300);
        assert_eq!(parse_utc_offset("+5.5"), 330);
        assert_eq!(parse_utc_offset("UTC-4"), -240);
        assert_eq!(format_timer(0), "00:00");
        assert_eq!(format_timer(75), "01:15");
        assert_eq!(format_timer(3661), "1:01:01");
        assert_eq!(parse_focus_secs(""), 25 * 60);
        assert_eq!(parse_focus_secs("50"), 50 * 60);
        assert_eq!(parse_focus_secs("0"), 60);
        assert_eq!(parse_focus_secs("999"), 180 * 60);
    }

    thread_local! { static WX: std::cell::RefCell<Option<Weather>> = const { std::cell::RefCell::new(None) }; }

    fn shot(name: &str, tiles: Vec<crate::widget_cfg::Tile>, cols: usize, glass: &str) {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let n = tiles.len();
        let mut w = fake(WidgetCfg {
            tiles,
            columns: cols,
            glass: glass.into(),
            ..WidgetCfg::default()
        });
        w.cpu_hist = vec![
            0.18, 0.22, 0.35, 0.29, 0.42, 0.55, 0.48, 0.31, 0.26, 0.38, 0.62, 0.44, 0.33, 0.23,
        ];
        w.mem_hist = vec![
            0.52, 0.54, 0.55, 0.57, 0.56, 0.61, 0.60, 0.58, 0.57, 0.59, 0.63, 0.60, 0.59, 0.58,
        ];
        w.sync_windows();
        w.place();
        w.s = 1.5;
        w.festive = true;
        w.place();
        w.festive = true;
        let wx = WX.with(|w| w.borrow().clone()).unwrap_or(Weather {
            place: "Tangerang".into(),
            temp: 31.4,
            code: 2,
            day: true,
            hi: 33.0,
            lo: 25.0,
            precip: 0.0,
            rain_at: None,
        });
        let d = data(n, Some(Ok(wx)));
        let (min_x, min_y) = w.tiles.iter().fold((i32::MAX, i32::MAX), |a, t| {
            (a.0.min(t.pos.0), a.1.min(t.pos.1))
        });
        let (max_x, max_y) = w.tiles.iter().fold((i32::MIN, i32::MIN), |a, t| {
            (
                a.0.max(t.pos.0 + t.size.0 as i32),
                a.1.max(t.pos.1 + t.size.1 as i32),
            )
        });
        let mut canvas =
            Pixmap::new((max_x - min_x).max(1) as u32, (max_y - min_y).max(1) as u32).unwrap();
        for i in 0..n {
            w.build_tile_glass(i);
            if let Some(tile_pm) = w.draw_tile(i, &d) {
                let (dx, dy) = (w.tiles[i].pos.0 - min_x, w.tiles[i].pos.1 - min_y);
                canvas.draw_pixmap(
                    dx,
                    dy,
                    tile_pm.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
        let path = format!("target/widgets_{name}.png");
        assert!(gfx::save_png(
            &path,
            canvas.width(),
            canvas.height(),
            canvas.data()
        ));
    }

    #[test]
    #[ignore]
    fn weather_snapshot() {
        use crate::widget_cfg::{Size::*, Tile};
        let tile = |s| Tile {
            size: s,
            text: "Tangerang".into(),
            ..Tile::new("weather")
        };
        shot(
            "weather",
            vec![tile(Small), tile(Wide), tile(Large)],
            4,
            "frosted",
        );
        for (name, code, day, rain) in [
            ("weather_rain", 51u32, true, Some((17u32, 81u32))),
            ("weather_night", 0, false, None),
            ("weather_storm", 95, true, None),
        ] {
            WX.with(|w| {
                *w.borrow_mut() = Some(Weather {
                    place: "Tangerang".into(),
                    temp: if day { 31.9 } else { 26.0 },
                    code,
                    day,
                    hi: 33.0,
                    lo: 25.0,
                    precip: 0.03,
                    rain_at: rain,
                })
            });
            shot(name, vec![tile(Small), tile(Wide)], 4, "frosted");
        }
        WX.with(|w| *w.borrow_mut() = None);
    }

    #[test]
    #[ignore]
    fn new_widgets_snapshot() {
        use crate::widget_cfg::{Size::*, Tile};
        let tiles = vec![
            Tile::new("uptime"),
            Tile {
                size: Small,
                text: "Tokyo".into(),
                date: "+9".into(),
                ..Tile::new("world_clock")
            },
            Tile::new("stopwatch"),
            Tile {
                size: Small,
                text: "Deep Work".into(),
                date: "25".into(),
                ..Tile::new("focus")
            },
            Tile::new("storage"),
            Tile::new("sparkline"),
            Tile {
                size: Small,
                text: "Water".into(),
                date: "8".into(),
                ..Tile::new("water")
            },
        ];
        shot("v04", tiles, 4, "frosted");
    }

    #[test]
    #[ignore]
    fn widgets_snapshot() {
        use crate::widget_cfg::{Size::*, Tile};
        let tile = |k: &str, s| Tile {
            size: s,
            text: if k == "weather" {
                "Tangerang".into()
            } else {
                String::new()
            },
            ..Tile::new(k)
        };
        shot(
            "small",
            [
                "clock",
                "digital_clock",
                "date",
                "month",
                "battery",
                "system",
                "countdown",
                "now_playing",
                "ai_usage",
                "notes",
                "tasks",
                "weather",
            ]
            .iter()
            .map(|k| tile(k, Small))
            .collect(),
            4,
            "frosted",
        );
        shot(
            "wide",
            [
                "clock",
                "digital_clock",
                "date",
                "battery",
                "system",
                "countdown",
                "now_playing",
                "ai_usage",
                "notes",
                "tasks",
                "weather",
                "month",
            ]
            .iter()
            .map(|k| tile(k, Wide))
            .collect(),
            4,
            "clear",
        );
        shot(
            "large",
            [
                "date",
                "month",
                "now_playing",
                "tasks",
                "notes",
                "ai_usage",
                "weather",
                "countdown",
            ]
            .iter()
            .map(|k| tile(k, Large))
            .collect(),
            4,
            "dark",
        );
        shot(
            "vivid",
            [
                "clock",
                "digital_clock",
                "date",
                "month",
                "battery",
                "system",
                "countdown",
                "now_playing",
                "ai_usage",
                "notes",
                "tasks",
                "weather",
            ]
            .iter()
            .map(|k| tile(k, Small))
            .collect(),
            4,
            "vivid",
        );
        shot(
            "tinted",
            vec![
                tile("clock", Small),
                tile("countdown", Wide),
                tile("weather", Small),
                tile("tasks", Large),
                tile("notes", Wide),
            ],
            3,
            "tinted",
        );
    }
}
