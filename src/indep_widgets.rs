//! Independent Desktop Widget Engine (MacDock V0.7).
//!
//! Every widget instance owns its own native Win32 layered window (`WS_EX_LAYERED | WS_EX_TOOLWINDOW |
//! WS_EX_NOACTIVATE`), position, size, four-corner resize, opacity, corner radius, glass material,
//! lock state, visibility, z-order, and JSON persistence. Moving or resizing one widget never moves
//! another, and a panic inside one widget's draw routine is isolated via `catch_unwind`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap,
    PixmapPaint, Point, RadialGradient, SpreadMode, Stroke, Transform,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config;
use crate::gfx::{self, Font, Surface};

pub const WIDGET_LIB: [(&str, &str, i32, i32); 27] = [
    ("digital_clock", "Digital Clock", 190, 110),
    ("world_clock", "World Clock", 220, 130),
    ("calendar", "Calendar", 210, 210),
    ("calendar_events", "Calendar Events", 230, 160),
    ("weather", "Weather", 190, 150),
    ("weather_forecast", "Weather Forecast", 240, 150),
    ("music_player", "Music Player", 260, 130),
    ("now_playing", "Now Playing Card", 372, 160),
    ("cpu_monitor", "CPU Monitor", 190, 130),
    ("ram_monitor", "RAM Monitor", 190, 130),
    ("cpu_ram_graph", "CPU & RAM Graph", 372, 168),
    ("system_bars", "System Bars", 180, 180),
    ("uptime", "Uptime", 180, 180),
    ("gpu_monitor", "GPU Monitor", 190, 120),
    ("network_speed", "Network Status", 190, 120),
    ("storage_monitor", "Storage Monitor", 240, 140),
    ("battery_dashboard", "Battery Dashboard", 220, 140),
    ("battery_ring", "Battery Ring", 180, 180),
    ("quick_notes", "Quick Notes", 230, 160),
    ("photo_frame", "Photo Frame", 210, 210),
    ("stopwatch", "Stopwatch", 190, 130),
    ("timer", "Timer", 190, 135),
    ("calculator", "Calculator", 210, 250),
    ("focus_session", "Focus Session", 200, 145),
    ("system_info", "System Info", 240, 160),
    ("recycle_bin", "Recycle Bin", 185, 115),
    ("media_queue", "Media Queue", 240, 160),
];

pub fn lib_name(kind: &str) -> &'static str {
    WIDGET_LIB
        .iter()
        .find(|k| k.0 == kind)
        .map_or("Widget", |k| k.1)
}

#[derive(Clone, Debug)]
pub struct IndepWidgetCfg {
    pub id: u64,
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub opacity: f32,
    pub radius: f32,
    pub material: String, // "liquid", "frosted", "clear", "solid"
    pub locked: bool,
    pub always_on_top: bool,
    pub visible: bool,
    pub compact: bool,
    pub snap_grid: i32,
    pub custom_path: String,
}

impl IndepWidgetCfg {
    pub fn default_new(id: u64, kind: &str, x: i32, y: i32) -> Self {
        let (_, _, w, h) = WIDGET_LIB.iter().find(|k| k.0 == kind).copied().unwrap_or((
            "digital_clock",
            "Digital Clock",
            200,
            130,
        ));
        Self {
            id,
            kind: kind.into(),
            x,
            y,
            w,
            h,
            opacity: 0.92,
            radius: 22.0,
            material: "liquid".into(),
            locked: false,
            always_on_top: false,
            visible: true,
            compact: false,
            snap_grid: 12,
            custom_path: String::new(),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "x": self.x,
            "y": self.y,
            "w": self.w,
            "h": self.h,
            "opacity": self.opacity,
            "radius": self.radius,
            "material": self.material,
            "locked": self.locked,
            "always_on_top": self.always_on_top,
            "visible": self.visible,
            "compact": self.compact,
            "snap_grid": self.snap_grid,
            "custom_path": self.custom_path,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let kind = v.get("kind")?.as_str()?.to_string();
        let id = v.get("id")?.as_u64()?;
        let def = Self::default_new(id, &kind, 60, 60);
        Some(Self {
            id,
            kind,
            x: v.get("x").and_then(Value::as_i64).unwrap_or(def.x as i64) as i32,
            y: v.get("y").and_then(Value::as_i64).unwrap_or(def.y as i64) as i32,
            w: (v.get("w").and_then(Value::as_i64).unwrap_or(def.w as i64) as i32).clamp(130, 640),
            h: (v.get("h").and_then(Value::as_i64).unwrap_or(def.h as i64) as i32).clamp(90, 560),
            opacity: v
                .get("opacity")
                .and_then(Value::as_f64)
                .unwrap_or(def.opacity as f64)
                .clamp(0.25, 1.0) as f32,
            radius: v
                .get("radius")
                .and_then(Value::as_f64)
                .unwrap_or(def.radius as f64)
                .clamp(8.0, 36.0) as f32,
            material: v
                .get("material")
                .and_then(Value::as_str)
                .filter(|s| ["liquid", "frosted", "clear", "solid"].contains(s))
                .unwrap_or("liquid")
                .into(),
            locked: v.get("locked").and_then(Value::as_bool).unwrap_or(false),
            always_on_top: v
                .get("always_on_top")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            visible: v.get("visible").and_then(Value::as_bool).unwrap_or(true),
            compact: v.get("compact").and_then(Value::as_bool).unwrap_or(false),
            snap_grid: (v.get("snap_grid").and_then(Value::as_i64).unwrap_or(12) as i32)
                .clamp(0, 48),
            custom_path: v
                .get("custom_path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
        })
    }
}

fn store_path() -> String {
    format!("{}\\independent_widgets.json", config::dir())
}

pub fn load_list() -> Vec<IndepWidgetCfg> {
    let raw = std::fs::read_to_string(store_path()).ok();
    if let Some(Value::Array(arr)) = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        return arr.iter().filter_map(IndepWidgetCfg::from_json).collect();
    }
    // Start clean with zero widgets until the user adds them in Widget Manager.
    Vec::new()
}

pub fn save_list(list: &[IndepWidgetCfg]) {
    let _ = std::fs::create_dir_all(config::dir());
    let arr: Vec<Value> = list.iter().map(IndepWidgetCfg::to_json).collect();
    if let Ok(s) = serde_json::to_string_pretty(&Value::Array(arr)) {
        let _ = std::fs::write(store_path(), s);
    }
}

pub fn export_layout_to(dest: &str) -> bool {
    let list = list_configs();
    let arr: Vec<Value> = list.iter().map(IndepWidgetCfg::to_json).collect();
    serde_json::to_string_pretty(&Value::Array(arr))
        .ok()
        .is_some_and(|s| std::fs::write(dest, s).is_ok())
}

pub fn import_layout_from(src: &str) -> bool {
    let Ok(raw) = std::fs::read_to_string(src) else {
        return false;
    };
    let Some(Value::Array(arr)) = serde_json::from_str::<Value>(&raw).ok() else {
        return false;
    };
    let items: Vec<IndepWidgetCfg> = arr.iter().filter_map(IndepWidgetCfg::from_json).collect();
    if items.is_empty() {
        return false;
    }
    save_list(&items);
    sync_all(&items);
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Move,
    ResizeTL,
    ResizeTR,
    ResizeBL,
    ResizeBR,
}

#[derive(Default)]
struct InteractiveState {
    // Stopwatch
    sw_running: bool,
    sw_started: Option<Instant>,
    sw_accum_ms: u64,
    // Timer (default 5 min)
    tm_running: bool,
    tm_target: u64,
    tm_started: Option<Instant>,
    tm_left: u64,
    // Focus (25 min)
    fc_running: bool,
    fc_started: Option<Instant>,
    fc_left: u64,
    // Calculator
    calc_expr: String,
    calc_out: String,
    // CPU & RAM tracking
    last_cpu: Option<(u64, u64)>,
    cpu_pct: f32,
    cpu_hist: Vec<f32>,
    ram_hist: Vec<f32>,
    // Cached photo
    photo_path: String,
    photo_pm: Option<Arc<Pixmap>>,
    // Throttled telemetry / filesystem snapshots so 60 fps hover frames never spam syscalls or scroll graphs
    last_sample: Option<Instant>,
    ram_pct: f32,
    ram_used_gb: f64,
    ram_tot_gb: f64,
    disk_pct: f32,
    drives_cache: Vec<(char, f32, f64)>,
    net_txt: String,
    events_lines: Vec<String>,
    notes_first: Option<String>,
    rb_items: i64,
    rb_mb: f64,
    // Clickable spots (id, x, y, w, h)
    spots: Vec<(u32, f32, f32, f32, f32)>,
}

struct WinWidget {
    cfg: IndepWidgetCfg,
    hwnd: HWND,
    surface: Option<(u32, u32, Surface)>,
    glass: Option<Pixmap>,
    glass_key: (i32, i32, i32, i32, u32, u32, u8),
    wp_sig: u64,
    #[allow(dead_code)]
    dpi: f32,
    drag: Option<(DragMode, POINT, RECT)>,
    state: InteractiveState,
    hover: bool,
    hover_mix: f32,
    ptr: (f32, f32),
    /// Smoothed pointer position for fluid Liquid Glass specular inertia
    sptr: (f32, f32),
    spot_hover: Option<u32>,
    tracking: bool,
    hover_anim: bool,
    last_hover_paint: Option<Instant>,
}

thread_local! {
    static MANAGER: RefCell<HashMap<u64, WinWidget>> = RefCell::new(HashMap::new());
    static HWND_MAP: RefCell<HashMap<isize, u64>> = RefCell::new(HashMap::new());
    static PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NEXT_ID: std::cell::Cell<u64> = const { std::cell::Cell::new(10) };
    static CLASS_READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const TIMER_TICK: usize = 1;
const TIMER_HOVER: usize = 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const CORNER_SZ: i32 = 16;

fn snap(v: i32, grid: i32) -> i32 {
    if grid <= 1 {
        v
    } else {
        ((v + grid / 2) / grid) * grid
    }
}

fn clamp_to_monitor(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let mon = MonitorFromPoint(
            POINT {
                x: x + w / 2,
                y: y + h / 2,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let r = mi.rcWork;
            let cx = x.clamp(r.left, (r.right - w).max(r.left));
            let cy = y.clamp(r.top, (r.bottom - h).max(r.top));
            return (cx, cy);
        }
    }
    (x.max(0), y.max(0))
}

fn register_class() {
    if CLASS_READY.get() {
        return;
    }
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("MacDockIndepWidget"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        CLASS_READY.set(true);
    }
}

fn create_widget_window(cfg: &IndepWidgetCfg) -> HWND {
    register_class();
    let (x, y) = clamp_to_monitor(cfg.x, cfg.y, cfg.w, cfg.h);
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return HWND::default();
        };
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | if cfg.always_on_top {
                    WS_EX_TOPMOST
                } else {
                    WINDOW_EX_STYLE(0)
                },
            w!("MacDockIndepWidget"),
            w!("MacDock Widget"),
            WS_POPUP,
            x,
            y,
            cfg.w,
            cfg.h,
            HWND::default(),
            HMENU::default(),
            hinst,
            None,
        )
        .unwrap_or_default();
        if !hwnd.0.is_null() {
            let after = if cfg.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_BOTTOM
            };
            let _ = SetWindowPos(hwnd, after, x, y, cfg.w, cfg.h, SWP_NOACTIVATE);
            if cfg.visible {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                SetTimer(hwnd, TIMER_TICK, 1000, None);
            }
        }
        hwnd
    }
}

pub fn start() {
    let list = load_list();
    let max_id = list.iter().map(|w| w.id).max().unwrap_or(0);
    NEXT_ID.set(max_id + 1);
    sync_all(&list);
}

