//! Mission Control & Window Management utilities (MacDock V0.7).
//!
//! Snap layouts, Move to Next Monitor, Always-on-Top toggle, Minimize All / Desktop Peek,
//! respecting Windows protected/elevated windows.

use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, WS_EX_TOPMOST,
};

#[derive(Clone, Copy)]
pub enum Snap {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    Center75,
    Maximize,
}

fn target_window() -> Option<HWND> {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || crate::shell::window_pid(fg) == std::process::id() {
        return None;
    }
    Some(fg)
}

fn work_rect(h: HWND) -> RECT {
    unsafe {
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

pub fn snap_active(snap: Snap) {
    let Some(h) = target_window() else { return };
    let r = work_rect(h);
    let (w, hh) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        if matches!(snap, Snap::Maximize) {
            let _ = ShowWindow(h, SW_MAXIMIZE);
            return;
        }
        let _ = ShowWindow(h, SW_RESTORE);
        let (x, y, tw, th) = match snap {
            Snap::LeftHalf => (r.left, r.top, w / 2, hh),
            Snap::RightHalf => (r.left + w / 2, r.top, w / 2, hh),
            Snap::TopHalf => (r.left, r.top, w, hh / 2),
            Snap::BottomHalf => (r.left, r.top + hh / 2, w, hh / 2),
            Snap::Center75 => {
                let cw = w * 3 / 4;
                let ch = hh * 3 / 4;
                (r.left + (w - cw) / 2, r.top + (hh - ch) / 2, cw, ch)
            }
            Snap::Maximize => return,
        };
        let _ = SetWindowPos(
            h,
            HWND::default(),
            x,
            y,
            tw,
            th,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn toggle_always_on_top() {
    let Some(h) = target_window() else { return };
    unsafe {
        let top = GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        let _ = SetWindowPos(
            h,
            if top { HWND_NOTOPMOST } else { HWND_TOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn move_to_next_monitor() {
    let Some(h) = target_window() else { return };
    let cur = crate::display::all();
    if cur.len() < 2 {
        return;
    }
    let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
    let idx = cur.iter().position(|d| d.id == mon).unwrap_or(0);
    let next = cur[(idx + 1) % cur.len()].rect;
    let mut r = RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_ok() {
        let w = (r.right - r.left).min(next.right - next.left);
        let hh = (r.bottom - r.top).min(next.bottom - next.top);
        let x = next.left + ((next.right - next.left) - w) / 2;
        let y = next.top + ((next.bottom - next.top) - hh) / 2;
        unsafe {
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetWindowPos(
                h,
                HWND::default(),
                x,
                y,
                w,
                hh,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

pub fn minimize_all() {
    unsafe extern "system" fn cb(h: HWND, _: LPARAM) -> BOOL {
        if crate::shell::window_pid(h) != std::process::id() {
            let _ = ShowWindow(h, SW_MINIMIZE);
        }
        BOOL(1)
    }
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::EnumWindows(Some(cb), LPARAM(0));
    }
}
