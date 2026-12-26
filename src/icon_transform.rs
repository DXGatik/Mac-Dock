//! Automatic macOS Tahoe App Icon Transformation Engine.
//!
//! Scans User Desktop (including OneDrive Desktop via `FOLDERID_Desktop`), Public Desktop, User & Common
//! Start Menu shortcuts, and per-user `HKCU` shell CLSID icons (`This PC`, `Recycle Bin` Empty & Full).
//! Applies original macOS Tahoe-inspired `.ico` icons (from `crate::tahoe_icons`) or wraps unsupported
//! apps' real extracted icons inside cohesive Tahoe squircle tiles (`crate::tile::make`).
//!
//! Safety guarantees:
//! - Never modifies application executables, protected system files, or `HKLM` registry keys.
//! - Creates duplicate-proof original icon backups in `%APPDATA%\MacDock\icon_backups\manifest.json`.
//! - Never overwrites an already-saved original backup with a Tahoe icon on repeated runs.
//! - Never prompts UAC automatically; permission-denied shortcuts are reported cleanly.
//! - Refreshes the Windows icon cache safely via `SHChangeNotify` without restarting Explorer.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::json;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, Point,
    SpreadMode, Stroke, Transform,
};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
    IShellLinkW, SHChangeNotify, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
    SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_IDLIST, SHCNF_PATHW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics, KillTimer,
    PeekMessageW, RegisterClassW, SetTimer, ShowWindow, TranslateMessage, MSG, PM_REMOVE,
    SM_CXSCREEN, SW_SHOWNOACTIVATE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::gfx::Surface;
use crate::shell::wide;
use crate::tahoe_icons;

const CLSID_THIS_PC: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}\DefaultIcon";
const CLSID_RECYCLE_BIN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\DefaultIcon";
const MAX_HISTORY: usize = 50;
const MAX_SCAN_DEPTH: usize = 4;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct DetectedApp {
    pub id: String,
    pub name: String,
    pub shortcut_path: String,
    pub target_path: String,
    pub scope: String,
    pub icon_id: String,
    pub icon_label: String,
    pub is_curated: bool,
    pub clsid_key: String,
    pub clsid_val: String,
    pub status: String,
}

#[derive(Clone, Debug)]
pub struct BackupEntry {
    pub key: String,
    /// `"shortcut"` or `"clsid"`
    pub kind: String,
    pub path: String,
    pub orig_icon_path: String,
    pub orig_icon_index: i32,
    pub clsid_value_name: String,
    pub orig_existed: bool,
    pub applied_ico: String,
    pub app_name: String,
    pub icon_id: String,
    pub timestamp: String,
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub action: String,
    pub transformed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub note: String,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub running: bool,
    pub is_restore: bool,
    pub phase: String,
    pub current_app: String,
    pub done: usize,
    pub total: usize,
    pub transformed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub error: Option<String>,
    pub last_message: String,
    pub finished_at: Option<Instant>,
}

static RUNNING: AtomicBool = AtomicBool::new(false);
static OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
static PROGRESS: Mutex<Progress> = Mutex::new(Progress {
    running: false,
    is_restore: false,
    phase: String::new(),
    current_app: String::new(),
    done: 0,
    total: 0,
    transformed: 0,
    skipped: 0,
    failed: 0,
    error: None,
    last_message: String::new(),
    finished_at: None,
});
static DETECTED: Mutex<Vec<DetectedApp>> = Mutex::new(Vec::new());
static HISTORY: Mutex<Vec<HistoryEntry>> = Mutex::new(Vec::new());
static HISTORY_LOADED: AtomicBool = AtomicBool::new(false);

fn backup_dir() -> PathBuf {
    PathBuf::from(format!("{}\\icon_backups", crate::config::dir()))
}

fn manifest_path() -> PathBuf {
    backup_dir().join("manifest.json")
}

fn history_path() -> PathBuf {
    backup_dir().join("history.json")
}

fn now_stamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn fnv1a_hex(s: &str) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.to_ascii_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn canonical_key(path: &str) -> String {
    let norm = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string());
    norm.trim_start_matches(r"\\?\").to_ascii_lowercase()
}

/// Public snapshot readers for the Settings UI.
pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

pub fn progress() -> Progress {
    lock(&PROGRESS).clone()
}

pub fn detected_apps() -> Vec<DetectedApp> {
    lock(&DETECTED).clone()
}

pub fn history() -> Vec<HistoryEntry> {
    if !HISTORY_LOADED.swap(true, Ordering::Relaxed) {
        let loaded = load_history(&history_path());
        *lock(&HISTORY) = loaded;
    }
    lock(&HISTORY).clone()
}

pub fn backup_count() -> usize {
    load_manifest(&manifest_path()).len()
}

fn push_history(
    action: &str,
    transformed: usize,
    skipped: usize,
    failed: usize,
    note: impl Into<String>,
) {
    if !HISTORY_LOADED.swap(true, Ordering::Relaxed) {
        let loaded = load_history(&history_path());
        *lock(&HISTORY) = loaded;
    }
    let entry = HistoryEntry {
        timestamp: now_stamp(),
        action: action.to_string(),
        transformed,
        skipped,
        failed,
        note: note.into(),
    };
    let mut h = lock(&HISTORY);
    h.insert(0, entry);
    h.truncate(MAX_HISTORY);
    let _ = save_history(&history_path(), &h);
}

// ------------------------------------------------------------------ JSON persistence (atomic)

fn write_json_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

fn load_manifest(path: &Path) -> HashMap<String, BackupEntry> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    let Ok(serde_json::Value::Array(arr)) = serde_json::from_str(&text) else {
        return out;
    };
    for v in arr {
        let Some(key) = v["key"].as_str().map(String::from) else {
            continue;
        };
        let entry = BackupEntry {
            key: key.clone(),
            kind: v["kind"].as_str().unwrap_or("shortcut").to_string(),
            path: v["path"].as_str().unwrap_or_default().to_string(),
            orig_icon_path: v["orig_icon_path"].as_str().unwrap_or_default().to_string(),
            orig_icon_index: v["orig_icon_index"].as_i64().unwrap_or(0) as i32,
            clsid_value_name: v["clsid_value_name"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            orig_existed: v["orig_existed"].as_bool().unwrap_or(true),
            applied_ico: v["applied_ico"].as_str().unwrap_or_default().to_string(),
            app_name: v["app_name"].as_str().unwrap_or_default().to_string(),
            icon_id: v["icon_id"].as_str().unwrap_or_default().to_string(),
            timestamp: v["timestamp"].as_str().unwrap_or_default().to_string(),
        };
        out.insert(key, entry);
    }
    out
}

