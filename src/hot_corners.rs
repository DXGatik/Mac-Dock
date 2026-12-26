//! Lightweight screen Hot Corners detector.
//!
//! Only polls while at least one corner is assigned, skips fullscreen apps/games, and waits for
//! `hot_delay_ms` before firing so passing the mouse over a corner never triggers accidentally.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_D,
    VK_LWIN, VK_MENU, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
};

use crate::config::Config;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corner {
    TL,
    TR,
    BL,
    BR,
}

#[derive(Default)]
pub struct State {
    active: Option<Corner>,
    since: Option<Instant>,
    fired: bool,
}

/// Detect which screen corner `pt` is inside given screen size `(w, h)` and tolerance `pad` px.
pub fn corner_at(pt: (i32, i32), screen: (i32, i32), pad: i32) -> Option<Corner> {
    let (x, y) = pt;
    let (w, h) = screen;
    if w <= 0 || h <= 0 {
        return None;
    }
    let left = x <= pad;
    let right = x >= w - 1 - pad;
    let top = y <= pad;
    let bottom = y >= h - 1 - pad;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(Corner::TL),
        (_, true, true, _) => Some(Corner::TR),
        (true, _, _, true) => Some(Corner::BL),
        (_, true, _, true) => Some(Corner::BR),
        _ => None,
    }
}

pub fn any_enabled(cfg: &Config) -> bool {
    [
        cfg.hot_tl.as_str(),
        cfg.hot_tr.as_str(),
        cfg.hot_bl.as_str(),
        cfg.hot_br.as_str(),
    ]
    .iter()
    .any(|a| *a != "off")
}

/// Returns the action name (`"desktop"`, `"cc"`, `"widgets"`, `"switcher"`, `"notes"`) when due.
pub fn poll(
    state: &mut State,
    cfg: &Config,
    fullscreen: bool,
    pointer_ok: bool,
) -> Option<&'static str> {
    if fullscreen || !pointer_ok || !any_enabled(cfg) {
        state.active = None;
        state.since = None;
        state.fired = false;
        return None;
    }
    let mut pt = POINT::default();
    let (w, h) = unsafe {
        let _ = GetCursorPos(&mut pt);
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let hit = corner_at((pt.x, pt.y), (w, h), 8);
    if hit != state.active {
        state.active = hit;
        state.since = hit.map(|_| Instant::now());
        state.fired = false;
        return None;
    }
    let corner = hit?;
    if state.fired {
        return None;
    }
    let action = match corner {
        Corner::TL => cfg.hot_tl.as_str(),
        Corner::TR => cfg.hot_tr.as_str(),
        Corner::BL => cfg.hot_bl.as_str(),
        Corner::BR => cfg.hot_br.as_str(),
    };
    if action == "off" {
        return None;
    }
    if state
        .since
        .is_some_and(|s| s.elapsed() >= Duration::from_millis(cfg.hot_delay_ms as u64))
    {
        state.fired = true;
        return match action {
            "desktop" => Some("desktop"),
            "cc" => Some("cc"),
            "widgets" => Some("widgets"),
            "switcher" => Some("switcher"),
            "notes" => Some("notes"),
            _ => None,
        };
    }
    None
}

fn send_combo(a: VIRTUAL_KEY, b: VIRTUAL_KEY) {
    let key = |vk: VIRTUAL_KEY, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [
        key(a, Default::default()),
        key(b, Default::default()),
        key(b, KEYEVENTF_KEYUP),
        key(a, KEYEVENTF_KEYUP),
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn show_desktop() {
    send_combo(VK_LWIN, VK_D);
}

pub fn open_switcher() {
    send_combo(VK_MENU, VK_TAB);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_detection_respects_edges() {
        assert_eq!(corner_at((0, 0), (1920, 1080), 8), Some(Corner::TL));
        assert_eq!(corner_at((1919, 3), (1920, 1080), 8), Some(Corner::TR));
        assert_eq!(corner_at((4, 1075), (1920, 1080), 8), Some(Corner::BL));
        assert_eq!(corner_at((1915, 1079), (1920, 1080), 8), Some(Corner::BR));
        assert_eq!(corner_at((500, 500), (1920, 1080), 8), None);
    }
}
