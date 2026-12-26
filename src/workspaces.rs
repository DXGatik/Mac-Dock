//! Workspace Memory (MacDock V0.7).
//!
//! Saves and restores Study, Work, Gaming, Entertainment, and Custom workspaces:
//! captures supported non-elevated window rects, dock profile, glass preset, and widget layout.
//! Never terminates or closes running applications.

use serde_json::{json, Value};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, SWP_NOACTIVATE, SWP_NOZORDER, SW_MAXIMIZE, SW_RESTORE,
    WS_EX_TOOLWINDOW,
};

use crate::config::{self, Config};

pub const PRESETS: [&str; 4] = ["work", "study", "gaming", "entertainment"];

#[derive(Clone, Debug)]
struct WinSnap {
    exe: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    maximized: bool,
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub name: String,
    pub profile: String,
    pub glass_preset: String,
    pub auto_hide: bool,
    pub dnd: bool,
    windows: Vec<WinSnap>,
}

fn path() -> String {
    format!("{}\\workspaces.json", config::dir())
}

pub fn load_all() -> Vec<Workspace> {
    let raw = std::fs::read_to_string(path()).ok();
    let Some(Value::Array(arr)) = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
        return PRESETS
            .iter()
            .map(|n| Workspace {
                name: n.to_string(),
                profile: if *n == "gaming" {
                    "gaming"
                } else if *n == "study" {
                    "study"
                } else {
                    "work"
                }
                .into(),
                glass_preset: if *n == "gaming" { "solid" } else { "liquid" }.into(),
                auto_hide: *n == "gaming",
                dnd: matches!(*n, "gaming" | "study"),
                windows: Vec::new(),
            })
            .collect();
    };
    arr.into_iter()
        .filter_map(|v| {
            let wins = v
                .get("windows")
                .and_then(Value::as_array)
                .map(|ws| {
                    ws.iter()
                        .filter_map(|w| {
                            Some(WinSnap {
                                exe: w.get("exe")?.as_str()?.to_string(),
                                x: w.get("x")?.as_i64()? as i32,
                                y: w.get("y")?.as_i64()? as i32,
                                w: w.get("w")?.as_i64()? as i32,
                                h: w.get("h")?.as_i64()? as i32,
                                maximized: w.get("max").and_then(Value::as_bool).unwrap_or(false),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(Workspace {
                name: v.get("name")?.as_str()?.to_string(),
                profile: v
                    .get("profile")
                    .and_then(Value::as_str)
                    .unwrap_or("work")
                    .into(),
                glass_preset: v
                    .get("glass_preset")
                    .and_then(Value::as_str)
                    .unwrap_or("liquid")
                    .into(),
                auto_hide: v.get("auto_hide").and_then(Value::as_bool).unwrap_or(false),
                dnd: v.get("dnd").and_then(Value::as_bool).unwrap_or(false),
                windows: wins,
            })
        })
        .collect()
}

fn save_all(list: &[Workspace]) {
    let _ = std::fs::create_dir_all(config::dir());
    let arr: Vec<Value> = list
        .iter()
        .map(|ws| {
            let wins: Vec<Value> = ws
                .windows
                .iter()
                .map(|w| json!({ "exe": w.exe, "x": w.x, "y": w.y, "w": w.w, "h": w.h, "max": w.maximized }))
                .collect();
            json!({
                "name": ws.name,
                "profile": ws.profile,
                "glass_preset": ws.glass_preset,
                "auto_hide": ws.auto_hide,
                "dnd": ws.dnd,
                "windows": wins,
            })
        })
        .collect();
    if let Ok(txt) = serde_json::to_string_pretty(&Value::Array(arr)) {
        let _ = std::fs::write(path(), txt);
    }
}

fn capture_windows() -> Vec<WinSnap> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return BOOL(1);
        }
        if GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize != 0 {
            return BOOL(1);
        }
        let pid = crate::shell::window_pid(h);
        if pid == std::process::id() {
            return BOOL(1);
        }
        if let Some(exe) = crate::shell::exe_name(pid) {
            if ["explorer.exe", "TextInputHost.exe", "SearchHost.exe"]
                .iter()
                .any(|s| crate::shell::eq_ic(s, &exe))
            {
                return BOOL(1);
            }
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_ok() && r.right - r.left > 120 && r.bottom - r.top > 100
            {
                let out = &mut *(l.0 as *mut Vec<WinSnap>);
                out.push(WinSnap {
                    exe,
                    x: r.left,
                    y: r.top,
                    w: r.right - r.left,
                    h: r.bottom - r.top,
                    maximized: IsZoomed(h).as_bool(),
                });
            }
        }
        BOOL(1)
    }
    let mut out = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut Vec<WinSnap> as isize));
    }
    out.truncate(20);
    out
}

pub fn save_current(name: &str, cfg: &Config) {
    let mut list = load_all();
    let snap = Workspace {
        name: name.to_string(),
        profile: cfg.active_profile.clone(),
        glass_preset: cfg.glass_preset.clone(),
        auto_hide: cfg.auto_hide,
        dnd: cfg.dock_dnd,
        windows: capture_windows(),
    };
    if let Some(existing) = list.iter_mut().find(|w| w.name.eq_ignore_ascii_case(name)) {
        *existing = snap;
    } else {
        list.push(snap);
    }
    save_all(&list);
}

/// Apply workspace preferences and restore matching running windows without closing any app.
/// Returns `(restored_windows, total_saved_windows)`.
pub fn restore(name: &str, cfg: &mut Config) -> (usize, usize) {
    let list = load_all();
    let Some(ws) = list.into_iter().find(|w| w.name.eq_ignore_ascii_case(name)) else {
        return (0, 0);
    };
    cfg.active_profile = ws.profile;
    cfg.glass_preset = ws.glass_preset;
    cfg.auto_hide = ws.auto_hide;
    cfg.dock_dnd = ws.dnd;

    let total = ws.windows.len();
    let mut restored = 0usize;
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        if !IsWindowVisible(h).as_bool() {
            return BOOL(1);
        }
        let pid = crate::shell::window_pid(h);
        if pid == std::process::id() {
            return BOOL(1);
        }
        let (targets, count) = &mut *(l.0 as *mut (&mut Vec<WinSnap>, usize));
        if let Some(exe) = crate::shell::exe_name(pid) {
            if let Some(pos) = targets
                .iter()
                .position(|t| crate::shell::eq_ic(&t.exe, &exe))
            {
                let t = targets.remove(pos);
                if t.maximized {
                    let _ = ShowWindow(h, SW_MAXIMIZE);
                } else {
                    let _ = ShowWindow(h, SW_RESTORE);
                    let _ = SetWindowPos(
                        h,
                        HWND::default(),
                        t.x,
                        t.y,
                        t.w,
                        t.h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                *count += 1;
            }
        }
        BOOL(1)
    }
    let mut targets = ws.windows;
    let mut pack = (&mut targets, 0usize);
    unsafe {
        let _ = EnumWindows(
            Some(cb),
            LPARAM(&mut pack as *mut (&mut Vec<WinSnap>, usize) as isize),
        );
    }
    restored += pack.1;
    (restored, total)
}
