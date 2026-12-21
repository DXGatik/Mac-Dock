//! macOS-style menu bar (port of MenuBarWindow.cs): Windows logo menu, the active app's name, generic app
//! menus that send real shortcuts to it, then status items (tray chevron, battery, network, search, Control
//! Center) and the clock. One layered window across the top of the primary screen with an acrylic accent
//! behind it, reserved as an AppBar so maximized windows stop under it. Drawn only when something changes.

use std::collections::HashMap;
use std::time::Duration;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, PixmapPaint,
    Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SetSuspendState, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, TrackMouseEvent, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::{self, Font, Surface};
use crate::menu::{self, Entry};
use crate::shell::{self, Shell};
use crate::{push, Ev};

const H: f64 = 30.0;
const FONT_PX: f64 = 14.0;
const GLYPH_PX: f64 = 15.0;
const PAD_X: f64 = 9.0; // inside each button
const GAP: f64 = 1.0; // between buttons
const SIDE: f64 = 10.0; // from the screen edges
const CB_APPBAR: u32 = WM_APP + 21;
/// an update worker finished (update::take_install has its result)
const WM_UPDATE_DONE: u32 = WM_APP + 22;
const TIMER_TICK: usize = 1;
const TIMER_DISPLAY: usize = 2;
/// a new wallpaper has faded in: read the desktop again
const TIMER_WALLPAPER: usize = 3;
/// the solid-menu-bar crossfade (about 150 ms of 16 ms steps)
const TIMER_SOLID: usize = 4;
/// the Dynamic Island equalizer animation (runs only while music is actively playing)
const TIMER_ISLAND: usize = 5;
/// top-edge peek check for MenuBarAutoHide
const TIMER_AUTOHIDE: usize = 6;
/// smooth hover-capsule fade for regular menu bar items (stops automatically once settled)
const TIMER_HOVER: usize = 7;
const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMRESUMESUSPEND: usize = 0x07;
const PBT_APMRESUMEAUTOMATIC: usize = 0x12;
const WM_MOUSELEAVE: u32 = 0x02A3;

const VK_CONTROL: u8 = 0x11;
const VK_SHIFT: u8 = 0x10;
const VK_LWIN: u8 = 0x5B;
const VK_F11: u8 = 0x7A;

pub enum BarEv {
    UpdateDone,
    Move(i32),
    Leave,
    Up(i32),
    RightUp(i32),
    Timer(usize),
    AppBar(usize, isize),
    Display,
    Wallpaper,
    PowerResume,
    Media,
    Wheel(i32, i16),
}

/// What the bar asks the app to do.
pub enum BarAct {
    Quit,
    /// an update was put in place: start it and quit
    Restart,
    ToggleAutoHide,
    Fullscreen,
    /// a menu bar setting was switched; the app saves it to config.json
    Option(BarOpt, bool),
    /// open (or close, if it is the open one) a menu bar extra under the item spanning these screen px
    Flyout(Extra, i32, i32),
    OpenSettings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarOpt {
    BatteryPercent,
    AiUsage,
    TrayIcons,
    NowPlaying,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Extra {
    Tray,
    Ai,
    Battery,
    Wifi,
    ControlCenter,
    Calendar,
    NowPlaying,
    Settings,
    QuickNotes,
    Calculator,
    Launchpad,
    Spotlight,
}

impl Extra {
    /// A panel of its own in the middle of the screen, not a drop-down under its menu bar item.
    pub fn centred(self) -> bool {
        matches!(self, Extra::Settings | Extra::QuickNotes | Extra::Calculator | Extra::Launchpad | Extra::Spotlight)
    }

    /// A window of its own (traffic lights, stays open, can be dragged), not a drop-down.
    pub fn is_window(self) -> bool {
        self == Extra::Settings
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Logo,
    App,
    Menu(&'static str),
    NowPlaying,
    Chevron,
    Ai,
    Battery,
    Net,
    Notif,
    Apps,
    Search,
    Cc,
    Clock,
}

struct Slot {
    item: Item,
    x: f64, // DIPs, button left
    w: f64, // button width (with padding)
}

// ------------------------------------------------------------------ status sources

fn power() -> Option<(u8, bool, bool)> {
    let mut ps = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut ps).ok()? };
    if ps.BatteryFlag == 128 || ps.BatteryLifePercent > 100 {
        return None; // no battery
    }
    let on_ac = ps.ACLineStatus == 1;
    Some((ps.BatteryLifePercent, on_ac, on_ac && ps.BatteryFlag & 8 != 0))
}

/// What the network icon shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Net {
    Wifi(u8), // bars 0-3
    Wired,
    /// connected, but no internet (local network only, or a captive portal not signed in yet)
    WifiLimited,
    WiredLimited,
    /// nothing connected
    Off,
}

pub mod net {
    use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};

    /// Connected SSID and its signal bars (0-3). Cheap: no scan.
    pub fn current() -> Option<(String, u8)> {
        let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
        if !p.IsWlanConnectionProfile().ok()? {
            return None;
        }
        let ssid = p.WlanConnectionProfileDetails().ok()?.GetConnectedSsid().ok()?.to_string();
        let bars = p.GetSignalBars().ok().and_then(|r| r.Value().ok()).map(bars).unwrap_or(3);
        (!ssid.is_empty()).then_some((ssid, bars))
    }

    /// The connected network wants a web sign-in before it passes traffic (hotel or campus Wi-Fi): Windows reports
    /// ConstrainedInternetAccess for it. Cheap, but the flyout calls it on its worker thread like the other reads.
    pub fn captive() -> bool {
        NetworkInformation::GetInternetConnectionProfile()
            .and_then(|p| p.GetNetworkConnectivityLevel())
            .is_ok_and(|l| l == NetworkConnectivityLevel::ConstrainedInternetAccess)
    }

    pub fn bars(signal: u8) -> u8 {
        match signal {
            4.. => 3,
            2 | 3 => 2,
            1 => 1,
            _ => 0,
        }
    }

    /// The best connected network right now as (is Wi-Fi, reaches the internet); None when nothing is connected.
    pub fn link() -> Option<(bool, bool)> {
        use windows::Networking::Connectivity::ConnectionProfile;
        let rate = |p: &ConnectionProfile| -> Option<(bool, bool, i32)> {
            let l = p.GetNetworkConnectivityLevel().ok()?;
            (l != NetworkConnectivityLevel::None).then(|| (p.IsWlanConnectionProfile().unwrap_or(false), l == NetworkConnectivityLevel::InternetAccess, l.0))
        };
        if let Some((w, i, _)) = NetworkInformation::GetInternetConnectionProfile().ok().and_then(|p| rate(&p)) {
            return Some((w, i));
        }
        // no internet profile: is anything connected at all (a LAN without internet, a Wi-Fi behind a portal)?
        let all = NetworkInformation::GetConnectionProfiles().ok()?;
        (0..all.Size().unwrap_or(0)).filter_map(|i| all.GetAt(i).ok()).filter_map(|p| rate(&p)).max_by_key(|r| (r.2, r.0)).map(|(w, i, _)| (w, i))
    }

    /// On a wired (or other non-Wi-Fi) connection.
    pub fn wired() -> bool {
        let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return false };
        !p.IsWlanConnectionProfile().unwrap_or(true)
            && !p.IsWwanConnectionProfile().unwrap_or(true)
            && p.GetNetworkConnectivityLevel().map(|l| l != NetworkConnectivityLevel::None).unwrap_or(false)
    }
}

fn read_net() -> Net {
    match net::link() {
        None => Net::Off,
        Some((true, true)) => Net::Wifi(net::current().map_or(3, |c| c.1)),
        Some((false, true)) => Net::Wired,
        Some((true, false)) => Net::WifiLimited,
        Some((false, false)) => Net::WiredLimited,
    }
}

/// The network icon's state, read every 5 s on a thread of its own. The WinRT calls take ~7 ms on the UI
/// thread (measured 27 Nov 2026), which held up a dock frame every 5 s; here they hold up nothing.
static NET: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

fn watch_net() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("net-watch".into()).spawn(|| {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            loop {
                let c = match read_net() {
                    Net::Wifi(b) => b.min(3),
                    Net::Wired => 4,
                    Net::Off => 5,
                    Net::WifiLimited => 6,
                    Net::WiredLimited => 7,
                };
                NET.store(c, std::sync::atomic::Ordering::Relaxed);
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    });
}

/// The last state the watcher read, or None before its first read.
fn net_now() -> Option<Net> {
    match NET.load(std::sync::atomic::Ordering::Relaxed) {
        b @ 0..=3 => Some(Net::Wifi(b)),
        4 => Some(Net::Wired),
        5 => Some(Net::Off),
        6 => Some(Net::WifiLimited),
        7 => Some(Net::WiredLimited),
        _ => None,
    }
}

fn clock_text() -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let t = unsafe { GetLocalTime() };
    if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
        let day = ["日", "一", "二", "三", "四", "五", "六"][t.wDayOfWeek as usize % 7];
        return format!("{}月{}日 周{day}   {}", t.wMonth, t.wDay, crate::i18n::hm(t.wHour, t.wMinute));
    }
    format!(
        "{} {} {}   {}",
        DAYS[t.wDayOfWeek as usize % 7], t.wDay, MONTHS[(t.wMonth as usize + 11) % 12], crate::i18n::hm(t.wHour, t.wMinute)
    )
}

// ------------------------------------------------------------------ input and system helpers

/// Press the keys in order, release them in reverse.
pub fn key(vks: &[u8]) {
    unsafe {
        for &vk in vks {
            keybd_event(vk, 0, KEYBD_EVENT_FLAGS(0), 0);
        }
        for &vk in vks.iter().rev() {
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}

fn confirm(owner: HWND, q: &str) -> bool {
    let t = shell::wide(q);
    unsafe {
        MessageBoxW(owner, windows::core::PCWSTR(t.as_ptr()), w!("MacDock"), MB_OKCANCEL | MB_ICONQUESTION | MB_TOPMOST) == IDOK
    }
}

fn inform(owner: HWND, msg: &str) {
    let t = shell::wide(msg);
    unsafe {
        MessageBoxW(owner, windows::core::PCWSTR(t.as_ptr()), w!("MacDock"), MB_OK | MB_ICONINFORMATION | MB_TOPMOST);
    }
}

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

/// Where Task Manager's Startup apps page (and Settings > Apps > Startup) records an entry it turned off.
const STARTUP_APPROVED: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

/// The command line in the Run key, if there is one.
fn run_value() -> Option<String> {
    unsafe {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("MacDock"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)).ok().ok()?;
        let n = (len as usize / 2).saturating_sub(1).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

/// Turned off in Task Manager's Startup apps: the Run value is still there, but Windows skips it (#25: the menu
/// said "Open MacDock at Login" was on while nothing started). The first byte is odd when it is off.
fn startup_disabled() -> bool {
    unsafe {
        let mut buf = [0u8; 16];
        let mut len = buf.len() as u32;
        RegGetValueW(HKEY_CURRENT_USER, STARTUP_APPROVED, w!("MacDock"), RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)).is_ok()
            && len > 0
            && buf[0] & 1 == 1
    }
}

fn at_login() -> bool {
    run_value().is_some() && !startup_disabled()
}

fn set_run_value(k: HKEY) {
    if let Ok(exe) = std::env::current_exe() {
        let v = shell::wide(&format!("\"{}\"", exe.display()));
        unsafe {
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            let _ = RegSetValueExW(k, w!("MacDock"), 0, REG_SZ, Some(bytes));
        }
    }
}

/// Clear Task Manager's "off" mark, so the Run value counts again.
fn clear_startup_disabled() {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, STARTUP_APPROVED, 0, KEY_SET_VALUE, &mut k).is_ok() {
            let _ = RegDeleteValueW(k, w!("MacDock"));
            let _ = RegCloseKey(k);
        }
    }
}

fn toggle_login() {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE | KEY_QUERY_VALUE, &mut k).is_err() {
            return;
        }
        if at_login() {
            let _ = RegDeleteValueW(k, w!("MacDock"));
        } else {
            set_run_value(k);
            clear_startup_disabled();
        }
        let _ = RegCloseKey(k);
    }
}

/// At start: when "Open MacDock at Login" is on but its Run value points at an exe that is no longer there
/// (macdock.exe moved, or unzipped again somewhere else), point it at this one, so the next login starts it (#25).
pub fn heal_login() {
    let Some(cmd) = run_value() else { return };
    let path = cmd.trim().trim_matches('"');
    if path.is_empty() || std::path::Path::new(path).is_file() {
        return;
    }
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut k).is_ok() {
            set_run_value(k);
            let _ = RegCloseKey(k);
        }
    }
}

// ------------------------------------------------------------------ window

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let x = (l.0 & 0xFFFF) as i16 as i32;
    match msg {
        WM_MOUSEMOVE => push(Ev::Bar(BarEv::Move(x))),
        WM_MOUSELEAVE => push(Ev::Bar(BarEv::Leave)),
        WM_LBUTTONUP => push(Ev::Bar(BarEv::Up(x))),
        WM_RBUTTONUP => push(Ev::Bar(BarEv::RightUp(x))),
        WM_TIMER => push(Ev::Bar(BarEv::Timer(w.0))),
        WM_MOUSEWHEEL => push(Ev::Bar(BarEv::Wheel(x, ((w.0 >> 16) & 0xFFFF) as u16 as i16))),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE => push(Ev::Bar(BarEv::Display)),
        WM_POWERBROADCAST if w.0 == PBT_APMRESUMEAUTOMATIC || w.0 == PBT_APMRESUMESUSPEND => push(Ev::Bar(BarEv::PowerResume)),
        WM_SETTINGCHANGE if w.0 == SPI_SETDESKWALLPAPER.0 as usize => push(Ev::Bar(BarEv::Wallpaper)),
        WM_DPICHANGED => {
            push(Ev::Bar(BarEv::Display));
            return LRESULT(0); // we place ourselves
        }
        CB_APPBAR => push(Ev::Bar(BarEv::AppBar(w.0, l.0))),
        WM_UPDATE_DONE => push(Ev::Bar(BarEv::UpdateDone)),
        crate::widget_data::WM_BAR_MEDIA => push(Ev::Bar(BarEv::Media)),
        _ => {}
    }
    DefWindowProcW(h, msg, w, l)
}

pub fn create_window() -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("MacDockMenuBar"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("MacDockMenuBar"), w!("MacDock Menu Bar"), WS_POPUP, 0, 0, 1, 1, HWND::default(), HMENU::default(), hinst, None,
        )
        .unwrap()
    }
}

// ------------------------------------------------------------------ the bar