fn save_manifest(path: &Path, map: &HashMap<String, BackupEntry>) -> Result<(), String> {
    let mut entries: Vec<&BackupEntry> = map.values().collect();
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    let arr: Vec<serde_json::Value> = entries
        .into_iter()
        .map(|e| {
            json!({
                "key": e.key,
                "kind": e.kind,
                "path": e.path,
                "orig_icon_path": e.orig_icon_path,
                "orig_icon_index": e.orig_icon_index,
                "clsid_value_name": e.clsid_value_name,
                "orig_existed": e.orig_existed,
                "applied_ico": e.applied_ico,
                "app_name": e.app_name,
                "icon_id": e.icon_id,
                "timestamp": e.timestamp,
            })
        })
        .collect();
    let txt = serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())?;
    write_json_atomic(path, &txt)
}

/// Insert a backup only if the key does not already exist (never overwrite original icons!).
fn insert_backup_if_absent(map: &mut HashMap<String, BackupEntry>, entry: BackupEntry) -> bool {
    if map.contains_key(&entry.key) {
        return false;
    }
    map.insert(entry.key.clone(), entry);
    true
}

fn load_history(path: &Path) -> Vec<HistoryEntry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(serde_json::Value::Array(arr)) = serde_json::from_str(&text) else {
        return Vec::new();
    };
    arr.into_iter()
        .take(MAX_HISTORY)
        .map(|v| HistoryEntry {
            timestamp: v["timestamp"].as_str().unwrap_or_default().to_string(),
            action: v["action"].as_str().unwrap_or_default().to_string(),
            transformed: v["transformed"].as_u64().unwrap_or(0) as usize,
            skipped: v["skipped"].as_u64().unwrap_or(0) as usize,
            failed: v["failed"].as_u64().unwrap_or(0) as usize,
            note: v["note"].as_str().unwrap_or_default().to_string(),
        })
        .collect()
}

fn save_history(path: &Path, items: &[HistoryEntry]) -> Result<(), String> {
    let arr: Vec<serde_json::Value> = items
        .iter()
        .map(|e| {
            json!({
                "timestamp": e.timestamp,
                "action": e.action,
                "transformed": e.transformed,
                "skipped": e.skipped,
                "failed": e.failed,
                "note": e.note,
            })
        })
        .collect();
    let txt = serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())?;
    write_json_atomic(path, &txt)
}

// ------------------------------------------------------------------ matching rules

/// Match an application shortcut (by target exe basename, launch args, and shortcut name) to a curated Tahoe icon.
pub fn match_app_icon(
    name: &str,
    target: &str,
    args: &str,
) -> Option<(&'static str, &'static str)> {
    let nl = name.trim().to_ascii_lowercase();
    let tl = Path::new(target.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let al = args.to_ascii_lowercase();
    let hay = format!("{nl} {tl} {al}");

    let hit = |id: &'static str| tahoe_icons::meta(id).map(|m| (m.id, m.label));

    // Exact executable matches first (most reliable identity signal)
    match tl.as_str() {
        "chrome.exe" | "chromium.exe" => return hit("chrome"),
        "msedge.exe" => return hit("edge"),
        "firefox.exe" => return hit("firefox"),
        "brave.exe" => return hit("brave"),
        "opera.exe" | "launcher.exe" if hay.contains("opera") => return hit("opera"),
        "explorer.exe" => {
            if al.contains("645ff040") || nl.contains("recycle") {
                return hit("trash_empty");
            }
            if nl.contains("this pc") || nl.contains("computer") {
                return hit("this_pc");
            }
            return hit("finder");
        }
        "code.exe" | "code - insiders.exe" => return hit("vscode"),
        "githubdesktop.exe" => return hit("github"),
        "antigravity.exe" => return hit("antigravity"),
        "gemini.exe" => return hit("gemini"),
        "wt.exe" | "cmd.exe" | "powershell.exe" | "pwsh.exe" | "git-bash.exe" => {
            return hit("terminal")
        }
        "taskmgr.exe" => return hit("task_manager"),
        "control.exe" => return hit("control_panel"),
        "calc.exe" => return hit("calculator"),
        "notepad.exe" | "notepad++.exe" => return hit("notepad"),
        "mspaint.exe" => return hit("paint"),
        "discord.exe" | "discordcanary.exe" | "discordptb.exe" => return hit("discord"),
        "slack.exe" => return hit("slack"),
        "telegram.exe" => return hit("telegram"),
        "whatsapp.exe" => return hit("whatsapp"),
        "spotify.exe" => return hit("spotify"),
        "vlc.exe" => return hit("vlc"),
        "obs64.exe" | "obs32.exe" => return hit("obs"),
        "zoom.exe" => return hit("zoom"),
        "steam.exe" => return hit("steam"),
        "notion.exe" => return hit("notion"),
        "obsidian.exe" => return hit("obsidian"),
        "7zfm.exe" | "winrar.exe" | "peazip.exe" => return hit("archive"),
        "blender.exe" => return hit("blender"),
        "figma.exe" => return hit("figma"),
        _ => {}
    }

    // URI / App Name keyword matching
    let rules: &[(&[&str], &str)] = &[
        (&["google chrome", "chrome"], "chrome"),
        (&["microsoft edge", "edge"], "edge"),
        (&["mozilla firefox", "firefox"], "firefox"),
        (&["brave"], "brave"),
        (&["opera"], "opera"),
        (&["file explorer", "windows explorer"], "finder"),
        (&["ms-settings", "windows settings", "settings"], "settings"),
        (&["recycle bin"], "trash_empty"),
        (&["this pc", "my computer"], "this_pc"),
        (&["visual studio code", "vs code", "vscode"], "vscode"),
        (&["github desktop"], "github"),
        (&["antigravity"], "antigravity"),
        (&["gemini"], "gemini"),
        (
            &[
                "windows terminal",
                "command prompt",
                "powershell",
                "git bash",
                "terminal",
            ],
            "terminal",
        ),
        (
            &["task manager", "resource monitor", "performance monitor"],
            "task_manager",
        ),
        (&["control panel"], "control_panel"),
        (&["calculator"], "calculator"),
        (&["notepad", "sticky notes", "wordpad"], "notepad"),
        (&["paint", "snipping tool"], "paint"),
        (&["photos"], "photos"),
        (&["outlook", "mail"], "mail"),
        (&["calendar"], "calendar"),
        (&["clock", "alarms"], "clock"),
        (&["microsoft store"], "store"),
        (&["camera"], "camera"),
        (&["discord"], "discord"),
        (&["slack"], "slack"),
        (&["telegram"], "telegram"),
        (&["whatsapp"], "whatsapp"),
        (&["spotify"], "spotify"),
        (&["vlc"], "vlc"),
        (&["obs studio"], "obs"),
        (&["zoom"], "zoom"),
        (&["steam"], "steam"),
        (&["notion"], "notion"),
        (&["obsidian"], "obsidian"),
        (&["7-zip", "winrar", "peazip"], "archive"),
        (&["blender"], "blender"),
        (&["figma"], "figma"),
    ];
    for (kws, id) in rules {
        if kws.iter().any(|k| nl.contains(k) || al.contains(k)) {
            return hit(id);
        }
    }
    None
}

fn should_skip_shortcut(name: &str, target: &str) -> bool {
    let nl = name.to_ascii_lowercase();
    let tl = target.to_ascii_lowercase();
    if nl.contains("macdock") || tl.contains("macdock") {
        return true;
    }
    const NOISE: &[&str] = &[
        "uninstall",
        "unins000",
        "remove ",
        "readme",
        "release notes",
        "license",
        "documentation",
        "help",
        "website",
        "manual",
    ];
    NOISE.iter().any(|k| nl.contains(k))
}

// ------------------------------------------------------------------ Win32 shell helpers

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let pw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = pw.to_string().ok();
        CoTaskMemFree(Some(pw.0 as *const c_void));
        s.filter(|p| !p.is_empty()).map(PathBuf::from)
    }
}