pub fn stop_all() {
    let hwnds: Vec<HWND> = MANAGER.with(|m| m.borrow_mut().drain().map(|(_, w)| w.hwnd).collect());
    HWND_MAP.with(|h| h.borrow_mut().clear());
    for hwnd in hwnds {
        if !hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

pub fn set_paused(on: bool) {
    PAUSED.set(on);
    MANAGER.with(|m| {
        for w in m.borrow_mut().values_mut() {
            if on {
                w.hover = false;
                w.hover_mix = 0.0;
                w.spot_hover = None;
                w.sync_hover_timer();
                unsafe {
                    let _ = KillTimer(w.hwnd, TIMER_TICK);
                }
            } else if w.cfg.visible {
                unsafe {
                    SetTimer(w.hwnd, TIMER_TICK, 1000, None);
                }
                w.render();
            }
        }
    });
}

pub fn rescue_offscreen() {
    let mut changed = false;
    MANAGER.with(|m| {
        for w in m.borrow_mut().values_mut() {
            let (cx, cy) = clamp_to_monitor(w.cfg.x, w.cfg.y, w.cfg.w, w.cfg.h);
            if (cx, cy) != (w.cfg.x, w.cfg.y) {
                w.cfg.x = cx;
                w.cfg.y = cy;
                w.glass = None;
                changed = true;
            }
            unsafe {
                let _ = SetWindowPos(
                    w.hwnd,
                    if w.cfg.always_on_top {
                        HWND_TOPMOST
                    } else {
                        HWND_BOTTOM
                    },
                    cx,
                    cy,
                    w.cfg.w,
                    w.cfg.h,
                    SWP_NOACTIVATE,
                );
            }
            w.render();
        }
    });
    if changed {
        persist_from_manager();
    }
}

pub fn sync_all(list: &[IndepWidgetCfg]) {
    let want_ids: Vec<u64> = list.iter().map(|c| c.id).collect();
    let mut to_destroy = Vec::new();
    MANAGER.with(|m| {
        let mut map = m.borrow_mut();
        let drop_ids: Vec<u64> = map
            .keys()
            .copied()
            .filter(|id| !want_ids.contains(id))
            .collect();
        for id in drop_ids {
            if let Some(w) = map.remove(&id) {
                HWND_MAP.with(|hm| hm.borrow_mut().remove(&(w.hwnd.0 as isize)));
                to_destroy.push(w.hwnd);
            }
        }
        for c in list {
            if let Some(w) = map.get_mut(&c.id) {
                let prev_key = w.glass_key;
                w.cfg = c.clone();
                let (cx, cy) = clamp_to_monitor(c.x, c.y, c.w, c.h);
                w.cfg.x = cx;
                w.cfg.y = cy;
                if w.compute_glass_key() != prev_key {
                    w.glass = None;
                }
                let after = if c.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_BOTTOM
                };
                unsafe {
                    let _ = SetWindowPos(w.hwnd, after, cx, cy, c.w, c.h, SWP_NOACTIVATE);
                    if c.visible {
                        let _ = ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
                        if !PAUSED.get() {
                            SetTimer(w.hwnd, TIMER_TICK, 1000, None);
                        }
                    } else {
                        let _ = ShowWindow(w.hwnd, SW_HIDE);
                        let _ = KillTimer(w.hwnd, TIMER_TICK);
                        w.hover = false;
                        w.hover_mix = 0.0;
                        w.spot_hover = None;
                        w.sync_hover_timer();
                    }
                }
                if c.visible {
                    w.render();
                }
            } else {
                let hwnd = create_widget_window(c);
                if !hwnd.0.is_null() {
                    let dpi = unsafe { GetDpiForSystem().max(96) as f32 / 96.0 };
                    let mut st = InteractiveState::default();
                    st.tm_target = 300;
                    st.tm_left = 300;
                    st.fc_left = 1500;
                    let (cx, cy) = clamp_to_monitor(c.x, c.y, c.w, c.h);
                    let mut cfg_c = c.clone();
                    cfg_c.x = cx;
                    cfg_c.y = cy;
                    let start_ptr = (cfg_c.w as f32 / 2.0, cfg_c.h as f32 / 2.0);
                    let mut w = WinWidget {
                        cfg: cfg_c,
                        hwnd,
                        surface: None,
                        glass: None,
                        glass_key: (0, 0, 0, 0, 0, 0, 255),
                        wp_sig: 0,
                        dpi,
                        drag: None,
                        state: st,
                        hover: false,
                        hover_mix: 0.0,
                        ptr: start_ptr,
                        sptr: start_ptr,
                        spot_hover: None,
                        tracking: false,
                        hover_anim: false,
                        last_hover_paint: None,
                    };
                    HWND_MAP.with(|hm| hm.borrow_mut().insert(hwnd.0 as isize, c.id));
                    if c.visible {
                        w.render();
                    }
                    map.insert(c.id, w);
                }
            }
        }
    });
    for hwnd in to_destroy {
        if !hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

pub fn list_configs() -> Vec<IndepWidgetCfg> {
    MANAGER.with(|m| {
        let mut v: Vec<IndepWidgetCfg> = m.borrow().values().map(|w| w.cfg.clone()).collect();
        v.sort_by_key(|w| w.id);
        v
    })
}

fn persist_from_manager() {
    save_list(&list_configs());
}

pub fn add_widget(kind: &str) {
    let mut list = list_configs();
    let id = list
        .iter()
        .map(|w| w.id)
        .max()
        .unwrap_or(0)
        .max(NEXT_ID.get().saturating_sub(1))
        + 1;
    NEXT_ID.set(id + 1);
    let offset = ((id % 6) as i32) * 28;
    let c = IndepWidgetCfg::default_new(id, kind, 120 + offset, 120 + offset);
    list.push(c);
    save_list(&list);
    sync_all(&list);
}

pub fn duplicate_widget(id: u64) {
    let mut list = list_configs();
    if let Some(mut c) = list.iter().find(|w| w.id == id).cloned() {
        let nid = list
            .iter()
            .map(|w| w.id)
            .max()
            .unwrap_or(0)
            .max(NEXT_ID.get().saturating_sub(1))
            + 1;
        NEXT_ID.set(nid + 1);
        c.id = nid;
        c.x += 26;
        c.y += 26;
        list.push(c);
        save_list(&list);
        sync_all(&list);
    }
}

pub fn remove_widget(id: u64) {
    let mut list = list_configs();
    list.retain(|w| w.id != id);
    save_list(&list);
    sync_all(&list);
}

pub fn toggle_lock(id: u64) {
    let mut list = list_configs();
    if let Some(c) = list.iter_mut().find(|w| w.id == id) {
        c.locked = !c.locked;
        save_list(&list);
        sync_all(&list);
    }
}

pub fn toggle_visible(id: u64) {
    let mut list = list_configs();
    if let Some(c) = list.iter_mut().find(|w| w.id == id) {
        c.visible = !c.visible;
        save_list(&list);
        sync_all(&list);
    }
}

pub fn toggle_topmost(id: u64) {
    let mut list = list_configs();
    if let Some(c) = list.iter_mut().find(|w| w.id == id) {
        c.always_on_top = !c.always_on_top;
        save_list(&list);
        sync_all(&list);
    }
}

pub fn restore_defaults() {
    let list: Vec<IndepWidgetCfg> = Vec::new();
    save_list(&list);
    sync_all(&list);
}

pub fn set_material(id: u64, mat: &str) {
    let mut list = list_configs();
    if let Some(c) = list.iter_mut().find(|w| w.id == id) {
        c.material = mat.into();
        save_list(&list);
        sync_all(&list);
    }
}

#[allow(dead_code)]
pub fn set_opacity(id: u64, op: f32) {
    let mut list = list_configs();
    if let Some(c) = list.iter_mut().find(|w| w.id == id) {
        c.opacity = op.clamp(0.25, 1.0);
        save_list(&list);
        sync_all(&list);
    }
}

fn fill_rrect(
    pm: &mut tiny_skia::PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    rgba: (u8, u8, u8, u8),
) {
    if let Some(p) = gfx::rrect(x, y, w, h, r) {
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(Color::from_rgba8(rgba.2, rgba.1, rgba.0, rgba.3)); // BGRA
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn stroke_rrect(
    pm: &mut tiny_skia::PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    sw: f32,
    rgba: (u8, u8, u8, u8),
) {
    if let Some(p) = gfx::rrect(x, y, w, h, r) {
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(Color::from_rgba8(rgba.2, rgba.1, rgba.0, rgba.3));
        pm.stroke_path(
            &p,
            &paint,
            &Stroke {
                width: sw,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
}

fn draw_str(
    pm: &mut tiny_skia::PixmapMut<'_>,
    text: &str,
    x: f32,
    y: f32,
    px: f32,
    weight: i32,
    rgba: (u8, u8, u8, u8),
    max_w: f32,
) {
    let f = Font {
        face: gfx::ui_face(),
        px: px.round() as i32,
        weight,
    };
    if let Some(img) = gfx::smooth_text_ex(text, f, (rgba.0, rgba.1, rgba.2)) {
        // Only allocate a clip Mask when the text actually overflows max_w (avoids churn on 60 fps hover frames).
        let needs_clip = img.width() as f32 > max_w.max(8.0);
        let clip = if needs_clip {
            tiny_skia::Mask::new(pm.width(), pm.height()).and_then(|mut m| {
                if let Some(p) = gfx::rrect(x, y, max_w.max(8.0), img.height() as f32 + 4.0, 0.0) {
                    m.fill_path(&p, FillRule::Winding, false, Transform::identity());
                }
                Some(m)
            })
        } else {
            None
        };
        pm.draw_pixmap(
            x.round() as i32,
            y.round() as i32,
            img.as_ref(),
            &PixmapPaint {
                opacity: rgba.3 as f32 / 255.0,
                ..Default::default()
            },
            Transform::identity(),
            clip.as_ref(),
        );
    }
}

fn draw_glyph(
    pm: &mut tiny_skia::PixmapMut<'_>,
    g: char,
    cx: f32,
    cy: f32,
    px: f32,
    rgba: (u8, u8, u8, u8),
) {
    let f = Font {
        face: gfx::ICONS,
        px: px.round() as i32,
        weight: 400,
    };
    let mut b = [0u8; 4];
    let s = g.encode_utf8(&mut b);
    let (tw, th) = gfx::measure(s, f);
    if let Some(img) = gfx::smooth_text_ex(s, f, (rgba.0, rgba.1, rgba.2)) {
        pm.draw_pixmap(
            (cx - tw as f32 / 2.0).round() as i32,
            (cy - th as f32 / 2.0).round() as i32,
            img.as_ref(),
            &PixmapPaint {
                opacity: rgba.3 as f32 / 255.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_cpu_sample(st: &mut InteractiveState) {
    let (mut idle, mut kern, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kern), Some(&mut user)) }.is_ok() {
        let i = ft_u64(idle);
        let t = ft_u64(kern) + ft_u64(user);
        if let Some((pi, pt)) = st.last_cpu {
            let dt = t.saturating_sub(pt);
            let di = i.saturating_sub(pi);
            if dt > 0 {
                let busy = ((dt.saturating_sub(di)) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0);
                st.cpu_pct = busy;
                st.cpu_hist.push(busy);
                if st.cpu_hist.len() > 24 {
                    st.cpu_hist.remove(0);
                }
            }
        }
        st.last_cpu = Some((i, t));
    }
}

/// Sample OS telemetry / disk / text files at most ~1 Hz so 60 fps hover frames never scroll graphs or cause lag.
fn refresh_telemetry(cfg: &IndepWidgetCfg, st: &mut InteractiveState) {
    let due = st
        .last_sample
        .is_none_or(|t| t.elapsed().as_millis() >= 900);
    if !due {
        return;
    }
    st.last_sample = Some(Instant::now());
    match cfg.kind.as_str() {
        "cpu_monitor" => read_cpu_sample(st),
        "ram_monitor" => {
            let mut ms = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
                st.ram_pct = ms.dwMemoryLoad as f32;
                st.ram_used_gb =
                    (ms.ullTotalPhys - ms.ullAvailPhys) as f64 / (1024.0 * 1024.0 * 1024.0);
                st.ram_tot_gb = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            }
        }
        "cpu_ram_graph" => {
            read_cpu_sample(st);
            let mut ms = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
                st.ram_pct = ms.dwMemoryLoad as f32;
            }
            st.ram_hist.push(st.ram_pct);
            if st.ram_hist.len() > 24 {
                st.ram_hist.remove(0);
            }
        }
        "system_bars" => {
            read_cpu_sample(st);
            let mut ms = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
                st.ram_pct = ms.dwMemoryLoad as f32;
            }
            let (mut free_b, mut tot_b) = (0u64, 0u64);
            let root = crate::shell::wide("C:\\");
            if unsafe {
                GetDiskFreeSpaceExW(
                    PCWSTR(root.as_ptr()),
                    Some(&mut free_b),
                    Some(&mut tot_b),
                    None,
                )
            }
            .is_ok()
                && tot_b > 0
            {
                st.disk_pct = ((tot_b.saturating_sub(free_b)) as f64 / tot_b as f64 * 100.0) as f32;
            }
        }
        "storage_monitor" => {
            let mask = unsafe { GetLogicalDrives() };
            st.drives_cache.clear();
            for i in 0..26 {
                if (mask & (1 << i)) == 0 || st.drives_cache.len() >= 3 {
                    continue;
                }
                let letter = (b'A' + i as u8) as char;
                let root = format!("{letter}:\\\0");
                let wroot: Vec<u16> = root.encode_utf16().collect();
                if unsafe { GetDriveTypeW(PCWSTR(wroot.as_ptr())) } != 3 {
                    continue;
                }
                let (mut free, mut tot) = (0u64, 0u64);
                if unsafe {
                    GetDiskFreeSpaceExW(
                        PCWSTR(wroot.as_ptr()),
                        Some(&mut free),
                        Some(&mut tot),
                        None,
                    )
                }
                .is_ok()
                    && tot > 0
                {
                    let frac = (tot - free) as f32 / tot as f32;
                    let free_gb = free as f64 / (1024.0 * 1024.0 * 1024.0);
                    st.drives_cache.push((letter, frac, free_gb));
                }
            }
        }
        "network_speed" => {
            st.net_txt = match crate::menubar::net::current() {
                Some((ssid, bars)) => format!("{ssid} ({bars}/4 bars)"),
                None if crate::menubar::net::wired() => "Ethernet Connected".into(),
                None => "Disconnected".into(),
            };
        }
        "calendar_events" => {
            let p = format!("{}\\events.txt", config::dir());
            st.events_lines = std::fs::read_to_string(p)
                .unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(5)
                .map(String::from)
                .collect();
        }
        "quick_notes" => {
            let p = format!("{}\\quick_notes.json", config::dir());
            st.notes_first = std::fs::read_to_string(p)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| {
                    v.as_array()?
                        .first()?
                        .get("text")?
                        .as_str()
                        .map(String::from)
                });
        }
        "recycle_bin" => {
            let mut info = SHQUERYRBINFO {
                cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
                ..Default::default()
            };
            let _ = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) };
            st.rb_items = info.i64NumItems;
            st.rb_mb = info.i64Size as f64 / (1024.0 * 1024.0);
        }
        _ => {}
    }
}

fn draw_widget_body(
    pm: &mut tiny_skia::PixmapMut<'_>,
    cfg: &IndepWidgetCfg,
    st: &mut InteractiveState,
    d: f32,
    hover_mix: f32,
    ptr: (f32, f32),
    spot_hover: Option<u32>,
    glass: Option<&Pixmap>,
) {
    let (w, h) = (cfg.w as f32 * d, cfg.h as f32 * d);
    let pad = 12.0 * d;
    let cw = (w - 2.0 * pad).max(40.0);
    let he = 1.0 - (1.0 - hover_mix.clamp(0.0, 1.0)).powi(3);
    st.spots.clear();
    refresh_telemetry(cfg, st);

    let media_now = if cfg.kind == "music_player" || cfg.kind == "now_playing" {
        crate::widget_data::current_media()
    } else {
        None
    };

    // Real wallpaper-refracting Liquid Glass backdrop when available, with calibrated readability veil.
    let (bg_a, border_a, base_rgb): (u8, u8, (u8, u8, u8)) = match cfg.material.as_str() {
        "solid" => ((245.0 * cfg.opacity) as u8, 0x35, (0x1D, 0x1E, 0x22)),
        "clear" => ((76.0 * cfg.opacity) as u8, 0x64, (0x14, 0x18, 0x22)),
        "frosted" => ((124.0 * cfg.opacity) as u8, 0x52, (0x1E, 0x22, 0x2A)),
        _ => ((92.0 * cfg.opacity) as u8, 0x6E, (0x14, 0x18, 0x24)), // true liquid glass
    };
    let rad = (cfg.radius * d).min(w.min(h) / 2.2);
    if let Some(body_p) = gfx::rrect(1.0, 1.0, w - 2.0, h - 2.0, rad) {
        if let Some(g_pm) = glass.filter(|_| cfg.material != "solid") {
            pm.draw_pixmap(
                0,
                0,
                g_pm.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let veil_base = if glass.is_some() && cfg.material != "solid" {
            bg_a
        } else {
            match cfg.material.as_str() {
                "solid" => bg_a,
                "clear" => ((115.0 * cfg.opacity) as u8).max(bg_a),
                "frosted" => ((192.0 * cfg.opacity) as u8).max(bg_a),
                _ => ((164.0 * cfg.opacity) as u8).max(bg_a),
            }
        };
        let lift = (14.0 + 18.0 * he).round() as u8;
        let top_c = (
            base_rgb.0.saturating_add(lift),
            base_rgb.1.saturating_add(lift),
            base_rgb.2.saturating_add(lift + 6),
            veil_base.saturating_add((16.0 * he) as u8),
        );
        let bot_c = (
            base_rgb.0.saturating_sub(4),
            base_rgb.1.saturating_sub(4),
            base_rgb.2.saturating_sub(2),
            veil_base.saturating_add((22.0 * he) as u8),
        );
        if let Some(lg) = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(w * 0.25, h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(top_c.2, top_c.1, top_c.0, top_c.3)),
                GradientStop::new(1.0, Color::from_rgba8(bot_c.2, bot_c.1, bot_c.0, bot_c.3)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            pm.fill_path(
                &body_p,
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
        // Adaptive Ambient Glass wash behind Music Player / Now Playing synced to artwork colours.
        if let Some(m) = media_now
            .as_ref()
            .filter(|m| m.has_art_color && cfg.material != "solid")
        {
            let (r1, g1, b1) = m.accent;
            let (r2, g2, b2) = m.accent2;
            let aa = (54.0 + 30.0 * he).round().min(98.0) as u8;
            if let Some(ag) = LinearGradient::new(
                Point::from_xy(0.0, 0.0),
                Point::from_xy(w, h),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(b1, g1, r1, aa)),
                    GradientStop::new(1.0, Color::from_rgba8(b2, g2, r2, (aa as f32 * 0.65) as u8)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                pm.fill_path(
                    &body_p,
                    &Paint {
                        anti_alias: true,
                        shader: ag,
                        ..Default::default()
                    },
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        // Subtle top specular meniscus + silky cursor-tracking radial Liquid Glass hover bloom
        if cfg.material != "solid" {
            if let (Some(sh_p), Some(sh_g)) = (
                gfx::rrect(
                    2.5 * d,
                    2.0 * d,
                    (w - 5.0 * d).max(2.0),
                    (h * 0.36).max(18.0 * d),
                    (rad - 1.5 * d).max(2.0),
                ),
                LinearGradient::new(
                    Point::from_xy(0.0, 2.0 * d),
                    Point::from_xy(0.0, (h * 0.38).max(20.0 * d)),
                    vec![
                        GradientStop::new(
                            0.0,
                            Color::from_rgba8(
                                255,
                                255,
                                255,
                                ((36.0 + 28.0 * he) * cfg.opacity).round().min(108.0) as u8,
                            ),
                        ),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ),
            ) {
                pm.fill_path(
                    &sh_p,
                    &Paint {
                        anti_alias: true,
                        shader: sh_g,
                        ..Default::default()
                    },
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if he > 0.008 {
                let (px, py) = ((ptr.0 * d).clamp(0.0, w), (ptr.1 * d).clamp(0.0, h));
                let gr = w.max(h) * 0.68;
                let ga = (66.0 * he * cfg.opacity).round().min(96.0) as u8;
                if let Some(rg) = RadialGradient::new(
                    Point::from_xy(px, py),
                    Point::from_xy(px, py),
                    gr,
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, ga)),
                        GradientStop::new(
                            0.42,
                            Color::from_rgba8(255, 255, 255, (ga as f32 * 0.42) as u8),
                        ),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    pm.fill_path(
                        &body_p,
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
            }
        }
        // Dual-rim Fresnel border that smoothly illuminates on cursor hover
        let ba = (border_a as f32 + 86.0 * he).round().min(230.0) as u8;
        if let Some(rim_g) = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(0.0, h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, ba)),
                GradientStop::new(
                    0.45,
                    Color::from_rgba8(255, 255, 255, (ba as f32 * 0.30) as u8),
                ),
                GradientStop::new(
                    1.0,
                    Color::from_rgba8(255, 255, 255, (ba as f32 * 0.56).round().max(24.0) as u8),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            pm.stroke_path(
                &body_p,
                &Paint {
                    anti_alias: true,
                    shader: rim_g,
                    ..Default::default()
                },
                &Stroke {
                    width: (1.15 + 0.5 * he) * d,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }

    // Tiny header lock indicator when locked
    if cfg.locked {
        draw_glyph(
            pm,
            '\u{E72E}',
            w - 16.0 * d,
            14.0 * d,
            10.0 * d,
            (255, 195, 60, 220),
        );
    }
    // Corner resize pip when unlocked (illuminates cleanly on hover)
    if !cfg.locked {
        let pip_a = (62.0 + 130.0 * he).round().min(210.0) as u8;
        let ps = (4.8 + 1.2 * he) * d;
        fill_rrect(
            pm,
            w - 14.5 * d,
            h - 14.5 * d,
            ps,
            ps,
            ps / 2.0,
            (255, 255, 255, pip_a),
        );
    }

    let hov = |id: u32| spot_hover == Some(id);

    let now = unsafe { GetLocalTime() };
    let white = (245, 246, 250, 255);
    let muted = (165, 172, 185, 255);
    let accent = (10, 132, 255, 255);
    let green = (48, 209, 88, 255);
    let orange = (255, 159, 10, 255);

    match cfg.kind.as_str() {
        "digital_clock" => {
            draw_str(pm, "CLOCK", pad, pad, 9.5 * d, 700, orange, cw);
            let time = if cfg.compact {
                format!("{:02}:{:02}", now.wHour, now.wMinute)
            } else {
                format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
            };
            draw_str(
                pm,
                &time,
                pad,
                pad + 20.0 * d,
                (if cfg.compact { 30.0 } else { 25.0 }) * d,
                700,
                white,
                cw,
            );
            let date = format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay);
            draw_str(pm, &date, pad, h - 24.0 * d, 11.0 * d, 500, muted, cw);
        }
        "world_clock" => {
            draw_str(pm, "WORLD CLOCK", pad, pad, 9.5 * d, 700, accent, cw);
            let utc = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
            let zones = [("UTC", 0i32), ("LON", 0), ("NYC", -5), ("TYO", 9)];
            let mut ry = pad + 18.0 * d;
            for (name, off) in zones {
                let hr = (utc.wHour as i32 + off).rem_euclid(24);
                draw_str(pm, name, pad, ry, 11.0 * d, 600, muted, cw * 0.4);
                draw_str(
                    pm,
                    &format!("{hr:02}:{:02}", utc.wMinute),
                    pad + cw * 0.48,
                    ry,
                    12.0 * d,
                    700,
                    white,
                    cw * 0.5,
                );
                ry += 20.0 * d;
            }
        }
        "calendar" => {
            let months = [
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
            let mname = months[(now.wMonth.saturating_sub(1) as usize).min(11)];
            draw_str(
                pm,
                &format!("{mname} {}", now.wYear),
                pad,
                pad,
                11.5 * d,
                700,
                (255, 69, 58, 255),
                cw,
            );
            let days = ["S", "M", "T", "W", "T", "F", "S"];
            let cell = (cw / 7.0).max(16.0 * d);
            for (i, dn) in days.iter().enumerate() {
                draw_str(
                    pm,
                    dn,
                    pad + i as f32 * cell + 3.0 * d,
                    pad + 20.0 * d,
                    9.5 * d,
                    700,
                    muted,
                    cell,
                );
            }
            let days_in_month = match now.wMonth {
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                4 | 6 | 9 | 11 => 30,
                _ => {
                    if (now.wYear % 4 == 0 && now.wYear % 100 != 0) || now.wYear % 400 == 0 {
                        29
                    } else {
                        28
                    }
                }
            };
            // Approximate day-of-week of 1st from current wDayOfWeek & wDay
            let first_dow = (now.wDayOfWeek as i32 - (now.wDay as i32 - 1)).rem_euclid(7) as usize;
            let mut ry = pad + 38.0 * d;
            for day in 1..=days_in_month {
                let slot = first_dow + (day - 1) as usize;
                let col = slot % 7;
                let row = slot / 7;
                let dx = pad + col as f32 * cell;
                let dy = ry + row as f32 * (20.0 * d);
                if day == now.wDay as u32 {
                    fill_rrect(
                        pm,
                        dx - 2.0 * d,
                        dy - 1.0 * d,
                        19.0 * d,
                        17.0 * d,
                        8.5 * d,
                        (255, 69, 58, 240),
                    );
                }
                draw_str(
                    pm,
                    &format!("{day}"),
                    dx + 2.0 * d,
                    dy,
                    10.0 * d,
                    if day == now.wDay as u32 { 700 } else { 400 },
                    white,
                    cell,
                );
            }
            let _ = &mut ry;
        }
        "calendar_events" => {
            draw_str(
                pm,
                "UPCOMING EVENTS",
                pad,
                pad,
                9.5 * d,
                700,
                (255, 69, 58, 255),
                cw,
            );
            if st.events_lines.is_empty() {
                draw_str(
                    pm,
                    "No events yet.",
                    pad,
                    pad + 24.0 * d,
                    11.5 * d,
                    500,
                    muted,
                    cw,
                );
                draw_str(
                    pm,
                    "Add lines to events.txt",
                    pad,
                    pad + 44.0 * d,
                    10.0 * d,
                    400,
                    (130, 138, 150, 220),
                    cw,
                );
            } else {
                for (i, l) in st.events_lines.iter().enumerate() {
                    draw_str(
                        pm,
                        l,
                        pad,
                        pad + (24.0 + i as f32 * 22.0) * d,
                        11.0 * d,
                        500,
                        white,
                        cw,
                    );
                }
            }
        }
        "weather" | "weather_forecast" => {
            draw_str(
                pm,
                if cfg.kind == "weather" {
                    "WEATHER"
                } else {
                    "FORECAST"
                },
                pad,
                pad,
                9.5 * d,
                700,
                accent,
                cw,
            );
            let city = if cfg.custom_path.trim().is_empty() {
                "London"
            } else {
                cfg.custom_path.trim()
            };
            let (wx, _) = crate::widget_data::weather(city);
            if let Some(Ok(wx)) = wx {
                draw_str(
                    pm,
                    &format!("{:.0}°", wx.temp),
                    pad,
                    pad + 18.0 * d,
                    28.0 * d,
                    700,
                    white,
                    cw,
                );
                draw_str(pm, &wx.place, pad, pad + 56.0 * d, 12.0 * d, 600, white, cw);
                draw_str(
                    pm,
                    &format!("H:{:.0}° L:{:.0}° · {:.1}mm", wx.hi, wx.lo, wx.precip),
                    pad,
                    pad + 76.0 * d,
                    10.5 * d,
                    400,
                    muted,
                    cw,
                );
            } else {
                draw_str(
                    pm,
                    "Fetching weather…",
                    pad,
                    pad + 32.0 * d,
                    11.5 * d,
                    400,
                    muted,
                    cw,
                );
            }
        }
        "music_player" => {
            if let Some(m) = media_now.as_ref() {
                let art_h = (48.0 * d).min(h - 2.0 * pad - 34.0 * d).max(36.0 * d);
                let wide_thumb = m
                    .art
                    .as_ref()
                    .is_some_and(|img| img.width() as f32 / img.height().max(1) as f32 > 1.25);
                let art_w = if wide_thumb {
                    (art_h * 1.42).min(cw * 0.44).max(art_h)
                } else {
                    art_h
                };
                let ax = pad;
                let ay = pad;
                if let Some(art) = m.art.as_ref() {
                    if let Some(rounded) = gfx::round_media_art(
                        art.as_ref(),
                        art_w.round().max(1.0) as u32,
                        art_h.round().max(1.0) as u32,
                        9.0 * d,
                    ) {
                        pm.draw_pixmap(
                            ax.round() as i32,
                            ay.round() as i32,
                            rounded.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                    }
                } else {
                    fill_rrect(pm, ax, ay, art_w, art_h, 9.0 * d, (78, 82, 92, 200));
                    draw_glyph(
                        pm,
                        '\u{E8D6}',
                        ax + art_w / 2.0,
                        ay + art_h / 2.0,
                        18.0 * d,
                        (220, 224, 232, 235),
                    );
                }
                stroke_rrect(
                    pm,
                    ax,
                    ay,
                    art_w,
                    art_h,
                    9.0 * d,
                    1.0 * d,
                    (255, 255, 255, if m.has_art_color { 75 } else { 42 }),
                );
                let tx = ax + art_w + 10.0 * d;
                let tw = (w - tx - pad).max(40.0);
                let label_c = if m.has_art_color {
                    (m.accent.0, m.accent.1, m.accent.2, 255)
                } else {
                    muted
                };
                draw_str(
                    pm,
                    if m.playing { "NOW PLAYING" } else { "PAUSED" },
                    tx,
                    ay,
                    8.5 * d,
                    700,
                    label_c,
                    tw,
                );
                draw_str(pm, &m.title, tx, ay + 13.0 * d, 12.5 * d, 700, white, tw);
                draw_str(pm, &m.artist, tx, ay + 30.0 * d, 10.5 * d, 400, muted, tw);
                if let Some(prog) = m.progress {
                    let py = h - 42.0 * d;
                    fill_rrect(pm, pad, py, cw, 3.5 * d, 1.75 * d, (255, 255, 255, 42));
                    let pc = if m.has_art_color {
                        (m.accent.0, m.accent.1, m.accent.2, 245)
                    } else {
                        white
                    };
                    fill_rrect(
                        pm,
                        pad,
                        py,
                        (cw * prog.clamp(0.0, 1.0)).max(3.5 * d),
                        3.5 * d,
                        1.75 * d,
                        pc,
                    );
                }
                let by = h - 32.0 * d;
                let btns = [
                    (1u32, '\u{E892}', w / 2.0 - 44.0 * d),
                    (2, if m.playing { '\u{E769}' } else { '\u{E768}' }, w / 2.0),
                    (3, '\u{E893}', w / 2.0 + 44.0 * d),
                ];
                for (id, g, cx) in btns {
                    let is_h = hov(id);
                    let bw = if is_h { 33.0 * d } else { 30.0 * d };
                    let bh = if is_h { 26.0 * d } else { 24.0 * d };
                    let bg = if id == 2 && m.has_art_color {
                        (
                            m.accent.0,
                            m.accent.1,
                            m.accent.2,
                            if is_h { 245 } else { 190 },
                        )
                    } else if is_h {
                        (255, 255, 255, 92)
                    } else {
                        (255, 255, 255, if id == 2 { 55 } else { 28 })
                    };
                    fill_rrect(
                        pm,
                        cx - bw / 2.0,
                        by - (bh - 24.0 * d) / 2.0,
                        bw,
                        bh,
                        bh / 2.0,
                        bg,
                    );
                    if is_h {
                        stroke_rrect(
                            pm,
                            cx - bw / 2.0,
                            by - (bh - 24.0 * d) / 2.0,
                            bw,
                            bh,
                            bh / 2.0,
                            1.0 * d,
                            (255, 255, 255, 130),
                        );
                    }
                    draw_glyph(pm, g, cx, by + 12.0 * d, 12.0 * d, white);
                    st.spots
                        .push((id, cx - 16.5 * d, by - 1.0 * d, 33.0 * d, 26.0 * d));
                }
            } else {
                draw_str(pm, "NOW PLAYING", pad, pad, 9.5 * d, 700, muted, cw);
                draw_str(
                    pm,
                    "Not Playing",
                    pad,
                    pad + 30.0 * d,
                    12.5 * d,
                    500,
                    muted,
                    cw,
                );
            }
        }
        "cpu_monitor" => {
            draw_str(pm, "CPU MONITOR", pad, pad, 9.5 * d, 700, accent, cw);
            draw_str(
                pm,
                &format!("{:.0}%", st.cpu_pct),
                pad,
                pad + 18.0 * d,
                24.0 * d,
                700,
                white,
                cw,
            );
            let gy = h - 38.0 * d;
            fill_rrect(pm, pad, gy, cw, 26.0 * d, 6.0 * d, (0, 0, 0, 55));
            let bw = (cw - 6.0 * d) / 24.0;
            for (i, &p) in st.cpu_hist.iter().enumerate() {
                let bh = (20.0 * d) * (p / 100.0).clamp(0.08, 1.0);
                fill_rrect(
                    pm,
                    pad + 3.0 * d + i as f32 * bw,
                    gy + 23.0 * d - bh,
                    (bw - 1.5 * d).max(2.0),
                    bh,
                    1.5 * d,
                    accent,
                );
            }
        }
        "ram_monitor" => {
            let frac = (st.ram_pct / 100.0).clamp(0.0, 1.0);
            draw_str(pm, "RAM MONITOR", pad, pad, 9.5 * d, 700, green, cw);
            draw_str(
                pm,
                &format!("{:.0}%", st.ram_pct),
                pad,
                pad + 18.0 * d,
                24.0 * d,
                700,
                white,
                cw,
            );
            draw_str(
                pm,
                &format!("{:.1} / {:.1} GB", st.ram_used_gb, st.ram_tot_gb),
                pad,
                pad + 52.0 * d,
                10.5 * d,
                500,
                muted,
                cw,
            );
            let by = h - 22.0 * d;
            fill_rrect(pm, pad, by, cw, 8.0 * d, 4.0 * d, (255, 255, 255, 32));
            fill_rrect(
                pm,
                pad,
                by,
                (cw * frac).max(8.0 * d),
                8.0 * d,
                4.0 * d,
                green,
            );
        }
        "gpu_monitor" => {
            draw_str(
                pm,
                "GPU MONITOR",
                pad,
                pad,
                9.5 * d,
                700,
                (191, 90, 242, 255),
                cw,
            );
            draw_str(
                pm,
                "Sensor via Power",
                pad,
                pad + 24.0 * d,
                12.0 * d,
                600,
                white,
                cw,
            );
            draw_str(
                pm,
                "Open Battery flyout for NVML GPU watts",
                pad,
                pad + 46.0 * d,
                9.5 * d,
                400,
                muted,
                cw,
            );
        }
        "network_speed" => {
            draw_str(
                pm,
                "NETWORK STATUS",
                pad,
                pad,
                9.5 * d,
                700,
                (100, 210, 255, 255),
                cw,
            );
            draw_str(
                pm,
                &st.net_txt,
                pad,
                pad + 26.0 * d,
                12.5 * d,
                600,
                white,
                cw,
            );
            draw_str(
                pm,
                "Live Wi-Fi / LAN status",
                pad,
                pad + 50.0 * d,
                10.0 * d,
                400,
                muted,
                cw,
            );
        }
        "storage_monitor" => {
            draw_str(pm, "STORAGE", pad, pad, 9.5 * d, 700, accent, cw);
            let mut ry = pad + 22.0 * d;
            for &(letter, frac, free_gb) in st.drives_cache.iter().take(3) {
                draw_str(
                    pm,
                    &format!("{letter}: {free_gb:.0} GB free"),
                    pad,
                    ry,
                    10.5 * d,
                    600,
                    white,
                    cw,
                );
                fill_rrect(
                    pm,
                    pad,
                    ry + 16.0 * d,
                    cw,
                    6.0 * d,
                    3.0 * d,
                    (255, 255, 255, 30),
                );
                fill_rrect(
                    pm,
                    pad,
                    ry + 16.0 * d,
                    (cw * frac).max(6.0 * d),
                    6.0 * d,
                    3.0 * d,
                    accent,
                );
                ry += 32.0 * d;
            }
        }
        "battery_ring" => {
            // Bold circular battery ring matching the user's screenshot ("100%" + "Plugged In")
            let b = crate::fly_battery::quick_status();
            let pct = if b.present {
                b.percent.clamp(0, 100) as f32
            } else {
                100.0
            };
            let status = if !b.present {
                "AC Power"
            } else if b.charging {
                "Charging"
            } else if b.on_ac {
                "Plugged In"
            } else {
                "On Battery"
            };
            let ring_col = if !b.present || b.on_ac || b.charging || pct >= 50.0 {
                (48, 224, 96, 255)
            } else if pct >= 20.0 {
                (255, 184, 56, 255)
            } else {
                (255, 75, 75, 255)
            };
            let cx = w / 2.0;
            let cy = h * 0.44;
            let r = (w.min(h) * 0.29).max(32.0 * d);
            let sw = (10.0 * d).max(6.0);
            if let Some(track) = PathBuilder::from_circle(cx, cy, r) {
                let mut tp = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                tp.set_color(Color::from_rgba8(255, 255, 255, 36));
                pm.stroke_path(
                    &track,
                    &tp,
                    &Stroke {
                        width: sw,
                        ..Default::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
            let sweep = (pct / 100.0) * std::f32::consts::TAU;
            if sweep > 0.02 {
                let mut pb = PathBuilder::new();
                let steps = 48;
                for i in 0..=steps {
                    let a = -std::f32::consts::FRAC_PI_2 + sweep * (i as f32 / steps as f32);
                    let px = cx + r * a.cos();
                    let py = cy + r * a.sin();
                    if i == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
                if let Some(arc) = pb.finish() {
                    let mut ap = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    ap.set_color(Color::from_rgba8(ring_col.2, ring_col.1, ring_col.0, 255));
                    pm.stroke_path(
                        &arc,
                        &ap,
                        &Stroke {
                            width: sw,
                            line_cap: LineCap::Round,
                            ..Default::default()
                        },
                        Transform::identity(),
                        None,
                    );
                }
            }
            let pct_s = format!("{:.0}%", pct);
            let pf = Font {
                face: gfx::ui_face(),
                px: (24.0 * d) as i32,
                weight: 700,
            };
            let (tw, th) = gfx::measure(&pct_s, pf);
            draw_str(
                pm,
                &pct_s,
                cx - tw as f32 / 2.0,
                cy - th as f32 / 2.0,
                24.0 * d,
                700,
                white,
                r * 1.9,
            );
            let sf = Font {
                face: gfx::ui_face(),
                px: (12.5 * d) as i32,
                weight: 600,
            };
            let (sw_t, _) = gfx::measure(status, sf);
            draw_str(
                pm,
                status,
                cx - sw_t as f32 / 2.0,
                cy + r + 16.0 * d,
                12.5 * d,
                600,
                (240, 245, 255, 235),
                cw,
            );
        }
        "cpu_ram_graph" => {
            draw_str(
                pm,
                "CPU & RAM",
                pad + 2.0 * d,
                pad,
                12.0 * d,
                700,
                white,
                cw * 0.45,
            );
            let info = format!("CPU {:.0}%  ·  RAM {:.0}%", st.cpu_pct, st.ram_pct);
            let ifont = Font {
                face: gfx::ui_face(),
                px: (11.5 * d) as i32,
                weight: 600,
            };
            let (iw, _) = gfx::measure(&info, ifont);
            draw_str(
                pm,
                &info,
                w - pad - iw as f32,
                pad + 1.0 * d,
                11.5 * d,
                600,
                (238, 242, 250, 235),
                cw * 0.6,
            );

            let gx = pad;
            let gy = pad + 26.0 * d;
            let gw = cw;
            let gh = (h - gy - pad).max(48.0 * d);
            fill_rrect(pm, gx, gy, gw, gh, 10.0 * d, (255, 255, 255, 18));

            let draw_area =
                |pm: &mut tiny_skia::PixmapMut<'_>, hist: &[f32], rgb: (u8, u8, u8), fill_a: u8| {
                    if hist.len() < 2 {
                        return;
                    }
                    let step = gw / (hist.len().saturating_sub(1) as f32).max(1.0);
                    let mut area = PathBuilder::new();
                    let mut line = PathBuilder::new();
                    area.move_to(gx, gy + gh);
                    for (i, &val) in hist.iter().enumerate() {
                        let px = gx + i as f32 * step;
                        let py = gy + gh - (gh * (val.clamp(2.0, 100.0) / 100.0));
                        area.line_to(px, py);
                        if i == 0 {
                            line.move_to(px, py);
                        } else {
                            line.line_to(px, py);
                        }
                    }
                    area.line_to(gx + (hist.len() - 1) as f32 * step, gy + gh);
                    area.close();
                    if let Some(ap) = area.finish() {
                        let mut paint = Paint {
                            anti_alias: true,
                            ..Default::default()
                        };
                        paint.set_color(Color::from_rgba8(rgb.2, rgb.1, rgb.0, fill_a));
                        pm.fill_path(&ap, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                    if let Some(lp) = line.finish() {
                        let mut paint = Paint {
                            anti_alias: true,
                            ..Default::default()
                        };
                        paint.set_color(Color::from_rgba8(rgb.2, rgb.1, rgb.0, 240));
                        pm.stroke_path(
                            &lp,
                            &paint,
                            &Stroke {
                                width: 2.2 * d,
                                line_cap: LineCap::Round,
                                ..Default::default()
                            },
                            Transform::identity(),
                            None,
                        );
                    }
                };
            // RAM purple area behind, CPU blue area in front (matching screenshot)
            draw_area(pm, &st.ram_hist, (191, 90, 242), 54);
            draw_area(pm, &st.cpu_hist, (28, 148, 255), 72);
        }
        "uptime" => {
            let secs =
                unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
            let days = secs / 86400;
            let hrs = (secs % 86400) / 3600;
            let mins = (secs % 3600) / 60;
            draw_str(
                pm,
                "Uptime",
                pad + 2.0 * d,
                pad,
                13.0 * d,
                700,
                (124, 224, 232, 255),
                cw,
            );
            let main = if days > 0 {
                format!("{days}d {hrs}h")
            } else {
                format!("{hrs}h {mins}m")
            };
            let mf = Font {
                face: gfx::ui_face(),
                px: (30.0 * d) as i32,
                weight: 700,
            };
            let (mw, mh) = gfx::measure(&main, mf);
            draw_str(
                pm,
                &main,
                (w - mw as f32) / 2.0,
                (h - mh as f32) / 2.0,
                30.0 * d,
                700,
                white,
                cw,
            );
            let sub = if days == 0 {
                "Started today".to_string()
            } else {
                format!("Started {days}d ago")
            };
            let sf = Font {
                face: gfx::ui_face(),
                px: (11.5 * d) as i32,
                weight: 500,
            };
            let (sw_t, _) = gfx::measure(&sub, sf);
            draw_str(
                pm,
                &sub,
                (w - sw_t as f32) / 2.0,
                h - pad - 18.0 * d,
                11.5 * d,
                500,
                muted,
                cw,
            );
        }
        "system_bars" => {
            draw_str(pm, "System", pad + 2.0 * d, pad, 13.0 * d, 700, white, cw);
            let rows: [(&str, f32, (u8, u8, u8, u8)); 3] = [
                ("CPU", st.cpu_pct, (20, 140, 255, 255)),
                ("Memory", st.ram_pct, (191, 90, 242, 255)),
                ("Disk C:", st.disk_pct, (255, 168, 28, 255)),
            ];
            for (i, (label, pct, col)) in rows.iter().enumerate() {
                let ry = pad + (34.0 + i as f32 * 44.0) * d;
                draw_str(
                    pm,
                    label,
                    pad + 2.0 * d,
                    ry,
                    11.5 * d,
                    600,
                    (238, 242, 250, 235),
                    cw * 0.6,
                );
                let ps = format!("{:.0}%", pct);
                let pf = Font {
                    face: gfx::ui_face(),
                    px: (11.5 * d) as i32,
                    weight: 700,
                };
                let (pw_t, _) = gfx::measure(&ps, pf);
                draw_str(
                    pm,
                    &ps,
                    w - pad - pw_t as f32,
                    ry,
                    11.5 * d,
                    700,
                    white,
                    cw * 0.4,
                );
                let by = ry + 19.0 * d;
                fill_rrect(pm, pad, by, cw, 6.5 * d, 3.25 * d, (255, 255, 255, 42));
                fill_rrect(
                    pm,
                    pad,
                    by,
                    (cw * (pct.clamp(0.0, 100.0) / 100.0)).max(6.5 * d),
                    6.5 * d,
                    3.25 * d,
                    *col,
                );
            }
        }
        "now_playing" => {
            draw_str(
                pm,
                "NOW PLAYING",
                pad + 2.0 * d,
                pad,
                11.5 * d,
                700,
                (240, 244, 252, 230),
                cw,
            );
            if let Some(m) = media_now.as_ref() {
                let ax = pad + 2.0 * d;
                let ay = pad + 28.0 * d;
                let asz = (h - ay - pad - 12.0 * d).clamp(48.0, 88.0);
                if let Some(art) = m.art.as_ref() {
                    if let Some(rounded) = gfx::round_media_art(
                        art.as_ref(),
                        asz.round().max(1.0) as u32,
                        asz.round().max(1.0) as u32,
                        10.0 * d,
                    ) {
                        pm.draw_pixmap(
                            ax.round() as i32,
                            ay.round() as i32,
                            rounded.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                    }
                } else {
                    fill_rrect(pm, ax, ay, asz, asz, 10.0 * d, (255, 255, 255, 28));
                    draw_glyph(
                        pm,
                        '\u{E8D6}',
                        ax + asz / 2.0,
                        ay + asz / 2.0,
                        24.0 * d,
                        (255, 255, 255, 190),
                    );
                }
                stroke_rrect(
                    pm,
                    ax,
                    ay,
                    asz,
                    asz,
                    10.0 * d,
                    1.0 * d,
                    (255, 255, 255, if m.has_art_color { 76 } else { 42 }),
                );
                let tx = ax + asz + 14.0 * d;
                let tw = (w - tx - pad).max(40.0);
                draw_str(pm, &m.title, tx, ay + 12.0 * d, 14.5 * d, 700, white, tw);
                draw_str(pm, &m.artist, tx, ay + 34.0 * d, 12.0 * d, 500, muted, tw);
                draw_str(
                    pm,
                    if m.playing { "Playing" } else { "Paused" },
                    tx,
                    ay + 54.0 * d,
                    10.5 * d,
                    500,
                    (124, 224, 232, 225),
                    tw,
                );
            } else {
                draw_glyph(
                    pm,
                    '\u{E8D6}',
                    w / 2.0,
                    h * 0.54,
                    34.0 * d,
                    (240, 244, 252, 165),
                );
                let np = "Not Playing";
                let nf = Font {
                    face: gfx::ui_face(),
                    px: (13.0 * d) as i32,
                    weight: 600,
                };
                let (nw, _) = gfx::measure(np, nf);
                draw_str(
                    pm,
                    np,
                    (w - nw as f32) / 2.0,
                    h * 0.75,
                    13.0 * d,
                    600,
                    (240, 244, 252, 220),
                    cw,
                );
            }
        }
        "battery_dashboard" => {
            let b = crate::fly_battery::quick_status();
            draw_str(pm, "BATTERY", pad, pad, 9.5 * d, 700, green, cw);
            if !b.present {
                draw_str(
                    pm,
                    "AC Power",
                    pad,
                    pad + 26.0 * d,
                    16.0 * d,
                    700,
                    white,
                    cw,
                );
                draw_str(
                    pm,
                    "No battery present",
                    pad,
                    pad + 52.0 * d,
                    10.5 * d,
                    400,
                    muted,
                    cw,
                );
            } else {
                draw_str(
                    pm,
                    &format!("{}%", b.percent),
                    pad,
                    pad + 18.0 * d,
                    26.0 * d,
                    700,
                    white,
                    cw,
                );
                let s = if b.charging {
                    "Charging"
                } else if b.on_ac {
                    "Plugged in"
                } else {
                    "On battery"
                };
                draw_str(pm, s, pad, pad + 54.0 * d, 11.0 * d, 500, muted, cw);
                fill_rrect(
                    pm,
                    pad,
                    h - 22.0 * d,
                    cw,
                    8.0 * d,
                    4.0 * d,
                    (255, 255, 255, 32),
                );
                fill_rrect(
                    pm,
                    pad,
                    h - 22.0 * d,
                    (cw * b.percent as f32 / 100.0).max(8.0 * d),
                    8.0 * d,
                    4.0 * d,
                    green,
                );
            }
        }
        "quick_notes" => {
            draw_str(
                pm,
                "QUICK NOTES",
                pad,
                pad,
                9.5 * d,
                700,
                (255, 214, 10, 255),
                cw,
            );
            let txt = st
                .notes_first
                .as_deref()
                .unwrap_or("Click to open Quick Notes (Ctrl+Alt+N)");
            draw_str(pm, txt, pad, pad + 24.0 * d, 11.5 * d, 400, white, cw);
            st.spots.push((10, 0.0, 22.0 * d, w, h - 22.0 * d));
        }
        "photo_frame" => {
            if cfg.custom_path.is_empty() && !st.photo_path.is_empty() {
                st.photo_path.clear();
                st.photo_pm = None;
            } else if !cfg.custom_path.is_empty() && st.photo_path != cfg.custom_path {
                st.photo_path = cfg.custom_path.clone();
                st.photo_pm = gfx::image_file(&st.photo_path, 512).map(Arc::new);
            }
            if let Some(img) = st.photo_pm.as_ref() {
                let sx = w / img.width() as f32;
                let sy = h / img.height() as f32;
                let sc = sx.max(sy);
                let tx = (w - img.width() as f32 * sc) / 2.0;
                let ty = (h - img.height() as f32 * sc) / 2.0;
                let clip = tiny_skia::Mask::new(pm.width(), pm.height()).and_then(|mut m| {
                    if let Some(p) = gfx::rrect(1.0, 1.0, w - 2.0, h - 2.0, rad) {
                        m.fill_path(&p, FillRule::Winding, true, Transform::identity());
                    }
                    Some(m)
                });
                pm.draw_pixmap(
                    0,
                    0,
                    img.as_ref().as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..Default::default()
                    },
                    Transform::from_scale(sc, sc).post_translate(tx, ty),
                    clip.as_ref(),
                );
                stroke_rrect(
                    pm,
                    1.0,
                    1.0,
                    w - 2.0,
                    h - 2.0,
                    rad,
                    (1.15 + 0.45 * he) * d,
                    (255, 255, 255, (92.0 + 90.0 * he).round().min(210.0) as u8),
                );
            } else {
                draw_str(pm, "PHOTO FRAME", pad, pad, 9.5 * d, 700, muted, cw);
                draw_str(
                    pm,
                    "Right-click to choose an image",
                    pad,
                    h / 2.0 - 8.0 * d,
                    11.0 * d,
                    500,
                    muted,
                    cw,
                );
            }
        }
        "stopwatch" => {
            let ms = st.sw_accum_ms + st.sw_started.map_or(0, |t| t.elapsed().as_millis() as u64);
            let secs = ms / 1000;
            draw_str(
                pm,
                "STOPWATCH",
                pad,
                pad,
                9.5 * d,
                700,
                (255, 214, 10, 255),
                cw,
            );
            draw_str(
                pm,
                &format!("{:02}:{:02}", secs / 60, secs % 60),
                pad,
                pad + 20.0 * d,
                26.0 * d,
                700,
                white,
                cw,
            );
            let by = h - 36.0 * d;
            let bw2 = (cw - 8.0 * d) / 2.0;
            let c1 = if st.sw_running { orange } else { green };
            let c1 = if hov(20) {
                (
                    c1.0.saturating_add(24),
                    c1.1.saturating_add(24),
                    c1.2.saturating_add(24),
                    255,
                )
            } else {
                c1
            };
            fill_rrect(pm, pad, by, bw2, 24.0 * d, 6.0 * d, c1);
            if hov(20) {
                stroke_rrect(
                    pm,
                    pad,
                    by,
                    bw2,
                    24.0 * d,
                    6.0 * d,
                    1.0 * d,
                    (255, 255, 255, 135),
                );
            }
            draw_str(
                pm,
                if st.sw_running { "Pause" } else { "Start" },
                pad + 14.0 * d,
                by + 5.0 * d,
                10.5 * d,
                700,
                white,
                60.0 * d,
            );
            st.spots.push((20, pad, by, bw2, 24.0 * d));
            let rx = pad + (cw + 8.0 * d) / 2.0;
            fill_rrect(
                pm,
                rx,
                by,
                bw2,
                24.0 * d,
                6.0 * d,
                (255, 255, 255, if hov(21) { 82 } else { 38 }),
            );
            if hov(21) {
                stroke_rrect(
                    pm,
                    rx,
                    by,
                    bw2,
                    24.0 * d,
                    6.0 * d,
                    1.0 * d,
                    (255, 255, 255, 120),
                );
            }
            draw_str(
                pm,
                "Reset",
                rx + 14.0 * d,
                by + 5.0 * d,
                10.5 * d,
                700,
                white,
                60.0 * d,
            );
            st.spots.push((21, rx, by, bw2, 24.0 * d));
        }
        "timer" | "focus_session" => {
            let is_focus = cfg.kind == "focus_session";
            let (running, started, left) = if is_focus {
                (st.fc_running, st.fc_started, st.fc_left)
            } else {
                (st.tm_running, st.tm_started, st.tm_left)
            };
            let rem = if running {
                left.saturating_sub(started.map_or(0, |t| t.elapsed().as_secs()))
            } else {
                left
            };
            draw_str(
                pm,
                if is_focus { "FOCUS SESSION" } else { "TIMER" },
                pad,
                pad,
                9.5 * d,
                700,
                (255, 69, 58, 255),
                cw,
            );
            draw_str(
                pm,
                &format!("{:02}:{:02}", rem / 60, rem % 60),
                pad,
                pad + 20.0 * d,
                26.0 * d,
                700,
                white,
                cw,
            );
            let by = h - 36.0 * d;
            let (sid1, sid2) = if is_focus {
                (30u32, 31u32)
            } else {
                (25u32, 26u32)
            };
            let bw2 = (cw - 8.0 * d) / 2.0;
            let c1 = if running { orange } else { accent };
            let c1 = if hov(sid1) {
                (
                    c1.0.saturating_add(24),
                    c1.1.saturating_add(24),
                    c1.2.saturating_add(24),
                    255,
                )
            } else {
                c1
            };
            fill_rrect(pm, pad, by, bw2, 24.0 * d, 6.0 * d, c1);
            if hov(sid1) {
                stroke_rrect(
                    pm,
                    pad,
                    by,
                    bw2,
                    24.0 * d,
                    6.0 * d,
                    1.0 * d,
                    (255, 255, 255, 135),
                );
            }
            draw_str(
                pm,
                if running { "Pause" } else { "Start" },
                pad + 14.0 * d,
                by + 5.0 * d,
                10.5 * d,
                700,
                white,
                60.0 * d,
            );
            st.spots.push((sid1, pad, by, bw2, 24.0 * d));
            let rx = pad + (cw + 8.0 * d) / 2.0;
            fill_rrect(
                pm,
                rx,
                by,
                bw2,
                24.0 * d,
                6.0 * d,
                (255, 255, 255, if hov(sid2) { 82 } else { 38 }),
            );
            if hov(sid2) {
                stroke_rrect(
                    pm,
                    rx,
                    by,
                    bw2,
                    24.0 * d,
                    6.0 * d,
                    1.0 * d,
                    (255, 255, 255, 120),
                );
            }
            draw_str(
                pm,
                "Reset",
                rx + 14.0 * d,
                by + 5.0 * d,
                10.5 * d,
                700,
                white,
                60.0 * d,
            );
            st.spots.push((sid2, rx, by, bw2, 24.0 * d));
        }
        "calculator" => {
            draw_str(pm, "CALC", pad, pad, 9.0 * d, 700, orange, cw);
            let disp = if st.calc_expr.is_empty() {
                if st.calc_out.is_empty() {
                    "0"
                } else {
                    &st.calc_out
                }
            } else {
                &st.calc_expr
            };
            fill_rrect(
                pm,
                pad,
                pad + 18.0 * d,
                cw,
                30.0 * d,
                6.0 * d,
                (0, 0, 0, 75),
            );
            draw_str(
                pm,
                disp,
                pad + 8.0 * d,
                pad + 24.0 * d,
                15.0 * d,
                700,
                white,
                cw - 16.0 * d,
            );
            let keys = [
                ["7", "8", "9", "/"],
                ["4", "5", "6", "*"],
                ["1", "2", "3", "-"],
                ["C", "0", "=", "+"],
            ];
            let bw = (cw - 12.0 * d) / 4.0;
            let bh = ((h - (pad + 60.0 * d) - 18.0 * d) / 4.0).max(24.0 * d);
            for (r, row) in keys.iter().enumerate() {
                for (c, lbl) in row.iter().enumerate() {
                    let bx = pad + c as f32 * (bw + 4.0 * d);
                    let by = pad + 56.0 * d + r as f32 * (bh + 4.0 * d);
                    let sid = 100 + (r * 4 + c) as u32;
                    let is_h = hov(sid);
                    let col = if c == 3 || *lbl == "=" {
                        if is_h {
                            (255, 185, 60, 255)
                        } else {
                            orange
                        }
                    } else if *lbl == "C" {
                        (120, 120, 130, if is_h { 235 } else { 190 })
                    } else {
                        (255, 255, 255, if is_h { 84 } else { 38 })
                    };
                    fill_rrect(pm, bx, by, bw, bh, 6.0 * d, col);
                    if is_h {
                        stroke_rrect(pm, bx, by, bw, bh, 6.0 * d, 0.9 * d, (255, 255, 255, 130));
                    }
                    draw_str(
                        pm,
                        lbl,
                        bx + bw / 2.0 - 4.0 * d,
                        by + bh / 2.0 - 7.0 * d,
                        12.0 * d,
                        700,
                        white,
                        bw,
                    );
                    st.spots.push((sid, bx, by, bw, bh));
                }
            }
        }
        "system_info" => {
            let mut si = SYSTEM_INFO::default();
            unsafe {
                GetSystemInfo(&mut si);
            }
            let mut ms = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            let _ = unsafe { GlobalMemoryStatusEx(&mut ms) };
            let up_mins = unsafe { GetTickCount64() } / 60_000;
            let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into());
            draw_str(
                pm,
                "SYSTEM INFO",
                pad,
                pad,
                9.5 * d,
                700,
                (100, 210, 255, 255),
                cw,
            );
            draw_str(pm, &host, pad, pad + 22.0 * d, 12.0 * d, 700, white, cw);
            draw_str(
                pm,
                &format!("Logical CPUs: {}", si.dwNumberOfProcessors),
                pad,
                pad + 44.0 * d,
                10.5 * d,
                400,
                muted,
                cw,
            );
            draw_str(
                pm,
                &format!(
                    "RAM: {:.1} GB total",
                    ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0)
                ),
                pad,
                pad + 62.0 * d,
                10.5 * d,
                400,
                muted,
                cw,
            );
            draw_str(
                pm,
                &format!("Uptime: {}h {:02}m", up_mins / 60, up_mins % 60),
                pad,
                pad + 80.0 * d,
                10.5 * d,
                400,
                muted,
                cw,
            );
        }
        "recycle_bin" => {
            draw_str(pm, "RECYCLE BIN", pad, pad, 9.5 * d, 700, muted, cw);
            draw_str(
                pm,
                &format!("{} items", st.rb_items),
                pad,
                pad + 22.0 * d,
                20.0 * d,
                700,
                white,
                cw,
            );
            draw_str(
                pm,
                &format!("{:.1} MB · Click to open", st.rb_mb),
                pad,
                pad + 52.0 * d,
                10.0 * d,
                400,
                muted,
                cw,
            );
            st.spots.push((40, 0.0, 22.0 * d, w, h - 22.0 * d));
        }
        "media_queue" => {
            draw_str(
                pm,
                "MEDIA PLAYERS",
                pad,
                pad,
                9.5 * d,
                700,
                (255, 55, 95, 255),
                cw,
            );
            let sess = crate::widget_data::media_sessions();
            if sess.is_empty() {
                draw_str(
                    pm,
                    "No active media apps",
                    pad,
                    pad + 28.0 * d,
                    11.5 * d,
                    400,
                    muted,
                    cw,
                );
            } else {
                for (i, s) in sess.iter().take(4).enumerate() {
                    let ry = pad + (24.0 + i as f32 * 28.0) * d;
                    let sid = 50 + i as u32;
                    let is_h = hov(sid);
                    fill_rrect(
                        pm,
                        pad,
                        ry,
                        cw,
                        24.0 * d,
                        6.0 * d,
                        (
                            255,
                            255,
                            255,
                            if is_h {
                                74
                            } else if s.playing {
                                42
                            } else {
                                20
                            },
                        ),
                    );
                    if is_h {
                        stroke_rrect(
                            pm,
                            pad,
                            ry,
                            cw,
                            24.0 * d,
                            6.0 * d,
                            0.9 * d,
                            (255, 255, 255, 110),
                        );
                    }
                    let tag = if s.playing { "▶ " } else { "" };
                    let label = if s.title.is_empty() {
                        format!("{tag}{}", s.display_name)
                    } else {
                        format!("{tag}{} — {}", s.display_name, s.title)
                    };
                    draw_str(
                        pm,
                        &label,
                        pad + 8.0 * d,
                        ry + 5.0 * d,
                        10.5 * d,
                        600,
                        white,
                        cw - 16.0 * d,
                    );
                    st.spots.push((sid, pad, ry, cw, 24.0 * d));
                }
            }
        }
        _ => {
            draw_str(pm, lib_name(&cfg.kind), pad, pad, 12.0 * d, 700, white, cw);
        }
    }
    let _ = (PathBuilder::new(), LineCap::Round); // suppress unused warnings cleanly
}

impl WinWidget {
    fn compute_glass_key(&self) -> (i32, i32, i32, i32, u32, u32, u8) {
        let mat = match self.cfg.material.as_str() {
            "clear" => 1,
            "frosted" => 2,
            "solid" => 3,
            _ => 0,
        };
        (
            self.cfg.x,
            self.cfg.y,
            self.cfg.w,
            self.cfg.h,
            (self.cfg.radius * 10.0).round() as u32,
            (self.cfg.opacity * 100.0).round() as u32,
            mat,
        )
    }

    fn build_glass(&mut self) {
        let key = self.compute_glass_key();
        self.glass_key = key;
        self.wp_sig = gfx::wallpaper_sig();
        if self.cfg.material == "solid" {
            self.glass = None;
            return;
        }
        let (w, h) = ((self.cfg.w as u32).max(1), (self.cfg.h as u32).max(1));
        let (sw, sh) = unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN) as u32,
                GetSystemMetrics(SM_CYSCREEN) as u32,
            )
        };
        let blur_r: f32 = match self.cfg.material.as_str() {
            "clear" => 8.0,
            "frosted" => 28.0,
            _ => 22.0,
        };
        let pad = blur_r.ceil().max(4.0) as i32;
        let (pw, ph) = ((w as i32 + 2 * pad) as u32, (h as i32 + 2 * pad) as u32);
        let Some(mut padded) = Pixmap::new(pw, ph) else {
            self.glass = None;
            return;
        };
        match gfx::wallpaper(sw, sh) {
            Some(full) => padded.draw_pixmap(
                -self.cfg.x + pad,
                -self.cfg.y + pad,
                full.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            ),
            None => padded.fill(Color::from_rgba8(0x28, 0x2C, 0x38, 0xFF)),
        }
        gfx::blur_clamp(&mut padded, blur_r);
        let Some(mut under) = Pixmap::new(w, h) else {
            self.glass = None;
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
        let rad = self.cfg.radius.min((w.min(h) as f32) / 2.2);
        let mut out = Pixmap::new(w, h);
        if let (Some(dst), Some((g, gx, gy))) = (
            out.as_mut(),
            gfx::liquid_glass(
                &under,
                1.0,
                1.0,
                (w as f32 - 2.0).max(1.0),
                (h as f32 - 2.0).max(1.0),
                rad,
                14.0,
                (0.0, 0.0),
                (0.0, 0.0),
            ),
        ) {
            dst.draw_pixmap(
                gx,
                gy,
                g.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        self.glass = out;
    }

    fn render(&mut self) {
        let w = (self.cfg.w as u32).max(1);
        let h = (self.cfg.h as u32).max(1);
        // Only rebuild the blurred wallpaper glass when idle (never during active drag/resize).
        if self.drag.is_none() && self.cfg.material != "solid" {
            let need_glass = self.glass.is_none() || self.compute_glass_key() != self.glass_key;
            if need_glass {
                self.build_glass();
            }
        }
        if self
            .surface
            .as_ref()
            .is_none_or(|(sw, sh, _)| *sw != w || *sh != h)
        {
            self.surface = Surface::new(w, h).map(|s| (w, h, s));
        }
        let Some((_, _, sf)) = self.surface.as_mut() else {
            return;
        };
        let mut pm = sf.pixmap();
        pm.fill(Color::TRANSPARENT);
        let cfg = self.cfg.clone();
        let hm = self.hover_mix;
        let ptr = self.sptr;
        let sh = self.spot_hover;
        let glass_ref = if self.drag.is_some() {
            None
        } else {
            self.glass.as_ref()
        };
        // Isolate any unexpected widget drawing panic so one widget never crashes MacDock.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Surface bitmap is exact `cfg.w × cfg.h` pixels, so draw at `d = 1.0`.
            draw_widget_body(&mut pm, &cfg, &mut self.state, 1.0, hm, ptr, sh, glass_ref);
        }));
        drop(pm);
        sf.present(self.hwnd, self.cfg.x, self.cfg.y);
    }

    fn sync_hover_timer(&mut self) {
        let target = if self.hover { 1.0 } else { 0.0 };
        let ptr_moving = self.hover
            && ((self.sptr.0 - self.ptr.0).abs() > 0.4 || (self.sptr.1 - self.ptr.1).abs() > 0.4);
        let want = (self.hover_mix - target).abs() > 0.008 || ptr_moving;
        if want == self.hover_anim {
            return;
        }
        self.hover_anim = want;
        unsafe {
            if want {
                SetTimer(self.hwnd, TIMER_HOVER, 16, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_HOVER);
            }
        }
    }

    fn hit_test_mode(&self, lx: i32, ly: i32) -> DragMode {
        let (w, h) = (self.cfg.w, self.cfg.h);
        if lx < CORNER_SZ && ly < CORNER_SZ {
            DragMode::ResizeTL
        } else if lx >= w - CORNER_SZ && ly < CORNER_SZ {
            DragMode::ResizeTR
        } else if lx < CORNER_SZ && ly >= h - CORNER_SZ {
            DragMode::ResizeBL
        } else if lx >= w - CORNER_SZ && ly >= h - CORNER_SZ {
            DragMode::ResizeBR
        } else {
            DragMode::Move
        }
    }

    fn handle_spot(&mut self, id: u32) {
        match id {
            1 => crate::widget_data::media_cmd(0),
            2 => crate::widget_data::media_cmd(1),
            3 => crate::widget_data::media_cmd(2),
            10 => crate::push(crate::Ev::Notes),
            20 => {
                if self.state.sw_running {
                    self.state.sw_accum_ms += self
                        .state
                        .sw_started
                        .map_or(0, |t| t.elapsed().as_millis() as u64);
                    self.state.sw_started = None;
                    self.state.sw_running = false;
                } else {
                    self.state.sw_started = Some(Instant::now());
                    self.state.sw_running = true;
                }
            }
            21 => {
                self.state.sw_running = false;
                self.state.sw_started = None;
                self.state.sw_accum_ms = 0;
            }
            25 => {
                if self.state.tm_running {
                    self.state.tm_left = self
                        .state
                        .tm_left
                        .saturating_sub(self.state.tm_started.map_or(0, |t| t.elapsed().as_secs()));
                    self.state.tm_started = None;
                    self.state.tm_running = false;
                } else {
                    if self.state.tm_left == 0 {
                        self.state.tm_left = self.state.tm_target.max(300);
                    }
                    self.state.tm_started = Some(Instant::now());
                    self.state.tm_running = true;
                }
            }
            26 => {
                self.state.tm_running = false;
                self.state.tm_started = None;
                self.state.tm_left = self.state.tm_target.max(300);
            }
            30 => {
                if self.state.fc_running {
                    self.state.fc_left = self
                        .state
                        .fc_left
                        .saturating_sub(self.state.fc_started.map_or(0, |t| t.elapsed().as_secs()));
                    self.state.fc_started = None;
                    self.state.fc_running = false;
                } else {
                    if self.state.fc_left == 0 {
                        self.state.fc_left = 1500;
                    }
                    self.state.fc_started = Some(Instant::now());
                    self.state.fc_running = true;
                }
            }
            31 => {
                self.state.fc_running = false;
                self.state.fc_started = None;
                self.state.fc_left = 1500;
            }
            40 => crate::shell::launch("shell:RecycleBinFolder"),
            50..=59 => {
                let idx = (id - 50) as usize;
                if let Some(s) = crate::widget_data::media_sessions().get(idx) {
                    crate::widget_data::set_preferred_media_app(&s.app_id);
                    config::save_key("MediaPreferredApp", json!(s.app_id));
                }
            }
            100..=115 => {
                let keys = [
                    "7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "C", "0", "=", "+",
                ];
                let k = keys[(id - 100) as usize];
                match k {
                    "C" => {
                        self.state.calc_expr.clear();
                        self.state.calc_out.clear();
                    }
                    "=" => {
                        if let Some(val) = crate::spotlight::calc(&self.state.calc_expr) {
                            self.state.calc_out = if val.fract().abs() < 1e-9 {
                                format!("{val:.0}")
                            } else {
                                format!("{val:.4}")
                            };
                            self.state.calc_expr = self.state.calc_out.clone();
                        }
                    }
                    _ => self.state.calc_expr.push_str(k),
                }
            }
            _ => {}
        }
        self.render();
    }

    #[allow(dead_code)]
    fn show_context_menu(&mut self) {
        // Superseded by `show_context_menu_unlocked` to prevent RefCell re-entrancy crashes.
    }
}

fn show_context_menu_unlocked(
    id: u64,
    hwnd: HWND,
    kind: &str,
    locked: bool,
    always_on_top: bool,
    compact: bool,
    material: &str,
) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |mid: usize, lbl: &str, checked: bool| {
            let w = crate::shell::wide(lbl);
            let _ = AppendMenuW(
                menu,
                if checked {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                },
                mid,
                PCWSTR(w.as_ptr()),
            );
        };
        add(
            1,
            if locked {
                "Unlock Widget"
            } else {
                "Lock Widget"
            },
            locked,
        );
        add(2, "Always on Top", always_on_top);
        add(
            3,
            if compact {
                "Expanded Mode"
            } else {
                "Compact Mode"
            },
            compact,
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(10, "Material: Liquid Glass", material == "liquid");
        add(11, "Material: Frosted", material == "frosted");
        add(12, "Material: Clear", material == "clear");
        add(13, "Material: Solid", material == "solid");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(20, "Duplicate", false);
        add(21, "Bring to Front", false);
        add(22, "Reset Size", false);
        if kind == "photo_frame" {
            add(23, "Choose Photo…", false);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(99, "Remove Widget", false);
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        )
        .0;
        let _ = DestroyMenu(menu);
        match choice {
            1 => toggle_lock(id),
            2 => toggle_topmost(id),
            3 => {
                MANAGER.with(|m| {
                    if let Some(wg) = m.borrow_mut().get_mut(&id) {
                        wg.cfg.compact = !wg.cfg.compact;
                        wg.render();
                    }
                });
                persist_from_manager();
            }
            10 => set_material(id, "liquid"),
            11 => set_material(id, "frosted"),
            12 => set_material(id, "clear"),
            13 => set_material(id, "solid"),
            20 => duplicate_widget(id),
            21 => {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            22 => {
                let (_, _, dw, dh) = WIDGET_LIB.iter().find(|k| k.0 == kind).copied().unwrap_or((
                    "digital_clock",
                    "",
                    200,
                    130,
                ));
                MANAGER.with(|m| {
                    if let Some(wg) = m.borrow_mut().get_mut(&id) {
                        wg.cfg.w = dw;
                        wg.cfg.h = dh;
                        wg.render();
                    }
                });
                persist_from_manager();
            }
            23 => {
                if let Some(p) = pick_image_file(hwnd) {
                    MANAGER.with(|m| {
                        if let Some(wg) = m.borrow_mut().get_mut(&id) {
                            wg.cfg.custom_path = p;
                            wg.render();
                        }
                    });
                    persist_from_manager();
                }
            }
            99 => remove_widget(id),
            _ => {}
        }
    }
}

fn pick_image_file(owner: HWND) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
    };
    let mut buf = [0u16; 512];
    let filter: Vec<u16> =
        "Images (*.png;*.jpg;*.jpeg;*.bmp)\0*.png;*.jpg;*.jpeg;*.bmp\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    } else {
        None
    }
}

fn finish_drag(id: u64) {
    let mut moved = false;
    MANAGER.with(|m| {
        let Ok(mut map) = m.try_borrow_mut() else {
            return;
        };
        if let Some(wg) = map.get_mut(&id) {
            if wg.drag.take().is_some() {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let (cx, cy) = clamp_to_monitor(wg.cfg.x, wg.cfg.y, wg.cfg.w, wg.cfg.h);
                wg.cfg.x = cx;
                wg.cfg.y = cy;
                wg.glass = None;
                unsafe {
                    let after = if wg.cfg.always_on_top {
                        HWND_TOPMOST
                    } else {
                        HWND_BOTTOM
                    };
                    let _ =
                        SetWindowPos(wg.hwnd, after, cx, cy, wg.cfg.w, wg.cfg.h, SWP_NOACTIVATE);
                }
                wg.render();
                moved = true;
            }
        }
    });
    if moved {
        persist_from_manager();
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let id = HWND_MAP.with(|hm| {
        hm.try_borrow()
            .ok()
            .and_then(|map| map.get(&(h.0 as isize)).copied())
    });
    let Some(id) = id else {
        return DefWindowProcW(h, msg, w, l);
    };
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER if w.0 == TIMER_TICK => {
            if !PAUSED.get() {
                let cur_sig = gfx::wallpaper_sig();
                MANAGER.with(|m| {
                    let Ok(mut map) = m.try_borrow_mut() else { return };
                    if let Some(wg) = map.get_mut(&id) {
                        if wg.cfg.material != "solid" && wg.glass.is_some() && wg.wp_sig != cur_sig {
                            gfx::forget_desktop();
                            wg.glass = None;
                        }
                        wg.render();
                    }
                });
            }
            return LRESULT(0);
        }
        WM_TIMER if w.0 == TIMER_HOVER => {
            MANAGER.with(|m| {
                let Ok(mut map) = m.try_borrow_mut() else { return };
                if let Some(wg) = map.get_mut(&id) {
                    let target = if wg.hover { 1.0 } else { 0.0 };
                    let diff = target - wg.hover_mix;
                    if diff.abs() <= 0.012 {
                        wg.hover_mix = target;
                    } else {
                        wg.hover_mix += diff * 0.22;
                    }
                    // Fluid inertia tracking so specular bloom glides smoothly like liquid glass.
                    let dx = wg.ptr.0 - wg.sptr.0;
                    let dy = wg.ptr.1 - wg.sptr.1;
                    if dx.abs() <= 0.4 {
                        wg.sptr.0 = wg.ptr.0;
                    } else {
                        wg.sptr.0 += dx * 0.28;
                    }
                    if dy.abs() <= 0.4 {
                        wg.sptr.1 = wg.ptr.1;
                    } else {
                        wg.sptr.1 += dy * 0.28;
                    }
                    wg.render();
                    wg.sync_hover_timer();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            MANAGER.with(|m| {
                let Ok(mut map) = m.try_borrow_mut() else { return };
                if let Some(wg) = map.get_mut(&id) {
                    wg.tracking = false;
                    wg.hover = false;
                    wg.spot_hover = None;
                    wg.sync_hover_timer();
                    wg.render();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let lx = (l.0 & 0xFFFF) as i16 as i32;
            let ly = ((l.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut hit_spot = None;
            MANAGER.with(|m| {
                let Ok(mut map) = m.try_borrow_mut() else { return };
                if let Some(wg) = map.get_mut(&id) {
                    if let Some(&(sid, _, _, _, _)) = wg.state.spots.iter().find(|&&(_, x, y, sw, sh)| {
                        lx as f32 >= x && (lx as f32) < x + sw && ly as f32 >= y && (ly as f32) < y + sh
                    }) {
                        hit_spot = Some(sid);
                    } else if !wg.cfg.locked {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let rect = RECT { left: wg.cfg.x, top: wg.cfg.y, right: wg.cfg.x + wg.cfg.w, bottom: wg.cfg.y + wg.cfg.h };
                        wg.drag = Some((wg.hit_test_mode(lx, ly), pt, rect));
                        let _ = SetCapture(h);
                    }
                }
            });
            if let Some(sid) = hit_spot {
                MANAGER.with(|m| {
                    let Ok(mut map) = m.try_borrow_mut() else { return };
                    if let Some(wg) = map.get_mut(&id) {
                        wg.handle_spot(sid);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let lx = (l.0 & 0xFFFF) as i16 as f32;
            let ly = ((l.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut drop_now = false;
            MANAGER.with(|m| {
                let Ok(mut map) = m.try_borrow_mut() else { return };
                if let Some(wg) = map.get_mut(&id) {
                    if !wg.tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        wg.tracking = true;
                        // Seed smoothed pointer at entry spot so bloom opens under the cursor instead of flying from center.
                        if wg.hover_mix < 0.05 {
                            wg.sptr = (lx, ly);
                        }
                    }
                    wg.ptr = (lx, ly);
                    wg.hover = true;
                    if let Some((mode, start_pt, start_r)) = wg.drag {
                        if w.0 & 0x0001 == 0 {
                            drop_now = true;
                            return;
                        }
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let dx = pt.x - start_pt.x;
                        let dy = pt.y - start_pt.y;
                        let g = wg.cfg.snap_grid;
                        let resized = !matches!(mode, DragMode::Move);
                        match mode {
                            DragMode::Move => {
                                wg.cfg.x = snap(start_r.left + dx, g);
                                wg.cfg.y = snap(start_r.top + dy, g);
                            }
                            DragMode::ResizeBR => {
                                wg.cfg.w = (start_r.right - start_r.left + dx).clamp(130, 640);
                                wg.cfg.h = (start_r.bottom - start_r.top + dy).clamp(90, 560);
                            }
                            DragMode::ResizeBL => {
                                let nw = (start_r.right - start_r.left - dx).clamp(130, 640);
                                wg.cfg.x = start_r.right - nw;
                                wg.cfg.w = nw;
                                wg.cfg.h = (start_r.bottom - start_r.top + dy).clamp(90, 560);
                            }
                            DragMode::ResizeTR => {
                                let nh = (start_r.bottom - start_r.top - dy).clamp(90, 560);
                                wg.cfg.y = start_r.bottom - nh;
                                wg.cfg.h = nh;
                                wg.cfg.w = (start_r.right - start_r.left + dx).clamp(130, 640);
                            }
                            DragMode::ResizeTL => {
                                let nw = (start_r.right - start_r.left - dx).clamp(130, 640);
                                let nh = (start_r.bottom - start_r.top - dy).clamp(90, 560);
                                wg.cfg.x = start_r.right - nw;
                                wg.cfg.y = start_r.bottom - nh;
                                wg.cfg.w = nw;
                                wg.cfg.h = nh;
                            }
                        }
                        let _ = SetWindowPos(h, HWND::default(), wg.cfg.x, wg.cfg.y, wg.cfg.w, wg.cfg.h, SWP_NOZORDER | SWP_NOACTIVATE);
                        if resized {
                            wg.render();
                        } else if let Some((_, _, sf)) = wg.surface.as_mut() {
                            sf.present(wg.hwnd, wg.cfg.x, wg.cfg.y);
                        }
                    } else {
                        let new_spot = wg.state.spots.iter().find(|&&(_, x, y, sw, sh)| {
                            lx >= x && lx < x + sw && ly >= y && ly < y + sh
                        }).map(|s| s.0);
                        let spot_changed = new_spot != wg.spot_hover;
                        wg.spot_hover = new_spot;
                        wg.sync_hover_timer();
                        let due = wg.last_hover_paint.is_none_or(|t| t.elapsed().as_millis() >= 16);
                        if spot_changed || (!wg.hover_anim && due) {
                            wg.last_hover_paint = Some(Instant::now());
                            wg.render();
                        }
                    }
                }
            });
            if drop_now {
                finish_drag(id);
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED | WM_LBUTTONUP => {
            finish_drag(id);
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            // Copy widget fields and DROP the MANAGER RefCell borrow BEFORE TrackPopupMenu!
            let snap = MANAGER.with(|m| {
                m.try_borrow().ok().and_then(|map| {
                    map.get(&id).map(|wg| (
                        wg.hwnd,
                        wg.cfg.kind.clone(),
                        wg.cfg.locked,
                        wg.cfg.always_on_top,
                        wg.cfg.compact,
                        wg.cfg.material.clone(),
                    ))
                })
            });
            if let Some((whwnd, kind, locked, always_on_top, compact, material)) = snap {
                show_context_menu_unlocked(id, whwnd, &kind, locked, always_on_top, compact, &material);
            }
            return LRESULT(0);
        }
        WM_SETTINGCHANGE if w.0 == 0x14 /* SPI_SETDESKWALLPAPER */ => {
            gfx::forget_desktop();
            MANAGER.with(|m| {
                let Ok(mut map) = m.try_borrow_mut() else { return };
                if let Some(wg) = map.get_mut(&id) {
                    wg.glass = None;
                    wg.render();
                }
            });
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            MANAGER.with(|m| {
                let Ok(mut map) = m.try_borrow_mut() else { return };
                if let Some(wg) = map.get_mut(&id) {
                    wg.glass = None;
                }
            });
            rescue_offscreen();
        }
        _ => {}
    }
    DefWindowProcW(h, msg, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_library_has_all_27_kinds() {
        assert_eq!(WIDGET_LIB.len(), 27);
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "digital_clock"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "battery_ring"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "cpu_ram_graph"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "uptime"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "system_bars"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "now_playing"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "media_queue"));
        assert!(WIDGET_LIB.iter().any(|k| k.0 == "recycle_bin"));
    }

    #[test]
    fn empty_or_invalid_json_spawns_no_default_widgets() {
        // Never touch the user's real independent_widgets.json from unit tests!
        assert!(IndepWidgetCfg::from_json(&json!({})).is_none());
        let parsed: Vec<IndepWidgetCfg> = serde_json::from_str::<Value>("[]")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .filter_map(IndepWidgetCfg::from_json)
            .collect();
        assert!(parsed.is_empty());
    }

    #[test]
    fn snap_and_config_round_trip() {
        assert_eq!(snap(14, 12), 12);
        assert_eq!(snap(20, 12), 24);
        let c = IndepWidgetCfg::default_new(7, "calculator", 100, 120);
        let back = IndepWidgetCfg::from_json(&c.to_json()).unwrap();
        assert_eq!(back.id, 7);
        assert_eq!(back.kind, "calculator");
        assert_eq!((back.x, back.y), (100, 120));
    }

    #[test]
    #[ignore]
    fn indep_widget_hover_snapshot() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let w = 580u32;
        let h = 190u32;
        let mut pm = Pixmap::new(w, h).unwrap();
        let bg = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(w as f32, h as f32),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(0xAA, 0x62, 0x26, 255)),
                GradientStop::new(1.0, Color::from_rgba8(0x46, 0x7A, 0xB8, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        pm.fill_rect(
            tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(),
            &Paint {
                shader: bg,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );

        // Resting stopwatch vs hovered stopwatch with Play button illuminated
        for (ox, hm, sh) in [(24i32, 0.0f32, None), (290, 1.0, Some(20u32))] {
            let mut card = Pixmap::new(260, 140).unwrap();
            let mut c_mut = card.as_mut();
            let cfg = IndepWidgetCfg::default_new(1, "stopwatch", 0, 0);
            let mut cfg2 = cfg;
            cfg2.w = 240;
            cfg2.h = 135;
            let mut st = InteractiveState::default();
            draw_widget_body(&mut c_mut, &cfg2, &mut st, 1.0, hm, (96.0, 52.0), sh, None);
            pm.draw_pixmap(
                ox,
                26,
                card.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let path = format!(r"{}/target/indep_hover.png", env!("CARGO_MANIFEST_DIR"));
        assert!(gfx::save_png(&path, w, h, pm.data()));
    }
}