pub struct MenuBar {
    pub hwnd: HWND,
    shell: Shell,
    dpi: f64,
    screen_w: f64,
    screen_h: f64,
    appbar: bool,
    hidden: bool,
    /// up over a full-screen app: drawn on a dark strip of its own (see set_over_app)
    over_app: bool,
    tray: bool,
    ai: bool,
    battery_pct: bool,
    ai_gen: u64,
    ai_label: String,
    ai_pct: Option<f64>,
    ai_available: bool,
    ai_active: bool,
    surface: Option<Surface>,
    dark_text: bool, // the wallpaper behind the bar is bright, so the content is drawn black
    slots: Vec<Slot>,
    hover: Option<usize>,
    open: Option<usize>,  // its menu or flyout is up
    target: HWND,         // the last foreground window that isn't ours
    app_name: String,
    names: HashMap<u32, String>,
    clock: String,
    update: bool, // a newer release is out: dot on the logo, item in its menu
    battery: Option<(u8, bool, bool)>,
    net: Net,
    tracking: bool,
    dirty: bool,
    pub auto_hide_dock: bool,
    solid_opt: bool,      // Settings: go solid while a maximized window is under the bar
    covered: bool,        // such a window is under the bar now
    solid_mix: f32,       // 0 = the usual bar, 1 = solid; crossfades to `covered`
    solid_dark: bool,     // the colour the solid bar takes: dark in Windows dark mode
    reduce_motion: bool,  // snap instead of crossfading
    np_opt: bool,         // Settings: Dynamic Island Now Playing pill in center
    notif_bell: bool,     // Settings: Notifications bell icon opening Action Center (Win+N)
    np_media: Option<crate::widget_data::Media>,
    np_timer: Option<crate::widget_data::LiveTimer>,
    np_phase: f32,        // equalizer wave phase (radians)
    np_scroll: f32,       // marquee scroll phase (seconds-ish ticks)
    np_has_overflow: bool, // Bug #6: only advance marquee when title genuinely overflows
    np_anim: bool,        // TIMER_ISLAND currently active
    np_cur_ms: u32,       // active timer interval (16 ms while hovering/expanding, island_ms when steady)
    np_last_tick: std::time::Instant,
    np_hover_paint: Option<std::time::Instant>,
    np_art_cache: Option<(String, u32, Pixmap)>, // cached rounded album art at fixed crisp size (scaled on zoom)
    np_title_cache: Option<(String, i32, Pixmap)>, // cached rasterized track title (zero DirectWrite/frame!)
    np_glyph_cache: HashMap<(&'static str, i32), Pixmap>, // cached Prev/Play/Pause/Next glyphs
    base_layer: Option<Pixmap>, // full menu bar rendered without Dynamic Island (avoids re-blurring per tick)
    island_buf: Option<Pixmap>, // reused scratch buffer so dirty-slice updates allocate zero bytes/frame
    base_dirty: bool,
    snow_on: bool,              // festive snow cap resting on the Dynamic Notch top edge
    // V0.5 Dynamic Island HUD (Volume, Charger, Caps Lock)
    hud: Option<(String, (u8, u8, u8), std::time::Instant)>,
    last_vol: Option<u32>,
    last_ac: Option<bool>,
    last_caps: bool,
    // V0.5 Privacy dots (mic / camera active via Windows ConsentStore registry)
    privacy_opt: bool,
    mic_active: bool,
    cam_active: bool,
    privacy_tick: u32,
    // V0.5 Menu Bar Auto-Hide & Hideable icons
    auto_hide_opt: bool,
    bar_peek: bool,
    show_search: bool,
    show_apps: bool,
    left_count: usize,
    last_click_x: i32,
    island_ms: u32,
    disable_blur: bool,
    disable_transparency: bool,
    np_hover_mix: f32, // smooth 0..1 hover expansion animation on Music Dynamic Island
    np_art_pop: f32,   // 0..1 track-change album art pop-in & specular sweep
    np_c1: (f32, f32, f32), // smoothly interpolated primary artwork RGB
    np_c2: (f32, f32, f32), // smoothly interpolated secondary artwork RGB
    pointer_x: f32,    // DIPs, tracked for cursor-following specular gleam on the notch
    slot_hover: Vec<f32>, // smooth per-slot 0..1 hover fade for regular menu bar items
    hover_anim: bool,  // TIMER_HOVER currently active
    glass_preset: String,
    glass_reflection: f32,
    glass_border: f32,
    glass_shadow: f32,
    audio_reactive: bool,
    audio_viz_style: String,
    audio_intensity: f32,
}

impl MenuBar {
    pub fn new(hwnd: HWND, tray: bool, ai: bool, battery_pct: bool) -> MenuBar {
        crate::widget_data::set_bar_notify(hwnd);
        let (sw, sh, dpi) = crate::dock::primary_screen();
        let b = power();
        let n = read_net();
        watch_net();
        let last_caps = unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x14) & 1) != 0 };
        let last_vol = crate::sysctl::volume().map(|v| (v * 100.0).round() as u32);
        let last_ac = b.map(|(_, ac, _)| ac);
        MenuBar {
            hwnd, shell: Shell::default(), dpi, screen_w: sw, screen_h: sh, appbar: false, hidden: false, over_app: false, tray, battery_pct,
            ai, ai_gen: u64::MAX, ai_label: String::new(), ai_pct: None, ai_available: false, ai_active: false,
            surface: None, dark_text: false, slots: Vec::new(), hover: None, open: None, target: HWND::default(),
            app_name: "File Explorer".into(), names: HashMap::new(), clock: clock_text(), update: false, battery: b, net: n,
            tracking: false, dirty: true, auto_hide_dock: false,
            solid_opt: false, covered: false, solid_mix: 0.0, solid_dark: false, reduce_motion: false,
            np_opt: true, notif_bell: true, np_media: None, np_timer: None, np_phase: 0.0, np_scroll: 0.0, np_has_overflow: false, np_anim: false,
            np_cur_ms: 0, np_last_tick: std::time::Instant::now(), np_hover_paint: None,
            np_art_cache: None, np_title_cache: None, np_glyph_cache: HashMap::new(),
            base_layer: None, island_buf: None, base_dirty: true, snow_on: false,
            hud: None, last_vol, last_ac, last_caps,
            privacy_opt: true, mic_active: false, cam_active: false, privacy_tick: 0,
            auto_hide_opt: false, bar_peek: false, show_search: true, show_apps: true, left_count: 7, last_click_x: 0,
            island_ms: 33, disable_blur: false, disable_transparency: false, np_hover_mix: 0.0,
            np_art_pop: 1.0, np_c1: (214.0, 218.0, 228.0), np_c2: (126.0, 134.0, 152.0),
            pointer_x: 0.0, slot_hover: Vec::new(), hover_anim: false,
            glass_preset: "liquid".into(), glass_reflection: 0.65, glass_border: 0.55, glass_shadow: 0.60,
            audio_reactive: true, audio_viz_style: "bars".into(), audio_intensity: 0.80,
        }
    }

    pub fn set_snow(&mut self, on: bool) {
        if self.snow_on != on {
            self.snow_on = on;
            self.dirty = true;
            self.render();
        }
    }

    pub fn set_glass_and_audio(
        &mut self,
        preset: &str,
        refl: f64,
        border: f64,
        shadow: f64,
        reactive: bool,
        viz_style: &str,
        intensity: f64,
    ) {
        self.glass_preset = preset.to_string();
        self.glass_reflection = (refl as f32).clamp(0.0, 1.0);
        self.glass_border = (border as f32).clamp(0.0, 1.0);
        self.glass_shadow = (shadow as f32).clamp(0.0, 1.0);
        self.audio_reactive = reactive;
        self.audio_viz_style = viz_style.to_string();
        self.audio_intensity = (intensity as f32).clamp(0.2, 1.0);
        self.base_dirty = true;
        self.dirty = true;
        self.render();
    }

    pub fn set_perf_options(&mut self, perf_mode: &str, disable_blur: bool, disable_transparency: bool) {
        let new_ms = match perf_mode {
            "low" => 80,
            "high" => 20,
            _ => 33, // tuned ~30 fps for 2C/4T i3-1115G4 + Intel UHD graphics
        };
        let eff_blur = disable_blur || perf_mode == "low";
        let changed = self.island_ms != new_ms || self.disable_blur != eff_blur || self.disable_transparency != disable_transparency;
        self.island_ms = new_ms;
        self.disable_blur = eff_blur;
        self.disable_transparency = disable_transparency;
        if changed {
            self.sync_island_timer();
            self.base_dirty = true;
            self.dirty = true;
            self.render();
        }
    }

    pub fn set_v05_options(&mut self, auto_hide: bool, show_search: bool, show_apps: bool, privacy_dots: bool) {
        self.auto_hide_opt = auto_hide;
        self.show_search = show_search;
        self.show_apps = show_apps;
        self.privacy_opt = privacy_dots;
        if !privacy_dots {
            self.mic_active = false;
            self.cam_active = false;
        }
        unsafe {
            if auto_hide {
                SetTimer(self.hwnd, TIMER_AUTOHIDE, 120, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_AUTOHIDE);
                self.bar_peek = false;
            }
        }
        self.base_dirty = true;
        self.dirty = true;
        self.render();
    }

    fn show_hud(&mut self, text: String, accent: (u8, u8, u8)) {
        self.hud = Some((text, accent, std::time::Instant::now() + Duration::from_millis(1800)));
        self.dirty = true;
        self.render_island_only();
    }

    fn sync_autohide_window(&mut self) {
        if !self.auto_hide_opt || self.hidden {
            return;
        }
        let mut pt = POINT::default();
        unsafe { let _ = GetCursorPos(&mut pt); }
        let near_top = pt.y <= (4.0 * self.dpi).round() as i32;
        let inside = pt.y <= self.px(H) + 2;
        let want_show = !self.covered || near_top || (self.bar_peek && inside) || self.open.is_some();
        if want_show != self.bar_peek {
            self.bar_peek = want_show;
            let _ = unsafe { ShowWindow(self.hwnd, if want_show { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }
    }

    pub fn set_notif_bell_option(&mut self, on: bool) {
        if self.notif_bell != on {
            self.notif_bell = on;
            self.base_dirty = true;
            self.dirty = true;
            self.render();
        }
    }

    pub fn set_now_playing_option(&mut self, on: bool) {
        self.np_opt = on;
        crate::widget_data::set_bar_media(on && !self.hidden);
        if !on {
            self.np_media = None;
            self.sync_island_timer();
        } else {
            self.read_media();
        }
        self.dirty = true;
        self.render();
    }

    fn read_media(&mut self) {
        if !self.np_opt {
            return;
        }
        let now = crate::widget_data::current_media();
        let changed = match (&self.np_media, &now) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                a.title != b.title || a.artist != b.artist || a.playing != b.playing || a.art.is_some() != b.art.is_some() || a.pos_secs != b.pos_secs
            }
            _ => true,
        };
        if changed {
            let art_arrived = match (&self.np_media, &now) {
                (Some(a), Some(b)) => a.art.is_none() && b.art.is_some(),
                _ => false,
            };
            let song_changed = match (&self.np_media, &now) {
                (Some(a), Some(b)) => a.title != b.title || a.artist != b.artist || art_arrived,
                _ => true,
            };
            if song_changed {
                self.np_art_cache = None;
                self.np_title_cache = None;
                self.np_scroll = 0.0;
                self.np_art_pop = if self.reduce_motion { 1.0 } else { 0.0 };
                self.base_dirty = true;
            }
            if self.reduce_motion {
                if let Some(m) = &now {
                    self.np_c1 = (m.accent.0 as f32, m.accent.1 as f32, m.accent.2 as f32);
                    self.np_c2 = (m.accent2.0 as f32, m.accent2.1 as f32, m.accent2.2 as f32);
                }
            }
            self.np_media = now;
            self.dirty = true;
        }
        let timer = crate::widget_data::live_timer();
        if timer != self.np_timer {
            self.np_timer = timer;
            self.dirty = true;
        }
        self.sync_island_timer();
    }

    fn island_hovered(&self) -> bool {
        let check = |idx: Option<usize>| idx.and_then(|i| self.slots.get(i)).is_some_and(|s| s.item == Item::NowPlaying);
        check(self.hover) || check(self.open)
    }

    fn np_color_settling(&self) -> bool {
        let Some(m) = &self.np_media else { return false };
        let diff = (self.np_c1.0 - m.accent.0 as f32).abs()
            + (self.np_c1.1 - m.accent.1 as f32).abs()
            + (self.np_c1.2 - m.accent.2 as f32).abs()
            + (self.np_c2.0 - m.accent2.0 as f32).abs()
            + (self.np_c2.1 - m.accent2.1 as f32).abs()
            + (self.np_c2.2 - m.accent2.2 as f32).abs();
        diff > 2.5
    }

    fn sync_island_timer(&mut self) {
        let target = if self.island_hovered() { 1.0 } else { 0.0 };
        let transitioning = (self.np_hover_mix - target).abs() > 0.005 || self.np_art_pop < 0.995 || self.np_color_settling();
        let playing = self.np_media.as_ref().is_some_and(|m| m.playing);
        // Only run TIMER_ISLAND while playing or animating; resting on a paused notch uses 0% CPU.
        let want = self.np_opt && !self.hidden && !self.reduce_motion && (playing || transitioning);
        // Burst at 60 fps (16 ms) while expanding/collapsing/crossfading; settle back to island_ms (33 ms) afterward.
        let want_ms = if transitioning && self.island_ms <= 40 { 16 } else { self.island_ms };
        if want == self.np_anim && (!want || want_ms == self.np_cur_ms) {
            return;
        }
        self.np_anim = want;
        self.np_cur_ms = if want { want_ms } else { 0 };
        unsafe {
            if want {
                self.np_last_tick = std::time::Instant::now();
                SetTimer(self.hwnd, TIMER_ISLAND, want_ms, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_ISLAND);
            }
        }
    }

    pub fn start(&mut self) {
        self.load_frost();
        crate::widget_data::set_bar_notify(self.hwnd);
        crate::widget_data::set_bar_media(self.np_opt);
        unsafe {
            SetTimer(self.hwnd, TIMER_TICK, 1000, None);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.place();
        self.on_foreground(unsafe { GetForegroundWindow() });
        self.read_media();
        self.render();
    }

    pub fn shutdown(&mut self) {
        self.unreserve();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn px(&self, v: f64) -> i32 {
        (v * self.dpi).round() as i32
    }

    /// Stretch across the primary screen and reserve the strip.
    fn place(&mut self) {
        let (sw, sh, dpi) = crate::dock::primary_screen();
        (self.screen_w, self.screen_h, self.dpi) = (sw, sh, dpi);
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, self.px(sw), self.px(H), SWP_NOACTIVATE);
        }
        self.surface = None;
        self.dirty = true;
        if !self.hidden {
            self.reserve();
        }
    }

    fn appbar_data(&self) -> APPBARDATA {
        APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: CB_APPBAR,
            uEdge: ABE_TOP,
            ..Default::default()
        }
    }

    fn reserve(&mut self) {
        let mut d = self.appbar_data();
        unsafe {
            if !self.appbar {
                if crate::taskbar::appbar_message(ABM_NEW, &mut d) == 0 {
                    return; // refused (e.g. we run at low integrity); maximized windows will slide under us
                }
                self.appbar = true;
            }
            d.rc = RECT { left: 0, top: 0, right: self.px(self.screen_w), bottom: self.px(H) };
            crate::taskbar::appbar_message(ABM_QUERYPOS, &mut d);
            d.rc.bottom = d.rc.top + self.px(H);
            crate::taskbar::appbar_message(ABM_SETPOS, &mut d);
        }
    }

    /// Explorer owns AppBar registrations; a new shell starts with an empty list.
    pub fn shell_restarted(&mut self) {
        self.appbar = false;
        self.reserve();
    }

    pub fn ensure_reservation(&mut self) {
        if !self.appbar {
            self.reserve();
        }
    }

    fn unreserve(&mut self) {
        if self.appbar {
            let mut d = self.appbar_data();
            unsafe {
                crate::taskbar::appbar_message(ABM_REMOVE, &mut d);
            }
            self.appbar = false;
        }
    }

    /// The bar is up over a full-screen app (MenuBarFullscreen) instead of over the wallpaper. Its content normally
    /// sits straight on the wallpaper, black or white to suit it; over an app that would be black text on a dark
    /// video one moment and white on a bright page the next. So there it gets a dark strip of its own and white
    /// content, like the macOS menu bar over a full-screen app.
    pub fn set_over_app(&mut self, on: bool) {
        if on != self.over_app {
            self.over_app = on;
            self.dirty = true;
            self.render();
        }
    }

    /// Out of the way while a fullscreen app (a game, a video) is in front.
    pub fn set_hidden(&mut self, on: bool) {
        if on == self.hidden {
            return;
        }
        self.hidden = on;
        crate::widget_data::set_bar_media(self.np_opt && !on);
        self.sync_island_timer();
        self.sync_hover_timer();
        unsafe {
            if on {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = KillTimer(self.hwnd, TIMER_TICK);
            } else {
                SetTimer(self.hwnd, TIMER_TICK, 1000, None);
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.tick();
                self.read_media();
                self.dirty = true;
                self.render();
            }
        }
    }

    pub fn on_foreground(&mut self, h: HWND) {
        if h.0.is_null() {
            return;
        }
        let pid = shell::window_pid(h);
        if pid == std::process::id() {
            return;
        }
        self.target = h;
        let name = match self.names.get(&pid) {
            Some(n) => n.clone(),
            None => {
                let (exe, aumid) = self.shell.process_info(pid);
                let aumid = shell::window_aumid(h).or(aumid);
                let is = |suffix: &str| exe.as_deref().is_some_and(|e| e.to_lowercase().ends_with(suffix));
                let name = if is("\\explorer.exe") {
                    "File Explorer".to_string()
                } else {
                    shell::friendly_name(exe.as_deref(), aumid.as_deref(), "File Explorer")
                };
                // a bare exe name ("notepad") reads better capitalized, like a real app name
                let mut c = name.chars();
                let name = match c.next() {
                    Some(f) if f.is_lowercase() => f.to_uppercase().chain(c).collect(),
                    _ => name,
                };
                // ApplicationFrameHost hosts many UWP apps under one pid: don't cache those
                if !is("applicationframehost.exe") {
                    self.names.insert(pid, name.clone());
                }
                name
            }
        };
        if name != self.app_name {
            self.app_name = name;
            self.dirty = true;
            self.render();
        }
    }

    /// Clock every second; battery too; the network every 5 s.
    fn tick(&mut self) {
        let c = clock_text();
        if c != self.clock {
            self.clock = c;
            self.dirty = true;
        }
        let u = crate::update::available().is_some();
        if u != self.update {
            self.update = u;
            self.dirty = true;
        }
        let b = power();
        if b != self.battery {
            if let (Some(prev_ac), Some((_, ac, _))) = (self.last_ac, b) {
                if ac != prev_ac && self.np_opt {
                    let msg = if ac { "Charging" } else { "On Battery" };
                    let col = if ac { (0x30, 0xD1, 0x58) } else { (0xFF, 0x9F, 0x0A) };
                    self.show_hud(crate::i18n::t(msg).to_string(), col);
                }
            }
            self.last_ac = b.map(|(_, ac, _)| ac);
            self.battery = b;
            self.dirty = true;
        }
        // Expire transient Dynamic Island HUD flash (Volume / Charger / Caps Lock).
        if let Some((_, _, until)) = &self.hud {
            if std::time::Instant::now() >= *until {
                self.hud = None;
                self.base_dirty = true;
                self.dirty = true;
            }
        }
        // Detect Caps Lock toggle for Dynamic Island flash (#22).
        let caps = unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x14) & 1) != 0 };
        if caps != self.last_caps {
            self.last_caps = caps;
            if self.np_opt {
                let txt = if caps { "Caps Lock ON" } else { "Caps Lock OFF" };
                self.show_hud(txt.to_string(), if caps { (0xFF, 0xD6, 0x0A) } else { (0x98, 0x98, 0x9D) });
            }
        }
        // Detect volume changes for Dynamic Island HUD (#2).
        if let Some(vol) = crate::sysctl::volume().map(|v| (v * 100.0).round() as u32) {
            if self.last_vol.is_some_and(|pv| pv != vol) && self.np_opt {
                self.show_hud(format!("Volume {vol}%"), (0x0A, 0x84, 0xFF));
            }
            self.last_vol = Some(vol);
        }
        // Check Windows ConsentStore registry for active mic / camera every 2 ticks (#20).
        if self.privacy_opt {
            self.privacy_tick = self.privacy_tick.wrapping_add(1);
            if self.privacy_tick % 2 == 1 {
                let (mic, cam) = (consent_active("microphone"), consent_active("webcam"));
                if mic != self.mic_active || cam != self.cam_active {
                    self.mic_active = mic;
                    self.cam_active = cam;
                    self.base_dirty = true;
                    self.dirty = true;
                }
            }
        }
        if self.ai {
            self.read_ai();
        }
        crate::spotlight::capture_clipboard();
        if let Some(n) = net_now().filter(|n| *n != self.net) {
            self.net = n;
            self.dirty = true;
        }
    }

    /// Pick up a new AI usage summary: ring = the limit closest to running out, text = burn rate while busy.
    fn read_ai(&mut self) {
        let g = crate::ai_usage::generation();
        if g == self.ai_gen {
            return;
        }
        self.ai_gen = g;
        let Some(s) = crate::ai_usage::summary() else { return };
        let rate = s.active_rate();
        let pct = s.worst_pct();
        let label = if let Some(r) = rate {
            crate::i18n::fmt!("{}/s", "{}/秒", crate::ai_usage::compact(r))
        } else {
            pct.map(|p| format!("{p:.0}%")).unwrap_or_default()
        };
        let available = s.providers().next().is_some();
        if label != self.ai_label || pct != self.ai_pct || available != self.ai_available || rate.is_some() != self.ai_active {
            self.ai_label = label;
            self.ai_pct = pct;
            self.ai_available = available;
            self.ai_active = rate.is_some();
            self.dirty = true;
        }
    }

    fn sync_hover_timer(&mut self) {
        let want = !self.hidden && !self.reduce_motion && self.slots.iter().enumerate().any(|(i, s)| {
            if s.item == Item::NowPlaying {
                return false;
            }
            let target = if self.open == Some(i) || self.hover == Some(i) { 1.0 } else { 0.0 };
            let cur = self.slot_hover.get(i).copied().unwrap_or(0.0);
            (cur - target).abs() > 0.008
        });
        if want == self.hover_anim {
            return;
        }
        self.hover_anim = want;
        unsafe {
            if want {
                SetTimer(self.hwnd, TIMER_HOVER, if self.island_ms > 40 { 40 } else if self.island_ms <= 20 { 16 } else { 28 }, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_HOVER);
            }
        }
    }

    pub fn handle(&mut self, e: BarEv) -> Option<BarAct> {
        match e {
            BarEv::Move(x) => {
                self.pointer_x = (x as f64 / self.dpi) as f32;
                if !self.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    self.tracking = true;
                }
                let h = self.slot_at(x);
                if h != self.hover {
                    let prev = self.hover;
                    let is_np = |idx: Option<usize>| idx.and_then(|i| self.slots.get(i)).is_some_and(|s| s.item == Item::NowPlaying);
                    let only_np = (is_np(prev) && h.is_none()) || (prev.is_none() && is_np(h));
                    self.hover = h;
                    if self.reduce_motion {
                        self.sync_hover_values_instant();
                    } else {
                        self.sync_hover_timer();
                    }
                    self.sync_island_timer();
                    // Never re-blur the full 1920px menu bar when only hovering/leaving the Dynamic Notch!
                    if only_np && !self.reduce_motion {
                        self.render_island_only();
                        return None;
                    }
                    self.dirty = true;
                } else if self.island_hovered() && !self.reduce_motion {
                    // When paused & settled, update cursor glint directly (throttled ~30 fps) so resting uses 0% CPU.
                    if !self.np_anim && self.np_hover_paint.is_none_or(|t| t.elapsed().as_millis() >= 33) {
                        self.np_hover_paint = Some(std::time::Instant::now());
                        self.render_island_only();
                    }
                    return None;
                }
            }
            BarEv::Leave => {
                self.tracking = false;
                if let Some(prev) = self.hover.take() {
                    let was_np = self.slots.get(prev).is_some_and(|s| s.item == Item::NowPlaying);
                    if self.reduce_motion {
                        self.sync_hover_values_instant();
                    } else {
                        self.sync_hover_timer();
                    }
                    self.sync_island_timer();
                    if was_np && !self.reduce_motion {
                        self.render_island_only();
                        return None;
                    }
                    self.dirty = true;
                }
            }
            BarEv::Up(x) => {
                self.last_click_x = x;
                let i = self.slot_at(x)?;
                return self.click(i);
            }
            BarEv::Wheel(x, delta) => {
                // Scroll wheel over the Dynamic Island adjusts system volume (#19)!
                if let Some(i) = self.slot_at(x) {
                    if self.slots[i].item == Item::NowPlaying {
                        if let Some(cur) = crate::sysctl::volume() {
                            let step = if delta > 0 { 0.04 } else { -0.04 };
                            let next = (cur + step).clamp(0.0, 1.0);
                            crate::sysctl::set_volume(next);
                            let pct = (next * 100.0).round() as u32;
                            self.last_vol = Some(pct);
                            self.show_hud(format!("Volume {pct}%"), (0x0A, 0x84, 0xFF));
                        }
                    }
                }
                return None;
            }
            BarEv::RightUp(x) => {
                let i = self.slot_at(x)?;
                match self.slots[i].item {
                    Item::Battery => shell::launch("ms-settings:batterysaver"),
                    Item::Net => shell::launch("ms-settings:network-wifi"),
                    Item::NowPlaying => crate::widget_data::media_cmd(1),
                    _ => {}
                }
            }
            BarEv::Media => {
                self.read_media();
            }
            BarEv::Timer(TIMER_TICK) => self.tick(),
            BarEv::Timer(TIMER_DISPLAY) => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_DISPLAY);
                }
                self.place();
            }
            BarEv::Timer(TIMER_WALLPAPER) => {
                unsafe { let _ = KillTimer(self.hwnd, TIMER_WALLPAPER); }
                crate::gfx::forget_desktop();
                crate::flyout::forget_backdrop();
                self.load_frost();
            }
            BarEv::Timer(TIMER_SOLID) => self.step_solid(),
            BarEv::Timer(TIMER_ISLAND) => {
                let dt = self.np_last_tick.elapsed().as_secs_f32().clamp(0.008, 0.06);
                self.np_last_tick = std::time::Instant::now();
                let dt_scale = dt / 0.016;
                let target = if self.island_hovered() { 1.0 } else { 0.0 };
                let k = 1.0 - (-dt * 18.0).exp();
                if (self.np_hover_mix - target).abs() > 0.004 {
                    self.np_hover_mix += (target - self.np_hover_mix) * k;
                    if (self.np_hover_mix - target).abs() <= 0.004 {
                        self.np_hover_mix = target;
                    }
                } else {
                    self.np_hover_mix = target;
                }
                if self.np_art_pop < 0.995 {
                    self.np_art_pop = (self.np_art_pop + dt * 4.5).min(1.0);
                }
                if let Some(m) = &self.np_media {
                    let kc = 1.0 - (-dt * 9.0).exp();
                    let lerp = |a: f32, b: u8| {
                        let d = b as f32 - a;
                        if d.abs() < 0.6 { b as f32 } else { a + d * kc }
                    };
                    self.np_c1 = (lerp(self.np_c1.0, m.accent.0), lerp(self.np_c1.1, m.accent.1), lerp(self.np_c1.2, m.accent.2));
                    self.np_c2 = (lerp(self.np_c2.0, m.accent2.0), lerp(self.np_c2.1, m.accent2.1), lerp(self.np_c2.2, m.accent2.2));
                }
                if self.np_media.as_ref().is_some_and(|m| m.playing) {
                    self.np_phase += 0.13 * dt_scale;
                    if self.np_has_overflow {
                        self.np_scroll += 0.022 * dt_scale;
                    }
                }
                self.dirty = true;
                self.render_island_only();
                self.sync_island_timer();
                return None;
            }
            BarEv::Timer(TIMER_HOVER) => {
                let mut moving = false;
                let step = if self.island_ms > 40 { 0.55 } else if self.island_ms <= 20 { 0.28 } else { 0.42 };
                if self.slot_hover.len() != self.slots.len() {
                    self.slot_hover.resize(self.slots.len(), 0.0);
                }
                for (i, s) in self.slots.iter().enumerate() {
                    if s.item == Item::NowPlaying {
                        continue;
                    }
                    let target = if self.open == Some(i) || self.hover == Some(i) { 1.0 } else { 0.0 };
                    let v = &mut self.slot_hover[i];
                    if (*v - target).abs() > 0.008 {
                        *v += (target - *v) * step;
                        if (*v - target).abs() <= 0.008 {
                            *v = target;
                        } else {
                            moving = true;
                        }
                    } else {
                        *v = target;
                    }
                }
                self.base_dirty = true;
                self.dirty = true;
                self.render();
                if !moving {
                    self.sync_hover_timer();
                }
                return None;
            }
            BarEv::Timer(TIMER_AUTOHIDE) => {
                self.sync_autohide_window();
                return None;
            }
            BarEv::Timer(_) => {}
            BarEv::Display => unsafe {
                // let Windows settle (several messages arrive per change), then refit once
                SetTimer(self.hwnd, TIMER_DISPLAY, 400, None);
            },
            BarEv::AppBar(1 /* ABN_POSCHANGED */, _) => {
                if !self.hidden {
                    self.reserve();
                }
            }
            BarEv::AppBar(2 /* ABN_FULLSCREENAPP */, _) => return Some(BarAct::Fullscreen),
            BarEv::AppBar(..) => {}
            BarEv::UpdateDone => return self.update_done(),
            BarEv::Wallpaper => {
                crate::gfx::forget_desktop();
                crate::flyout::forget_backdrop();
                self.load_frost();
                unsafe { SetTimer(self.hwnd, TIMER_WALLPAPER, 3500, None) };
                self.render();
            }
            BarEv::PowerResume => {
                crate::gfx::forget_desktop();
                crate::flyout::forget_backdrop();
                self.base_layer = None;
                self.base_dirty = true;
                self.np_art_cache = None;
                self.load_frost();
                self.place();
                self.dirty = true;
                self.render();
            }
        }
        self.render();
        None
    }

    /// Settings: the solid mode is on or off. Off, a bar that is solid right now goes back to the usual look.
    pub fn set_solid_option(&mut self, on: bool) {
        self.solid_opt = on;
        if !on {
            self.set_covered(false);
            self.render();
        }
    }

    /// Settings: Reduce motion snaps the solid bar instead of crossfading it.
    pub fn set_reduce_motion(&mut self, on: bool) {
        self.reduce_motion = on;
        self.sync_island_timer();
    }

    /// Once per refresh (main.rs, next to the fullscreen check): is a maximized window under the bar? Asks Windows
    /// only while the option is on (a walk over the top-level windows); no hooks, no timer of its own.
    pub fn poll_covered(&mut self) {
        if !self.solid_opt || self.hidden {
            return;
        }
        // a full-screen window covers the bar too, but there the bar has its dark strip instead (set_over_app)
        let covered = !self.over_app && unsafe { covers_bar(self.px(H)) };
        self.set_covered(covered);
        self.render();
    }

    fn set_covered(&mut self, on: bool) {
        if on == self.covered {
            return;
        }
        self.covered = on;
        if on {
            self.solid_dark = crate::sysctl::system_dark();
        }
        if self.reduce_motion {
            self.solid_mix = if on { 1.0 } else { 0.0 };
            self.dirty = true;
        } else {
            unsafe { SetTimer(self.hwnd, TIMER_SOLID, 16, None) };
        }
    }

    /// One frame of the smooth exponential ease-out crossfade; stops once settled.
    fn step_solid(&mut self) {
        let target = if self.covered { 1.0 } else { 0.0 };
        let diff = target - self.solid_mix;
        self.solid_mix = if diff.abs() < 0.008 { target } else { self.solid_mix + diff * 0.22 };
        self.dirty = true;
        if self.solid_mix == target {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_SOLID);
            }
        }
    }

    /// Draw again from scratch (the interface language changed).
    pub fn redraw(&mut self) {
        self.dirty = true;
        self.render();
    }

    /// A menu bar option changed in the Settings panel.
    pub fn set_option(&mut self, o: BarOpt, on: bool) {
        let f = match o {
            BarOpt::BatteryPercent => &mut self.battery_pct,
            BarOpt::AiUsage => &mut self.ai,
            BarOpt::TrayIcons => &mut self.tray,
            BarOpt::NowPlaying => &mut self.np_opt,
        };
        if *f == on {
            return;
        }
        *f = on;
        if o == BarOpt::AiUsage && on {
            self.ai_gen = u64::MAX;
        }
        if o == BarOpt::NowPlaying {
            self.set_now_playing_option(on);
            return;
        }
        self.dirty = true;
        self.render();
    }

    /// The extra under this item has closed (or opened): keep its button lit while it is up.
    pub fn set_open_extra(&mut self, e: Option<Extra>) {
        let want = e.and_then(|e| {
            self.slots.iter().position(|s| {
                matches!((s.item, e), (Item::Chevron, Extra::Tray) | (Item::Ai, Extra::Ai) | (Item::Battery, Extra::Battery) | (Item::Net, Extra::Wifi) | (Item::Cc, Extra::ControlCenter) | (Item::Clock, Extra::Calendar) | (Item::NowPlaying, Extra::NowPlaying) | (Item::Apps, Extra::Launchpad) | (Item::Search, Extra::Spotlight))
            })
        });
        if want != self.open {
            self.open = want;
            self.dirty = true;
            self.render();
        }
    }

    /// Screen px span of an extra's button, for placing its flyout.
    pub fn extra_span(&self, e: Extra) -> Option<(i32, i32)> {
        let item = match e {
            Extra::Tray => Item::Chevron,
            Extra::Ai => Item::Ai,
            Extra::Battery => Item::Battery,
            Extra::Wifi => Item::Net,
            Extra::ControlCenter => Item::Cc,
            Extra::Calendar => Item::Clock,
            Extra::NowPlaying => Item::NowPlaying,
            Extra::Settings => Item::Logo,
            Extra::Launchpad => Item::Apps,
            Extra::Spotlight => Item::Search,
            Extra::QuickNotes | Extra::Calculator => return None,
        };
        self.slots.iter().find(|s| s.item == item).map(|s| (self.px(s.x), self.px(s.x + s.w)))
    }

    pub fn dpi(&self) -> f64 {
        self.dpi
    }

    pub fn bottom_px(&self) -> i32 {
        self.px(H)
    }

    fn slot_at(&self, x_px: i32) -> Option<usize> {
        let x = x_px as f64 / self.dpi;
        self.slots.iter().position(|s| x >= s.x - GAP && x < s.x + s.w + GAP)
    }

    fn click(&mut self, i: usize) -> Option<BarAct> {
        let s = &self.slots[i];
        let (l, r) = (self.px(s.x), self.px(s.x + s.w));
        match s.item {
            Item::Logo | Item::App | Item::Menu(_) => return self.show_menu(i),
            Item::Chevron => return Some(BarAct::Flyout(Extra::Tray, l, r)),
            Item::Ai => return Some(BarAct::Flyout(Extra::Ai, l, r)),
            Item::Battery => return Some(BarAct::Flyout(Extra::Battery, l, r)),
            Item::Net => return Some(BarAct::Flyout(Extra::Wifi, l, r)),
            Item::Cc => return Some(BarAct::Flyout(Extra::ControlCenter, l, r)),
            Item::Search => return Some(BarAct::Flyout(Extra::Spotlight, l, r)),
            Item::Notif => {
                key(&[VK_LWIN, b'N']);
                return None;
            }
            Item::Apps => return Some(BarAct::Flyout(Extra::Launchpad, l, r)),
            Item::Clock => return Some(BarAct::Flyout(Extra::Calendar, l, r)),
            Item::NowPlaying => {
                let show_song = self.np_media.as_ref().is_some_and(|m| m.playing || self.np_timer.is_none());
                // Bug #4 & Feature #5: clicking the Live Timer pill pauses/resumes it instead of opening paused music!
                if !show_song && self.np_timer.is_some() {
                    crate::widget_data::request_timer_toggle();
                    return None;
                }
                if self.np_media.is_some() {
                    // Expanded hover inline controls: [Prev] [Play/Pause] [Next] on the right side of the notch.
                    let cx_dip = self.last_click_x as f64 / self.dpi;
                    let right = s.x + s.w + 28.0 * self.np_hover_mix as f64;
                    if self.np_hover_mix > 0.35 && cx_dip >= right - 68.0 {
                        if cx_dip >= right - 26.0 {
                            crate::widget_data::media_cmd(2); // Next
                        } else if cx_dip >= right - 47.0 {
                            crate::widget_data::media_cmd(1); // Play / Pause
                        } else {
                            crate::widget_data::media_cmd(0); // Prev
                        }
                        return None;
                    } else if cx_dip >= s.x + s.w - 36.0 {
                        crate::widget_data::media_cmd(1); // Compact right equalizer toggles Play / Pause
                        return None;
                    }
                    // Center the 320 DIP expanded Dynamic Island 2.0 player directly beneath the pill.
                    let mid = (s.x + s.w / 2.0 + 160.0).min(self.screen_w - 8.0);
                    let rr = self.px(mid);
                    return Some(BarAct::Flyout(Extra::NowPlaying, l, rr));
                }
                return None;
            }
        }
    }

    // -------------------------------------------------------------- menus

    fn show_menu(&mut self, mut i: usize) -> Option<BarAct> {
        loop {
            let (entries, acts) = self.menu_entries(self.slots[i].item);
            self.open = Some(i);
            self.dirty = true;
            self.render();
            let result = menu::bar_popup(self.hwnd, &entries, self.px(self.slots[i].x), self.px(H) + 1, self.dpi);
            self.open = None;
            self.hover = None;
            self.dirty = true;
            if let menu::MenuResult::BarClick(x) = result {
                if let Some(next) = self.slot_at(x).filter(|&next| next != i) {
                    if matches!(self.slots[next].item, Item::Logo | Item::App | Item::Menu(_)) {
                        i = next;
                        continue;
                    }
                    self.render();
                    return self.click(next);
                }
            }
            self.render();
            return match result {
                menu::MenuResult::Chosen(row) => self.run(acts.into_iter().nth(row)?),
                _ => None,
            };
        }
    }

    fn menu_entries(&self, item: Item) -> (Vec<Entry>, Vec<Do>) {
        let app = self.display_app_name().to_string();
        match item {
            Item::Logo => self.system_menu(),
            Item::App => split(vec![
                (Entry::item(crate::i18n::fill("Hide {}", &app)), Do::HideApp),
                (Entry::item("Hide Others"), Do::HideOthers),
                (Entry::Sep, Do::None),
                (Entry::item(crate::i18n::fill("Quit {}", &app)), Do::QuitApp),
            ]),
            Item::Menu("File") => split(vec![
                (Entry::item("New Window").gesture("Ctrl+N"), Do::Keys(&[VK_CONTROL, b'N'])),
                (Entry::item("New Tab").gesture("Ctrl+T"), Do::Keys(&[VK_CONTROL, b'T'])),
                (Entry::item("Open…").gesture("Ctrl+O"), Do::Keys(&[VK_CONTROL, b'O'])),
                (Entry::Sep, Do::None),
                (Entry::item("Save").gesture("Ctrl+S"), Do::Keys(&[VK_CONTROL, b'S'])),
                (Entry::item("Save As…").gesture("Ctrl+Shift+S"), Do::Keys(&[VK_CONTROL, VK_SHIFT, b'S'])),
                (Entry::item("Print…").gesture("Ctrl+P"), Do::Keys(&[VK_CONTROL, b'P'])),
                (Entry::Sep, Do::None),
                (Entry::item("Close Window").gesture("Alt+F4"), Do::CloseWindow),
            ]),
            Item::Menu("Edit") => split(vec![
                (Entry::item("Undo").gesture("Ctrl+Z"), Do::Keys(&[VK_CONTROL, b'Z'])),
                (Entry::item("Redo").gesture("Ctrl+Y"), Do::Keys(&[VK_CONTROL, b'Y'])),
                (Entry::Sep, Do::None),
                (Entry::item("Cut").gesture("Ctrl+X"), Do::Keys(&[VK_CONTROL, b'X'])),
                (Entry::item("Copy").gesture("Ctrl+C"), Do::Keys(&[VK_CONTROL, b'C'])),
                (Entry::item("Paste").gesture("Ctrl+V"), Do::Keys(&[VK_CONTROL, b'V'])),
                (Entry::item("Select All").gesture("Ctrl+A"), Do::Keys(&[VK_CONTROL, b'A'])),
                (Entry::Sep, Do::None),
                (Entry::item("Find…").gesture("Ctrl+F"), Do::Keys(&[VK_CONTROL, b'F'])),
                (Entry::Sep, Do::None),
                (Entry::item("Emoji & Symbols").gesture("Win+."), Do::Keys(&[VK_LWIN, 0xBE])),
            ]),
            Item::Menu("View") => split(vec![
                (Entry::item("Enter Full Screen").gesture("F11"), Do::Keys(&[VK_F11])),
                (Entry::Sep, Do::None),
                (Entry::item("Zoom In").gesture("Ctrl+="), Do::Keys(&[VK_CONTROL, 0xBB])),
                (Entry::item("Zoom Out").gesture("Ctrl+-"), Do::Keys(&[VK_CONTROL, 0xBD])),
                (Entry::item("Actual Size").gesture("Ctrl+0"), Do::Keys(&[VK_CONTROL, b'0'])),
            ]),
            Item::Menu("Window") => {
                let on_top = self.target_ok() && unsafe { GetWindowLongPtrW(self.target, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 };
                split(vec![
                    (Entry::item("Minimize").gesture("Win+↓"), Do::Minimize),
                    (Entry::item("Zoom"), Do::Zoom),
                    (Entry::item("Keep on Top").checked(on_top), Do::ToggleTopmost),
                    (Entry::Sep, Do::None),
                    (Entry::item("Move to Left Half").gesture("Win+←"), Do::Keys(&[VK_LWIN, 0x25])),
                    (Entry::item("Move to Right Half").gesture("Win+→"), Do::Keys(&[VK_LWIN, 0x27])),
                    (Entry::Sep, Do::None),
                    (Entry::item("Mission Control").gesture("Win+Tab"), Do::KeysNow(&[VK_LWIN, 0x09])),
                ])
            }
            Item::Menu(_) => split(vec![
                (Entry::item(crate::i18n::fill("{} Help", &app)).gesture("F1"), Do::Keys(&[0x70])),
                (Entry::item("Windows Tips"), Do::Launch("ms-get-started:")),
            ]),
            _ => unreachable!("only menu titles have entries"),
        }
    }

    fn system_menu(&self) -> (Vec<Entry>, Vec<Do>) {
        split(vec![
            (Entry::item("About This PC"), Do::Launch("ms-settings:about")),
            match crate::update::available() {
                Some((v, _)) => (Entry::item(crate::i18n::fill("Update Available: MacDock {}…", &v.to_string())), Do::OpenUpdate),
                None => (Entry::item("Check for MacDock Updates…"), Do::CheckUpdate),
            },
            (Entry::Sep, Do::None),
            (Entry::item("System Settings…"), Do::Launch("ms-settings:")),
            (Entry::item("Microsoft Store…"), Do::Launch("ms-windows-store:")),
            (Entry::Sep, Do::None),
            (Entry::item("Force Quit…").gesture("Ctrl+Shift+Esc"), Do::Launch("taskmgr.exe")),
            (Entry::Sep, Do::None),
            (Entry::item("Sleep"), Do::Sleep),
            (Entry::item("Restart…"), Do::Restart),
            (Entry::item("Shut Down…"), Do::ShutDown),
            (Entry::Sep, Do::None),
            (Entry::item("Lock Screen").gesture("Win+L"), Do::Lock),
            (Entry::Sep, Do::None),
            (Entry::item("Show Battery Percentage").checked(self.battery_pct), Do::Opt(BarOpt::BatteryPercent)),
            (Entry::item("Show AI Usage").checked(self.ai), Do::Opt(BarOpt::AiUsage)),
            (Entry::item("Show Tray Icons").checked(self.tray), Do::Opt(BarOpt::TrayIcons)),
            (Entry::Sep, Do::None),
            (Entry::item("Automatically Hide Dock").checked(self.auto_hide_dock), Do::AutoHide),
            (Entry::item("Open MacDock at Login").checked(at_login()), Do::Login),
            (Entry::item("MacDock Settings…"), Do::Settings),
            (Entry::item("Quit MacDock"), Do::Quit),
        ])
    }

    fn target_ok(&self) -> bool {
        !self.target.0.is_null() && unsafe { IsWindow(self.target) }.as_bool()
    }

    fn run(&mut self, d: Do) -> Option<BarAct> {
        match d {
            Do::None => {}
            Do::Keys(k) => {
                // hand focus back to the app the user was in, then send it the shortcut
                if self.target_ok() {
                    shell::activate(self.target);
                    std::thread::sleep(Duration::from_millis(90));
                    key(k);
                }
            }
            Do::KeysNow(k) => key(k),
            Do::Launch(t) => shell::launch(t),
            Do::HideApp | Do::QuitApp | Do::HideOthers => {
                if self.target_ok() {
                    let pid = shell::window_pid(self.target);
                    for w in self.shell.app_windows() {
                        match d {
                            Do::HideApp if w.pid == pid => shell::minimize(w.hwnd),
                            Do::HideOthers if w.pid != pid => shell::minimize(w.hwnd),
                            Do::QuitApp if w.pid == pid => shell::close(w.hwnd),
                            _ => {}
                        }
                    }
                }
            }
            Do::CloseWindow => {
                if self.target_ok() {
                    shell::close(self.target);
                }
            }
            Do::Minimize => {
                if self.target_ok() {
                    shell::minimize(self.target);
                }
            }
            Do::Zoom => {
                if self.target_ok() {
                    let cmd = if unsafe { IsZoomed(self.target) }.as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
                    unsafe {
                        let _ = PostMessageW(self.target, WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
                    }
                }
            }
            Do::Sleep => unsafe {
                let _ = SetSuspendState(false, false, false);
            },
            Do::Restart => {
                // 60-second cancellable countdown (#9).
                shell::run_hidden("shutdown.exe", "/r /t 60");
                if !confirm(self.hwnd, "Restarting in 60 seconds. Click OK to keep restarting, or Cancel to abort.") {
                    shell::run_hidden("shutdown.exe", "/a");
                }
            }
            Do::ShutDown => {
                shell::run_hidden("shutdown.exe", "/s /t 60");
                if !confirm(self.hwnd, "Shutting down in 60 seconds. Click OK to keep shutting down, or Cancel to abort.") {
                    shell::run_hidden("shutdown.exe", "/a");
                }
            }
            Do::ToggleTopmost => {
                if self.target_ok() {
                    let on_top = unsafe { GetWindowLongPtrW(self.target, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 };
                    unsafe {
                        let _ = SetWindowPos(self.target, if on_top { HWND_NOTOPMOST } else { HWND_TOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
            }
            Do::Lock => unsafe {
                let _ = LockWorkStation();
            },
            Do::AutoHide => return Some(BarAct::ToggleAutoHide),
            Do::Opt(o) => {
                let f = match o {
                    BarOpt::BatteryPercent => &mut self.battery_pct,
                    BarOpt::AiUsage => &mut self.ai,
                    BarOpt::TrayIcons => &mut self.tray,
                    BarOpt::NowPlaying => &mut self.np_opt,
                };
                *f = !*f;
                let on = *f;
                if o == BarOpt::AiUsage && on {
                    self.ai_gen = u64::MAX; // read the summary again on the next tick
                }
                if o == BarOpt::NowPlaying {
                    self.set_now_playing_option(on);
                    return Some(BarAct::Option(o, on));
                }
                self.dirty = true;
                self.render();
                return Some(BarAct::Option(o, on));
            }
            Do::Login => toggle_login(),
            Do::Settings => return Some(BarAct::OpenSettings),
            Do::OpenUpdate => {
                if let Some((v, url)) = crate::update::available() {
                    return self.offer_update(&v, &url);
                }
            }
            Do::CheckUpdate => {
                let cur = crate::update::CURRENT;
                match crate::update::check() {
                    Ok(Some((v, url))) => {
                        self.update = true;
                        return self.offer_update(&v, &url);
                    }
                    Ok(None) => inform(self.hwnd, &crate::i18n::fmt!("MacDock {cur} is the latest version.", "MacDock {cur} 已是最新版本。")),
                    Err(e) => inform(self.hwnd, &crate::i18n::fmt!("Could not check for updates: {e}.", "检查更新失败：{e}。")),
                }
                self.update = crate::update::available().is_some();
                self.dirty = true;
                self.render();
            }
            Do::Quit => return Some(BarAct::Quit),
        }
        None
    }

    /// "Install and restart" (the exe is swapped in place, see update::install), or the release page.
    fn offer_update(&mut self, v: &str, url: &str) -> Option<BarAct> {
        let cur = crate::update::CURRENT;
        let q = crate::i18n::fmt!("MacDock {v} is available (you have {cur}).

Install it now? MacDock downloads it, checks it and restarts.

Yes: install and restart
No: open the release page", "发现新版本 MacDock {v}，当前版本为 {cur}。

是否立即安装？MacDock 将下载并校验更新，然后重新启动。

是：安装并重启
否：打开发布页面");
        let t = shell::wide(&q);
        let answer = unsafe { MessageBoxW(self.hwnd, windows::core::PCWSTR(t.as_ptr()), w!("MacDock"), MB_YESNOCANCEL | MB_ICONQUESTION | MB_TOPMOST) };
        if answer == IDNO {
            shell::launch(url);
        }
        if answer != IDYES {
            return None;
        }
        // the download takes seconds: a worker does it and posts WM_UPDATE_DONE back, so the bar and dock keep going
        let (h, v, url) = (self.hwnd.0 as isize, v.to_string(), url.to_string());
        if !crate::update::begin_install() {
            return None; // one is already on its way
        }
        std::thread::spawn(move || {
            let r = crate::update::install(&v);
            crate::update::finish_install(r.map(|()| v.clone()).map_err(|e| (v, url, e)));
            unsafe {
                let _ = PostMessageW(HWND(h as *mut _), WM_UPDATE_DONE, WPARAM(0), LPARAM(0));
            }
        });
        None
    }

    fn update_done(&mut self) -> Option<BarAct> {
        match crate::update::take_install()? {
            Ok(_) => Some(BarAct::Restart),
            Err((v, url, e)) => {
                if confirm(self.hwnd, &crate::i18n::fmt!("Could not install MacDock {v}: {e}.

Open the release page to update by hand?", "安装 MacDock {v} 失败：{e}。

是否打开发布页面手动更新？")) {
                    shell::launch(&url);
                }
                None
            }
        }
    }

    // -------------------------------------------------------------- layout and drawing

    fn display_app_name(&self) -> &str {
        if self.app_name == "File Explorer" { crate::i18n::t("File Explorer") } else { &self.app_name }
    }

    fn font(&self, weight: i32) -> Font {
        Font { face: gfx::ui_face(), px: (FONT_PX * self.dpi).round() as i32, weight }
    }

    fn glyph_font(&self, px: f64) -> Font {
        Font { face: gfx::ICONS, px: (px * self.dpi).round() as i32, weight: 400 }
    }

    fn text_w(&self, s: &str, f: Font) -> f64 {
        gfx::smooth_text_width(s, f) / self.dpi
    }

    fn battery_text(&self) -> String {
        match self.battery {
            // macOS hides the number by default; we still show it when the battery runs low
            Some((pct, ac, _)) if self.battery_pct || (pct <= 20 && !ac) => format!("{pct}%"),
            _ => String::new(),
        }
    }

    /// Content width (DIPs) of each item.
    fn content_w(&self, it: Item) -> f64 {
        match it {
            Item::Logo => 13.0,
            Item::App => self.text_w(self.display_app_name(), self.font(600)),
            Item::Menu(m) => self.text_w(crate::i18n::t(m), self.font(400)),
            Item::NowPlaying => 180.0,
            Item::Chevron => self.text_w("\u{E70E}", self.glyph_font(11.0)),
            Item::Ai => 14.0 + if self.ai_label.is_empty() { 0.0 } else { 5.0 + self.text_w(&self.ai_label, self.font(400)) },
            Item::Battery => {
                let t = self.battery_text();
                if t.is_empty() { 26.0 } else { self.text_w(&t, self.font(400)) + 6.0 + 26.0 }
            }
            Item::Net => if matches!(self.net, Net::WifiLimited | Net::WiredLimited) { 17.0 + NET_BANG } else { 17.0 },
            Item::Notif => self.text_w("\u{EA8F}", self.glyph_font(GLYPH_PX)),
            Item::Search => self.text_w("\u{E721}", self.glyph_font(GLYPH_PX)),
            Item::Apps => self.text_w("\u{F0E2}", self.glyph_font(GLYPH_PX)),
            Item::Cc => 17.0,
            Item::Clock => self.text_w(&self.clock, self.font(400)),
        }
    }

    fn layout(&mut self) {
        let mut slots = Vec::new();
        let mut x = SIDE;
        let left_items = [Item::Logo, Item::App, Item::Menu("File"), Item::Menu("Edit"), Item::Menu("View"), Item::Menu("Window"), Item::Menu("Help")];
        self.left_count = left_items.len();
        for it in left_items {
            let w = self.content_w(it) + PAD_X * 2.0;
            slots.push(Slot { item: it, x: x + GAP, w });
            x += w + GAP * 2.0;
        }
        let mut right = vec![];
        if self.tray {
            right.push(Item::Chevron);
        }
        if self.ai && self.ai_available {
            right.push(Item::Ai);
        }
        if self.battery.is_some() {
            right.push(Item::Battery);
        }
        right.push(Item::Net);
        if self.notif_bell {
            right.push(Item::Notif);
        }
        if self.show_apps {
            right.push(Item::Apps);
        }
        if self.show_search {
            right.push(Item::Search);
        }
        right.extend([Item::Cc, Item::Clock]);
        let mut x = self.screen_w - SIDE;
        for it in right.into_iter().rev() {
            let w = self.content_w(it) + PAD_X * 2.0;
            x -= w + GAP;
            slots.push(Slot { item: it, x, w });
            x -= GAP;
        }
        // Dynamic Island centered in the open gap: HUD flash > active song > running Focus/Stopwatch pill.
        let show_hud = self.hud.is_some();
        let show_song = !show_hud && self.np_opt && self.np_media.as_ref().is_some_and(|m| m.playing || self.np_timer.is_none());
        let show_timer = !show_hud && !show_song && self.np_opt && self.np_timer.is_some();
        if show_hud || show_song || show_timer {
            let lc = self.left_count;
            let left_end = slots.iter().take(lc).map(|s| s.x + s.w + GAP).fold(0.0f64, f64::max);
            let right_start = slots.iter().skip(lc).map(|s| s.x - GAP).fold(self.screen_w, f64::min);
            let avail = right_start - left_end - 24.0;
            if avail >= 66.0 {
                let want_w = if let Some((ref txt, _, _)) = self.hud {
                    let tw = self.text_w(txt, self.font(600)).min(180.0);
                    (14.0 + 8.0 + tw + 14.0).min(avail)
                } else if show_song {
                    let m = self.np_media.as_ref().unwrap();
                    let title_w = self.text_w(&m.title, self.font(500)).min(168.0);
                    (8.0 + 18.0 + 7.0 + title_w + 10.0 + 18.0 + 9.0).min(avail)
                } else {
                    let tm = self.np_timer.as_ref().unwrap();
                    let label_w = self.text_w(&format!("{}  {}", tm.label, tm.text), self.font(500)).min(168.0);
                    (12.0 + 10.0 + 7.0 + label_w + 14.0).min(avail)
                };
                let pill_w = want_w.max(66.0);
                let cx = self.screen_w / 2.0;
                // Keep strictly inside the free center span.
                let px = (cx - pill_w / 2.0).clamp(left_end + 12.0, (right_start - 12.0 - pill_w).max(left_end + 12.0));
                slots.push(Slot { item: Item::NowPlaying, x: px, w: pill_w });
            }
        }
        self.slots = slots;
        if self.slot_hover.len() != self.slots.len() {
            self.slot_hover.resize(self.slots.len(), 0.0);
        }
    }

    fn sync_hover_values_instant(&mut self) {
        if self.slot_hover.len() != self.slots.len() {
            self.slot_hover.resize(self.slots.len(), 0.0);
        }
        for i in 0..self.slots.len() {
            self.slot_hover[i] = if self.open == Some(i) || self.hover == Some(i) { 1.0 } else { 0.0 };
        }
        self.sync_hover_timer();
    }

    pub fn render(&mut self) {
        if !self.dirty || self.hidden {
            return;
        }
        self.dirty = false;
        self.base_dirty = false;
        self.layout();
        let (w, h) = (self.px(self.screen_w).max(1) as u32, self.px(H).max(1) as u32);
        if self.surface.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            self.surface = Surface::new(w, h);
        }
        let dpi = self.dpi as f32;
        // the content colour: white over the wallpaper, or the opposite of the solid colour once it is mostly solid;
        // always white on the dark strip over a full-screen app
        let text_dark = !self.over_app && if self.solid_mix >= 0.5 { !self.solid_dark } else { self.dark_text };
        let mut pm = Pixmap::new(w, h).unwrap();
        // macOS 26: no bar at all, the content sits on the wallpaper. The bar's own pixels stay at alpha 1 so
        // the whole strip still takes clicks; hover / open highlights go on that layer, under the content.
        if self.over_app {
            // over a full-screen app: a dark strip of its own, so the content reads whatever the app shows under it
            // (it takes the place of the solid bar: poll_covered leaves that off there)
            pm.fill(Color::from_rgba8(0x1E, 0x1C, 0x1C, 0xEB));
        } else {
            pm.fill(Color::from_rgba8(0, 0, 0, 1));
            if self.solid_mix > 0.0 {
                // a maximized window under the bar: a solid bar fades in over it, dark or light by the system theme
                let v = if self.solid_dark { 30 } else { 246 };
                pm.fill(Color::from_rgba8(v, v, v, (self.solid_mix * 255.0).round().max(1.0) as u8));
            }
        }
        let mut content = Pixmap::new(w, h).unwrap();
        let mut island_idx = None;
        let mut battery_draw: Option<(f32, f32, f32, f32, u8, bool, bool)> = None;
        for (i, s) in self.slots.iter().enumerate() {
            if s.item == Item::NowPlaying {
                island_idx = Some(i);
                continue;
            }
            let is_open = self.open == Some(i);
            let hm = if self.reduce_motion {
                if is_open || self.hover == Some(i) { 1.0 } else { 0.0 }
            } else {
                let target = if is_open || self.hover == Some(i) { 1.0 } else { 0.0 };
                self.slot_hover.get(i).copied().unwrap_or(target).max(if is_open { 1.0 } else { 0.0 })
            };
            if hm > 0.01 {
                let ease = 1.0 - (1.0 - hm).powi(3);
                let pad_y = (3.5 - 0.8 * ease) * dpi;
                let rx = s.x as f32 * dpi;
                let rw = s.w as f32 * dpi;
                let rh = (H as f32 * dpi - pad_y * 2.0).max(4.0);
                let rr = (6.5 * dpi).min(rh / 2.0);
                if let Some(p) = gfx::rrect(rx, pad_y, rw, rh, rr) {
                    let mut paint = Paint { anti_alias: true, ..Default::default() };
                    let (top_a, bot_a, rim_a) = if text_dark {
                        (
                            ((if is_open { 0x36 } else { 0x26 }) as f32 * ease).round() as u8,
                            ((if is_open { 0x22 } else { 0x16 }) as f32 * ease).round() as u8,
                            ((if is_open { 0x46 } else { 0x32 }) as f32 * ease).round() as u8,
                        )
                    } else {
                        (
                            ((if is_open { 0x62 } else { 0x4E }) as f32 * ease).round() as u8,
                            ((if is_open { 0x32 } else { 0x24 }) as f32 * ease).round() as u8,
                            ((if is_open { 0x80 } else { 0x64 }) as f32 * ease).round() as u8,
                        )
                    };
                    let (c0, c1, rim_c) = if text_dark {
                        (Color::from_rgba8(0, 0, 0, top_a), Color::from_rgba8(0, 0, 0, bot_a), Color::from_rgba8(255, 255, 255, rim_a))
                    } else {
                        (Color::from_rgba8(255, 255, 255, top_a), Color::from_rgba8(255, 255, 255, bot_a), Color::from_rgba8(255, 255, 255, rim_a))
                    };
                    if let Some(lg) = LinearGradient::new(
                        Point::from_xy(rx, pad_y),
                        Point::from_xy(rx, pad_y + rh),
                        vec![GradientStop::new(0.0, c0), GradientStop::new(1.0, c1)],
                        SpreadMode::Pad, Transform::identity(),
                    ) {
                        paint.shader = lg;
                        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                    // Upper specular sheen across the hover capsule
                    if !self.disable_blur && self.glass_preset != "solid" && self.glass_reflection > 0.05 {
                        if let (Some(sh_p), Some(sh_g)) = (
                            gfx::rrect(rx + 1.0 * dpi, pad_y + 0.8 * dpi, (rw - 2.0 * dpi).max(1.0), (rh * 0.42).max(2.0), (rr - 1.0 * dpi).max(1.0)),
                            LinearGradient::new(
                                Point::from_xy(rx, pad_y),
                                Point::from_xy(rx, pad_y + rh * 0.45),
                                vec![
                                    GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, ((if text_dark { 42.0 } else { 58.0 }) * ease * self.glass_reflection).round().min(120.0) as u8)),
                                    GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                                ],
                                SpreadMode::Pad, Transform::identity(),
                            ),
                        ) {
                            let sp = Paint { anti_alias: true, shader: sh_g, ..Default::default() };
                            pm.fill_path(&sh_p, &sp, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                    let mut rp = Paint { anti_alias: true, ..Default::default() };
                    rp.set_color(rim_c);
                    pm.stroke_path(&p, &rp, &Stroke { width: (0.85 * dpi).max(0.7), ..Default::default() }, Transform::identity(), None);
                }
            }
            let cx = (s.x + PAD_X) as f32 * dpi; // content left
            let mid = H as f32 / 2.0 * dpi;
            match s.item {
                Item::Logo => {
                    draw_logo(&mut content, cx, mid, dpi);
                    if self.update {
                        // update available: a small blue dot on the logo's top-right corner, like a badge
                        if let Some(p) = tiny_skia::PathBuilder::from_circle(cx + 13.0 * dpi, mid - 6.5 * dpi, 3.2 * dpi) {
                            let mut paint = Paint::default();
                            paint.set_color_rgba8(0xFF, 0x84, 0x0A, 0xFF); // BGRA: #0A84FF
                            paint.anti_alias = true;
                            content.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                }
                Item::App => self.draw_text(&mut content, self.display_app_name(), self.font(600), cx, mid),
                Item::Menu(m) => self.draw_text(&mut content, crate::i18n::t(m), self.font(400), cx, mid),
                Item::Chevron => self.draw_text(&mut content, "\u{E70E}", self.glyph_font(11.0), cx, mid),
                Item::Ai => {
                    draw_ai_ring(&mut content, cx + 7.0 * dpi, mid, 6.0 * dpi, dpi, self.ai_pct, self.ai_active);
                    if !self.ai_label.is_empty() {
                        self.draw_text(&mut content, &self.ai_label, self.font(400), cx + 19.0 * dpi, mid);
                    }
                }
                Item::Battery => {
                    let t = self.battery_text();
                    self.draw_text(&mut content, &t, self.font(400), cx, mid);
                    let gx = if t.is_empty() { cx } else { cx + (self.text_w(&t, self.font(400)) as f32 + 6.0) * dpi };
                    if let Some((pct, ac, charging)) = self.battery {
                        // Draw after the text_dark monochrome pass so the green fill and white bolt never turn black.
                        battery_draw = Some((gx, mid - 6.25 * dpi + 1.0 * dpi, 26.0 * dpi, 12.5 * dpi, pct, ac, charging));
                    }
                }
                Item::Net => match self.net {
                    Net::Wired => self.draw_text(&mut content, "\u{E839}", self.glyph_font(GLYPH_PX), cx, mid),
                    Net::Wifi(b) => draw_wifi(&mut content, cx, mid - 6.25 * dpi, 17.0 * dpi, 12.5 * dpi, b, false),
                    Net::WifiLimited => {
                        draw_wifi(&mut content, cx, mid - 6.25 * dpi, 17.0 * dpi, 12.5 * dpi, 0, true);
                        draw_bang(&mut content, cx + (17.0 + NET_BANG as f32 * 0.55) * dpi, mid - 6.25 * dpi, 12.5 * dpi);
                    }
                    Net::WiredLimited => {
                        self.draw_text(&mut content, "\u{E839}", self.glyph_font(GLYPH_PX), cx, mid);
                        draw_bang(&mut content, cx + (17.0 + NET_BANG as f32 * 0.55) * dpi, mid - 6.25 * dpi, 12.5 * dpi);
                    }
                    Net::Off => draw_wifi_slashed(&mut content, cx, mid - 6.25 * dpi, 17.0 * dpi, 12.5 * dpi),
                },
                Item::Notif => self.draw_text(&mut content, "\u{EA8F}", self.glyph_font(GLYPH_PX), cx, mid),
                Item::Search => self.draw_text(&mut content, "\u{E721}", self.glyph_font(GLYPH_PX), cx, mid),
                Item::Apps => self.draw_text(&mut content, "\u{F0E2}", self.glyph_font(GLYPH_PX), cx, mid),
                Item::Cc => {
                    draw_cc(&mut content, cx, mid, dpi);
                    // Live orange (mic) / green (camera) macOS privacy dots right beside Control Center (#20).
                    let mut dx = cx - 9.0 * dpi;
                    if self.cam_active {
                        if let Some(p) = tiny_skia::PathBuilder::from_circle(dx, mid - 6.5 * dpi, 2.8 * dpi) {
                            let mut paint = Paint { anti_alias: true, ..Default::default() };
                            paint.set_color_rgba8(0x58, 0xD1, 0x30, 0xFF); // BGRA: #30D158 green
                            content.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                        }
                        dx -= 7.0 * dpi;
                    }
                    if self.mic_active {
                        if let Some(p) = tiny_skia::PathBuilder::from_circle(dx, mid - 6.5 * dpi, 2.8 * dpi) {
                            let mut paint = Paint { anti_alias: true, ..Default::default() };
                            paint.set_color_rgba8(0x0A, 0x9F, 0xFF, 0xFF); // BGRA: #FF9F0A orange
                            content.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                }
                Item::Clock => self.draw_text(&mut content, &self.clock, self.font(400), cx, mid),
                Item::NowPlaying => {}
            }
        }
        if text_dark {
            // bright wallpaper: the white glyphs turn black (coloured ones, like a charging battery, stay)
            for px in content.pixels_mut() {
                let (r, g, b) = (px.red(), px.green(), px.blue());
                if r.max(g).max(b) - r.min(g).min(b) < 24 {
                    *px = tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, px.alpha()).unwrap();
                }
            }
        } else if !self.disable_blur {
            // dark wallpaper: white content with a soft shadow, like macOS
            let mut shadow = content.clone();
            for px in shadow.pixels_mut() {
                *px = tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, (px.alpha() as u16 * 110 / 255) as u8).unwrap();
            }
            gfx::blur(&mut shadow, 2.0 * dpi);
            pm.draw_pixmap(0, (0.5 * dpi).round() as i32, shadow.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        pm.draw_pixmap(0, 0, content.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        if let Some((bx, by, bw, bh, pct, ac, charging)) = battery_draw {
            draw_battery_ex(&mut pm, bx, by, bw, bh, pct, ac, charging, text_dark);
        }
        // Save base layer (without Dynamic Island) so equalizer frames don't re-blur the full bar.
        self.base_layer = Some(pm.clone());
        if let Some(i) = island_idx {
            self.draw_island(&mut pm, i, dpi);
        }
        if let Some(sf) = self.surface.as_mut() {
            // replace, not blend: the surface still holds the last frame
            let copy = PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() };
            sf.pixmap().draw_pixmap(0, 0, pm.as_ref(), &copy, Transform::identity(), None);
            sf.present(self.hwnd, 0, 0);
        }
    }

    fn render_island_only(&mut self) {
        if self.hidden {
            return;
        }
        if self.base_dirty || self.base_layer.is_none() {
            self.dirty = true;
            self.render();
            return;
        }
        let Some(island_idx) = self.slots.iter().position(|s| s.item == Item::NowPlaying) else {
            self.dirty = false;
            return;
        };
        let Some(base) = self.base_layer.as_ref() else { return };
        let (bw, bh) = (base.width(), base.height());
        let s = &self.slots[island_idx];
        let dpi = self.dpi as f32;
        // Compute tight dirty horizontal strip covering maximum expansion + shadow aura (avoids full 1920px blit!).
        let margin = (42.0 * dpi).ceil() as i32;
        let x0 = ((s.x as f32 * dpi).floor() as i32 - margin).clamp(0, bw as i32);
        let x1 = (((s.x + s.w) as f32 * dpi).ceil() as i32 + margin).clamp(x0, bw as i32);
        let dirty_w = (x1 - x0).max(1);
        let mut pm = match self.island_buf.take().filter(|b| b.width() == bw && b.height() == bh) {
            Some(b) => b,
            None => match Pixmap::new(bw, bh) {
                Some(b) => b,
                None => return,
            },
        };
        let row_bytes = bw as usize * 4;
        let (ba, bb) = (x0 as usize * 4, x1 as usize * 4);
        let src_data = base.data();
        let dst_data = pm.data_mut();
        for y in 0..bh as usize {
            let off = y * row_bytes;
            dst_data[off + ba..off + bb].copy_from_slice(&src_data[off + ba..off + bb]);
        }
        self.dirty = false;
        self.draw_island(&mut pm, island_idx, dpi);
        if let Some(sf) = self.surface.as_mut() {
            let buf_data = pm.data();
            let sf_bytes = sf.bytes();
            for y in 0..bh as usize {
                let off = y * row_bytes;
                sf_bytes[off + ba..off + bb].copy_from_slice(&buf_data[off + ba..off + bb]);
            }
            sf.present_dirty(self.hwnd, 0, 0, (x0, 0, dirty_w, bh as i32));
        }
        self.island_buf = Some(pm);
    }

    fn rounded_art(&mut self, title: &str, art: &Pixmap, sz_px: u32, r_px: f32) -> Option<Pixmap> {
        if let Some((k, sz, cached)) = self.np_art_cache.as_ref() {
            if k == title && *sz == sz_px {
                return Some(cached.clone());
            }
        }
        let n = sz_px.max(1);
        let mut tpm = Pixmap::new(n, n)?;
        let side = art.width().min(art.height()) as f32;
        let sc = n as f32 / side;
        let ox = (n as f32 - art.width() as f32 * sc) / 2.0;
        let oy = (n as f32 - art.height() as f32 * sc) / 2.0;
        tpm.draw_pixmap(0, 0, art.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, Transform::from_scale(sc, sc).post_translate(ox, oy), None);
        // Apply rounded corners in LOCAL coordinates using DestinationIn (fixing the invisible art bug in V0.2!).
        let mut cut = Pixmap::new(n, n)?;
        if let Some(local_r) = gfx::rrect(0.0, 0.0, n as f32, n as f32, r_px) {
            let mut white = Paint { anti_alias: true, ..Default::default() };
            white.set_color_rgba8(255, 255, 255, 255);
            cut.fill_path(&local_r, &white, FillRule::Winding, Transform::identity(), None);
            tpm.draw_pixmap(0, 0, cut.as_ref(), &PixmapPaint { blend_mode: tiny_skia::BlendMode::DestinationIn, ..Default::default() }, Transform::identity(), None);
        }
        self.np_art_cache = Some((title.to_string(), n, tpm.clone()));
        Some(tpm)
    }

    /// Layered Adaptive Liquid Glass capsule shared by the Dynamic Notch, HUD flashes, and Live Timer pills.
    #[allow(clippy::too_many_arguments)]
    fn draw_liquid_notch(
        &self,
        pm: &mut Pixmap,
        px: f32,
        py: f32,
        pw: f32,
        ph: f32,
        accent: (u8, u8, u8),
        accent2: (u8, u8, u8),
        he: f32,
        playing: bool,
        dpi: f32,
        sweep_progress: Option<f32>,
    ) {
        let (ar, ag, ab) = accent;
        let (ar2, ag2, ab2) = accent2;
        let pr = ph / 2.0;
        let solid = self.disable_transparency || self.glass_preset == "solid";
        let refl = if solid { 0.0 } else { self.glass_reflection };
        let border_k = (0.45 + self.glass_border * 0.9).clamp(0.0, 1.5);
        let shadow_k = (self.glass_shadow * 1.35).clamp(0.0, 1.8);

        // 1. Soft outer drop shadow + dual-color blurred ambient glow aura (skipped in low-power / disable_blur)
        if !self.disable_blur && shadow_k > 0.05 {
            for k in 1..=2 {
                let g = k as f32 * 1.2 * dpi;
                if let Some(sh) = gfx::rrect(px - g, py - g * 0.35 + 0.8 * dpi, pw + g * 2.0, ph + g * 1.4, pr + g) {
                    let mut sp = Paint { anti_alias: true, ..Default::default() };
                    let a = ((if k == 1 { 0x26 } else { 0x12 }) as f32 * shadow_k).round().min(80.0) as u8;
                    sp.set_color_rgba8(0, 0, 0, a);
                    pm.fill_path(&sh, &sp, FillRule::Winding, Transform::identity(), None);
                }
            }
            if playing || he > 0.05 {
                let aura_a = (((if playing { 26.0 } else { 12.0 }) + 38.0 * he) * shadow_k).round().min(105.0) as u8;
                let g = 1.9 * dpi;
                if let (Some(aura), Some(ag_sh)) = (
                    gfx::rrect(px - g, py - g * 0.6, pw + g * 2.0, ph + g * 1.2, pr + g),
                    LinearGradient::new(
                        Point::from_xy(px, py),
                        Point::from_xy(px + pw, py + ph),
                        vec![
                            GradientStop::new(0.0, Color::from_rgba8(ab, ag, ar, aura_a)),
                            GradientStop::new(1.0, Color::from_rgba8(ab2, ag2, ar2, aura_a)),
                        ],
                        SpreadMode::Pad, Transform::identity(),
                    ),
                ) {
                    let ap = Paint { anti_alias: true, shader: ag_sh, ..Default::default() };
                    pm.stroke_path(&aura, &ap, &Stroke { width: (2.6 * dpi).max(1.4), ..Default::default() }, Transform::identity(), None);
                }
            }
        }

        let Some(p) = gfx::rrect(px, py, pw, ph, pr) else { return };

        // 2. Multi-stop diagonal Liquid Glass body gradient blended with extracted artwork colours
        let (base_a, top_lift, mid_lift) = match self.glass_preset.as_str() {
            "clear" => (0xBC_u8, 0.22_f32, 0.08_f32),
            "frosted" => (0xDE, 0.26, 0.14),
            "solid" => (0xFA, 0.06, 0.02),
            _ => (0xD2, 0.20, 0.07), // pure "liquid" glass
        };
        let a_top = if solid { 0xFA } else { (base_a as f32 + 16.0 * he).round().min(248.0) as u8 };
        let a_bot = if solid { 0xFC } else { (base_a as f32 + 24.0 + 10.0 * he).round().min(252.0) as u8 };
        let mix = |base: f32, acc: u8, w: f32| (base + acc as f32 * w).round().clamp(0.0, 255.0) as u8;
        let top_r = mix(30.0 + 18.0 * top_lift + 12.0 * he, ar, 0.22);
        let top_g = mix(30.0 + 18.0 * top_lift + 12.0 * he, ag, 0.22);
        let top_b = mix(38.0 + 22.0 * top_lift + 14.0 * he, ab, 0.24);
        let mid_r = mix(14.0 + 14.0 * mid_lift, ((ar as u16 + ar2 as u16) / 2) as u8, 0.10);
        let mid_g = mix(14.0 + 14.0 * mid_lift, ((ag as u16 + ag2 as u16) / 2) as u8, 0.10);
        let mid_b = mix(20.0 + 16.0 * mid_lift, ((ab as u16 + ab2 as u16) / 2) as u8, 0.12);
        let bot_r = mix(10.0, ar2, 0.16);
        let bot_g = mix(10.0, ag2, 0.16);
        let bot_b = mix(15.0, ab2, 0.18);
        if let Some(body_g) = LinearGradient::new(
            Point::from_xy(px, py),
            Point::from_xy(px + pw * 0.25, py + ph),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(top_b, top_g, top_r, a_top)),
                GradientStop::new(0.48, Color::from_rgba8(mid_b, mid_g, mid_r, a_top.saturating_add(8))),
                GradientStop::new(1.0, Color::from_rgba8(bot_b, bot_g, bot_r, a_bot)),
            ],
            SpreadMode::Pad, Transform::identity(),
        ) {
            let bp = Paint { anti_alias: true, shader: body_g, ..Default::default() };
            pm.fill_path(&p, &bp, FillRule::Winding, Transform::identity(), None);
        }

        // 3. Curved top specular glass reflection sheen + cursor-tracking gleam
        if refl > 0.03 {
            let sh_inset = 1.6 * dpi;
            let sh_h = (ph * 0.44).max(3.0 * dpi);
            let sh_r = (sh_h / 2.0).min(pr - sh_inset).max(1.0);
            if let (Some(sh_path), Some(sh_g)) = (
                gfx::rrect(px + sh_inset * 1.4, py + 0.8 * dpi, (pw - sh_inset * 2.8).max(2.0), sh_h, sh_r),
                LinearGradient::new(
                    Point::from_xy(px, py),
                    Point::from_xy(px, py + sh_h),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, ((44.0 + 48.0 * he) * refl).round().min(125.0) as u8)),
                        GradientStop::new(0.6, Color::from_rgba8(255, 255, 255, ((10.0 + 14.0 * he) * refl).round().min(48.0) as u8)),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                    ],
                    SpreadMode::Pad, Transform::identity(),
                ),
            ) {
                let sp = Paint { anti_alias: true, shader: sh_g, ..Default::default() };
                pm.fill_path(&sh_path, &sp, FillRule::Winding, Transform::identity(), None);
            }
            // Subtle cursor-following specular glint along the top edge
            let cursor_px = (self.pointer_x * dpi).clamp(px + pr * 0.5, px + pw - pr * 0.5);
            let gx = if he > 0.05 { cursor_px } else { px + pw * 0.5 };
            let g_half = (pw * 0.36).max(22.0 * dpi);
            let glint_a = ((24.0 + 68.0 * he) * refl).round().min(160.0) as u8;
            if let Some(glint_g) = LinearGradient::new(
                Point::from_xy(gx - g_half, py),
                Point::from_xy(gx + g_half, py),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 0)),
                    GradientStop::new(0.5, Color::from_rgba8(255, 255, 255, glint_a)),
                    GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                ],
                SpreadMode::Pad, Transform::identity(),
            ) {
                let gp = Paint { anti_alias: true, shader: glint_g, ..Default::default() };
                pm.stroke_path(&p, &gp, &Stroke { width: (1.25 * dpi).max(0.9), ..Default::default() }, Transform::identity(), None);
            }
        }

        // 4. Soft bottom internal caustics bounce glow (dual artwork colours refracted inside the glass!)
        if !solid && (playing || he > 0.05) && refl > 0.05 {
            let ca = (((if playing { 34.0 } else { 16.0 }) + 40.0 * he) * refl).round().min(110.0) as u8;
            let cg_y0 = py + ph * 0.48;
            if let Some(cg) = LinearGradient::new(
                Point::from_xy(px, cg_y0),
                Point::from_xy(px + pw * 0.35, py + ph),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(ab, ag, ar, 0)),
                    GradientStop::new(0.7, Color::from_rgba8(ab, ag, ar, ca / 2)),
                    GradientStop::new(1.0, Color::from_rgba8(ab2, ag2, ar2, ca)),
                ],
                SpreadMode::Pad, Transform::identity(),
            ) {
                let cp = Paint { anti_alias: true, shader: cg, ..Default::default() };
                pm.fill_path(&p, &cp, FillRule::Winding, Transform::identity(), None);
            }
        }

        // 5. Track-change diagonal specular sheen sweep
        if let Some(sp_u) = sweep_progress.filter(|&u| u > 0.01 && u < 0.99 && refl > 0.05) {
            let sx = px - pw * 0.25 + sp_u * pw * 1.5;
            let sw = (pw * 0.28).max(26.0 * dpi);
            let sa = (((1.0 - (sp_u - 0.5).abs() * 2.0).max(0.0)) * 78.0 * refl).round() as u8;
            if sa > 2 {
                if let Some(sg) = LinearGradient::new(
                    Point::from_xy(sx - sw, py),
                    Point::from_xy(sx + sw, py + ph),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 0)),
                        GradientStop::new(0.5, Color::from_rgba8(255, 255, 255, sa)),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                    ],
                    SpreadMode::Pad, Transform::identity(),
                ) {
                    let paint = Paint { anti_alias: true, shader: sg, ..Default::default() };
                    pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }

        // 6. Dual-rim Fresnel border: crisp inner top-lit white rim + dual-colour outer edge
        let inset = 0.85 * dpi;
        if let (Some(inner_p), Some(rim_g)) = (
            gfx::rrect(px + inset, py + inset, (pw - inset * 2.0).max(1.0), (ph - inset * 2.0).max(1.0), (pr - inset).max(1.0)),
            LinearGradient::new(
                Point::from_xy(px, py),
                Point::from_xy(px + pw * 0.2, py + ph),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, ((86.0 + 48.0 * he) * border_k).round().min(190.0) as u8)),
                    GradientStop::new(0.5, Color::from_rgba8(255, 255, 255, ((22.0 + 18.0 * he) * border_k).round().min(90.0) as u8)),
                    GradientStop::new(1.0, Color::from_rgba8(ab2, ag2, ar2, ((52.0 + 50.0 * he) * border_k).round().min(165.0) as u8)),
                ],
                SpreadMode::Pad, Transform::identity(),
            ),
        ) {
            let rp = Paint { anti_alias: true, shader: rim_g, ..Default::default() };
            pm.stroke_path(&inner_p, &rp, &Stroke { width: (0.85 * dpi).max(0.7), ..Default::default() }, Transform::identity(), None);
        }
        let sa = if playing {
            let breath = (self.np_phase * 0.45).sin() * 0.5 + 0.5;
            let base_sa = 0x42 as f32 + breath * 0x42 as f32;
            ((base_sa + he * (0xD2 as f32 - base_sa)) * border_k).round().clamp(0.0, 240.0) as u8
        } else {
            ((0x32 as f32 + he * 0x5E as f32) * border_k).round().clamp(0.0, 220.0) as u8
        };
        let edge_g = LinearGradient::new(
            Point::from_xy(px, py),
            Point::from_xy(px + pw, py + ph),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(ab, ag, ar, sa)),
                GradientStop::new(1.0, Color::from_rgba8(ab2, ag2, ar2, sa)),
            ],
            SpreadMode::Pad, Transform::identity(),
        );
        if let Some(eg) = edge_g {
            let outer_s = Paint { anti_alias: true, shader: eg, ..Default::default() };
            pm.stroke_path(&p, &outer_s, &Stroke { width: ((0.9 + 0.55 * he) * dpi).max(0.8), ..Default::default() }, Transform::identity(), None);
        }

        // 7. Delicate festive snow cap + twinkling ice glint resting on the Dynamic Notch top shoulder
        if self.snow_on && pw > 48.0 * dpi {
            let pad_x = (pr * 0.85).max(8.0 * dpi);
            let x0 = px + pad_x;
            let x1 = px + pw - pad_x;
            if x1 > x0 + 12.0 * dpi {
                let mut sb = tiny_skia::PathBuilder::new();
                let steps = 16usize;
                for k in 0..=steps {
                    let u = k as f32 / steps as f32;
                    let sx = x0 + (x1 - x0) * u;
                    let taper = (u * (1.0 - u) * 4.0).sqrt().clamp(0.0, 1.0);
                    let mound = (2.1 + 1.0 * (u * 9.0 + 0.6).sin().abs()) * dpi * taper;
                    let sy = (py + 0.4 * dpi - mound).max(0.0);
                    if k == 0 { sb.move_to(sx, py + 1.6 * dpi); }
                    sb.line_to(sx, sy);
                }
                sb.line_to(x1, py + 1.6 * dpi);
                sb.close();
                if let Some(cap) = sb.finish() {
                    let mut sp = Paint { anti_alias: true, ..Default::default() };
                    sp.set_color_rgba8(0xFF, 0xFC, 0xF8, 0xEE);
                    pm.fill_path(&cap, &sp, FillRule::Winding, Transform::identity(), None);
                }
                // One subtle twinkling crystal sparkle drifting along the notch snow cap
                let glint = ((self.np_phase * 0.85).sin() * 0.5 + 0.5).powi(3);
                if glint > 0.3 {
                    let gx = x0 + (x1 - x0) * 0.28;
                    let gy = (py - 0.8 * dpi).max(1.0 * dpi);
                    let len = (2.0 + 1.6 * glint) * dpi;
                    let mut gb = tiny_skia::PathBuilder::new();
                    gb.move_to(gx - len, gy); gb.line_to(gx + len, gy);
                    gb.move_to(gx, gy - len); gb.line_to(gx, gy + len);
                    if let Some(star) = gb.finish() {
                        let mut gp = Paint { anti_alias: true, ..Default::default() };
                        gp.set_color_rgba8(0xFF, 0xFF, 0xFF, (glint * 235.0) as u8);
                        pm.stroke_path(&star, &gp, &Stroke { width: (0.85 * dpi).max(0.7), line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
                    }
                }
            }
        }
    }

    fn draw_island(&mut self, pm: &mut Pixmap, i: usize, dpi: f32) {
        let Some(s) = self.slots.get(i) else { return };
        let (sx, sw) = (s.x, s.w);
        if let Some((txt, (ar, ag, ab), _)) = self.hud.clone() {
            let mid = H as f32 / 2.0 * dpi;
            let px = sx as f32 * dpi;
            let pw = sw as f32 * dpi;
            let ph = (H as f32 - 3.0) * dpi;
            let py = 1.5 * dpi;
            self.draw_liquid_notch(pm, px, py, pw, ph, (ar, ag, ab), (ar, ag, ab), 0.45, true, dpi, None);
            if let Some(dot) = tiny_skia::PathBuilder::from_circle(px + 11.5 * dpi, mid, 3.6 * dpi) {
                let mut dp = Paint { anti_alias: true, ..Default::default() };
                dp.set_color_rgba8(ab, ag, ar, 0xFF);
                pm.fill_path(&dot, &dp, FillRule::Winding, Transform::identity(), None);
            }
            self.draw_text(pm, &txt, self.font(600), px + 21.0 * dpi, mid);
            return;
        }
        let show_song = self.np_media.as_ref().is_some_and(|m| m.playing || self.np_timer.is_none());
        if !show_song {
            let Some(tm) = self.np_timer.clone() else { return };
            let mid = H as f32 / 2.0 * dpi;
            let px = sx as f32 * dpi;
            let pw = sw as f32 * dpi;
            let ph = (H as f32 - 3.0) * dpi;
            let py = 1.5 * dpi;
            let pr = ph / 2.0;
            let (ar, ag, ab) = tm.accent;
            self.draw_liquid_notch(pm, px, py, pw, ph, (ar, ag, ab), (ar, ag, ab), 0.25, true, dpi, None);
            if let Some(prog) = tm.progress {
                let bx = px + pr * 0.65;
                let bw = (pw - pr * 1.3).max(4.0);
                let by = py + ph - 2.2 * dpi;
                let bh = (1.8 * dpi).max(1.2);
                if let Some(fill) = gfx::rrect(bx, by, (bw * prog.clamp(0.0, 1.0)).max(bh), bh, bh / 2.0) {
                    let mut fp = Paint { anti_alias: true, ..Default::default() };
                    fp.set_color_rgba8(ab, ag, ar, 0xEE);
                    pm.fill_path(&fill, &fp, FillRule::Winding, Transform::identity(), None);
                }
            }
            if let Some(dot) = tiny_skia::PathBuilder::from_circle(px + 13.0 * dpi, mid, 3.8 * dpi) {
                let mut dp = Paint { anti_alias: true, ..Default::default() };
                dp.set_color_rgba8(ab, ag, ar, 0xFF);
                pm.fill_path(&dot, &dp, FillRule::Winding, Transform::identity(), None);
            }
            self.draw_text(pm, &format!("{}  {}", tm.label, tm.text), self.font(500), px + 23.0 * dpi, mid);
            return;
        }
        let Some(m) = self.np_media.clone() else { return };
        let mid = H as f32 / 2.0 * dpi;
        let hm = if self.reduce_motion {
            if self.open == Some(i) || self.hover == Some(i) { 1.0 } else { 0.0 }
        } else {
            self.np_hover_mix.clamp(0.0, 1.0)
        };
        // Smooth ease-out cubic hover expansion (widens pill for inline Prev / Play-Pause / Next controls).
        let he = 1.0 - (1.0 - hm).powi(3);
        let grow_w = 56.0 * he * dpi;
        let grow_h = 2.6 * he * dpi;
        let px = (sx as f32 * dpi - grow_w / 2.0).max(4.0 * dpi);
        let pw = (sw as f32 * dpi + grow_w).min(self.screen_w as f32 * dpi - 8.0 * dpi);
        let ph = ((H as f32 - 4.0) * dpi + grow_h).min((H as f32 - 1.0) * dpi);
        let py = (H as f32 * dpi - ph) / 2.0;
        let pr = ph / 2.0;
        let (ar, ag, ab) = if self.reduce_motion {
            m.accent
        } else {
            (self.np_c1.0.round() as u8, self.np_c1.1.round() as u8, self.np_c1.2.round() as u8)
        };
        let (ar2, ag2, ab2) = if self.reduce_motion {
            m.accent2
        } else {
            (self.np_c2.0.round() as u8, self.np_c2.1.round() as u8, self.np_c2.2.round() as u8)
        };
        let sweep = if !self.reduce_motion && self.np_art_pop < 0.99 { Some(self.np_art_pop) } else { None };
        // Layered Adaptive Liquid Glass Dynamic Notch capsule
        self.draw_liquid_notch(pm, px, py, pw, ph, (ar, ag, ab), (ar2, ag2, ab2), he, m.playing, dpi, sweep);
        // Subtle glowing progress hairline + luminous playhead bead emerging on hover
        if let Some(prog) = m.progress {
            let p_cl = prog.clamp(0.0, 1.0);
            let bar_x = px + pr * 0.7;
            let bar_w = (pw - pr * 1.4).max(4.0);
            let bar_h = ((1.6 + 0.65 * he) * dpi).max(1.2);
            let bar_y = py + ph - (2.4 + 0.9 * he) * dpi;
            if let Some(track) = gfx::rrect(bar_x, bar_y, bar_w, bar_h, bar_h / 2.0) {
                let mut tp = Paint { anti_alias: true, ..Default::default() };
                tp.set_color_rgba8(255, 255, 255, 0x28);
                pm.fill_path(&track, &tp, FillRule::Winding, Transform::identity(), None);
            }
            let fw = (bar_w * p_cl).max(bar_h);
            if let Some(fill) = gfx::rrect(bar_x, bar_y, fw, bar_h, bar_h / 2.0) {
                let mut fp = Paint { anti_alias: true, ..Default::default() };
                fp.set_color_rgba8(ab, ag, ar, 0xF2);
                pm.fill_path(&fill, &fp, FillRule::Winding, Transform::identity(), None);
            }
            if he > 0.1 {
                let bead_x = bar_x + fw;
                let bead_r = (2.1 * he * dpi).max(1.0);
                if let Some(bead) = tiny_skia::PathBuilder::from_circle(bead_x, bar_y + bar_h / 2.0, bead_r) {
                    let mut bp = Paint { anti_alias: true, ..Default::default() };
                    bp.set_color_rgba8(255, 255, 255, (0xE8 as f32 * he).round() as u8);
                    pm.fill_path(&bead, &bp, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        // Mini rounded album art on left: cached once at fixed crisp size, then GPU-free scaled on zoom/pop-in!
        let pop_ease = if self.reduce_motion { 1.0 } else { 1.0 - (1.0 - self.np_art_pop.clamp(0.0, 1.0)).powi(3) };
        let art_base = (15.5 + 2.4 * he) * dpi;
        let art_sz = art_base * (0.76 + 0.24 * pop_ease);
        let ax = px + 6.0 * dpi + (art_base - art_sz) / 2.0;
        let ay = mid - art_sz / 2.0;
        let art_r = (4.6 + 1.0 * he) * dpi;
        if let Some(art) = m.art.as_ref() {
            let cache_px = (22.0 * dpi).round().max(16.0) as u32;
            let cache_r = 6.2 * dpi;
            if let Some(tpm) = self.rounded_art(&m.title, art.as_ref(), cache_px, cache_r) {
                let sc = art_sz / cache_px as f32;
                let tf = Transform::from_scale(sc, sc).post_translate(ax, ay);
                pm.draw_pixmap(0, 0, tpm.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, tf, None);
            }
        } else if let Some(bg) = gfx::rrect(ax, ay, art_sz, art_sz, art_r) {
            // Neutral frosted placeholder when artwork/thumbnail is unavailable (never show an app logo).
            let mut paint = Paint { anti_alias: true, ..Default::default() };
            paint.set_color_rgba8(0x52, 0x4A, 0x44, 0xC8);
            pm.fill_path(&bg, &paint, FillRule::Winding, Transform::identity(), None);
            let nf = self.glyph_font((9.5 + 1.0 * he) as f64);
            let ng = self.cached_glyph("\u{E8D6}", nf);
            if let Some(gpm) = ng {
                let gx = ax + (art_sz - gpm.width() as f32) / 2.0;
                let gy = mid - gpm.height() as f32 / 2.0;
                pm.draw_pixmap(gx.round() as i32, gy.round() as i32, gpm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
        }
        // Crisp glass ring around the thumbnail
        if let Some(ring) = gfx::rrect(ax, ay, art_sz, art_sz, art_r) {
            let mut rp = Paint { anti_alias: true, ..Default::default() };
            rp.set_color_rgba8(255, 255, 255, (0x34 as f32 + 0x26 as f32 * he).round() as u8);
            pm.stroke_path(&ring, &rp, &Stroke { width: (0.75 * dpi).max(0.6), ..Default::default() }, Transform::identity(), None);
        }
        // Right visualizer ("bars" / "wave" / "pulse") smoothly morphing into inline [Prev] [Play/Pause] [Next]!
        let eq_w = (19.0 + 38.0 * he) * dpi;
        let ex0 = px + pw - eq_w - 8.0 * dpi;
        let eq_hover = self.island_hovered() && self.pointer_x as f64 >= (ex0 / dpi) as f64 - 4.0;
        let viz_on = self.audio_reactive && m.playing;
        let inten = self.audio_intensity;
        if he < 0.78 {
            let fade = (1.0 - he / 0.78).clamp(0.0, 1.0);
            let ba = ((if m.playing { 0xFF } else { 0x90 }) as f32 * fade).round() as u8;
            let vx0 = px + pw - 19.0 * dpi - 8.0 * dpi;
            match self.audio_viz_style.as_str() {
                "wave" => {
                    let max_r = 2.1 * dpi;
                    let step = (19.0 * dpi) / 4.5;
                    for b in 0..5 {
                        let wv = if viz_on {
                            ((self.np_phase * 1.15 + b as f32 * 0.95).sin() * 0.5 + 0.5) * inten
                        } else {
                            0.25
                        };
                        let cy = mid + if viz_on { (self.np_phase * 1.15 + b as f32 * 0.95).cos() * 3.8 * inten * dpi } else { 0.0 };
                        let r = (1.25 * dpi + (max_r - 1.0 * dpi) * wv).max(1.0);
                        if let Some(dot) = tiny_skia::PathBuilder::from_circle(vx0 + 2.0 * dpi + b as f32 * step, cy, r) {
                            let mut paint = Paint { anti_alias: true, ..Default::default() };
                            paint.set_color_rgba8(ab, ag, ar, ba);
                            pm.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                }
                "pulse" => {
                    let cx = vx0 + 9.5 * dpi;
                    let wv = if viz_on { (self.np_phase * 0.95).sin() * 0.5 + 0.5 } else { 0.15 };
                    let ring_r = (3.4 + 4.4 * wv * inten) * dpi;
                    if let (Some(halo), Some(rg)) = (
                        tiny_skia::PathBuilder::from_circle(cx, mid, ring_r),
                        RadialGradient::new(
                            Point::from_xy(cx, mid), Point::from_xy(cx, mid), ring_r,
                            vec![
                                GradientStop::new(0.0, Color::from_rgba8(ab, ag, ar, ((140.0 * fade) * inten).round().min(200.0) as u8)),
                                GradientStop::new(1.0, Color::from_rgba8(ab, ag, ar, 0)),
                            ],
                            SpreadMode::Pad, Transform::identity(),
                        ),
                    ) {
                        let hp = Paint { anti_alias: true, shader: rg, ..Default::default() };
                        pm.fill_path(&halo, &hp, FillRule::Winding, Transform::identity(), None);
                    }
                    if let Some(core) = tiny_skia::PathBuilder::from_circle(cx, mid, (2.6 + 1.2 * wv * inten) * dpi) {
                        let mut cp = Paint { anti_alias: true, ..Default::default() };
                        cp.set_color_rgba8(ab, ag, ar, ba);
                        pm.fill_path(&core, &cp, FillRule::Winding, Transform::identity(), None);
                    }
                }
                _ => {
                    let max_bh = 12.5 * dpi;
                    let bw = 2.4 * dpi;
                    let gap = 2.7 * dpi;
                    for b in 0..4 {
                        let frac = if viz_on {
                            let p = self.np_phase + b as f32 * 1.45;
                            let raw = (p.sin() * 0.5 + 0.5) * 0.65 + ((p * 1.7 + 0.8).cos() * 0.5 + 0.5) * 0.35;
                            (0.22 + 0.78 * raw * inten).clamp(0.18, 1.0)
                        } else {
                            [0.24, 0.38, 0.28, 0.20][b]
                        };
                        let bh = (max_bh * frac).max(2.5 * dpi);
                        let bx = vx0 + b as f32 * (bw + gap);
                        let by = mid - bh / 2.0;
                        if let Some(bar_p) = gfx::rrect(bx, by, bw, bh, bw / 2.0) {
                            let mut paint = Paint { anti_alias: true, ..Default::default() };
                            paint.set_color_rgba8(ab, ag, ar, ba);
                            pm.fill_path(&bar_p, &paint, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                }
            }
        }
        if he > 0.18 {
            let pop = ((he - 0.18) / 0.82).clamp(0.0, 1.0);
            let pe = 1.0 - (1.0 - pop).powi(2);
            let ptr_d = self.pointer_x * dpi;
            let btns = [
                (px + pw - 56.0 * dpi, "\u{E892}", false, 6.8 * dpi), // Prev
                (px + pw - 36.5 * dpi, if m.playing { "\u{E769}" } else { "\u{E768}" }, true, 8.2 * dpi), // Play/Pause
                (px + pw - 17.0 * dpi, "\u{E893}", false, 6.8 * dpi), // Next
            ];
            for (bcx, glyph, primary, base_r) in btns {
                let over_this = self.island_hovered() && (ptr_d - bcx).abs() <= 9.5 * dpi;
                let r = (base_r + if over_this { 0.8 * dpi } else { 0.0 }) * (0.72 + 0.28 * pe);
                if let Some(circ) = tiny_skia::PathBuilder::from_circle(bcx, mid, r) {
                    let mut cp = Paint { anti_alias: true, ..Default::default() };
                    if primary {
                        cp.set_color_rgba8(ab, ag, ar, (pe * if over_this || eq_hover { 250.0 } else { 222.0 }).round() as u8);
                    } else {
                        cp.set_color_rgba8(255, 255, 255, (pe * if over_this { 92.0 } else { 36.0 }).round() as u8);
                    }
                    pm.fill_path(&circ, &cp, FillRule::Winding, Transform::identity(), None);
                    if primary || over_this {
                        let mut cr = Paint { anti_alias: true, ..Default::default() };
                        cr.set_color_rgba8(255, 255, 255, (pe * if over_this { 150.0 } else { 85.0 }).round() as u8);
                        pm.stroke_path(&circ, &cr, &Stroke { width: (0.8 * dpi).max(0.6), ..Default::default() }, Transform::identity(), None);
                    }
                }
                let gf = self.glyph_font(if primary { 8.8 } else { 7.6 });
                let nudge = if primary && !m.playing { 0.5 * dpi } else { 0.0 };
                if let Some(gpm) = self.cached_glyph(glyph, gf) {
                    let gx = bcx - gpm.width() as f32 / 2.0 + nudge;
                    let gy = mid - gpm.height() as f32 / 2.0;
                    pm.draw_pixmap(gx.round() as i32, gy.round() as i32, gpm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                }
            }
        }
        // Track title in the center: cached once per track (zero DirectWrite rasterization during animation!).
        let tx = ax + art_sz + 7.0 * dpi;
        let max_tw = ex0 - tx - 8.0 * dpi;
        if max_tw > 28.0 * dpi {
            let f = self.font(500);
            if let Some(t_pm) = self.cached_title(&m.title, f) {
                let view_w = max_tw.floor().max(1.0) as u32;
                let view_h = t_pm.height().max(1);
                let ty = (mid - view_h as f32 / 2.0).round() as i32;
                if t_pm.width() <= view_w {
                    self.np_has_overflow = false;
                    pm.draw_pixmap(tx.round() as i32, ty, t_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                } else if let Some(mut strip) = Pixmap::new(view_w, view_h) {
                    self.np_has_overflow = true;
                    let overflow = (t_pm.width() - view_w) as f32;
                    let scroll_x = if m.playing && !self.reduce_motion {
                        // Gentle pause -> glide -> pause loop across the full title width.
                        let cycle = (overflow / 26.0).max(2.0) + 3.0;
                        let u = self.np_scroll.rem_euclid(cycle * 2.0);
                        let p = if u < cycle {
                            ((u - 1.2) / (cycle - 2.4).max(0.5)).clamp(0.0, 1.0)
                        } else {
                            1.0 - ((u - cycle - 1.2) / (cycle - 2.4).max(0.5)).clamp(0.0, 1.0)
                        };
                        let eased = p * p * (3.0 - 2.0 * p);
                        -overflow * eased
                    } else {
                        0.0
                    };
                    strip.draw_pixmap(scroll_x.round() as i32, 0, t_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                    pm.draw_pixmap(tx.round() as i32, ty, strip.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                }
            }
        }
    }

    /// Look at the wallpaper's top strip: bright means black content, as macOS does.
    fn load_frost(&mut self) {
        let fw = 128u32;
        let fh = (fw as f64 * self.screen_h / self.screen_w).round().max(1.0) as u32;
        if let Some(fr) = gfx::wallpaper(fw, fh) {
            let rows = ((fh as f64 * H / self.screen_h).ceil() as u32 + 1).min(fh);
            let d = fr.data();
            let n = (rows * fw) as usize;
            let sum: f64 = (0..n).map(|p| p * 4).map(|i| 0.0722 * d[i] as f64 + 0.7152 * d[i + 1] as f64 + 0.2126 * d[i + 2] as f64).sum();
            self.dark_text = n > 0 && sum / n as f64 / 255.0 > 0.62;
        }
        self.dirty = true;
    }

    fn cached_title(&mut self, title: &str, f: Font) -> Option<Pixmap> {
        if let Some((k, px, pm)) = self.np_title_cache.as_ref() {
            if k == title && *px == f.px {
                return Some(pm.clone());
            }
        }
        let pm = gfx::smooth_text(title, f)?;
        self.np_title_cache = Some((title.to_string(), f.px, pm.clone()));
        Some(pm)
    }

    fn cached_glyph(&mut self, glyph: &'static str, f: Font) -> Option<Pixmap> {
        let key = (glyph, f.px);
        if let Some(pm) = self.np_glyph_cache.get(&key) {
            return Some(pm.clone());
        }
        let pm = gfx::smooth_text(glyph, f)?;
        self.np_glyph_cache.insert(key, pm.clone());
        Some(pm)
    }

    fn draw_text(&self, pm: &mut Pixmap, s: &str, f: Font, x: f32, mid: f32) {
        if let Some(t) = gfx::smooth_text(s, f) {
            let y = (mid - t.height() as f32 / 2.0).round() as i32;
            pm.draw_pixmap(x.round() as i32, y, t.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
}

enum Do {
    None,
    Keys(&'static [u8]),
    KeysNow(&'static [u8]),
    Launch(&'static str),
    HideApp,
    HideOthers,
    QuitApp,
    CloseWindow,
    Minimize,
    Zoom,
    Sleep,
    Restart,
    ShutDown,
    Lock,
    AutoHide,
    Opt(BarOpt),
    Login,
    Settings,
    OpenUpdate,
    CheckUpdate,
    ToggleTopmost,
    Quit,
}

/// Read Windows 11 ConsentStore registry to detect active microphone/webcam use (LastUsedTimeStop == 0).
fn consent_active(device: &str) -> bool {
    let base = format!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{device}");
    fn scan_key(path: &str, depth: u8) -> bool {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let mut hkey = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, windows::core::PCWSTR(wide.as_ptr()), 0, KEY_READ, &mut hkey) }.is_err() {
            return false;
        }
        let mut val = 1u64;
        let mut sz = std::mem::size_of::<u64>() as u32;
        if unsafe { RegQueryValueExW(hkey, w!("LastUsedTimeStop"), None, None, Some(&mut val as *mut u64 as *mut u8), Some(&mut sz)) }.is_ok() && val == 0 {
            unsafe { let _ = RegCloseKey(hkey); }
            return true;
        }
        let mut found = false;
        if depth > 0 {
            let mut idx = 0u32;
            loop {
                let mut name = [0u16; 256];
                let mut nlen = name.len() as u32;
                if unsafe { RegEnumKeyExW(hkey, idx, windows::core::PWSTR(name.as_mut_ptr()), &mut nlen, None, windows::core::PWSTR::null(), None, None) }.is_err() {
                    break;
                }
                idx += 1;
                let sub = String::from_utf16_lossy(&name[..nlen as usize]);
                if scan_key(&format!("{path}\\{sub}"), depth - 1) {
                    found = true;
                    break;
                }
            }
        }
        unsafe { let _ = RegCloseKey(hkey); }
        found
    }
    scan_key(&base, 2)
}

fn split(v: Vec<(Entry, Do)>) -> (Vec<Entry>, Vec<Do>) {
    v.into_iter().unzip()
}

// ------------------------------------------------------------------ glyphs (pixels)

fn white(a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(255, 255, 255, a);
    p.anti_alias = true;
    p
}

/// A maximized window is under the bar: an app window on the primary monitor, of its width, reaching the bar's
/// bottom edge (Windows keeps a maximized window under the AppBar space). Any such window, not only the one in
/// front: a small dialog, a floating window or the Start menu over a maximized app leaves the bar over that app,
/// and asking only about the foreground window turned the bar clear for as long as one was open (#37).
unsafe fn covers_bar(bar_px: i32) -> bool {
    // the bar lives on the primary monitor only
    let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(primary, &mut mi).as_bool() {
        return false;
    }
    let mut st = (mi.rcMonitor, bar_px, primary, std::process::id(), false);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::Win32::Foundation::BOOL {
        let st = &mut *(l.0 as *mut (RECT, i32, windows::Win32::Graphics::Gdi::HMONITOR, u32, bool));
        if covers(h, st.0, st.1, st.2, st.3) {
            st.4 = true;
            return false.into(); // found one: stop
        }
        true.into()
    }
    let _ = EnumWindows(Some(each), LPARAM(&mut st as *mut _ as isize));
    st.4
}

/// This window is an app's maximized window on the bar's monitor. GetWindowRect includes the invisible resize
/// border, hence the slack.
unsafe fn covers(h: HWND, m: RECT, bar_px: i32, primary: windows::Win32::Graphics::Gdi::HMONITOR, me: u32) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || shell::window_pid(h) == me {
        return false;
    }
    // tool windows, and click-through overlays the size of the screen (a GPU vendor's overlay) are no app
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
    if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0) as isize != 0 {
        return false;
    }
    let mut r = RECT::default();
    if GetWindowRect(h, &mut r).is_err() {
        return false;
    }
    const SLACK: i32 = 16; // the invisible border of a maximized window
    if !(r.left <= m.left + SLACK && r.right >= m.right - SLACK && r.top <= m.top + bar_px + 2 && r.bottom > m.top + bar_px) {
        return false;
    }
    if MonitorFromWindow(h, MONITOR_DEFAULTTONULL) != primary {
        return false;
    }
    let mut cls = [0u16; 64];
    let n = GetClassNameW(h, &mut cls) as usize;
    let cls = String::from_utf16_lossy(&cls[..n]);
    if ["Progman", "WorkerW", "Shell_TrayWnd", "Windows.UI.Core.CoreWindow"].contains(&cls.as_str()) {
        return false;
    }
    // on another virtual desktop, or a suspended store app: there but not shown
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
    cloaked == 0
}

fn draw_logo(pm: &mut Pixmap, x: f32, mid: f32, dpi: f32) {
    let s = 13.0 * dpi;
    let cell = s / 2.0;
    let m = 0.6 * dpi;
    for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        if let Some(r) = Rect::from_xywh(x + i * cell + m, mid - s / 2.0 + j * cell + m, cell - 2.0 * m, cell - 2.0 * m) {
            pm.fill_rect(r, &white(255), Transform::identity(), None);
        }
    }
}

/// Two switch pills, knob left in the top one and right in the bottom one.
fn draw_cc(pm: &mut Pixmap, x: f32, mid: f32, dpi: f32) {
    let (w, h, gap) = (17.0 * dpi, 7.0 * dpi, 2.0 * dpi);
    let top = mid - (h * 2.0 + gap) / 2.0;
    let stroke = Stroke { width: 1.3 * dpi, ..Default::default() };
    for i in 0..2 {
        let y = top + i as f32 * (h + gap);
        let sw = stroke.width / 2.0;
        if let Some(p) = gfx::rrect(x + sw, y + sw, w - stroke.width, h - stroke.width, h / 2.0 - sw) {
            pm.stroke_path(&p, &white(255), &stroke, Transform::identity(), None);
        }
        let r = 1.8 * dpi;
        let cx = if i == 0 { x + 1.2 * dpi + stroke.width + r } else { x + w - 1.2 * dpi - stroke.width - r };
        if let Some(c) = PathBuilder::from_circle(cx, y + h / 2.0, r) {
            pm.fill_path(&c, &white(255), FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// Wi-Fi as a dot and two arcs (macOS style); missing bars dimmed.
pub fn draw_wifi(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, bars: u8, off: bool) {
    let (cx, cy) = (x + w / 2.0, y + h * 0.95);
    let width = (h * 0.14).max(1.2);
    let stroke = Stroke { width, line_cap: LineCap::Round, ..Default::default() };
    let s45 = std::f32::consts::FRAC_1_SQRT_2;
    for i in 1..=2u8 {
        let r = h * (0.08 + 0.40 * i as f32);
        // a quarter circle from -45° to +45° around straight up, as one cubic
        let (x0, y0, x1) = (cx - r * s45, cy - r * s45, cx + r * s45);
        let k = 0.5523 * r;
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.cubic_to(x0 + k * s45, y0 - k * s45, x1 - k * s45, y0 - k * s45, x1, y0);
        let lit = !off && bars > i;
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &white(if lit { 255 } else { 0x4D }), &stroke, Transform::identity(), None);
        }
    }
    let dot = (h * 0.12).max(1.2);
    if let Some(c) = PathBuilder::from_circle(cx, cy - dot, dot) {
        pm.fill_path(&c, &white(if !off && bars >= 1 { 255 } else { 0x4D }), FillRule::Winding, Transform::identity(), None);
    }
}

/// Room (DIPs) for the "!" after a network icon that has no internet.
const NET_BANG: f64 = 5.0;

/// A small "!" centred on x, top at y, h tall: connected, but no internet.
pub fn draw_bang(pm: &mut Pixmap, x: f32, y: f32, h: f32) {
    let width = (h * 0.16).max(1.4);
    let stroke = Stroke { width, line_cap: LineCap::Round, ..Default::default() };
    let mut pb = PathBuilder::new();
    pb.move_to(x, y + h * 0.12);
    pb.line_to(x, y + h * 0.58);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &white(255), &stroke, Transform::identity(), None);
    }
    if let Some(c) = PathBuilder::from_circle(x, y + h * 0.86, width * 0.62) {
        pm.fill_path(&c, &white(255), FillRule::Winding, Transform::identity(), None);
    }
}

/// Wi-Fi with nothing connected: the dimmed fan crossed out.
pub fn draw_wifi_slashed(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
    draw_wifi(pm, x, y, w, h, 0, true);
    let width = (h * 0.14).max(1.2);
    let stroke = Stroke { width, line_cap: LineCap::Round, ..Default::default() };
    let (cx, s) = (x + w / 2.0, h * 0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(cx - s, y + h * 0.02);
    pb.line_to(cx + s, y + h * 1.0);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &white(255), &stroke, Transform::identity(), None);
    }
}

/// AI usage: a ring filled to the worst limit's percentage (colour by level), a dot in the middle while tokens burn.
fn draw_ai_ring(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, dpi: f32, pct: Option<f64>, live: bool) {
    let sw = 1.9 * dpi;
    let ring = |pm: &mut Pixmap, from: f32, to: f32, paint: &Paint| {
        let mut pb = PathBuilder::new();
        let n = ((to - from) / 0.12).ceil().max(2.0) as usize;
        for i in 0..=n {
            let t = from + (to - from) * i as f32 / n as f32;
            let (x, y) = (cx + r * t.sin(), cy - r * t.cos());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(p) = pb.finish() {
            let st = Stroke { width: sw, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
            pm.stroke_path(&p, paint, &st, Transform::identity(), None);
        }
    };
    let tau = std::f32::consts::TAU;
    ring(pm, 0.0, tau, &white(0x55));
    if let Some(p) = pct.filter(|p| *p > 0.0) {
        let (r_, g, b) = crate::fly_ai::level(p);
        let mut paint = Paint::default();
        paint.set_color_rgba8(b, g, r_, 255); // surfaces are BGRA
        paint.anti_alias = true;
        ring(pm, 0.0, tau * (p.min(100.0) / 100.0) as f32, &paint);
    }
    if live {
        if let Some(c) = PathBuilder::from_circle(cx, cy, 2.2 * dpi) {
            pm.fill_path(&c, &white(0xF0), FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// macOS battery: outline, fill by charge, terminal nub, bolt while plugged in.
pub fn draw_battery(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, pct: u8, plugged: bool, charging: bool) {
    draw_battery_ex(pm, x, y, w, h, pct, plugged, charging, false);
}

/// Battery icon with explicit outline polarity so light-wallpaper menu bars keep the green fill and white bolt intact.
pub fn draw_battery_ex(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, pct: u8, plugged: bool, charging: bool, dark_chrome: bool) {
    let nub_w = (w * 0.07).max(1.5);
    let body_w = w - nub_w - w * 0.03;
    let stroke = (h * 0.085).max(1.0);
    let r = h * 0.3;
    let chrome = |a: u8| {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        if dark_chrome {
            p.set_color_rgba8(0, 0, 0, a);
        } else {
            p.set_color_rgba8(255, 255, 255, a);
        }
        p
    };
    if let Some(p) = gfx::rrect(x + stroke / 2.0, y + stroke / 2.0, body_w - stroke, h - stroke, r) {
        pm.stroke_path(&p, &chrome(if dark_chrome { 0x9C } else { 0x8C }), &Stroke { width: stroke, ..Default::default() }, Transform::identity(), None);
    }
    let nub_h = h * 0.36;
    if let Some(p) = gfx::rrect(x + w - nub_w, y + (h - nub_h) / 2.0, nub_w, nub_h, nub_w / 2.0) {
        pm.fill_path(&p, &chrome(if dark_chrome { 0x9C } else { 0x8C }), FillRule::Winding, Transform::identity(), None);
    }
    let inset = stroke + (h * 0.09).max(1.0);
    let (iw, ih) = (body_w - 2.0 * inset, h - 2.0 * inset);
    let fill_w = (iw * pct as f32 / 100.0).max(if pct > 0 { ih * 0.5 } else { 0.0 });
    let (cr, cg, cb) = if charging || (plugged && pct >= 95) {
        (0x34, 0xC7, 0x59)
    } else if pct <= 10 && !plugged {
        (0xFF, 0x45, 0x3A)
    } else if pct <= 20 && !plugged {
        (0xFF, 0x9F, 0x0A)
    } else if dark_chrome {
        (0x22, 0x22, 0x26)
    } else {
        (255, 255, 255)
    };
    let ir = (r - inset + stroke / 2.0).max(0.5);
    if fill_w > 0.0 {
        if let Some(p) = gfx::rrect(x + inset, y + inset, fill_w, ih, ir) {
            let mut paint = Paint::default();
            paint.set_color_rgba8(cb, cg, cr, 255);
            paint.anti_alias = true;
            pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    if plugged {
        let (bh, bw) = (h * 0.86, h * 0.86 * 0.56);
        let (cx, cy) = (x + stroke / 2.0 + (body_w - stroke) / 2.0, y + h / 2.0);
        let mut pb = PathBuilder::new();
        pb.move_to(cx + bw * 0.12, cy - bh / 2.0);
        pb.line_to(cx - bw * 0.50, cy + bh * 0.08);
        pb.line_to(cx - bw * 0.02, cy + bh * 0.08);
        pb.line_to(cx - bw * 0.12, cy + bh / 2.0);
        pb.line_to(cx + bw * 0.50, cy - bh * 0.08);
        pb.line_to(cx + bw * 0.02, cy - bh * 0.08);
        pb.close();
        if let Some(p) = pb.finish() {
            let mut rim = Paint::default();
            rim.set_color_rgba8(0, 0, 0, 0xB8);
            rim.anti_alias = true;
            let s = Stroke { width: (h * 0.14).max(1.2), line_join: tiny_skia::LineJoin::Round, ..Default::default() };
            pm.stroke_path(&p, &rim, &s, Transform::identity(), None);
            pm.fill_path(&p, &white(255), FillRule::Winding, Transform::identity(), None);
        }
    }
}

#[cfg(test)]
mod net_icon_tests {
    use super::*;

    /// The network icon states side by side on a dark strip, to target/net_icons.png
    /// (cargo test net_icons_snapshot -- --ignored).
    #[test]
    #[ignore]
    fn net_icons_snapshot() {
        let s = 4.0f32; // big, to judge the shapes
        let (w, h) = ((5.0 * 30.0 * s) as u32, (24.0 * s) as u32);
        let mut pm = Pixmap::new(w, h).unwrap();
        pm.fill(Color::from_rgba8(40, 44, 52, 255));
        let (y, ih) = (6.0 * s, 12.5 * s);
        draw_wifi(&mut pm, 6.0 * s, y, 17.0 * s, ih, 3, false);
        draw_wifi(&mut pm, 36.0 * s, y, 17.0 * s, ih, 0, true);
        draw_bang(&mut pm, (36.0 + 17.0 + NET_BANG as f32 * 0.55) * s, y, ih);
        draw_wifi_slashed(&mut pm, 66.0 * s, y, 17.0 * s, ih);
        draw_wifi(&mut pm, 96.0 * s, y, 17.0 * s, ih, 1, false);
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let path = format!(r"{}/target/net_icons.png", env!("CARGO_MANIFEST_DIR"));
        assert!(crate::gfx::save_png(&path, w, h, pm.data()));
    }

    /// Renders the Liquid Glass Dynamic Notch (resting bars, hovered Play/Pause, wave, pulse, and HUD)
    /// to target/liquid_notch.png for visual inspection.
    #[test]
    #[ignore]
    fn liquid_notch_snapshot() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let dpi = 2.0f32;
        let w = (540.0 * dpi) as u32;
        let h = (180.0 * dpi) as u32;
        let mut pm = Pixmap::new(w, h).unwrap();
        // Simulated colorful wallpaper gradient so Liquid Glass translucency & specular shine are clearly visible
        let bg_g = LinearGradient::new(
            Point::from_xy(0.0, 0.0), Point::from_xy(w as f32, h as f32),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(0xAA, 0x56, 0x28, 255)),
                GradientStop::new(0.5, Color::from_rgba8(0x78, 0x3C, 0x62, 255)),
                GradientStop::new(1.0, Color::from_rgba8(0x42, 0x86, 0xB8, 255)),
            ],
            SpreadMode::Pad, Transform::identity(),
        ).unwrap();
        pm.fill_rect(Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(), &Paint { shader: bg_g, ..Default::default() }, Transform::identity(), None);

        let mut bar = MenuBar::new(HWND::default(), false, false, false);
        bar.dpi = dpi as f64;
        bar.pointer_x = 120.0;
        bar.np_phase = 1.1;
        bar.np_art_pop = 1.0;
        bar.snow_on = true;

        // 1. Resting Liquid Glass notch (accent #0A84FF -> #BF5AF2)
        let mut row = Pixmap::new(w, (30.0 * dpi) as u32).unwrap();
        bar.draw_liquid_notch(&mut row, 24.0 * dpi, 2.0 * dpi, 220.0 * dpi, 26.0 * dpi, (0x0A, 0x84, 0xFF), (0xBF, 0x5A, 0xF2), 0.0, true, dpi, None);
        bar.draw_liquid_notch(&mut row, 270.0 * dpi, 2.0 * dpi, 242.0 * dpi, 26.0 * dpi, (0xFF, 0x37, 0x5F), (0xFF, 0x9F, 0x0A), 1.0, true, dpi, None);
        pm.draw_pixmap(0, (12.0 * dpi) as i32, row.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

        // 2. Full MenuBar Dynamic Island mockups: bars, wave, pulse, hovered Play/Pause
        let make_media = |title: &str, accent: (u8, u8, u8), accent2: (u8, u8, u8), has_art_color: bool| crate::widget_data::Media {
            title: title.into(),
            artist: "Demo Artist".into(),
            app_id: "Spotify.exe".into(),
            playing: true,
            art: None,
            accent,
            accent2,
            has_art_color,
            progress: Some(0.62),
            pos_secs: Some((92, 148)),
            can_seek: true,
        };
        for (idx, (style, hm, title, acc, acc2, has_col)) in [
            ("bars", 0.0f32, "Blinding Lights", (0xFF, 0x45, 0x3A), (0xFF, 0x9F, 0x0A), true),
            ("bars", 1.0f32, "Midnight City", (0x0A, 0x84, 0xFF), (0xBF, 0x5A, 0xF2), true),
            ("wave", 0.0f32, "No Art Track", (0xD6, 0xDA, 0xE4), (0x7E, 0x86, 0x98), false),
            ("pulse", 0.0f32, "Starboy", (0x30, 0xD1, 0x58), (0x0A, 0x84, 0xFF), true),
        ].iter().enumerate() {
            let mut row = Pixmap::new(w, (30.0 * dpi) as u32).unwrap();
            bar.audio_viz_style = (*style).to_string();
            bar.np_hover_mix = *hm;
            bar.np_c1 = (acc.0 as f32, acc.1 as f32, acc.2 as f32);
            bar.np_c2 = (acc2.0 as f32, acc2.1 as f32, acc2.2 as f32);
            bar.np_media = Some(make_media(title, *acc, *acc2, *has_col));
            bar.slots = vec![Slot { item: Item::NowPlaying, x: 140.0, w: 220.0 }];
            bar.hover = if *hm > 0.5 { Some(0) } else { None };
            bar.pointer_x = 290.0;
            bar.draw_island(&mut row, 0, dpi);
            let y = ((50.0 + idx as f32 * 32.0) * dpi) as i32;
            pm.draw_pixmap(0, y, row.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        let path = format!(r"{}/target/liquid_notch.png", env!("CARGO_MANIFEST_DIR"));
        assert!(crate::gfx::save_png(&path, w, h, pm.data()));
    }

    #[test]
    fn battery_icon_keeps_green_fill_and_white_bolt_on_light_wallpaper() {
        let mut pm = Pixmap::new(64, 32).unwrap();
        draw_battery_ex(&mut pm, 6.0, 4.0, 52.0, 24.0, 100, true, false, true);
        let mut saw_green = false;
        let mut saw_white_bolt = false;
        for px in pm.pixels() {
            // Remember surface bytes are BGRA (tiny_skia red() == B, green() == G, blue() == R).
            let (b, g, r, a) = (px.red(), px.green(), px.blue(), px.alpha());
            if a > 200 && g > 170 && r < 90 && b < 120 {
                saw_green = true;
            }
            if a > 240 && r > 240 && g > 240 && b > 240 {
                saw_white_bolt = true;
            }
        }
        assert!(saw_green, "plugged-in 100% battery must stay green even on bright wallpaper");
        assert!(saw_white_bolt, "charging bolt must stay crisp white even on bright wallpaper");
    }
}