fn read_shortcut(path: &Path) -> Option<(String, String, String, i32)> {
    let w = wide(&path.to_string_lossy());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        persist.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        let mut args = [0u16; 1024];
        let mut icon = [0u16; 1024];
        let mut icon_idx = 0i32;
        let _ = link.GetPath(&mut target, std::ptr::null_mut(), 0);
        let _ = link.GetArguments(&mut args);
        let _ = link.GetIconLocation(&mut icon, &mut icon_idx);
        let str_of = |buf: &[u16]| {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..n])
        };
        Some((str_of(&target), str_of(&args), str_of(&icon), icon_idx))
    }
}

fn write_shortcut_icon(path: &Path, icon_path: &str, icon_index: i32) -> Result<(), String> {
    let w = wide(&path.to_string_lossy());
    let wi = wide(icon_path);
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let persist: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        persist
            .Load(PCWSTR(w.as_ptr()), STGM_READWRITE)
            .map_err(|e| format!("Permission denied or locked ({})", e.code().0))?;
        link.SetIconLocation(PCWSTR(wi.as_ptr()), icon_index)
            .map_err(|e| e.to_string())?;
        persist
            .Save(None, true)
            .map_err(|e| format!("Save failed ({})", e.code().0))?;
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(w.as_ptr() as *const c_void),
            None,
        );
    }
    Ok(())
}

fn read_hkcu_str(subkey: &str, value_name: &str) -> (bool, String) {
    let sk = wide(subkey);
    let vn = wide(value_name);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return (false, String::new());
        }
        let mut buf = [0u16; 1024];
        let mut bytes = (buf.len() * 2) as u32;
        let mut typ = REG_VALUE_TYPE::default();
        let vn_ptr = if value_name.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(vn.as_ptr())
        };
        let ok = RegQueryValueExW(
            hkey,
            vn_ptr,
            None,
            Some(&mut typ),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut bytes),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok || (typ != REG_SZ && typ != REG_EXPAND_SZ) {
            return (false, String::new());
        }
        let chars = (bytes as usize / 2).min(buf.len());
        let end = buf[..chars].iter().position(|&c| c == 0).unwrap_or(chars);
        (true, String::from_utf16_lossy(&buf[..end]))
    }
}

fn write_hkcu_str(subkey: &str, value_name: &str, data: &str) -> Result<(), String> {
    let sk = wide(subkey);
    let vn = wide(value_name);
    let val_w = wide(data);
    let val_bytes =
        unsafe { std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2) };
    unsafe {
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| e.to_string())?;
        let vn_ptr = if value_name.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(vn.as_ptr())
        };
        let res = RegSetValueExW(hkey, vn_ptr, 0, REG_SZ, Some(val_bytes))
            .ok()
            .map_err(|e| e.to_string());
        let _ = RegCloseKey(hkey);
        res
    }
}

fn delete_hkcu_value_or_empty_key(subkey: &str, value_name: &str) {
    let sk = wide(subkey);
    let vn = wide(value_name);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let vn_ptr = if value_name.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(vn.as_ptr())
            };
            let _ = RegDeleteValueW(hkey, vn_ptr);
            let _ = RegCloseKey(hkey);
        }
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()));
    }
}

fn refresh_shell_icon_cache() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

// ------------------------------------------------------------------ scanning

fn walk_lnk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            walk_lnk(&p, depth + 1, out);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            out.push(p);
        }
    }
}

