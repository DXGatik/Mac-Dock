//! Multi-Monitor Profiles (MacDock V0.7).
//!
//! Saves and restores named display layout snapshots (monitor layout metadata, dock position,
//! secondary dock setting, and independent widget positions) in `%APPDATA%\MacDock\monitor_profiles.json`.

use serde_json::{json, Value};

use crate::config::{self, Config};

#[derive(Clone, Debug)]
pub struct MonitorProfile {
    pub name: String,
    pub monitors: Vec<String>,
    pub dock_position: String,
    pub secondary_docks: bool,
    pub widgets: Value,
}

fn path() -> String {
    format!("{}\\monitor_profiles.json", config::dir())
}

pub fn load_all() -> Vec<MonitorProfile> {
    let raw = std::fs::read_to_string(path()).ok();
    let Some(Value::Array(arr)) = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
        return Vec::new();
    };
    arr.into_iter()
        .filter_map(|v| {
            Some(MonitorProfile {
                name: v.get("name")?.as_str()?.to_string(),
                monitors: v
                    .get("monitors")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                dock_position: v
                    .get("dock_position")
                    .and_then(Value::as_str)
                    .unwrap_or("bottom")
                    .into(),
                secondary_docks: v
                    .get("secondary_docks")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                widgets: v.get("widgets").cloned().unwrap_or(Value::Array(vec![])),
            })
        })
        .collect()
}

pub fn save_current(name: &str, cfg: &Config) {
    let mut list = load_all();
    let mons: Vec<String> = crate::display::all()
        .into_iter()
        .map(|d| {
            format!(
                "{}x{} ({},{})",
                d.rect.right - d.rect.left,
                d.rect.bottom - d.rect.top,
                d.rect.left,
                d.rect.top
            )
        })
        .collect();
    let widgets_raw =
        std::fs::read_to_string(format!("{}\\independent_widgets.json", config::dir()))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Array(vec![]));
    let prof = MonitorProfile {
        name: name.to_string(),
        monitors: mons,
        dock_position: cfg.dock_position.clone(),
        secondary_docks: cfg.secondary_docks,
        widgets: widgets_raw,
    };
    if let Some(ex) = list.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
        *ex = prof;
    } else {
        list.push(prof);
    }
    let arr: Vec<Value> = list
        .iter()
        .map(|p| {
            json!({
                "name": p.name,
                "monitors": p.monitors,
                "dock_position": p.dock_position,
                "secondary_docks": p.secondary_docks,
                "widgets": p.widgets,
            })
        })
        .collect();
    let _ = std::fs::create_dir_all(config::dir());
    if let Ok(txt) = serde_json::to_string_pretty(&Value::Array(arr)) {
        let _ = std::fs::write(path(), txt);
    }
}

pub fn apply(name: &str, cfg: &mut Config) -> bool {
    let Some(p) = load_all()
        .into_iter()
        .find(|x| x.name.eq_ignore_ascii_case(name))
    else {
        return false;
    };
    cfg.dock_position = p.dock_position;
    cfg.secondary_docks = p.secondary_docks;
    if let Ok(txt) = serde_json::to_string_pretty(&p.widgets) {
        let _ = std::fs::write(format!("{}\\independent_widgets.json", config::dir()), txt);
        crate::indep_widgets::sync_all(&crate::indep_widgets::load_list());
    }
    crate::indep_widgets::rescue_offscreen();
    true
}
