//! Dynamic Wallpaper Engine (MacDock V0.7).
//!
//! Non-destructive wallpaper slideshow & time-of-day switcher using `SystemParametersInfoW`.
//! Remembers the previous wallpaper so users can restore it in one click, and never overwrites or
//! modifies any image file on disk.

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER,
    SPI_SETDESKWALLPAPER,
};

struct State {
    previous: Option<String>,
    last_switch: Option<Instant>,
    index: usize,
    paused: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        previous: current_wallpaper(),
        last_switch: None,
        index: 0,
        paused: false,
    })
});

pub fn current_wallpaper() -> Option<String> {
    let mut buf = [0u16; 520];
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            Default::default(),
        )
        .is_ok()
        {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..end]);
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn set_wallpaper_file(path: &str) -> bool {
    let w = crate::shell::wide(path);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(w.as_ptr() as *mut _),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .is_ok()
    };
    if ok {
        crate::gfx::forget_desktop();
    }
    ok
}

pub fn list_images(folder: &str) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
            if ["jpg", "jpeg", "png", "bmp", "webp"].contains(&ext.as_str()) {
                Some(p.to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect();
    files.sort();
    files
}

/// Time-of-day bucket: 0 Morning (5-11), 1 Afternoon (12-16), 2 Evening (17-20), 3 Night (21-4).
pub fn time_bucket(hour: u16) -> usize {
    match hour {
        5..=11 => 0,
        12..=16 => 1,
        17..=20 => 2,
        _ => 3,
    }
}

pub fn restore_previous() -> bool {
    let prev = STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .previous
        .clone();
    prev.is_some_and(|p| set_wallpaper_file(&p))
}

pub fn set_paused(p: bool) {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).paused = p;
}

pub fn is_paused() -> bool {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).paused
}

pub fn switch_next(folder: &str, mode: &str) -> bool {
    let imgs = list_images(folder);
    if imgs.is_empty() {
        return false;
    }
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if st.previous.is_none() {
        st.previous = current_wallpaper();
    }
    let target = if mode == "time_of_day" {
        let h = unsafe { GetLocalTime() }.wHour;
        let bucket = time_bucket(h);
        &imgs[bucket % imgs.len()]
    } else {
        st.index = (st.index + 1) % imgs.len();
        &imgs[st.index]
    };
    st.last_switch = Some(Instant::now());
    set_wallpaper_file(target)
}

pub fn tick(enabled: bool, folder: &str, mins: u32, mode: &str) {
    if !enabled || folder.trim().is_empty() {
        return;
    }
    let due = {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        !st.paused
            && st
                .last_switch
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(mins.max(5) as u64 * 60))
    };
    if due {
        let _ = switch_next(folder, mode);
    }
}

pub fn pick_folder(owner: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };
    let mut bi = BROWSEINFOW {
        hwndOwner: owner,
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..Default::default()
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&mut bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut buf).as_bool();
        windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const _));
        if ok {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_buckets_cover_full_day() {
        assert_eq!(time_bucket(7), 0);
        assert_eq!(time_bucket(14), 1);
        assert_eq!(time_bucket(19), 2);
        assert_eq!(time_bucket(23), 3);
        assert_eq!(time_bucket(2), 3);
    }
}