fn scan_inner() -> Vec<DetectedApp> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut found: Vec<DetectedApp> = Vec::new();
    let manifest = load_manifest(&manifest_path());

    // 1. Per-user Explorer Desktop shell icons (zero admin, strictly HKCU)
    for (name, clsid, val_name, icon_id, icon_label) in [
        (
            "This PC",
            CLSID_THIS_PC,
            "",
            "this_pc",
            "This PC (Mac Display)",
        ),
        (
            "Recycle Bin (Empty)",
            CLSID_RECYCLE_BIN,
            "empty",
            "trash_empty",
            "Trash (Empty)",
        ),
        (
            "Recycle Bin (Full)",
            CLSID_RECYCLE_BIN,
            "full",
            "trash_full",
            "Trash (Full)",
        ),
        (
            "Recycle Bin",
            CLSID_RECYCLE_BIN,
            "",
            "trash_empty",
            "Trash (Empty)",
        ),
    ] {
        let key = format!("hkcu:{}:{}", clsid.to_ascii_lowercase(), val_name);
        let (_, cur_val) = read_hkcu_str(clsid, val_name);
        let cur_clean = cur_val.split(',').next().unwrap_or_default().trim();
        let status = if tahoe_icons::is_library_ico(cur_clean) || manifest.contains_key(&key) {
            "Transformed".to_string()
        } else {
            "Ready".to_string()
        };
        found.push(DetectedApp {
            id: key,
            name: name.to_string(),
            shortcut_path: String::new(),
            target_path: String::new(),
            scope: "System".to_string(),
            icon_id: icon_id.to_string(),
            icon_label: icon_label.to_string(),
            is_curated: true,
            clsid_key: clsid.to_string(),
            clsid_val: val_name.to_string(),
            status,
        });
    }

    // 2. Shortcut roots (user desktop incl. OneDrive, public desktop, user & common Start Menu)
    let mut roots: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(d) = known_folder(&FOLDERID_Desktop) {
        roots.push((d, "Desktop"));
    }
    if let Ok(prof) = std::env::var("USERPROFILE") {
        let local_desk = PathBuf::from(prof).join("Desktop");
        if local_desk.exists() {
            roots.push((local_desk, "Desktop"));
        }
    }
    if let Some(d) = known_folder(&FOLDERID_PublicDesktop) {
        roots.push((d, "Public Desktop"));
    }
    if let Some(d) = known_folder(&FOLDERID_Programs) {
        roots.push((d, "Start Menu"));
    }
    if let Some(d) = known_folder(&FOLDERID_CommonPrograms) {
        roots.push((d, "All Users Start Menu"));
    }

    for (root, scope) in roots {
        let mut links = Vec::new();
        walk_lnk(&root, 0, &mut links);
        links.sort();
        for lnk in links {
            let lnk_str = lnk.to_string_lossy().into_owned();
            let ckey = canonical_key(&lnk_str);
            if !seen.insert(ckey.clone()) {
                continue;
            }
            let name = lnk
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("App")
                .to_string();
            let Some((target, args, cur_icon, _)) = read_shortcut(&lnk) else {
                continue;
            };
            if should_skip_shortcut(&name, &target) {
                continue;
            }
            let matched = match_app_icon(&name, &target, &args);
            let (icon_id, icon_label, is_curated) = match matched {
                Some((id, lbl)) => (id.to_string(), lbl.to_string(), true),
                None => (
                    "fallback".to_string(),
                    "Tahoe Squircle (Original)".to_string(),
                    false,
                ),
            };
            let already = tahoe_icons::is_library_ico(&cur_icon);
            let status = if already {
                "Transformed".to_string()
            } else {
                "Ready".to_string()
            };
            found.push(DetectedApp {
                id: ckey,
                name,
                shortcut_path: lnk_str,
                target_path: target,
                scope: scope.to_string(),
                icon_id,
                icon_label,
                is_curated,
                clsid_key: String::new(),
                clsid_val: String::new(),
                status,
            });
        }
    }

    // Sort: System first, then Desktop, Start Menu, All Users; curated before fallback; A-Z.
    let scope_rank = |s: &str| match s {
        "System" => 0,
        "Desktop" => 1,
        "Public Desktop" => 2,
        "Start Menu" => 3,
        _ => 4,
    };
    found.sort_by(|a, b| {
        scope_rank(&a.scope)
            .cmp(&scope_rank(&b.scope))
            .then(b.is_curated.cmp(&a.is_curated))
            .then(
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase()),
            )
    });
    found
}

/// Kick off an asynchronous scan (non-blocking).
pub fn start_scan() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    *lock(&PROGRESS) = Progress {
        running: true,
        phase: "Scanning installed shortcuts…".into(),
        ..Default::default()
    };
    std::thread::Builder::new()
        .name("icon-scan".into())
        .spawn(|| {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let list = scan_inner();
            let curated = list.iter().filter(|a| a.is_curated).count();
            let total = list.len();
            *lock(&DETECTED) = list;
            let msg = format!("Detected {total} items ({curated} curated Tahoe matches)");
            push_history("Scan", 0, total, 0, msg.clone());
            *lock(&PROGRESS) = Progress {
                running: false,
                phase: "Scan complete".into(),
                total,
                done: total,
                last_message: msg,
                finished_at: Some(Instant::now()),
                ..Default::default()
            };
            RUNNING.store(false, Ordering::SeqCst);
        })
        .ok();
}

