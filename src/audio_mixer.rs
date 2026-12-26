//! Per-app Windows Core Audio session mixer via `IAudioSessionManager2` + `ISimpleAudioVolume`.
//!
//! Lists active audio render sessions, lets the user adjust each app's volume (0.0..=1.0) and mute
//! state cleanly without extra dependencies.

use windows::core::Interface;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};

#[derive(Clone, Debug)]
pub struct AppSession {
    pub pid: u32,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
}

fn friendly_name(pid: u32, display: &str) -> String {
    if pid == 0 {
        return "System Sounds".into();
    }
    let clean = display.trim();
    if !clean.is_empty() && !clean.starts_with('@') {
        return clean.to_string();
    }
    if let Some(exe) = crate::shell::exe_name(pid) {
        let stem = exe
            .strip_suffix(".exe")
            .or_else(|| exe.strip_suffix(".EXE"))
            .unwrap_or(&exe);
        return stem.to_string();
    }
    format!("App ({pid})")
}

fn with_enumerator<R>(
    f: impl FnOnce(&windows::Win32::Media::Audio::IAudioSessionEnumerator) -> R,
) -> Option<R> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let de: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = de.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None).ok()?;
        let en = mgr.GetSessionEnumerator().ok()?;
        Some(f(&en))
    }
}

/// Returns active audio render sessions deduplicated by PID.
pub fn list_sessions() -> Vec<AppSession> {
    with_enumerator(|en| unsafe {
        let count = en.GetCount().unwrap_or(0);
        let mut out: Vec<AppSession> = Vec::new();
        for i in 0..count {
            let Ok(ctrl) = en.GetSession(i) else { continue };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 || out.iter().any(|s| s.pid == pid) {
                continue;
            }
            let display = ctrl
                .GetDisplayName()
                .ok()
                .map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                    s
                })
                .unwrap_or_default();
            let volume = vol.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
            let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            out.push(AppSession {
                pid,
                name: friendly_name(pid, &display),
                volume,
                muted,
            });
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    })
    .unwrap_or_default()
}

pub fn set_app_volume(pid: u32, volume: f32) {
    let v = volume.clamp(0.0, 1.0);
    let _ = with_enumerator(|en| unsafe {
        let count = en.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = en.GetSession(i) else { continue };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.GetProcessId().unwrap_or(0) == pid {
                if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                    let _ = vol.SetMasterVolume(v, std::ptr::null());
                }
            }
        }
    });
}

pub fn set_app_mute(pid: u32, muted: bool) {
    let _ = with_enumerator(|en| unsafe {
        let count = en.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = en.GetSession(i) else { continue };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.GetProcessId().unwrap_or(0) == pid {
                if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                    let _ = vol.SetMute(muted, std::ptr::null());
                }
            }
        }
    });
}
