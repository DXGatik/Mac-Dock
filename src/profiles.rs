//! Customizable Dock Profiles: Work, Gaming, Study, Minimal.
//!
//! Each profile adjusts visual density, performance, auto-hide, blur, and Do Not Disturb.
//! Custom snapshots are saved locally under `%APPDATA%\MacDock\profiles.json`.

use serde_json::{json, Map, Value};

use crate::config::{self, Config};

fn path() -> String {
    format!("{}\\profiles.json", config::dir())
}

fn read_store() -> Map<String, Value> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write_store(m: &Map<String, Value>) {
    let _ = std::fs::create_dir_all(config::dir());
    if let Ok(s) = serde_json::to_string_pretty(&Value::Object(m.clone())) {
        let _ = std::fs::write(path(), s);
    }
}

/// Save the user's current dock profile-relevant settings under `name`.
pub fn save_current(name: &str, c: &Config) {
    let mut store = read_store();
    store.insert(
        name.to_string(),
        json!({
            "PerfMode": c.perf_mode,
            "DisableBlur": c.disable_blur,
            "DisableTransparency": c.disable_transparency,
            "AnimIntensity": c.anim_intensity,
            "AutoHide": c.auto_hide,
            "DockIntelliHide": c.dock_intelli_hide,
            "DockDnd": c.dock_dnd,
            "MenuBarAutoHide": c.menu_bar_auto_hide,
            "LiveGlass": c.live_glass,
            "DockOpacity": c.dock_opacity,
            "IconSize": c.icon_size,
            "Magnify": c.magnify,
        }),
    );
    write_store(&store);
}

/// Apply either the user's saved snapshot for `name` or the built-in preset.
pub fn apply(name: &str, c: &mut Config) {
    c.active_profile = if config::PROFILES.contains(&name) {
        name.into()
    } else {
        "work".into()
    };
    let store = read_store();
    if let Some(obj) = store
        .get(c.active_profile.as_str())
        .and_then(Value::as_object)
    {
        if let Some(v) = obj.get("PerfMode").and_then(Value::as_str) {
            if config::PERF_MODES.contains(&v) {
                c.perf_mode = v.into();
            }
        }
        if let Some(v) = obj.get("DisableBlur").and_then(Value::as_bool) {
            c.disable_blur = v;
        }
        if let Some(v) = obj.get("DisableTransparency").and_then(Value::as_bool) {
            c.disable_transparency = v;
        }
        if let Some(v) = obj.get("AnimIntensity").and_then(Value::as_f64) {
            c.anim_intensity = v.clamp(0.25, 1.0);
        }
        if let Some(v) = obj.get("AutoHide").and_then(Value::as_bool) {
            c.auto_hide = v;
        }
        if let Some(v) = obj.get("DockIntelliHide").and_then(Value::as_bool) {
            c.dock_intelli_hide = v;
        }
        if let Some(v) = obj.get("DockDnd").and_then(Value::as_bool) {
            c.dock_dnd = v;
        }
        if let Some(v) = obj.get("MenuBarAutoHide").and_then(Value::as_bool) {
            c.menu_bar_auto_hide = v;
        }
        if let Some(v) = obj.get("LiveGlass").and_then(Value::as_bool) {
            c.live_glass = v;
        }
        if let Some(v) = obj.get("DockOpacity").and_then(Value::as_f64) {
            c.dock_opacity = v.clamp(0.25, 1.0);
        }
        if let Some(v) = obj.get("IconSize").and_then(Value::as_f64) {
            c.icon_size = v.clamp(16.0, 128.0);
        }
        if let Some(v) = obj.get("Magnify").and_then(Value::as_f64) {
            c.magnify = v.clamp(1.0, 3.0);
        }
        return;
    }
    match c.active_profile.as_str() {
        "gaming" => {
            c.perf_mode = "low".into();
            c.disable_blur = true;
            c.auto_hide = true;
            c.dock_dnd = true;
            c.menu_bar_auto_hide = true;
            c.live_glass = false;
            c.anim_intensity = 0.5;
        }
        "study" => {
            c.perf_mode = "balanced".into();
            c.disable_blur = false;
            c.auto_hide = false;
            c.dock_dnd = true;
            c.menu_bar_auto_hide = false;
            c.live_glass = true;
            c.anim_intensity = 0.75;
        }
        "minimal" => {
            c.perf_mode = "low".into();
            c.disable_blur = true;
            c.auto_hide = true;
            c.dock_dnd = true;
            c.menu_bar_auto_hide = true;
            c.live_glass = false;
            c.dock_opacity = 0.85;
            c.anim_intensity = 0.5;
        }
        _ => {
            // "work"
            c.perf_mode = "balanced".into();
            c.disable_blur = false;
            c.disable_transparency = false;
            c.auto_hide = false;
            c.dock_dnd = false;
            c.menu_bar_auto_hide = false;
            c.live_glass = true;
            c.dock_opacity = 1.0;
            c.anim_intensity = 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaming_and_work_presets_switch_cleanly() {
        let mut c = Config::default();
        apply("gaming", &mut c);
        assert_eq!(c.active_profile, "gaming");
        assert_eq!(c.perf_mode, "low");
        assert!(c.disable_blur && c.dock_dnd && c.auto_hide);
        apply("work", &mut c);
        assert_eq!(c.active_profile, "work");
        assert_eq!(c.perf_mode, "balanced");
        assert!(!c.disable_blur && !c.dock_dnd && !c.auto_hide);
    }
}
