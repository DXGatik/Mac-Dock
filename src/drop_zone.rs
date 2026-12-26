//! Floating File Drop Zone (MacDock V0.7).
//!
//! Uses Win32 `DragAcceptFiles` / `WM_DROPFILES` to collect file references without ever moving,
//! copying, modifying, or deleting original files. Click to open, right-click to reveal or remove.

use std::cell::RefCell;

use serde_json::{json, Value};
use tiny_skia::{Color, FillRule, Paint, Stroke, Transform};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config;
use crate::gfx::{self, Font, Surface};

const W: i32 = 260;
const H: i32 = 280;

#[derive(Default)]
struct State {
    hwnd: HWND,
    files: Vec<String>,
    x: i32,
    y: i32,
    pinned: bool,
    surface: Option<Surface>,
    drag: Option<(POINT, (i32, i32))>,
    visible: bool,
}

thread_local! {
    static DZ: RefCell<State> = RefCell::new(State::default());
    static READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn store_path() -> String {
    format!("{}\\drop_zone.json", config::dir())
}

fn clamp_pos(x: i32, y: i32) -> (i32, i32) {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    unsafe {
        let mon = MonitorFromPoint(
            POINT {
                x: x + W / 2,
                y: y + H / 2,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let r = mi.rcWork;
            return (
                x.clamp(r.left, (r.right - W).max(r.left)),
                y.clamp(r.top, (r.bottom - H).max(r.top)),
            );
        }
    }
    (x.max(0), y.max(0))
}

fn load_state(st: &mut State) {
    let raw = std::fs::read_to_string(store_path()).ok();
    if let Some(v) = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        st.x = v.get("x").and_then(Value::as_i64).unwrap_or(80) as i32;
        st.y = v.get("y").and_then(Value::as_i64).unwrap_or(120) as i32;
        st.pinned = v.get("pinned").and_then(Value::as_bool).unwrap_or(true);
        if let Some(arr) = v.get("files").and_then(Value::as_array) {
            st.files = arr
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .filter(|p| std::path::Path::new(p).exists())
                .collect();
        }
    } else {
        st.x = 80;
        st.y = 120;
        st.pinned = true;
    }
    let (cx, cy) = clamp_pos(st.x, st.y);
    st.x = cx;
    st.y = cy;
}

fn save_state(st: &State) {
    let _ = std::fs::create_dir_all(config::dir());
    let val = json!({ "x": st.x, "y": st.y, "pinned": st.pinned, "files": st.files });
    if let Ok(s) = serde_json::to_string_pretty(&val) {
        let _ = std::fs::write(store_path(), s);
    }
}

fn ensure_window() {
    if READY.get() {
        return;
    }
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("MacDockDropZone"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("MacDockDropZone"),
            w!("MacDock Drop Zone"),
            WS_POPUP,
            80,
            120,
            W,
            H,
            HWND::default(),
            HMENU::default(),
            hinst,
            None,
        )
        .unwrap_or_default();
        if !hwnd.0.is_null() {
            DragAcceptFiles(hwnd, true);
            DZ.with(|s| {
                let mut st = s.borrow_mut();
                st.hwnd = hwnd;
                load_state(&mut st);
                let after = if st.pinned { HWND_TOPMOST } else { HWND_BOTTOM };
                let _ = SetWindowPos(hwnd, after, st.x, st.y, W, H, SWP_NOACTIVATE);
            });
            READY.set(true);
        }
    }
}

pub fn toggle() {
    ensure_window();
    DZ.with(|s| {
        let mut st = s.borrow_mut();
        st.visible = !st.visible;
        if st.visible {
            let (cx, cy) = clamp_pos(st.x, st.y);
            st.x = cx;
            st.y = cy;
            unsafe {
                let after = if st.pinned { HWND_TOPMOST } else { HWND_BOTTOM };
                let _ = SetWindowPos(st.hwnd, after, st.x, st.y, W, H, SWP_NOACTIVATE);
            }
            render(&mut st);
            unsafe {
                let _ = ShowWindow(st.hwnd, SW_SHOWNOACTIVATE);
            }
        } else {
            unsafe {
                let _ = ShowWindow(st.hwnd, SW_HIDE);
            }
        }
    });
}

#[allow(dead_code)]
pub fn is_open() -> bool {
    DZ.with(|s| s.borrow().visible)
}