/// Run automatic or manual transformation on a background worker thread with the macOS loading overlay.
pub fn start_transform(auto: bool, include_fallback: bool) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    *lock(&PROGRESS) = Progress {
        running: true,
        phase: "Preparing macOS Tahoe icons…".into(),
        ..Default::default()
    };
    spawn_overlay();
    std::thread::Builder::new()
        .name("icon-transform".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            if auto {
                // Brief settle so dock/menu bar paint immediately at launch.
                std::thread::sleep(Duration::from_millis(650));
            }
            if let Err(e) = tahoe_icons::ensure_library() {
                let msg = format!("Icon library error: {e}");
                *lock(&PROGRESS) = Progress {
                    running: false,
                    phase: "Transformation failed".into(),
                    error: Some(e),
                    last_message: msg.clone(),
                    finished_at: Some(Instant::now()),
                    ..Default::default()
                };
                push_history(
                    if auto {
                        "Auto-Transform"
                    } else {
                        "Transform All"
                    },
                    0,
                    0,
                    1,
                    msg,
                );
                RUNNING.store(false, Ordering::SeqCst);
                return;
            }
            {
                let mut p = lock(&PROGRESS);
                p.phase = "Scanning shortcuts…".into();
            }
            let mut apps = scan_inner();
            let total = apps.len();
            {
                let mut p = lock(&PROGRESS);
                p.phase = "Applying macOS Tahoe icons…".into();
                p.total = total;
            }

            let mut manifest = load_manifest(&manifest_path());
            let mut manifest_dirty = false;
            let (mut transformed, mut skipped, mut failed) = (0usize, 0usize, 0usize);

            for (i, app) in apps.iter_mut().enumerate() {
                {
                    let mut p = lock(&PROGRESS);
                    p.done = i;
                    p.current_app = app.name.clone();
                    p.transformed = transformed;
                    p.skipped = skipped;
                    p.failed = failed;
                }
                if !app.is_curated && !include_fallback {
                    app.status = "Skipped".into();
                    skipped += 1;
                    continue;
                }
                // System HKCU CLSID icons (This PC, Recycle Bin)
                if !app.clsid_key.is_empty() {
                    let (existed, cur_val) = read_hkcu_str(&app.clsid_key, &app.clsid_val);
                    let cur_clean = cur_val.split(',').next().unwrap_or_default().trim();
                    if tahoe_icons::is_library_ico(cur_clean) {
                        app.status = "Transformed".into();
                        skipped += 1;
                        continue;
                    }
                    let ico = tahoe_icons::ico_path(&app.icon_id);
                    let ico_str = format!("{},0", ico.to_string_lossy());
                    match write_hkcu_str(&app.clsid_key, &app.clsid_val, &ico_str) {
                        Ok(()) => {
                            let added = insert_backup_if_absent(
                                &mut manifest,
                                BackupEntry {
                                    key: app.id.clone(),
                                    kind: "clsid".into(),
                                    path: app.clsid_key.clone(),
                                    orig_icon_path: cur_val,
                                    orig_icon_index: 0,
                                    clsid_value_name: app.clsid_val.clone(),
                                    orig_existed: existed,
                                    applied_ico: ico_str,
                                    app_name: app.name.clone(),
                                    icon_id: app.icon_id.clone(),
                                    timestamp: now_stamp(),
                                },
                            );
                            manifest_dirty |= added;
                            app.status = "Transformed".into();
                            transformed += 1;
                        }
                        Err(e) => {
                            app.status = format!("Error: {e}");
                            failed += 1;
                        }
                    }
                    continue;
                }

                // Regular `.lnk` shortcut
                let p_lnk = Path::new(&app.shortcut_path);
                let Some((_, _, cur_icon, cur_idx)) = read_shortcut(p_lnk) else {
                    app.status = "Skipped".into();
                    skipped += 1;
                    continue;
                };
                if tahoe_icons::is_library_ico(&cur_icon) {
                    app.status = "Transformed".into();
                    skipped += 1;
                    continue;
                }
                let ico_buf = if app.is_curated {
                    tahoe_icons::ico_path(&app.icon_id)
                } else {
                    let src_pm = crate::shell::icon(&app.shortcut_path, 256).or_else(|| {
                        (!app.target_path.is_empty())
                            .then(|| crate::shell::icon(&app.target_path, 256))
                            .flatten()
                    });
                    if let Some(pm) = src_pm {
                        let key = fnv1a_hex(&app.id);
                        tahoe_icons::ensure_fallback_ico(&key, &pm)
                            .unwrap_or_else(|_| tahoe_icons::ico_path("utility"))
                    } else {
                        tahoe_icons::ico_path("utility")
                    }
                };
                let ico_str = ico_buf.to_string_lossy().into_owned();
                match write_shortcut_icon(p_lnk, &ico_str, 0) {
                    Ok(()) => {
                        let added = insert_backup_if_absent(
                            &mut manifest,
                            BackupEntry {
                                key: app.id.clone(),
                                kind: "shortcut".into(),
                                path: app.shortcut_path.clone(),
                                orig_icon_path: cur_icon,
                                orig_icon_index: cur_idx,
                                clsid_value_name: String::new(),
                                orig_existed: true,
                                applied_ico: ico_str,
                                app_name: app.name.clone(),
                                icon_id: app.icon_id.clone(),
                                timestamp: now_stamp(),
                            },
                        );
                        manifest_dirty |= added;
                        app.status = "Transformed".into();
                        transformed += 1;
                    }
                    Err(e) => {
                        if e.contains("denied")
                            || e.contains("2147024891")
                            || e.contains("-2147024891")
                        {
                            app.status = "Permission Denied".into();
                        } else {
                            app.status = "Skipped (Locked)".into();
                        }
                        failed += 1;
                    }
                }
            }

            if manifest_dirty {
                let _ = save_manifest(&manifest_path(), &manifest);
            }
            if transformed > 0 {
                refresh_shell_icon_cache();
            }
            *lock(&DETECTED) = apps;
            let msg = if transformed > 0 {
                format!(
                    "Transformed {transformed} icons · {skipped} unchanged · {failed} protected"
                )
            } else if failed > 0 {
                format!("All editable icons up to date · {failed} protected")
            } else {
                format!("All {skipped} Tahoe icons are up to date")
            };
            push_history(
                if auto {
                    "Auto-Transform"
                } else {
                    "Transform All"
                },
                transformed,
                skipped,
                failed,
                msg.clone(),
            );
            *lock(&PROGRESS) = Progress {
                running: false,
                is_restore: false,
                phase: if transformed > 0 {
                    "Tahoe Icons Applied".into()
                } else {
                    "Tahoe Icons Ready".into()
                },
                current_app: String::new(),
                done: total,
                total,
                transformed,
                skipped,
                failed,
                error: None,
                last_message: msg,
                finished_at: Some(Instant::now()),
            };
            RUNNING.store(false, Ordering::SeqCst);
        })
        .ok();
}

/// Synchronously apply a specific curated Tahoe icon ID to one detected app (backing up original if absent).
pub fn apply_library_icon(app_id: &str, icon_id: &str) -> Result<String, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let _ = tahoe_icons::ensure_library();
    let label = tahoe_icons::meta(icon_id)
        .map(|m| m.label.to_string())
        .unwrap_or_else(|| icon_id.to_string());
    let ico = tahoe_icons::ico_path(icon_id);
    apply_ico_to_app(app_id, &ico, icon_id, &label)
}

/// Synchronously apply a user-downloaded `.ico`/`.png`/`.jpg`/`.webp` icon file to one detected app.
pub fn apply_custom_file_icon(app_id: &str, file: &Path) -> Result<String, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let key = fnv1a_hex(app_id);
    let ico = tahoe_icons::import_custom_icon(&key, file)?;
    let fname = file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Custom")
        .to_string();
    apply_ico_to_app(app_id, &ico, "custom", &format!("Custom ({fname})"))
}

