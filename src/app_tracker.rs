//! Local-only Application Time Tracker (MacDock V0.7).
//!
//! Tracks active foreground executable duration (seconds/day) stored locally in
//! `%APPDATA%\MacDock\app_usage.json`. Never reads window titles, document contents, or keystrokes,
//! and never uploads data anywhere.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use serde_json::{json, Map, Value};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::config;

#[derive(Default)]
struct Store {
    days: HashMap<String, HashMap<String, u64>>, // "YYYY-MM-DD" -> exe -> secs
    excluded: Vec<String>,
    paused: bool,
    last_save: Option<Instant>,
    dirty: bool,
}

static TRACKER: LazyLock<Mutex<Store>> = LazyLock::new(|| {
    let mut s = Store::default();
    load_into(&mut s);
    Mutex::new(s)
});

fn path() -> String {
    format!("{}\\app_usage.json", config::dir())
}

fn today_key() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

fn load_into(s: &mut Store) {
    let raw = std::fs::read_to_string(path()).ok();
    let Some(v) = raw.and_then(|txt| serde_json::from_str::<Value>(&txt).ok()) else {
        return;
    };
    if let Some(arr) = v.get("excluded").and_then(Value::as_array) {
        s.excluded = arr
            .iter()
            .filter_map(|x| x.as_str().map(|a| a.to_ascii_lowercase()))
            .collect();
    }
    if let Some(days) = v.get("days").and_then(Value::as_object) {
        for (dk, apps) in days {
            if let Some(map) = apps.as_object() {
                let mut inner = HashMap::new();
                for (app, sec) in map {
                    if let Some(n) = sec.as_u64() {
                        inner.insert(app.clone(), n);
                    }
                }
                s.days.insert(dk.clone(), inner);
            }
        }
    }
}

fn save(s: &mut Store) {
    let _ = std::fs::create_dir_all(config::dir());
    let mut days_obj = Map::new();
    for (dk, apps) in &s.days {
        let mut inner = Map::new();
        for (app, &sec) in apps {
            inner.insert(app.clone(), json!(sec));
        }
        days_obj.insert(dk.clone(), Value::Object(inner));
    }
    let val = json!({ "excluded": s.excluded, "days": days_obj });
    if let Ok(txt) = serde_json::to_string_pretty(&val) {
        let _ = std::fs::write(path(), txt);
    }
    s.dirty = false;
    s.last_save = Some(Instant::now());
}

pub fn category_of(exe: &str) -> &'static str {
    let l = exe.to_ascii_lowercase();
    if ["chrome", "msedge", "brave", "firefox", "opera"]
        .iter()
        .any(|x| l.contains(x))
    {
        "Browser"
    } else if [
        "code",
        "devenv",
        "rust",
        "cargo",
        "wt",
        "powershell",
        "cmd",
        "antigravity",
        "cursor",
    ]
    .iter()
    .any(|x| l.contains(x))
    {
        "Development"
    } else if ["spotify", "vlc", "mpv", "wmplayer", "netflix"]
        .iter()
        .any(|x| l.contains(x))
    {
        "Media"
    } else if ["discord", "telegram", "slack", "teams", "whatsapp"]
        .iter()
        .any(|x| l.contains(x))
    {
        "Chat"
    } else if ["explorer", "taskmgr", "settings", "notepad"]
        .iter()
        .any(|x| l.contains(x))
    {
        "System"
    } else {
        "Other"
    }
}

/// Called once per refresh tick (~1 s). Uses minimal CPU and writes to disk at most every 30 s.
pub fn tick(enabled: bool) {
    if !enabled {
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return;
    }
    let pid = crate::shell::window_pid(fg);
    if pid == std::process::id() {
        return;
    }
    let Some(exe) = crate::shell::exe_name(pid) else {
        return;
    };
    let key = today_key();
    let mut s = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    if s.paused || s.excluded.iter().any(|e| e.eq_ignore_ascii_case(&exe)) {
        return;
    }
    let entry = s.days.entry(key).or_default().entry(exe).or_insert(0);
    *entry += 1;
    s.dirty = true;
    if s.last_save.is_none_or(|t| t.elapsed().as_secs() >= 30) {
        save(&mut s);
    }
}

pub fn set_paused(paused: bool) {
    TRACKER.lock().unwrap_or_else(|e| e.into_inner()).paused = paused;
}

pub fn is_paused() -> bool {
    TRACKER.lock().unwrap_or_else(|e| e.into_inner()).paused
}

pub fn clear_history() {
    let mut s = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    s.days.clear();
    save(&mut s);
}

/// Returns `(exe, secs, category)` sorted descending for today.
pub fn today_summary() -> Vec<(String, u64, &'static str)> {
    let key = today_key();
    let s = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<(String, u64, &'static str)> = s
        .days
        .get(&key)
        .map(|m| {
            m.iter()
                .map(|(k, &v)| (k.clone(), v, category_of(k)))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

/// Returns `(total_week_secs, top_apps)` aggregated across stored days (capped at 7 most recent).
pub fn weekly_summary() -> (u64, Vec<(String, u64, &'static str)>) {
    let s = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let mut keys: Vec<&String> = s.days.keys().collect();
    keys.sort();
    keys.reverse();
    let mut agg: HashMap<String, u64> = HashMap::new();
    for k in keys.into_iter().take(7) {
        if let Some(m) = s.days.get(k) {
            for (app, &sec) in m {
                *agg.entry(app.clone()).or_insert(0) += sec;
            }
        }
    }
    let total: u64 = agg.values().sum();
    let mut out: Vec<(String, u64, &'static str)> = agg
        .into_iter()
        .map(|(k, v)| (k.clone(), v, category_of(&k)))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    (total, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categorizes_common_apps() {
        assert_eq!(category_of("Brave.exe"), "Browser");
        assert_eq!(category_of("Code.exe"), "Development");
        assert_eq!(category_of("Spotify.exe"), "Media");
        assert_eq!(category_of("Discord.exe"), "Chat");
    }
}