fn fill_rr(
    pm: &mut tiny_skia::PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    c: (u8, u8, u8, u8),
) {
    if let Some(p) = gfx::rrect(x, y, w, h, r) {
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(Color::from_rgba8(c.2, c.1, c.0, c.3));
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_s(
    pm: &mut tiny_skia::PixmapMut<'_>,
    txt: &str,
    x: f32,
    y: f32,
    px: i32,
    weight: i32,
    c: (u8, u8, u8, u8),
    max_w: f32,
) {
    let f = Font {
        face: gfx::ui_face(),
        px,
        weight,
    };
    if let Some(img) = gfx::smooth_text_ex(txt, f, (c.0, c.1, c.2)) {
        let clip = tiny_skia::Mask::new(pm.width(), pm.height()).and_then(|mut m| {
            if let Some(p) = gfx::rrect(x, y, max_w.max(8.0), img.height() as f32 + 4.0, 0.0) {
                m.fill_path(&p, FillRule::Winding, false, Transform::identity());
            }
            Some(m)
        });
        pm.draw_pixmap(
            x.round() as i32,
            y.round() as i32,
            img.as_ref(),
            &tiny_skia::PixmapPaint {
                opacity: c.3 as f32 / 255.0,
                ..Default::default()
            },
            Transform::identity(),
            clip.as_ref(),
        );
    }
}

fn render(st: &mut State) {
    if st.hwnd.0.is_null() {
        return;
    }
    if st.surface.is_none() {
        st.surface = Surface::new(W as u32, H as u32);
    }
    let Some(sf) = st.surface.as_mut() else {
        return;
    };
    let mut pm = sf.pixmap();
    pm.fill(Color::TRANSPARENT);
    fill_rr(
        &mut pm,
        1.0,
        1.0,
        W as f32 - 2.0,
        H as f32 - 2.0,
        18.0,
        (0x1B, 0x1D, 0x24, 0xE8),
    );
    if let Some(p) = gfx::rrect(1.0, 1.0, W as f32 - 2.0, H as f32 - 2.0, 18.0) {
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        paint.set_color(Color::from_rgba8(255, 255, 255, 0x55));
        pm.stroke_path(
            &p,
            &paint,
            &Stroke {
                width: 1.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
    draw_s(
        &mut pm,
        "FILE DROP ZONE",
        14.0,
        12.0,
        10,
        700,
        (10, 132, 255, 255),
        140.0,
    );
    // Clear & Close buttons
    fill_rr(
        &mut pm,
        W as f32 - 80.0,
        9.0,
        42.0,
        20.0,
        5.0,
        (255, 255, 255, 30),
    );
    draw_s(
        &mut pm,
        "Clear",
        W as f32 - 73.0,
        12.0,
        10,
        600,
        (240, 240, 245, 255),
        38.0,
    );
    fill_rr(
        &mut pm,
        W as f32 - 32.0,
        9.0,
        20.0,
        20.0,
        10.0,
        (255, 95, 87, 220),
    );
    draw_s(
        &mut pm,
        "×",
        W as f32 - 25.0,
        10.0,
        13,
        700,
        (255, 255, 255, 255),
        16.0,
    );

    if st.files.is_empty() {
        fill_rr(
            &mut pm,
            14.0,
            42.0,
            W as f32 - 28.0,
            H as f32 - 58.0,
            12.0,
            (255, 255, 255, 16),
        );
        draw_s(
            &mut pm,
            "Drop files here",
            74.0,
            128.0,
            13,
            600,
            (220, 225, 235, 230),
            140.0,
        );
        draw_s(
            &mut pm,
            "Originals stay untouched.",
            54.0,
            150.0,
            10,
            400,
            (150, 158, 170, 220),
            170.0,
        );
    } else {
        for (i, path) in st.files.iter().take(7).enumerate() {
            let ry = 40.0 + i as f32 * 32.0;
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            fill_rr(
                &mut pm,
                12.0,
                ry,
                W as f32 - 24.0,
                28.0,
                7.0,
                (255, 255, 255, 24),
            );
            draw_s(
                &mut pm,
                &name,
                20.0,
                ry + 7.0,
                11,
                500,
                (240, 242, 248, 255),
                W as f32 - 64.0,
            );
            draw_s(
                &mut pm,
                "×",
                W as f32 - 28.0,
                ry + 6.0,
                12,
                600,
                (180, 185, 195, 220),
                16.0,
            );
        }
    }
    drop(pm);
    sf.present(st.hwnd, st.x, st.y);
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_DROPFILES => {
            let hdrop = HDROP(w.0 as *mut _);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            let mut added = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let path = String::from_utf16_lossy(&buf[..len]);
                if !path.is_empty() {
                    added.push(path);
                }
            }
            DragFinish(hdrop);
            DZ.with(|s| {
                let mut st = s.borrow_mut();
                for p in added {
                    if !st.files.contains(&p) {
                        st.files.insert(0, p);
                    }
                }
                st.files.truncate(30);
                save_state(&st);
                render(&mut st);
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let lx = (l.0 & 0xFFFF) as i16 as i32;
            let ly = ((l.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut action: Option<u8> = None;
            let mut launch_target: Option<String> = None;
            DZ.with(|s| {
                let Ok(mut st) = s.try_borrow_mut() else {
                    return;
                };
                if ly < 34 {
                    if lx >= W - 34 {
                        action = Some(1); // close
                    } else if lx >= W - 82 && lx <= W - 38 {
                        st.files.clear();
                        save_state(&st);
                        render(&mut st);
                    } else {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        st.drag = Some((pt, (st.x, st.y)));
                        let _ = SetCapture(h);
                    }
                } else if ly >= 40 {
                    let idx = ((ly - 40) / 32) as usize;
                    if idx < st.files.len() {
                        if lx >= W - 36 {
                            st.files.remove(idx);
                            save_state(&st);
                            render(&mut st);
                        } else {
                            launch_target = Some(st.files[idx].clone());
                        }
                    }
                }
            });
            if let Some(target) = launch_target {
                crate::shell::launch(&target);
            }
            if action == Some(1) {
                toggle();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mut drop_now = false;
            DZ.with(|s| {
                let Ok(mut st) = s.try_borrow_mut() else {
                    return;
                };
                if let Some((start_pt, (ox, oy))) = st.drag {
                    if w.0 & 0x0001 == 0 {
                        drop_now = true;
                        return;
                    }
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    st.x = ox + (pt.x - start_pt.x);
                    st.y = oy + (pt.y - start_pt.y);
                    let _ = SetWindowPos(
                        h,
                        HWND::default(),
                        st.x,
                        st.y,
                        W,
                        H,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            });
            if drop_now {
                DZ.with(|s| {
                    let Ok(mut st) = s.try_borrow_mut() else {
                        return;
                    };
                    if st.drag.take().is_some() {
                        let _ = ReleaseCapture();
                        save_state(&st);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED | WM_LBUTTONUP => {
            DZ.with(|s| {
                let Ok(mut st) = s.try_borrow_mut() else {
                    return;
                };
                if st.drag.take().is_some() {
                    let _ = ReleaseCapture();
                    let (cx, cy) = clamp_pos(st.x, st.y);
                    st.x = cx;
                    st.y = cy;
                    let after = if st.pinned { HWND_TOPMOST } else { HWND_BOTTOM };
                    let _ = SetWindowPos(h, after, st.x, st.y, W, H, SWP_NOACTIVATE);
                    save_state(&st);
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let ly = ((l.0 >> 16) & 0xFFFF) as i16 as i32;
            // Snapshot and DROP the DZ RefCell borrow BEFORE TrackPopupMenu to avoid panic-abort re-entrancy crashes.
            let snap = DZ.with(|s| {
                let Ok(st) = s.try_borrow() else { return None };
                let idx = if ly >= 40 {
                    Some(((ly - 40) / 32) as usize).filter(|&i| i < st.files.len())
                } else {
                    None
                };
                let target = idx.map(|i| st.files[i].clone());
                Some((idx, target, st.pinned))
            });
            let Some((idx, target, pinned)) = snap else {
                return LRESULT(0);
            };
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let Ok(menu) = CreatePopupMenu() else {
                return LRESULT(0);
            };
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
            if idx.is_some() {
                add(1, "Quick Look", false);
                add(2, "Reveal in Explorer", false);
                add(3, "Remove from Zone", false);
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            add(10, "Always on Top", pinned);
            add(11, "Clear All", false);
            let choice =
                TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, h, None).0;
            let _ = DestroyMenu(menu);
            match (choice, idx, target) {
                (1, _, Some(path)) => crate::quick_look::open(&path),
                (2, _, Some(path)) => {
                    crate::shell::run_hidden("explorer.exe", &format!("/select,\"{path}\""))
                }
                (3, Some(i), _) => {
                    DZ.with(|s| {
                        let Ok(mut st) = s.try_borrow_mut() else {
                            return;
                        };
                        if i < st.files.len() {
                            st.files.remove(i);
                            save_state(&st);
                            render(&mut st);
                        }
                    });
                }
                (10, _, _) => {
                    DZ.with(|s| {
                        let Ok(mut st) = s.try_borrow_mut() else {
                            return;
                        };
                        st.pinned = !st.pinned;
                        let after = if st.pinned { HWND_TOPMOST } else { HWND_BOTTOM };
                        let _ = SetWindowPos(h, after, st.x, st.y, W, H, SWP_NOACTIVATE);
                        save_state(&st);
                    });
                }
                (11, _, _) => {
                    DZ.with(|s| {
                        let Ok(mut st) = s.try_borrow_mut() else {
                            return;
                        };
                        st.files.clear();
                        save_state(&st);
                        render(&mut st);
                    });
                }
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, w, l)
}