fn apply_ico_to_app(
    app_id: &str,
    ico: &Path,
    icon_id: &str,
    icon_label: &str,
) -> Result<String, String> {
    let app = lock(&DETECTED)
        .iter()
        .find(|a| a.id == app_id)
        .cloned()
        .ok_or_else(|| "App entry not found. Click Scan Applications first.".to_string())?;
    let mut manifest = load_manifest(&manifest_path());
    if !app.clsid_key.is_empty() {
        let (existed, cur_val) = read_hkcu_str(&app.clsid_key, &app.clsid_val);
        let ico_str = format!("{},0", ico.to_string_lossy());
        write_hkcu_str(&app.clsid_key, &app.clsid_val, &ico_str)?;
        insert_backup_if_absent(
            &mut manifest,
            BackupEntry {
                key: app.id.clone(),
                kind: "clsid".into(),
                path: app.clsid_key.clone(),
                orig_icon_path: cur_val,
                orig_icon_index: 0,
                clsid_value_name: app.clsid_val.clone(),
                orig_existed: existed,
                applied_ico: ico_str,
                app_name: app.name.clone(),
                icon_id: icon_id.to_string(),
                timestamp: now_stamp(),
            },
        );
    } else {
        let p_lnk = Path::new(&app.shortcut_path);
        let (_, _, cur_icon, cur_idx) =
            read_shortcut(p_lnk).ok_or_else(|| "Shortcut could not be read.".to_string())?;
        let ico_str = ico.to_string_lossy().into_owned();
        write_shortcut_icon(p_lnk, &ico_str, 0)?;
        insert_backup_if_absent(
            &mut manifest,
            BackupEntry {
                key: app.id.clone(),
                kind: "shortcut".into(),
                path: app.shortcut_path.clone(),
                orig_icon_path: cur_icon,
                orig_icon_index: cur_idx,
                clsid_value_name: String::new(),
                orig_existed: true,
                applied_ico: ico_str,
                app_name: app.name.clone(),
                icon_id: icon_id.to_string(),
                timestamp: now_stamp(),
            },
        );
    }
    let _ = save_manifest(&manifest_path(), &manifest);
    refresh_shell_icon_cache();
    if let Some(slot) = lock(&DETECTED).iter_mut().find(|a| a.id == app_id) {
        slot.icon_id = icon_id.to_string();
        slot.icon_label = icon_label.to_string();
        slot.is_curated = icon_id != "fallback" && icon_id != "custom";
        slot.status = "Transformed".into();
    }
    let msg = format!("Changed {} → {}", app.name, icon_label);
    push_history("Custom Icon", 1, 0, 0, msg.clone());
    lock(&PROGRESS).last_message = msg.clone();
    Ok(msg)
}

/// Restore a single app's original icon from the backup manifest.
pub fn restore_single_icon(app_id: &str) -> Result<String, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mpath = manifest_path();
    let mut manifest = load_manifest(&mpath);
    let Some(e) = manifest.remove(app_id) else {
        return Err("No original backup saved for this item.".into());
    };
    if e.kind == "clsid" {
        if e.orig_existed {
            write_hkcu_str(&e.path, &e.clsid_value_name, &e.orig_icon_path)?;
        } else {
            delete_hkcu_value_or_empty_key(&e.path, &e.clsid_value_name);
        }
    } else {
        let lnk = Path::new(&e.path);
        if lnk.exists() {
            write_shortcut_icon(lnk, &e.orig_icon_path, e.orig_icon_index)?;
        }
    }
    if manifest.is_empty() {
        let _ = std::fs::remove_file(&mpath);
    } else {
        let _ = save_manifest(&mpath, &manifest);
    }
    refresh_shell_icon_cache();
    if let Some(slot) = lock(&DETECTED).iter_mut().find(|a| a.id == app_id) {
        slot.status = "Ready".into();
    }
    let msg = format!("Restored original icon for {}", e.app_name);
    push_history("Restore One", 1, 0, 0, msg.clone());
    lock(&PROGRESS).last_message = msg.clone();
    Ok(msg)
}

/// Synchronously restore all backed-up original icons (used by `--restore-icons` and worker thread).
pub fn restore_all_sync() -> (usize, usize, usize, String) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mpath = manifest_path();
    let manifest = load_manifest(&mpath);
    if manifest.is_empty() {
        tahoe_icons::remove_fallback_icos();
        return (0, 0, 0, "No backed-up icons to restore.".into());
    }
    let mut entries: Vec<BackupEntry> = manifest.into_values().collect();
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    let total = entries.len();
    let (mut restored, mut skipped, mut failed) = (0usize, 0usize, 0usize);
    let mut remaining: HashMap<String, BackupEntry> = HashMap::new();

    for (i, e) in entries.into_iter().enumerate() {
        {
            let mut p = lock(&PROGRESS);
            p.done = i;
            p.total = total;
            p.current_app = e.app_name.clone();
            p.transformed = restored;
            p.skipped = skipped;
            p.failed = failed;
        }
        if e.kind == "clsid" {
            let res = if e.orig_existed {
                write_hkcu_str(&e.path, &e.clsid_value_name, &e.orig_icon_path)
            } else {
                delete_hkcu_value_or_empty_key(&e.path, &e.clsid_value_name);
                Ok(())
            };
            match res {
                Ok(()) => restored += 1,
                Err(_) => {
                    failed += 1;
                    remaining.insert(e.key.clone(), e);
                }
            }
            continue;
        }
        let lnk = Path::new(&e.path);
        if !lnk.exists() {
            skipped += 1;
            continue;
        }
        match write_shortcut_icon(lnk, &e.orig_icon_path, e.orig_icon_index) {
            Ok(()) => restored += 1,
            Err(_) => {
                failed += 1;
                remaining.insert(e.key.clone(), e);
            }
        }
    }

    if remaining.is_empty() {
        let _ = std::fs::remove_file(&mpath);
        tahoe_icons::remove_fallback_icos();
    } else {
        let _ = save_manifest(&mpath, &remaining);
    }
    refresh_shell_icon_cache();
    let msg = format!("Restored {restored} original icons · {skipped} removed · {failed} failed");
    push_history("Restore", restored, skipped, failed, msg.clone());
    (restored, skipped, failed, msg)
}

pub fn start_restore() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    *lock(&PROGRESS) = Progress {
        running: true,
        is_restore: true,
        phase: "Restoring original Windows icons…".into(),
        ..Default::default()
    };
    spawn_overlay();
    std::thread::Builder::new()
        .name("icon-restore".into())
        .spawn(|| {
            let (restored, skipped, failed, msg) = restore_all_sync();
            let refreshed = scan_inner();
            *lock(&DETECTED) = refreshed;
            *lock(&PROGRESS) = Progress {
                running: false,
                is_restore: true,
                phase: "Original Icons Restored".into(),
                done: restored + skipped + failed,
                total: restored + skipped + failed,
                transformed: restored,
                skipped,
                failed,
                last_message: msg,
                finished_at: Some(Instant::now()),
                ..Default::default()
            };
            RUNNING.store(false, Ordering::SeqCst);
        })
        .ok();
}

// ------------------------------------------------------------------ macOS-style loading overlay

const TIMER_OVERLAY: usize = 1;
const OVL_W: u32 = 340;
const OVL_H: u32 = 76;

fn spawn_overlay() {
    if OVERLAY_ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("icon-overlay".into())
        .spawn(|| unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
                return;
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(overlay_proc),
                hInstance: hinst.into(),
                lpszClassName: w!("MacDockIconOverlay"),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let sw = GetSystemMetrics(SM_CXSCREEN).max(OVL_W as i32);
            let x = (sw - OVL_W as i32) / 2;
            let y = 44;
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                w!("MacDockIconOverlay"),
                w!("MacDock Icons"),
                WS_POPUP,
                x,
                y,
                OVL_W as i32,
                OVL_H as i32,
                HWND::default(),
                windows::Win32::UI::WindowsAndMessaging::HMENU::default(),
                hinst,
                None,
            ) else {
                OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
                return;
            };
            let Some(mut surf) = Surface::new(OVL_W, OVL_H) else {
                let _ = DestroyWindow(hwnd);
                OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
                return;
            };
            let born = Instant::now();
            render_overlay(&mut surf, hwnd, x, y, born);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(hwnd, TIMER_OVERLAY, 33, None);
            let mut msg = MSG::default();
            loop {
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let p = progress();
                let done_wait = if p.transformed > 0 || p.is_restore || p.error.is_some() {
                    Duration::from_millis(2400)
                } else {
                    Duration::from_millis(1300)
                };
                if !p.running && p.finished_at.is_some_and(|t| t.elapsed() >= done_wait) {
                    break;
                }
                render_overlay(&mut surf, hwnd, x, y, born);
                std::thread::sleep(Duration::from_millis(33));
            }
            let _ = KillTimer(hwnd, TIMER_OVERLAY);
            let _ = DestroyWindow(hwnd);
            OVERLAY_ACTIVE.store(false, Ordering::SeqCst);
        });
}

unsafe extern "system" fn overlay_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    if msg == WM_TIMER {
        return windows::Win32::Foundation::LRESULT(0);
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn render_overlay(surf: &mut Surface, hwnd: HWND, x: i32, y: i32, born: Instant) {
    let p = progress();
    let alpha_u8 = if let Some(fin) = p.finished_at.filter(|_| !p.running) {
        let hold = if p.transformed > 0 || p.is_restore || p.error.is_some() {
            2.0
        } else {
            0.9
        };
        let e = fin.elapsed().as_secs_f32();
        if e > hold {
            ((1.0 - (e - hold) / 0.4).clamp(0.0, 1.0) * 255.0) as u8
        } else {
            255
        }
    } else {
        let e = born.elapsed().as_secs_f32();
        ((e / 0.22).clamp(0.0, 1.0) * 255.0) as u8
    };

    let Some(mut pm) = Pixmap::new(OVL_W, OVL_H) else {
        return;
    };
    let (w, h) = (OVL_W as f32, OVL_H as f32);
    let col = |r: u8, g: u8, b: u8, a: u8| Color::from_rgba8(b, g, r, a);

    // Shadow & obsidian Liquid Glass pill body
    if let Some(sh) =
        crate::gfx::rrect_shadow(12.0, 8.0, w - 24.0, h - 18.0, 16.0, 8.0, (0, 0, 0, 0x7A))
    {
        pm.draw_pixmap(
            0,
            0,
            sh.0.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::from_translate(sh.1, sh.2),
            None,
        );
    }
    if let Some(body) = crate::gfx::rrect(12.0, 6.0, w - 24.0, h - 18.0, 16.0) {
        let mut gp = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(lg) = LinearGradient::new(
            Point::from_xy(0.0, 6.0),
            Point::from_xy(0.0, h - 12.0),
            vec![
                GradientStop::new(0.0, col(36, 40, 52, 236)),
                GradientStop::new(1.0, col(18, 20, 28, 238)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            gp.shader = lg;
        }
        pm.fill_path(&body, &gp, FillRule::Winding, Transform::identity(), None);
        let mut rim = Paint {
            anti_alias: true,
            ..Default::default()
        };
        rim.set_color(col(255, 255, 255, 68));
        pm.stroke_path(
            &body,
            &rim,
            &Stroke {
                width: 1.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }

    // Animated ring spinner (while running) or checkmark/warning badge (done)
    let (scx, scy, sr) = (40.0f32, 35.0f32, 11.5f32);
    if p.running {
        let head = (born.elapsed().as_secs_f32() * 9.0) as usize % 8;
        for i in 0..8 {
            let ang = i as f32 / 8.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let (si, co) = ang.sin_cos();
            let age = (head + 8 - i) % 8;
            let a = (240.0 * (1.0 - age as f32 / 8.0)).max(46.0) as u8;
            let mut pb = PathBuilder::new();
            pb.move_to(scx + co * 6.0, scy + si * 6.0);
            pb.line_to(scx + co * sr, scy + si * sr);
            if let Some(lp) = pb.finish() {
                let mut sp = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                sp.set_color(col(112, 198, 255, a));
                pm.stroke_path(
                    &lp,
                    &sp,
                    &Stroke {
                        width: 2.2,
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        }
    } else {
        let badge_c = if p.error.is_some() {
            col(255, 69, 58, 240)
        } else {
            col(48, 209, 88, 240)
        };
        if let Some(c) = PathBuilder::from_circle(scx, scy, sr) {
            let mut bp = Paint {
                anti_alias: true,
                ..Default::default()
            };
            bp.set_color(badge_c);
            pm.fill_path(&c, &bp, FillRule::Winding, Transform::identity(), None);
        }
        let mut cb = PathBuilder::new();
        cb.move_to(scx - 4.8, scy + 0.2);
        cb.line_to(scx - 1.2, scy + 4.0);
        cb.line_to(scx + 5.2, scy - 3.6);
        if let Some(cp) = cb.finish() {
            let mut wp = Paint {
                anti_alias: true,
                ..Default::default()
            };
            wp.set_color(col(255, 255, 255, 255));
            pm.stroke_path(
                &cp,
                &wp,
                &Stroke {
                    width: 2.2,
                    line_cap: LineCap::Round,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }

    // Crisp text lines
    let f_title = crate::gfx::Font {
        face: crate::gfx::ui_face(),
        px: 13,
        weight: 600,
    };
    let f_sub = crate::gfx::Font {
        face: crate::gfx::ui_face(),
        px: 11,
        weight: 400,
    };
    let title = if p.phase.is_empty() {
        "macOS Tahoe Icons"
    } else {
        &p.phase
    };
    let sub = if p.running {
        if p.total > 0 && !p.current_app.is_empty() {
            format!("{} ({}/{})", p.current_app, p.done + 1, p.total)
        } else {
            "Scanning desktop & Start Menu…".into()
        }
    } else {
        p.last_message.clone()
    };
    if let Some(tp) = crate::gfx::smooth_text_ex(title, f_title, (245, 248, 255)) {
        pm.draw_pixmap(
            62,
            16,
            tp.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    if let Some(sp) = crate::gfx::smooth_text_ex(&sub, f_sub, (186, 198, 218)) {
        pm.draw_pixmap(
            62,
            33,
            sp.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }

    // Progress bar
    let (bx, by, bw, bh) = (62.0f32, 50.0f32, w - 88.0, 4.0f32);
    if let Some(track) = crate::gfx::rrect(bx, by, bw, bh, 2.0) {
        let mut tp = Paint {
            anti_alias: true,
            ..Default::default()
        };
        tp.set_color(col(255, 255, 255, 34));
        pm.fill_path(&track, &tp, FillRule::Winding, Transform::identity(), None);
    }
    let frac = if !p.running {
        1.0
    } else if p.total > 0 {
        (p.done as f32 / p.total as f32).clamp(0.08, 1.0)
    } else {
        0.28 + 0.18 * (born.elapsed().as_secs_f32() * 3.0).sin().abs()
    };
    if let Some(fill) = crate::gfx::rrect(bx, by, (bw * frac).max(6.0), bh, 2.0) {
        let mut fp = Paint {
            anti_alias: true,
            ..Default::default()
        };
        fp.set_color(if p.error.is_some() {
            col(255, 69, 58, 255)
        } else if !p.running {
            col(48, 209, 88, 255)
        } else {
            col(10, 132, 255, 255)
        });
        pm.fill_path(&fill, &fp, FillRule::Winding, Transform::identity(), None);
    }

    surf.pixmap().draw_pixmap(
        0,
        0,
        pm.as_ref(),
        &tiny_skia::PixmapPaint {
            blend_mode: tiny_skia::BlendMode::Source,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
    surf.present_alpha(hwnd, x, y, alpha_u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_expected_apps_accurately() {
        assert_eq!(
            match_app_icon(
                "Google Chrome",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                ""
            )
            .map(|x| x.0),
            Some("chrome")
        );
        assert_eq!(
            match_app_icon("Edge", r"C:\...\msedge.exe", "").map(|x| x.0),
            Some("edge")
        );
        assert_eq!(
            match_app_icon("File Explorer", r"C:\Windows\explorer.exe", "").map(|x| x.0),
            Some("finder")
        );
        assert_eq!(
            match_app_icon("Windows Settings", "", "ms-settings:").map(|x| x.0),
            Some("settings")
        );
        assert_eq!(
            match_app_icon(
                "Recycle Bin",
                r"C:\Windows\explorer.exe",
                "{645FF040-5081-101B-9F08-00AA002F954E}"
            )
            .map(|x| x.0),
            Some("trash_empty")
        );
        assert_eq!(
            match_app_icon("This PC - Shortcut", r"C:\Windows\explorer.exe", "").map(|x| x.0),
            Some("this_pc")
        );
        assert_eq!(
            match_app_icon("Visual Studio Code", r"C:\...\Code.exe", "").map(|x| x.0),
            Some("vscode")
        );
        assert_eq!(
            match_app_icon("Gemini", r"C:\Apps\Gemini\Gemini.exe", "").map(|x| x.0),
            Some("gemini")
        );
        assert_eq!(
            match_app_icon("Discord", r"C:\Apps\Discord.exe", "").map(|x| x.0),
            Some("discord")
        );
        assert_eq!(
            match_app_icon("GitHub Desktop", r"C:\Apps\GitHubDesktop.exe", "").map(|x| x.0),
            Some("github")
        );
        assert_eq!(
            match_app_icon("Notepad", r"C:\Windows\notepad.exe", "").map(|x| x.0),
            Some("notepad")
        );
        assert_eq!(
            match_app_icon("Antigravity", r"C:\Apps\Antigravity.exe", "").map(|x| x.0),
            Some("antigravity")
        );
        assert_eq!(
            match_app_icon("Unknown Custom App", r"C:\Apps\custom.exe", ""),
            None
        );
    }

    #[test]
    fn backup_manifest_never_duplicates_or_overwrites_original() {
        let dir = std::env::temp_dir().join(format!("macdock_icon_bk_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("manifest.json");
        let mut map = HashMap::new();
        let e1 = BackupEntry {
            key: r"c:\users\u\desktop\chrome.lnk".into(),
            kind: "shortcut".into(),
            path: r"C:\Users\u\Desktop\Chrome.lnk".into(),
            orig_icon_path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
            orig_icon_index: 0,
            clsid_value_name: String::new(),
            orig_existed: true,
            applied_ico: r"C:\AppData\MacDock\tahoe_icons\chrome.ico".into(),
            app_name: "Chrome".into(),
            icon_id: "chrome".into(),
            timestamp: "2026-12-26 12:00:00".into(),
        };
        let e2 = BackupEntry {
            orig_icon_path: r"C:\SHOULD_NOT_OVERWRITE\chrome.ico".into(),
            ..e1.clone()
        };
        assert!(insert_backup_if_absent(&mut map, e1));
        assert!(!insert_backup_if_absent(&mut map, e2));
        save_manifest(&p, &map).unwrap();
        let loaded = load_manifest(&p);
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded[r"c:\users\u\desktop\chrome.lnk"].orig_icon_path,
            r"C:\Program Files\Google\Chrome\Application\chrome.exe"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
