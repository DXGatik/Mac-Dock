//! MacDock V0.7 Settings: 19-pane macOS-inspired Settings window with live cross-pane search.
//!
//! Strictly local and desktop-focused: zero AI assistants, zero Antigravity integration, zero plugins.

use crate::config::{self, Config};
use crate::flyout::{white, Cmd, Content, Ui, ACCENT};
use crate::i18n::{t, LANGUAGES};
use crate::{push, Ev};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, SetMenuInfo, TrackPopupMenu, MENUINFO, MF_CHECKED, MF_STRING,
    MIM_MAXHEIGHT, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    IconSize,
    Magnify,
    AutoHide,
    Recents,
    WindowFan,
    Downloads,
    Batteries,
    Tiles,
    Badges,
    HideTaskbar,
    MenuBar,
    Widgets,
    Switcher,
    ThisScreen,
    PerWindow,
    WinSpotlight,
    SpotlightHotkey,
    BatteryPct,
    SecondaryDocks,
    AiUsage,
    ClaudeOAuth,
    TrayIcons,
    Genie,
    GenieMs,
    MagnifySpeed,
    HideDelay,
    HideSpeed,
    ReduceMotion,
    LiveGlass,
    DockBlur,
    LaunchBounce,
    BounceUntilOpened,
    DockTint,
    DockTintColor,
    DockTintStrength,
    DockGap,
    DockPosition,
    Language,
    InterfaceFont,
    LaunchpadStyle,
    Seasonal,
    Snow,
    MenuBarSolid,
    FullscreenReveal,
    WindowPreview,
    WindowDots,
    ClickCycles,
    MenuBarFullscreen,
    MenuBarNowPlaying,
    MenuBarNotifBell,
    MenuBarAutoHide,
    MenuBarShowSearch,
    MenuBarShowApps,
    MenuBarPrivacyDots,
    DockRadius,
    DockOpacity,
    DockIconGap,
    DockDnd,
    DockIntelliHide,
    AltBacktick,
    FsHideDock,
    FsKeepAvailable,
    FsAutoRestore,
    FsSeparateGames,
    PerfMode,
    DisableBlur,
    DisableTransparency,
    AnimIntensity,
    ClipEnabled,
    ClipRetention,
    HotTL,
    HotTR,
    HotBL,
    HotBR,
    HotDelayMs,
    AutoGamingProfile,
    HkNotes,
    HkClipboard,
    HkCc,
    // --- V0.7 keys ---
    HkMedia,
    GlassPreset,
    GlassReflection,
    GlassBorder,
    GlassShadow,
    AudioReactiveIsland,
    AudioReactiveDock,
    AudioReactiveWidgets,
    AudioVizStyle,
    AudioReactiveIntensity,
    IndepWidgets,
    DynWallEnabled,
    DynWallMins,
    DynWallMode,
    TrackerEnabled,
    MbShowCpu,
    MbShowRam,
    MbShowStorage,
    MbShowWorldClock,
    MbSpacing,
}

pub enum Change {
    Set(Key, f64, bool),
    ResetAnimations,
    ResetAll,
    Restart,
    OpenConfig,
    Open,
    EditWidgets(usize),
    ToggleDnd,
    ExportConfig,
    ImportConfig,
    RestoreTaskbar,
    ApplyProfile(String),
    SaveProfile(String),
    OpenNotes,
    OpenCalc,
    ToggleDropZone,
    OpenClipboardInSpotlight,
    CheckUpdates,
    PickWallFolder,
    WallNext,
    WallRestore,
    SaveWorkspace(String),
    RestoreWorkspace(String),
    SaveMonProfile(String),
    ApplyMonProfile(String),
    RescueWidgets,
    ExportWidgets,
    ImportWidgets,
    SnapWin(u8),
    MoveWinNextMon,
    ToggleWinTop,
    MinimizeAllWins,
    PickColourClip,
}

const STYLES: [&str; 2] = ["apps", "classic"];
const STYLE_NAMES: [&str; 2] = ["Apps window", "Full screen"];
const SEASONS: [&str; 3] = ["auto", "on", "off"];
const SEASON_NAMES: [&str; 3] = ["December", "On", "Off"];
const PREVIEWS: [&str; 2] = ["fan", "picker"];
const PREVIEW_NAMES: [&str; 2] = ["Fan", "Previews"];
const POS_NAMES: [&str; 3] = ["Left", "Bottom", "Right"];
const PERF_NAMES: [&str; 3] = ["Low power", "Balanced", "High quality"];
const HOT_NAMES: [&str; 6] = ["Off", "Desktop", "CC", "Widgets", "Switcher", "Notes"];
const GLASS_NAMES: [&str; 4] = ["Liquid", "Frosted", "Clear", "Solid"];
const VIZ_NAMES: [&str; 3] = ["Bars", "Wave", "Pulse"];
const WALL_NAMES: [&str; 2] = ["Slideshow", "Time of day"];

const CHOICES: [Key; 13] = [
    Key::LaunchpadStyle,
    Key::Seasonal,
    Key::DockTint,
    Key::DockTintColor,
    Key::WindowPreview,
    Key::PerfMode,
    Key::HotTL,
    Key::HotTR,
    Key::HotBL,
    Key::HotBR,
    Key::GlassPreset,
    Key::AudioVizStyle,
    Key::DynWallMode,
];
const TINT_NAMES: [&str; 5] = ["None", "Auto", "Dark", "Light", "Colour"];
const TINT_COLOR_NAMES: [&str; 6] = ["Blue", "Purple", "Pink", "Orange", "Green", "Custom…"];
const TINT_CUSTOM: usize = 5;
const CUSTOM_RGB: f64 = 1000.0;

pub fn apply(c: &mut Config, k: Key, v: f64) -> bool {
    let on = v >= 0.5;
    let before1 = (c.icon_size, c.magnify, c.genie_ms, c.magnify_speed, c.hide_delay_ms, c.hide_speed);
    let before2 = (c.dock_gap, c.dock_radius, c.dock_opacity, c.dock_icon_gap, c.anim_intensity, c.clip_retention, c.hot_delay_ms);
    let before3 = (c.glass_reflection, c.glass_border, c.glass_shadow, c.audio_reactive_intensity, c.dyn_wall_mins, c.mb_spacing);
    let flag = match k {
        Key::IconSize => { c.icon_size = v.round().clamp(config::ICON_SIZE.0, config::ICON_SIZE.1); None }
        Key::Magnify => { c.magnify = ((v * 20.0).round() / 20.0).clamp(config::MAGNIFY.0, config::MAGNIFY.1); None }
        Key::GenieMs => { c.genie_ms = ((v / 10.0).round() * 10.0).clamp(config::GENIE_MS.0, config::GENIE_MS.1); None }
        Key::MagnifySpeed => { c.magnify_speed = ((v * 20.0).round() / 20.0).clamp(config::SPEED.0, config::SPEED.1); None }
        Key::HideDelay => { c.hide_delay_ms = ((v / 10.0).round() * 10.0).clamp(config::HIDE_DELAY_MS.0, config::HIDE_DELAY_MS.1); None }
        Key::HideSpeed => { c.hide_speed = ((v * 20.0).round() / 20.0).clamp(config::SPEED.0, config::SPEED.1); None }
        Key::AnimIntensity => { c.anim_intensity = ((v * 20.0).round() / 20.0).clamp(config::ANIM_INTENSITY.0, config::ANIM_INTENSITY.1); None }
        Key::ClipRetention => { c.clip_retention = (v.round() as i64).clamp(5, 50) as u32; None }
        Key::HotDelayMs => { c.hot_delay_ms = (((v / 50.0).round() * 50.0) as i64).clamp(100, 1500) as u32; None }
        Key::GlassReflection => { c.glass_reflection = ((v * 20.0).round() / 20.0).clamp(0.0, 1.0); None }
        Key::GlassBorder => { c.glass_border = ((v * 20.0).round() / 20.0).clamp(0.0, 1.0); None }
        Key::GlassShadow => { c.glass_shadow = ((v * 20.0).round() / 20.0).clamp(0.0, 1.0); None }
        Key::AudioReactiveIntensity => { c.audio_reactive_intensity = ((v * 20.0).round() / 20.0).clamp(0.25, 1.0); None }
        Key::DynWallMins => { c.dyn_wall_mins = (v.round() as i64).clamp(5, 180) as u32; None }
        Key::MbSpacing => { c.mb_spacing = v.round().clamp(4.0, 20.0); None }
        Key::InterfaceFont => {
            let fonts = crate::gfx::interface_fonts();
            let face = &fonts[(v.round() as usize).min(fonts.len() - 1)];
            let changed = &c.interface_font != face;
            c.interface_font.clone_from(face);
            return changed;
        }
        Key::Language => {
            let l = LANGUAGES[(v.round() as usize).min(LANGUAGES.len() - 1)].0;
            let changed = c.language != l;
            c.language = l.into();
            return changed;
        }
        Key::LaunchpadStyle => {
            let l = STYLES[(v.round() as usize).min(STYLES.len() - 1)];
            let changed = c.launchpad_style != l;
            c.launchpad_style = l.into();
            return changed;
        }
        Key::Seasonal => {
            let s = SEASONS[(v.round() as usize).min(SEASONS.len() - 1)];
            let changed = c.seasonal != s;
            c.seasonal = s.into();
            return changed;
        }
        Key::WindowPreview => {
            let p = PREVIEWS[(v.round() as usize).min(PREVIEWS.len() - 1)];
            let changed = c.window_preview != p;
            c.window_preview = p.into();
            return changed;
        }
        Key::PerfMode => {
            let m = config::PERF_MODES[(v.round() as usize).min(config::PERF_MODES.len() - 1)];
            let changed = c.perf_mode != m;
            c.perf_mode = m.into();
            return changed;
        }
        Key::GlassPreset => {
            let g = config::GLASS_PRESETS[(v.round() as usize).min(config::GLASS_PRESETS.len() - 1)];
            let changed = c.glass_preset != g;
            c.glass_preset = g.into();
            return changed;
        }
        Key::AudioVizStyle => {
            let s = config::VIZ_STYLES[(v.round() as usize).min(config::VIZ_STYLES.len() - 1)];
            let changed = c.audio_viz_style != s;
            c.audio_viz_style = s.into();
            return changed;
        }
        Key::DynWallMode => {
            let s = config::WALL_MODES[(v.round() as usize).min(config::WALL_MODES.len() - 1)];
            let changed = c.dyn_wall_mode != s;
            c.dyn_wall_mode = s.into();
            return changed;
        }
        Key::HotTL | Key::HotTR | Key::HotBL | Key::HotBR => {
            let a = config::HOT_ACTIONS[(v.round() as usize).min(config::HOT_ACTIONS.len() - 1)];
            let dst = match k {
                Key::HotTL => &mut c.hot_tl,
                Key::HotTR => &mut c.hot_tr,
                Key::HotBL => &mut c.hot_bl,
                _ => &mut c.hot_br,
            };
            let changed = *dst != a;
            *dst = a.into();
            return changed;
        }
        Key::DockPosition => {
            let p = config::POSITIONS[(v.round() as usize).min(config::POSITIONS.len() - 1)];
            let changed = c.dock_position != p;
            c.dock_position = p.into();
            return changed;
        }
        Key::FullscreenReveal => Some(&mut c.fullscreen_reveal),
        Key::FsHideDock => Some(&mut c.fs_hide_dock),
        Key::FsKeepAvailable => Some(&mut c.fs_keep_available),
        Key::FsAutoRestore => Some(&mut c.fs_auto_restore),
        Key::FsSeparateGames => Some(&mut c.fs_separate_games),
        Key::DisableBlur => Some(&mut c.disable_blur),
        Key::DisableTransparency => Some(&mut c.disable_transparency),
        Key::ClipEnabled => Some(&mut c.clip_enabled),
        Key::AutoGamingProfile => Some(&mut c.auto_gaming_profile),
        Key::HkNotes => Some(&mut c.hk_notes),
        Key::HkClipboard => Some(&mut c.hk_clipboard),
        Key::HkCc => Some(&mut c.hk_cc),
        Key::HkMedia => Some(&mut c.hk_media),
        Key::AudioReactiveIsland => Some(&mut c.audio_reactive_island),
        Key::AudioReactiveDock => Some(&mut c.audio_reactive_dock),
        Key::AudioReactiveWidgets => Some(&mut c.audio_reactive_widgets),
        Key::IndepWidgets => Some(&mut c.indep_widgets),
        Key::DynWallEnabled => Some(&mut c.dyn_wall_enabled),
        Key::TrackerEnabled => Some(&mut c.tracker_enabled),
        Key::MbShowCpu => Some(&mut c.mb_show_cpu),
        Key::MbShowRam => Some(&mut c.mb_show_ram),
        Key::MbShowStorage => Some(&mut c.mb_show_storage),
        Key::MbShowWorldClock => Some(&mut c.mb_show_world_clock),
        Key::WindowDots => Some(&mut c.window_dots),
        Key::ClickCycles => Some(&mut c.click_cycles),
        Key::MenuBarFullscreen => Some(&mut c.menu_bar_fullscreen),
        Key::MenuBarNowPlaying => Some(&mut c.menu_bar_now_playing),
        Key::MenuBarNotifBell => Some(&mut c.menu_bar_notif_bell),
        Key::MenuBarAutoHide => Some(&mut c.menu_bar_auto_hide),
        Key::MenuBarShowSearch => Some(&mut c.menu_bar_show_search),
        Key::MenuBarShowApps => Some(&mut c.menu_bar_show_apps),
        Key::MenuBarPrivacyDots => Some(&mut c.menu_bar_privacy_dots),
        Key::DockDnd => Some(&mut c.dock_dnd),
        Key::DockIntelliHide => Some(&mut c.dock_intelli_hide),
        Key::DockTint => {
            let s = config::TINTS[(v.round() as usize).min(config::TINTS.len() - 1)];
            let changed = c.dock_tint != s;
            c.dock_tint = s.into();
            return changed;
        }
        Key::DockTintColor => {
            let s = if v >= CUSTOM_RGB {
                format!("#{:06X}", (v - CUSTOM_RGB).round() as u32 & 0xFF_FFFF)
            } else if (v.round() as usize) < config::TINT_COLORS.len() {
                config::TINT_COLORS[v.round() as usize].0.to_string()
            } else {
                return false;
            };
            let changed = c.dock_tint_color != s || c.dock_tint != "color";
            c.dock_tint_color = s;
            c.dock_tint = "color".into();
            return changed;
        }
        Key::DockGap => { c.dock_gap = v.round().clamp(config::DOCK_GAP.0, config::DOCK_GAP.1); None }
        Key::DockRadius => { c.dock_radius = v.round().clamp(config::DOCK_RADIUS.0, config::DOCK_RADIUS.1); None }
        Key::DockOpacity => { c.dock_opacity = ((v * 20.0).round() / 20.0).clamp(config::DOCK_OPACITY.0, config::DOCK_OPACITY.1); None }
        Key::DockIconGap => { c.dock_icon_gap = v.round().clamp(config::DOCK_ICON_GAP.0, config::DOCK_ICON_GAP.1); None }
        Key::DockTintStrength => {
            let s = ((v * 20.0).round() / 20.0).clamp(0.0, 1.0);
            let changed = c.dock_tint_strength != s;
            c.dock_tint_strength = s;
            return changed;
        }
        Key::Snow => Some(&mut c.snow),
        Key::AutoHide => Some(&mut c.auto_hide),
        Key::Recents => Some(&mut c.show_recents),
        Key::WindowFan => Some(&mut c.window_fan),
        Key::Downloads => Some(&mut c.downloads_stack),
        Key::Batteries => Some(&mut c.dock_batteries),
        Key::Tiles => Some(&mut c.icon_tiles),
        Key::Badges => Some(&mut c.badges),
        Key::HideTaskbar => Some(&mut c.hide_taskbar),
        Key::MenuBar => Some(&mut c.menu_bar),
        Key::Widgets => Some(&mut c.desktop_widgets),
        Key::Switcher => Some(&mut c.app_switcher),
        Key::ThisScreen => Some(&mut c.switcher_this_screen),
        Key::PerWindow => Some(&mut c.switcher_per_window),
        Key::AltBacktick => Some(&mut c.alt_backtick),
        Key::WinSpotlight => Some(&mut c.win_spotlight),
        Key::SpotlightHotkey => Some(&mut c.spotlight_hotkey),
        Key::BatteryPct => Some(&mut c.battery_percent),
        Key::SecondaryDocks => Some(&mut c.secondary_docks),
        Key::AiUsage => Some(&mut c.ai_usage),
        Key::ClaudeOAuth => Some(&mut c.claude_usage_oauth),
        Key::TrayIcons => Some(&mut c.tray_icons),
        Key::MenuBarSolid => Some(&mut c.menu_bar_solid),
        Key::Genie => Some(&mut c.genie),
        Key::ReduceMotion => Some(&mut c.reduce_motion),
        Key::LiveGlass => Some(&mut c.live_glass),
        Key::DockBlur => Some(&mut c.dock_blur_over_windows),
        Key::LaunchBounce => Some(&mut c.launch_bounce),
        Key::BounceUntilOpened => Some(&mut c.attention_repeat),
    };
    match flag {
        Some(f) => {
            let changed = *f != on;
            *f = on;
            changed
        }
        None => {
            before1 != (c.icon_size, c.magnify, c.genie_ms, c.magnify_speed, c.hide_delay_ms, c.hide_speed)
                || before2 != (c.dock_gap, c.dock_radius, c.dock_opacity, c.dock_icon_gap, c.anim_intensity, c.clip_retention, c.hot_delay_ms)
                || before3 != (c.glass_reflection, c.glass_border, c.glass_shadow, c.audio_reactive_intensity, c.dyn_wall_mins, c.mb_spacing)
        }
    }
}

pub fn reset_animations(c: &mut Config) {
    let d = Config::default();
    c.genie_ms = d.genie_ms;
    c.magnify_speed = d.magnify_speed;
    c.hide_delay_ms = d.hide_delay_ms;
    c.hide_speed = d.hide_speed;
    c.reduce_motion = d.reduce_motion;
    c.launch_bounce = d.launch_bounce;
    c.attention_repeat = d.attention_repeat;
    c.anim_intensity = d.anim_intensity;
    c.perf_mode = d.perf_mode;
    c.disable_blur = d.disable_blur;
    c.disable_transparency = d.disable_transparency;
}

pub fn defaults_differing(c: &Config) -> Vec<(Key, f64)> {
    let d = Config::default();
    ALL.iter().filter_map(|&k| {
        let v = value_of(&d, k);
        (value_of(c, k) != v).then_some((k, v))
    }).collect()
}

fn needs_restart(k: Key) -> bool {
    matches!(k, Key::MenuBar | Key::Widgets | Key::Switcher | Key::ClaudeOAuth)
}

fn restart_state(c: &Config) -> [bool; 4] {
    [c.menu_bar, c.desktop_widgets, c.app_switcher, c.claude_usage_oauth]
}

#[derive(Clone, Copy)]
enum Row {
    Dropdown(Key),
    Menu(Key, &'static str, &'static [&'static str]),
    Switch(Key, &'static str),
    Slider(Key, &'static str, f64, f64),
    Choice(Key, &'static str, &'static [&'static str]),
    Note(&'static str),
    Swatches(Key, &'static str),
}

// Keep button IDs >= 120 so ALL (99 keys -> ids 1..=99) never collides with controls!
const ID_RESTART: u32 = 120;
const ID_CONFIG: u32 = 121;
const ID_RESET: u32 = 122;
const ID_RESET_ALL: u32 = 123;
const ID_WIDGETS: u32 = 124;
const ID_CLOSE: u32 = 130;
const ID_MIN: u32 = 131;
const ID_ZOOM: u32 = 132;
const ID_LANGUAGE: u32 = 133;
const ID_FONT: u32 = 134;
const ID_DOCK_POS: u32 = 135;

const ID_PANE: u32 = 140; // 140..160
const ID_EXPORT: u32 = 165;
const ID_IMPORT: u32 = 166;
const ID_RESTORE_TB: u32 = 167;
const ID_CHECK_UPD: u32 = 168;
const ID_NOTES_OPEN: u32 = 169;
const ID_CLIP_SPOT: u32 = 170;
const ID_CLIP_CLEAR: u32 = 171;
const ID_CLIP_CLEAR_ALL: u32 = 172;
const ID_SEARCH_CLEAR: u32 = 173;
const ID_AUDIO_REFRESH: u32 = 174;
const ID_WALL_FOLDER: u32 = 175;
const ID_WALL_NEXT: u32 = 176;
const ID_WALL_PAUSE: u32 = 177;
const ID_WALL_RESTORE: u32 = 178;
const ID_TRK_PAUSE: u32 = 179;
const ID_TRK_CLEAR: u32 = 180;
const ID_WG_EXPORT: u32 = 181;
const ID_WG_IMPORT: u32 = 182;
const ID_WG_RESET: u32 = 183;
const ID_RESCUE_WG: u32 = 184;
const ID_MON_SAVE: u32 = 185;
const ID_MON_APPLY: u32 = 186;
const ID_UTIL_DROP: u32 = 187;
const ID_UTIL_CALC: u32 = 188;
const ID_UTIL_PICK: u32 = 189;
const ID_UTIL_SHOT: u32 = 190;
const ID_UTIL_REC: u32 = 191;
const ID_UTIL_BIN: u32 = 192;
const ID_WIN_NEXTMON: u32 = 193;
const ID_WIN_TOP: u32 = 194;
const ID_WIN_MINALL: u32 = 195;

const ID_PROFILE_APPLY: u32 = 200; // 200..204
const ID_PROFILE_SAVE: u32 = 205; // 205..209
const ID_WS_RESTORE: u32 = 210; // 210..214
const ID_WS_SAVE: u32 = 215; // 215..219
const ID_SNAP: u32 = 220; // 220..226

const ID_CHOICE: u32 = 250; // 250..380 (13 * 10 = 130)
const ID_CLIP_PIN: u32 = 400; // 400..450
const ID_CLIP_COPY: u32 = 450; // 450..500
const ID_CLIP_DEL: u32 = 500; // 500..550
const ID_AUDIO_VOL: u32 = 550; // 550..570
const ID_AUDIO_MUTE: u32 = 570; // 570..590
const ID_WG_ADD: u32 = 600; // 600..625
const ID_WG_VIS: u32 = 640; // 640..660
const ID_WG_LOCK: u32 = 660; // 660..680
const ID_WG_DUP: u32 = 680; // 680..700
const ID_WG_DEL: u32 = 700; // 700..720

const W: f32 = 776.0;
const COL_GAP: f32 = 22.0;
const SWITCH_H: f32 = 33.0;
const SLIDER_H: f32 = 52.0;
const CHOICE_H: f32 = 40.0;
const GROUP_R: f32 = 10.0;
const INSET: f32 = 12.0;
const TITLE_H: f32 = 24.0;
const SIDE_W: f32 = 190.0;
const PANE_H: f32 = 680.0;

/// 19 focused V0.7 panes (Antigravity Usage strictly excluded).
const PANES: [(&str, char, (u8, u8, u8)); 19] = [
    ("General", '\u{E713}', (142, 142, 147)),
    ("Liquid Glass", '\u{E790}', (191, 90, 242)),
    ("Dock Pro", '\u{E75B}', (10, 132, 255)),
    ("Menu Bar Pro", '\u{E700}', (90, 96, 110)),
    ("Control Center", '\u{E9E9}', (94, 92, 230)),
    ("Widget Manager", '\u{E7F4}', (48, 176, 199)),
    ("Fullscreen & Overlay", '\u{E740}', (255, 69, 58)),
    ("Performance", '\u{E945}', (255, 159, 10)),
    ("Dynamic Island", '\u{E8D6}', (255, 55, 95)),
    ("Clipboard", '\u{E77F}', (10, 132, 255)),
    ("Hot Corners", '\u{E7C1}', (100, 210, 255)),
    ("Audio Mixer", '\u{E767}', (255, 55, 95)),
    ("Workspaces", '\u{E77B}', (48, 209, 88)),
    ("Dynamic Wallpaper", '\u{EB9F}', (255, 159, 10)),
    ("App Tracker", '\u{E9D2}', (10, 132, 255)),
    ("Monitors & Windows", '\u{E7F8}', (94, 92, 230)),
    ("Utilities", '\u{E90F}', (48, 209, 88)),
    ("Keyboard Shortcuts", '\u{E765}', (255, 149, 0)),
    ("About MacDock", '\u{E946}', (110, 120, 135)),
];

pub const PANE_CLIPBOARD: usize = 9;

fn pane_groups(p: usize, c: &Config) -> Vec<(&'static str, Vec<Row>)> {
    let mut v: Vec<(&'static str, Vec<Row>)> = Vec::new();
    match p {
        0 => {
            v.push(("", vec![Row::Dropdown(Key::Language)]));
            v.push(("Windows Integration", vec![
                Row::Switch(Key::HideTaskbar, "Hide the Windows taskbar"),
                Row::Switch(Key::SecondaryDocks, "Bottom dock on every monitor"),
                Row::Note("MacDock never permanently replaces the Windows taskbar. Run MacDock_V0.7.exe --restore at any time to recover."),
            ]));
        }
        1 => {
            let mut glass = vec![
                Row::Choice(Key::GlassPreset, "Preset", &GLASS_NAMES),
                Row::Switch(Key::LiveGlass, "Show windows through the glass"),
                Row::Switch(Key::DockBlur, "Blur windows behind the glass"),
                Row::Slider(Key::DockOpacity, "Glass opacity", config::DOCK_OPACITY.0, config::DOCK_OPACITY.1),
                Row::Slider(Key::GlassReflection, "Reflection intensity", 0.0, 1.0),
                Row::Slider(Key::GlassBorder, "Border brightness", 0.0, 1.0),
                Row::Slider(Key::GlassShadow, "Shadow depth", 0.0, 1.0),
                Row::Slider(Key::DockRadius, "Corner radius", config::DOCK_RADIUS.0, config::DOCK_RADIUS.1),
                Row::Choice(Key::DockTint, "Glass tint", &TINT_NAMES),
            ];
            if c.dock_tint == "color" { glass.push(Row::Swatches(Key::DockTintColor, "Tint colour")); }
            if c.dock_tint != "none" { glass.push(Row::Slider(Key::DockTintStrength, "Tint strength", 0.0, 1.0)); }
            v.push(("Liquid Glass 2.0", glass));
            v.push(("", vec![Row::Dropdown(Key::InterfaceFont), Row::Choice(Key::LaunchpadStyle, "All apps", &STYLE_NAMES), Row::Choice(Key::Seasonal, "Christmas theme", &SEASON_NAMES)]));
        }
        2 => {
            v.push(("", vec![
                Row::Slider(Key::IconSize, "Size", 32.0, 96.0),
                Row::Slider(Key::Magnify, "Magnification", 1.0, 3.0),
                Row::Slider(Key::DockGap, "Edge gap", config::DOCK_GAP.0, config::DOCK_GAP.1),
                Row::Slider(Key::DockIconGap, "Icon spacing", config::DOCK_ICON_GAP.0, config::DOCK_ICON_GAP.1),
                Row::Menu(Key::DockPosition, "Dock position screen", &POS_NAMES),
            ]));
            let mut dock = vec![
                Row::Switch(Key::Tiles, "Icons on rounded tiles"),
                Row::Switch(Key::AutoHide, "Automatically hide the dock"),
                Row::Switch(Key::DockIntelliHide, "Smart auto-hide (IntelliHide)"),
                Row::Switch(Key::Recents, "Show recent apps"),
                Row::Switch(Key::WindowFan, "Show windows on hover"),
            ];
            if c.window_fan { dock.push(Row::Choice(Key::WindowPreview, "Preview style", &PREVIEW_NAMES)); }
            dock.extend([
                Row::Switch(Key::WindowDots, "A dot for each window"),
                Row::Switch(Key::ClickCycles, "Click cycles app windows"),
                Row::Switch(Key::Downloads, "Downloads stack"),
                Row::Switch(Key::Batteries, "Wireless device batteries"),
                Row::Switch(Key::Badges, "Notification badges"),
                Row::Switch(Key::DockDnd, "Do Not Disturb (hide badges)"),
            ]);
            v.push(("", dock));
        }
        3 => {
            let mut bar = vec![Row::Switch(Key::MenuBar, "Menu bar")];
            if c.menu_bar {
                bar.push(Row::Switch(Key::BatteryPct, "Battery percentage"));
                bar.push(Row::Switch(Key::TrayIcons, "Tray icons in the menu bar"));
                bar.push(Row::Switch(Key::MenuBarSolid, "Solid when a window is maximized"));
                bar.push(Row::Switch(Key::MenuBarAutoHide, "Auto-hide over maximized windows"));
                bar.push(Row::Switch(Key::MenuBarNotifBell, "Notifications bell"));
                bar.push(Row::Switch(Key::MenuBarShowSearch, "Spotlight icon"));
                bar.push(Row::Switch(Key::MenuBarShowApps, "Apps grid icon"));
                bar.push(Row::Switch(Key::MenuBarPrivacyDots, "Mic & camera privacy dots"));
                bar.push(Row::Slider(Key::MbSpacing, "Module spacing", 4.0, 20.0));
            }
            v.push(("", bar));
            v.push(("Optional Modules", vec![
                Row::Switch(Key::MbShowCpu, "Show CPU monitor (roadmap toggle)"),
                Row::Switch(Key::MbShowRam, "Show RAM monitor (roadmap toggle)"),
                Row::Switch(Key::MbShowStorage, "Show Storage indicator (roadmap toggle)"),
                Row::Switch(Key::MbShowWorldClock, "Show World Clock (roadmap toggle)"),
                Row::Note("Use Independent Desktop Widgets for live CPU, RAM, Storage & World Clock readouts right now; Menu Bar module rendering is staged separately."),
            ]));
        }
        4 => {
            v.push(("Controls", vec![
                Row::Switch(Key::DockDnd, "Do Not Disturb (silence badges)"),
                Row::Switch(Key::HkCc, "Ctrl+Alt+C opens Control Center"),
            ]));
        }
        5 => {
            v.push(("Engines", vec![
                Row::Switch(Key::IndepWidgets, "Independent desktop widgets (per-widget windows)"),
                Row::Switch(Key::Widgets, "Legacy grouped desktop widget grid"),
            ]));
        }
        6 => {
            v.push(("Fullscreen Overlay Behavior", vec![
                Row::Switch(Key::FsHideDock, "Automatically hide Dock in fullscreen"),
                Row::Switch(Key::FsKeepAvailable, "Keep Dock available when requested"),
                Row::Switch(Key::FullscreenReveal, "Show Dock when cursor reaches screen edge"),
                Row::Switch(Key::FsAutoRestore, "Automatically restore Dock after fullscreen"),
                Row::Switch(Key::FsSeparateGames, "Separate behavior for games and ordinary apps"),
                Row::Switch(Key::MenuBarFullscreen, "Menu bar over ordinary full-screen apps"),
                Row::Note("Handles borderless fullscreen, maximized windows, multi-monitor setups and sleep/wake recovery without stealing focus."),
            ]));
        }
        7 => {
            v.push(("Power & Rendering", vec![
                Row::Choice(Key::PerfMode, "Mode", &PERF_NAMES),
                Row::Switch(Key::DisableBlur, "Disable blur effects"),
                Row::Switch(Key::DisableTransparency, "Disable expensive transparency"),
                Row::Slider(Key::AnimIntensity, "Animation intensity", config::ANIM_INTENSITY.0, config::ANIM_INTENSITY.1),
                Row::Note("Tuned for Intel Core i3 / UHD integrated graphics / 8 GB RAM laptops."),
            ]));
            let mut a = vec![Row::Switch(Key::Genie, "Genie minimize effect")];
            if c.genie { a.push(Row::Slider(Key::GenieMs, "Minimize duration", config::GENIE_MS.0, 1200.0)); }
            v.push(("Animations", a));
            v.push(("", vec![
                Row::Slider(Key::MagnifySpeed, "Magnification speed", config::SPEED.0, 3.0),
                Row::Slider(Key::HideSpeed, "Dock show / hide speed", config::SPEED.0, 3.0),
                Row::Slider(Key::HideDelay, "Hide delay", 0.0, 1500.0),
                Row::Switch(Key::LaunchBounce, "Bounce icons while apps open"),
                Row::Switch(Key::BounceUntilOpened, "Keep bouncing until opened"),
                Row::Switch(Key::ReduceMotion, "Reduce motion"),
            ]));
        }
        8 => {
            v.push(("Dynamic Island 2.0 & Audio Reactive", vec![
                Row::Switch(Key::MenuBarNowPlaying, "Music Dynamic Island in menu bar"),
                Row::Switch(Key::AudioReactiveIsland, "Audio-reactive Island visualizer"),
                Row::Switch(Key::AudioReactiveDock, "Subtle Dock reaction when playing"),
                Row::Switch(Key::AudioReactiveWidgets, "Widget visualizer effects"),
                Row::Choice(Key::AudioVizStyle, "Visualizer style", &VIZ_NAMES),
                Row::Slider(Key::AudioReactiveIntensity, "Effect intensity", 0.25, 1.0),
                Row::Switch(Key::HkMedia, "Media shortcuts (Ctrl+Alt+Space/Left/Right)"),
                Row::Note("Driven by Windows media session (GSMTC) playback state — microphone audio is never recorded or stored."),
            ]));
        }
        9 => {
            v.push(("Retention & Privacy", vec![
                Row::Switch(Key::ClipEnabled, "Record clipboard text history"),
                Row::Slider(Key::ClipRetention, "History retention", 5.0, 50.0),
                Row::Note("Respects Windows privacy tags (ExcludeClipboardContentFromMonitorProcessing and CanIncludeInClipboardHistory = 0)."),
            ]));
        }
        10 => {
            v.push(("Screen Corners", vec![
                Row::Choice(Key::HotTL, "Top left", &HOT_NAMES),
                Row::Choice(Key::HotTR, "Top right", &HOT_NAMES),
                Row::Choice(Key::HotBL, "Bottom left", &HOT_NAMES),
                Row::Choice(Key::HotBR, "Bottom right", &HOT_NAMES),
                Row::Slider(Key::HotDelayMs, "Activation delay", 100.0, 1500.0),
                Row::Note("Automatically pauses during fullscreen games and mouse drags."),
            ]));
        }
        12 => {
            v.push(("Automation", vec![
                Row::Switch(Key::AutoGamingProfile, "Auto-switch to Gaming profile for fullscreen games"),
            ]));
        }
        13 => {
            v.push(("Slideshow & Schedule", vec![
                Row::Switch(Key::DynWallEnabled, "Enable Dynamic Wallpaper"),
                Row::Choice(Key::DynWallMode, "Mode", &WALL_NAMES),
                Row::Slider(Key::DynWallMins, "Switch interval (minutes)", 5.0, 180.0),
                Row::Note("Never modifies or overwrites original image files. Use Restore Previous anytime."),
            ]));
        }
        14 => {
            v.push(("Privacy", vec![
                Row::Switch(Key::TrackerEnabled, "Track active app duration locally"),
                Row::Note("Records only executable name + seconds per day in app_usage.json. Zero titles, keystrokes, or network uploads."),
            ]));
        }
        17 => {
            v.push(("Global Shortcuts", vec![
                Row::Switch(Key::WinSpotlight, "Windows key opens Spotlight"),
                Row::Switch(Key::SpotlightHotkey, "Alt+Space opens Spotlight"),
                Row::Switch(Key::HkNotes, "Ctrl+Alt+N opens Quick Notes"),
                Row::Switch(Key::HkClipboard, "Ctrl+Alt+V opens Clipboard History"),
                Row::Switch(Key::HkCc, "Ctrl+Alt+C opens Control Center"),
                Row::Switch(Key::HkMedia, "Ctrl+Alt+Space/Left/Right media controls"),
            ]));
        }
        _ => {}
    }
    v
}

fn font_menu_layout(anchor_y: i32, top: i32, bottom: i32, dpi: u32) -> (i32, u32, bool) {
    let px = |dip: i32| (dip * dpi as i32 + 48) / 96;
    let field_top = anchor_y - px(26);
    let above = (field_top - top - px(8)).max(0);
    let below = (bottom - anchor_y - px(8)).max(0);
    let limit = px(280);
    if below < limit && above > below {
        (field_top, above.min(limit).max(1) as u32, true)
    } else {
        (anchor_y, below.min(limit).max(1) as u32, false)
    }
}

fn font_name(index: usize) -> &'static str {
    if index == 0 { t("Auto") } else { &crate::gfx::interface_fonts()[index] }
}

pub struct Settings {
    cfg: Config,
    started: [bool; 4],
    confirm_reset: bool,
    pane: usize,
    search: String,
    audio_sessions: Vec<crate::audio_mixer::AppSession>,
    hotkey_status: Vec<(&'static str, &'static str, bool, bool)>,
}

impl Settings {
    pub fn new(cfg: &Config) -> Settings {
        Settings {
            cfg: cfg.clone(),
            started: restart_state(cfg),
            confirm_reset: false,
            pane: 0,
            search: String::new(),
            audio_sessions: Vec::new(),
            hotkey_status: Vec::new(),
        }
    }

    pub fn set_pane(&mut self, pane: usize) {
        self.pane = pane.min(PANES.len() - 1);
        if self.pane == 11 {
            self.audio_sessions = crate::audio_mixer::list_sessions();
        }
    }

    pub fn set_started(&mut self, started: [bool; 4]) { self.started = started; }
    pub fn set_hotkey_status(&mut self, st: Vec<(&'static str, &'static str, bool, bool)>) { self.hotkey_status = st; }
    fn restart_due(&self) -> bool { restart_state(&self.cfg) != self.started }
    fn value(&self, k: Key) -> f64 { value_of(&self.cfg, k) }

    fn label(&self, k: Key) -> String {
        let v = self.value(k);
        match k {
            Key::IconSize | Key::DockGap | Key::DockRadius | Key::DockIconGap | Key::MbSpacing => crate::i18n::fmt!("{v:.0} px", "{v:.0} 像素"),
            Key::Magnify => if v <= 1.001 { t("Off").into() } else { format!("{v:.2}×") },
            Key::GenieMs | Key::HideDelay => crate::i18n::fmt!("{:.2} s", "{:.2} 秒", v / 1000.0),
            Key::HotDelayMs => format!("{v:.0} ms"),
            Key::ClipRetention => format!("{v:.0} items"),
            Key::DynWallMins => format!("{v:.0} min"),
            Key::MagnifySpeed | Key::HideSpeed => format!("{v:.2}×"),
            Key::DockTintStrength | Key::DockOpacity | Key::AnimIntensity | Key::GlassReflection | Key::GlassBorder | Key::GlassShadow | Key::AudioReactiveIntensity => format!("{:.0}%", v * 100.0),
            _ => String::new(),
        }
    }

    fn range(k: Key) -> Option<(f64, f64)> {
        let mut every = Config::default();
        (every.dock_tint, every.seasonal) = ("color".into(), "on".into());
        (every.menu_bar, every.ai_usage, every.app_switcher, every.genie) = (true, true, true, true);
        (0..PANES.len()).flat_map(|p| pane_groups(p, &every)).flat_map(|(_, rows)| rows).find_map(|r| match r {
            Row::Slider(key, _, lo, hi) if key == k => Some((lo, hi)),
            _ => None,
        })
    }

    fn key_of(id: u32) -> Option<Key> { ALL.get(id.checked_sub(1)? as usize).copied() }
    fn slider_of(id: u32) -> Option<(Key, f64, f64)> {
        let k = Self::key_of(id)?;
        Self::range(k).map(|(lo, hi)| (k, lo, hi))
    }

    fn set(&mut self, k: Key, v: f64, done: bool) {
        if apply(&mut self.cfg, k, v) || done {
            if k == Key::Language { crate::i18n::set(&self.cfg.language); }
            if k == Key::InterfaceFont { crate::gfx::set_interface_font(&self.cfg.interface_font); }
            push(Ev::Settings(Change::Set(k, v, done)));
        }
    }

    fn slide(&mut self, id: u32, fx: f32, done: bool) {
        if (ID_AUDIO_VOL..ID_AUDIO_VOL + 20).contains(&id) {
            let idx = (id - ID_AUDIO_VOL) as usize;
            if let Some(s) = self.audio_sessions.get_mut(idx) {
                let vol = fx.clamp(0.0, 1.0);
                s.volume = vol;
                crate::audio_mixer::set_app_volume(s.pid, vol);
            }
            return;
        }
        let Some((k, lo, hi)) = Self::slider_of(id) else { return };
        self.set(k, lo + (hi - lo) * fx.clamp(0.0, 1.0) as f64, done);
    }

    fn group(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32, title: &str, rows: &[Row]) -> f32 {
        let top = if title.is_empty() { y } else {
            ui.text(x + 4.0, y, t(title), 11.0, 600, white(0x99), 0.0);
            y + 19.0
        };
        let h: f32 = rows.iter().map(|r| match r {
            Row::Switch(..) => SWITCH_H,
            Row::Slider(..) => SLIDER_H,
            Row::Dropdown(_) | Row::Menu(..) | Row::Choice(..) | Row::Swatches(..) => CHOICE_H,
            Row::Note(s) => note_h(ui, t(s), w),
        }).sum();
        ui.fill(x, top, w, h, GROUP_R, white(0x0F));
        let mut ry = top;
        let n = rows.len();
        for (i, r) in rows.iter().enumerate() {
            match *r {
                Row::Switch(k, label) => {
                    let label = t(label);
                    ui.text_mid(x + INSET, ry + SWITCH_H / 2.0, label, 12.0, 400, white(0xEB), w - 84.0);
                    if needs_restart(k) {
                        let lw = ui.text_w(label, 12.0, 400);
                        ui.text_mid(x + INSET + lw + 6.0, ry + SWITCH_H / 2.0 + 1.0, t("restart"), 10.0, 400, white(0x66), 0.0);
                    }
                    ui.switch(id_of(k), x + w - INSET - 36.0, ry + (SWITCH_H - 20.0) / 2.0, self.value(k) >= 0.5);
                    ry += SWITCH_H;
                }
                Row::Slider(k, label, lo, hi) => {
                    ui.text_mid(x + INSET, ry + 15.0, t(label), 12.0, 400, white(0xEB), w - 110.0);
                    let val = self.label(k);
                    let vw = ui.text_w(&val, 11.0, 400);
                    ui.text_mid(x + w - INSET - vw, ry + 15.0, &val, 11.0, 400, white(0x8C), 0.0);
                    let f = ((self.value(k) - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
                    slider(ui, id_of(k), x + INSET, ry + 27.0, w - 2.0 * INSET, f);
                    ry += SLIDER_H;
                }
                Row::Menu(key, caption, opts) => {
                    let selected = (self.value(key) as usize).min(opts.len() - 1);
                    let cy = ry + CHOICE_H / 2.0;
                    ui.text_mid(x + INSET, cy, t(caption), 12.0, 400, white(0xEB), 0.0);
                    let name = t(opts[selected]);
                    let width = 132.0;
                    let left = x + w - INSET - width;
                    let hover = ui.hit(ID_DOCK_POS, left, cy - 12.0, width, 24.0);
                    ui.fill(left, cy - 12.0, width, 24.0, 7.0, white(if hover { 0x42 } else { 0x28 }));
                    ui.text_mid(left + 10.0, cy, name, 11.5, 500, white(0xEB), width - 36.0);
                    ui.glyph(left + width - 14.0, cy, '\u{E70D}', 10.0, white(0xC0));
                    ry += CHOICE_H;
                }
                Row::Dropdown(key) => {
                    let selected = self.value(key) as usize;
                    let (id, caption, name) = if key == Key::InterfaceFont {
                        (ID_FONT, "Interface font", font_name(selected))
                    } else {
                        (ID_LANGUAGE, "Language", t(LANGUAGES[selected].1))
                    };
                    let cy = ry + CHOICE_H / 2.0;
                    ui.text_mid(x + INSET, cy, t(caption), 12.0, 400, white(0xEB), 0.0);
                    let width = if key == Key::InterfaceFont { w - 2.0 * INSET - ui.text_w(t(caption), 12.0, 400) - 12.0 } else { 132.0 };
                    let left = x + w - INSET - width;
                    let hover = ui.hit(id, left, cy - 12.0, width, 24.0);
                    ui.fill(left, cy - 12.0, width, 24.0, 7.0, white(if hover { 0x42 } else { 0x28 }));
                    ui.text_mid(left + 10.0, cy, name, 11.5, 500, white(0xEB), width - 36.0);
                    ui.glyph(left + width - 14.0, cy, '\u{E70D}', 10.0, white(0xC0));
                    ry += CHOICE_H;
                }
                Row::Choice(k, label, opts) => {
                    ui.text_mid(x + INSET, ry + CHOICE_H / 2.0, t(label), 12.0, 400, white(0xEB), 0.0);
                    let cur = self.value(k).round() as usize;
                    let text_w: Vec<f32> = opts.iter().map(|o| ui.text_w(t(o), 10.5, 500)).collect();
                    let room = w - 2.0 * INSET - ui.text_w(t(label), 12.0, 400) - 12.0;
                    let pad = ((room - text_w.iter().sum::<f32>()) / opts.len() as f32).clamp(6.0, 18.0);
                    let seg_w: Vec<f32> = text_w.iter().map(|tw| tw + pad).collect();
                    let total: f32 = seg_w.iter().sum();
                    let (sx, sy, sh) = (x + w - INSET - total, ry + (CHOICE_H - 24.0) / 2.0, 24.0);
                    ui.fill(sx, sy, total, sh, 7.0, white(0x1A));
                    let mut cx = sx;
                    let row = CHOICES.iter().position(|&key| key == k).unwrap_or(0) as u32;
                    for (j, o) in opts.iter().enumerate() {
                        let sw = seg_w[j];
                        let hov = ui.hit(ID_CHOICE + 10 * row + j as u32, cx, sy, sw, sh);
                        if j == cur { ui.fill(cx + 2.0, sy + 2.0, sw - 4.0, sh - 4.0, 5.5, white(0x5C)); }
                        else if hov { ui.fill(cx + 2.0, sy + 2.0, sw - 4.0, sh - 4.0, 5.5, white(0x24)); }
                        ui.text_mid(cx + (sw - text_w[j]) / 2.0, sy + sh / 2.0, t(o), 10.5, 500, white(if j == cur { 0xFF } else { 0xB3 }), 0.0);
                        cx += sw;
                    }
                    ry += CHOICE_H;
                }
                Row::Swatches(k, label) => {
                    let cy = ry + CHOICE_H / 2.0;
                    ui.text_mid(x + INSET, cy, t(label), 12.0, 400, white(0xEB), 0.0);
                    let row = CHOICES.iter().position(|&key| key == k).unwrap_or(0) as u32;
                    let cur = self.value(k).round() as usize;
                    let custom = config::tint_rgb(&self.cfg.dock_tint_color).filter(|_| cur == TINT_CUSTOM);
                    const R: f32 = 9.0;
                    const STEP: f32 = 28.0;
                    let n = TINT_COLOR_NAMES.len();
                    let x0 = x + w - INSET - R - (n - 1) as f32 * STEP;
                    for j in 0..n {
                        let cx = x0 + j as f32 * STEP;
                        let hov = ui.hit(ID_CHOICE + 10 * row + j as u32, cx - R - 3.0, cy - R - 3.0, 2.0 * R + 6.0, 2.0 * R + 6.0);
                        if hov || j == cur { ui.circle(cx, cy, R + 3.0, white(if j == cur { 0xD0 } else { 0x40 })); }
                        if j < config::TINT_COLORS.len() {
                            let (r, g, b) = config::TINT_COLORS[j].1;
                            ui.circle(cx, cy, R, (r, g, b, 255));
                        } else if let Some((r, g, b)) = custom {
                            ui.circle(cx, cy, R, (r, g, b, 255));
                        } else {
                            for (q, (_, (r, g, b))) in config::TINT_COLORS.iter().enumerate() {
                                let a = q as f32 / config::TINT_COLORS.len() as f32 * std::f32::consts::TAU;
                                ui.circle(cx + 4.5 * a.cos(), cy + 4.5 * a.sin(), 4.6, (*r, *g, *b, 255));
                            }
                            ui.glyph(cx, cy, '\u{E710}', 8.0, white(0xFF));
                        }
                        if j == cur { ui.circle(cx, cy, 3.0, white(0xFF)); }
                    }
                    ry += CHOICE_H;
                }
                Row::Note(s) => {
                    let s = t(s);
                    let nh = note_h(ui, s, w);
                    ui.text_wrap(x + INSET, ry + 6.0, s, 10.5, 400, white(0x80), w - 2.0 * INSET);
                    ry += nh;
                }
            }
            if i + 1 < n && !matches!(rows[i + 1], Row::Note(_)) {
                ui.fill(x + INSET, ry - 0.5, w - 2.0 * INSET, 1.0, 0.0, white(0x14));
            }
        }
        ry
    }

    fn draw_battery_card(&self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let b = crate::fly_battery::quick_status();
        let h = if b.present { 132.0 } else { 64.0 };
        ui.fill(x, y, w, h, GROUP_R, white(0x0F));
        if !b.present {
            ui.text_mid(x + INSET, y + 22.0, t("Battery Dashboard"), 13.0, 600, white(0xF0), w - 24.0);
            ui.text_mid(x + INSET, y + 44.0, t("No battery detected (AC desktop power)."), 11.5, 400, white(0x88), w - 24.0);
            return y + h + 12.0;
        }
        let status = if b.charging { "Charging" } else if b.on_ac { "Plugged in" } else if b.percent <= 20 { "Low battery" } else { "On battery" };
        let accent = if b.charging || b.on_ac { (0x30, 0xD1, 0x58, 255) } else if b.percent <= 20 { (0xFF, 0x9F, 0x0A, 255) } else { (0x0A, 0x84, 0xFF, 255) };
        ui.text_mid(x + INSET, y + 20.0, t("Battery Dashboard"), 13.0, 600, white(0xF0), w - 120.0);
        let pct_str = format!("{}%", b.percent);
        let pw = ui.text_w(&pct_str, 18.0, 700);
        ui.text_mid(x + w - INSET - pw, y + 20.0, &pct_str, 18.0, 700, accent, 0.0);
        let eta = if b.secs_left > 0 {
            let mins = b.secs_left / 60;
            format!("{} · {} h {:02} min remaining", t(status), mins / 60, mins % 60)
        } else {
            format!("{} · Remaining time not exposed by Windows", t(status))
        };
        ui.text(x + INSET, y + 36.0, &eta, 10.5, 400, white(0x99), w - 24.0);
        let bw = w - 2.0 * INSET;
        ui.fill(x + INSET, y + 58.0, bw, 8.0, 4.0, white(0x1C));
        ui.fill(x + INSET, y + 58.0, (bw * (b.percent as f32 / 100.0)).max(6.0), 8.0, 4.0, accent);
        ui.text(x + INSET, y + 74.0, t("Session History"), 10.5, 500, white(0x78), w - 24.0);
        let chart_y = y + 90.0;
        ui.fill(x + INSET, chart_y, bw, 30.0, 5.0, white(0x0B));
        let slot_w = (bw - 8.0) / 60.0;
        for (i, &pct) in b.history.iter().enumerate() {
            let bh = 26.0 * (pct as f32 / 100.0).max(0.08);
            ui.fill(x + INSET + 4.0 + i as f32 * slot_w, chart_y + 28.0 - bh, (slot_w - 1.0).max(2.0), bh, 1.5, accent);
        }
        y + h + 12.0
    }

    fn draw_widget_manager(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        let bw = (pw - 12.0) / 3.0;
        button(ui, ID_WG_EXPORT, x, y, bw, t("Export Layout"), false);
        button(ui, ID_WG_IMPORT, x + bw + 6.0, y, bw, t("Import Layout"), false);
        button(ui, ID_WG_RESET, x + 2.0 * (bw + 6.0), y, bw, t("Restore Defaults"), false);
        y += 38.0;

        ui.text(x + 4.0, y, t("Add Independent Widget (22 available)"), 11.0, 600, white(0x99), 0.0);
        y += 18.0;
        let cols = 4;
        let cw = (pw - (cols - 1) as f32 * 5.0) / cols as f32;
        for (i, &(_id, name, _, _)) in crate::indep_widgets::WIDGET_LIB.iter().enumerate() {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            let bx = x + col * (cw + 5.0);
            let by = y + row * 26.0;
            let hov = ui.hit(ID_WG_ADD + i as u32, bx, by, cw, 22.0);
            ui.fill(bx, by, cw, 22.0, 5.0, white(if hov { 0x30 } else { 0x16 }));
            ui.text_centre(bx + cw / 2.0, by + 11.0, name, 9.5, 500, white(0xEC));
        }
        let rows = (crate::indep_widgets::WIDGET_LIB.len() + cols - 1) / cols;
        y += rows as f32 * 26.0 + 10.0;

        ui.text(x + 4.0, y, t("Active Widget Windows"), 11.0, 600, white(0x99), 0.0);
        y += 18.0;
        let list = crate::indep_widgets::list_configs();
        if list.is_empty() {
            ui.fill(x, y, pw, 44.0, 8.0, white(0x0E));
            ui.text_mid(x + INSET, y + 22.0, "No active independent widgets. Click any tile above to add one.", 11.0, 400, white(0x88), pw - 24.0);
            y += 54.0;
        } else {
            let show = list.len().min(7);
            ui.fill(x, y, pw, show as f32 * 30.0, 9.0, white(0x0F));
            for (i, wg) in list.iter().take(show).enumerate() {
                let ry = y + i as f32 * 30.0;
                ui.text_mid(x + 10.0, ry + 15.0, &format!("{} ({}×{})", crate::indep_widgets::lib_name(&wg.kind), wg.w, wg.h), 11.0, 500, white(0xEC), pw - 170.0);
                let btns = [
                    (ID_WG_VIS + i as u32, if wg.visible { "Hide" } else { "Show" }, pw - 154.0),
                    (ID_WG_LOCK + i as u32, if wg.locked { "Unlock" } else { "Lock" }, pw - 110.0),
                    (ID_WG_DUP + i as u32, "Dup", pw - 62.0),
                    (ID_WG_DEL + i as u32, "×", pw - 28.0),
                ];
                for (id, lbl, ox) in btns {
                    let bwid = if lbl == "×" { 20.0 } else { 40.0 };
                    let hov = ui.hit(id, x + ox, ry + 5.0, bwid, 20.0);
                    ui.fill(x + ox, ry + 5.0, bwid, 20.0, 5.0, white(if hov { 0x35 } else { 0x1A }));
                    ui.text_centre(x + ox + bwid / 2.0, ry + 15.0, lbl, 9.5, 600, white(0xF0));
                }
            }
            y += show as f32 * 30.0 + 10.0;
        }
        button(ui, ID_WIDGETS, x, y, pw, t("Edit Legacy Widget Grid…"), false);
        y + 38.0
    }

    fn draw_clipboard_pane(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        let bw = (pw - 12.0) / 3.0;
        button(ui, ID_CLIP_SPOT, x, y, bw, t("Spotlight"), true);
        button(ui, ID_CLIP_CLEAR, x + bw + 6.0, y, bw, t("Clear Unpinned"), false);
        button(ui, ID_CLIP_CLEAR_ALL, x + 2.0 * (bw + 6.0), y, bw, t("Clear All"), false);
        y += 38.0;
        let items = crate::spotlight::clipboard_entries();
        if items.is_empty() {
            ui.fill(x, y, pw, 56.0, 10.0, white(0x0E));
            ui.text_mid(x + INSET, y + 28.0, t("Clipboard history is empty. Copy text to capture it here."), 11.5, 400, white(0x88), pw - 24.0);
            return y + 66.0;
        }
        let max_show = items.len().min(10);
        ui.fill(x, y, pw, max_show as f32 * 34.0, 10.0, white(0x0F));
        for (i, (text, pinned)) in items.iter().take(max_show).enumerate() {
            let ry = y + i as f32 * 34.0;
            if *pinned { ui.circle(x + 12.0, ry + 17.0, 3.0, (0xFF, 0x9F, 0x0A, 255)); }
            let hov = ui.hit(ID_CLIP_COPY + i as u32, x, ry, pw - 58.0, 34.0);
            if hov { ui.fill(x + 2.0, ry + 2.0, pw - 60.0, 30.0, 6.0, white(0x16)); }
            ui.text_mid(x + if *pinned { 22.0 } else { 12.0 }, ry + 17.0, text, 11.5, 400, white(0xEB), pw - 86.0);
            ui.hit(ID_CLIP_PIN + i as u32, x + pw - 50.0, ry + 3.0, 22.0, 28.0);
            ui.text_centre(x + pw - 39.0, ry + 17.0, if *pinned { "★" } else { "☆" }, 12.0, 400, if *pinned { (0xFF, 0x9F, 0x0A, 255) } else { white(0x70) });
            ui.hit(ID_CLIP_DEL + i as u32, x + pw - 24.0, ry + 3.0, 20.0, 28.0);
            ui.text_centre(x + pw - 14.0, ry + 17.0, "×", 13.0, 500, white(0x88));
        }
        y + max_show as f32 * 34.0 + 12.0
    }

    fn draw_audio_pane(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        button(ui, ID_AUDIO_REFRESH, x, y, 130.0, t("Refresh Apps"), false);
        y += 38.0;
        if self.audio_sessions.is_empty() {
            ui.fill(x, y, pw, 62.0, 10.0, white(0x0E));
            ui.text_mid(x + INSET, y + 31.0, t("No active audio apps detected. Play sound in an app and click Refresh."), 11.5, 400, white(0x88), pw - 24.0);
            return y + 72.0;
        }
        let max_show = self.audio_sessions.len().min(9);
        ui.fill(x, y, pw, max_show as f32 * 52.0, 10.0, white(0x0F));
        for (i, s) in self.audio_sessions.iter().take(max_show).enumerate() {
            let ry = y + i as f32 * 52.0;
            let pct = format!("{}%", (s.volume * 100.0).round() as u32);
            ui.text_mid(x + INSET, ry + 16.0, &s.name, 12.0, 600, white(0xF0), pw - 130.0);
            let pw_lbl = ui.text_w(&pct, 11.0, 400);
            ui.text_mid(x + pw - 62.0 - pw_lbl, ry + 16.0, &pct, 11.0, 400, white(0x99), 0.0);
            let mx = x + pw - 52.0;
            let hov_m = ui.hit(ID_AUDIO_MUTE + i as u32, mx, ry + 8.0, 40.0, 22.0);
            ui.fill(mx, ry + 8.0, 40.0, 22.0, 5.0, if s.muted { (0xFF, 0x45, 0x3A, 220) } else if hov_m { white(0x30) } else { white(0x1E) });
            ui.text_centre(mx + 20.0, ry + 19.0, if s.muted { "Off" } else { "Mute" }, 10.0, 600, white(0xFF));
            slider(ui, ID_AUDIO_VOL + i as u32, x + INSET, ry + 28.0, pw - 2.0 * INSET, s.volume);
        }
        y + max_show as f32 * 52.0 + 12.0
    }

    fn draw_workspaces_pane(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        ui.text(x + 4.0, y, t("Workspace Memory (window layouts + dock preferences)"), 11.0, 600, white(0x99), 0.0);
        y += 18.0;
        let info = [
            ("work", "Work", "Captures running window positions, dock & glass."),
            ("study", "Study", "Distraction-free DND layout & saved windows."),
            ("gaming", "Gaming", "Low-power 15 FPS, auto-hide, blur off, DND."),
            ("entertainment", "Entertainment", "Relaxed media layout & saved windows."),
        ];
        for (i, (_id, name, desc)) in info.iter().enumerate() {
            ui.fill(x, y, pw, 54.0, 9.0, white(0x0F));
            ui.text(x + INSET, y + 10.0, name, 12.5, 600, white(0xF5), pw - 190.0);
            ui.text(x + INSET, y + 29.0, desc, 10.0, 400, white(0x90), pw - 190.0);
            button(ui, ID_WS_RESTORE + i as u32, x + pw - 166.0, y + 12.0, 74.0, "Restore", false);
            button(ui, ID_WS_SAVE + i as u32, x + pw - 86.0, y + 12.0, 74.0, "Save", true);
            y += 60.0;
        }
        ui.text(x + 4.0, y + 4.0, t("Dock Profiles"), 11.0, 600, white(0x99), 0.0);
        y += 22.0;
        let bw = (pw - 18.0) / 4.0;
        for (i, p) in config::PROFILES.iter().enumerate() {
            let act = self.cfg.active_profile == *p;
            let lbl = format!("{}{}", p[..1].to_ascii_uppercase(), &p[1..]);
            button(ui, ID_PROFILE_APPLY + i as u32, x + i as f32 * (bw + 6.0), y, bw, &lbl, act);
        }
        y += 38.0;
        let b2 = (pw - 18.0) / 4.0;
        for (i, p) in config::PROFILES.iter().enumerate() {
            let lbl = format!("Save {}", p);
            button(ui, ID_PROFILE_SAVE + i as u32, x + i as f32 * (b2 + 6.0), y, b2, &lbl, false);
        }
        y + 38.0
    }

    fn draw_tracker_pane(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        let paused = crate::app_tracker::is_paused();
        let bw = (pw - 10.0) / 2.0;
        button(ui, ID_TRK_PAUSE, x, y, bw, if paused { "Resume Tracking" } else { "Pause Tracking" }, paused);
        button(ui, ID_TRK_CLEAR, x + bw + 10.0, y, bw, "Clear History", false);
        y += 40.0;
        let (wk_tot, wk_top) = crate::app_tracker::weekly_summary();
        let today = crate::app_tracker::today_summary();
        let fmt_s = |s: u64| if s >= 3600 { format!("{}h {:02}m", s / 3600, (s % 3600) / 60) } else if s >= 60 { format!("{}m {}s", s / 60, s % 60) } else { format!("{s}s") };
        ui.fill(x, y, pw, 42.0, 9.0, white(0x12));
        ui.text_mid(x + INSET, y + 21.0, &format!("7-Day Total: {}  ·  Today: {} apps tracked", fmt_s(wk_tot), today.len()), 12.0, 600, white(0xF0), pw - 24.0);
        y += 52.0;
        let show = wk_top.len().min(8);
        if show == 0 {
            ui.fill(x, y, pw, 52.0, 9.0, white(0x0E));
            ui.text_mid(x + INSET, y + 26.0, "No usage data collected yet. Active foreground apps appear here automatically.", 11.0, 400, white(0x88), pw - 24.0);
            return y + 62.0;
        }
        let max_s = wk_top[0].1.max(1) as f32;
        ui.fill(x, y, pw, show as f32 * 34.0, 9.0, white(0x0F));
        for (i, (exe, sec, cat)) in wk_top.iter().take(show).enumerate() {
            let ry = y + i as f32 * 34.0;
            ui.text_mid(x + INSET, ry + 13.0, &format!("{exe}  ·  {cat}"), 11.0, 500, white(0xEC), pw - 110.0);
            let ts = fmt_s(*sec);
            let tw = ui.text_w(&ts, 11.0, 600);
            ui.text_mid(x + pw - INSET - tw, ry + 13.0, &ts, 11.0, 600, white(0xAA), 0.0);
            let bw_bar = pw - 2.0 * INSET;
            ui.fill(x + INSET, ry + 25.0, bw_bar, 4.0, 2.0, white(0x1C));
            ui.fill(x + INSET, ry + 25.0, (bw_bar * (*sec as f32 / max_s)).max(4.0), 4.0, 2.0, (ACCENT.0, ACCENT.1, ACCENT.2, 255));
        }
        y + show as f32 * 34.0 + 12.0
    }

    fn draw_monitors_pane(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        let mons = crate::display::all();
        ui.fill(x, y, pw, (mons.len().max(1) as f32) * 26.0 + 22.0, 9.0, white(0x0F));
        ui.text(x + INSET, y + 8.0, &format!("Connected Monitors ({})", mons.len()), 11.5, 600, white(0xF0), pw - 24.0);
        for (i, d) in mons.iter().enumerate() {
            ui.text(x + INSET, y + 28.0 + i as f32 * 22.0, &format!("#{} · {}×{} at ({},{}) · {:.0}% DPI{}", i + 1, d.rect.right - d.rect.left, d.rect.bottom - d.rect.top, d.rect.left, d.rect.top, d.scale * 100.0, if d.primary { " (Primary)" } else { "" }), 10.5, 400, white(0xA8), pw - 24.0);
        }
        y += (mons.len().max(1) as f32) * 26.0 + 32.0;
        let bw = (pw - 12.0) / 3.0;
        button(ui, ID_MON_SAVE, x, y, bw, "Save Profile", true);
        button(ui, ID_MON_APPLY, x + bw + 6.0, y, bw, "Restore Profile", false);
        button(ui, ID_RESCUE_WG, x + 2.0 * (bw + 6.0), y, bw, "Rescue Widgets", false);
        y += 42.0;

        ui.text(x + 4.0, y, "Mission Control — Snap Active Window", 11.0, 600, white(0x99), 0.0);
        y += 18.0;
        let snaps = ["Left Half", "Right Half", "Top Half", "Bottom Half", "Center 75%", "Maximize"];
        for (i, lbl) in snaps.iter().enumerate() {
            let col = (i % 3) as f32;
            let row = (i / 3) as f32;
            button(ui, ID_SNAP + i as u32, x + col * (bw + 6.0), y + row * 36.0, bw, lbl, false);
        }
        y += 76.0;
        button(ui, ID_WIN_NEXTMON, x, y, bw, "Next Monitor", false);
        button(ui, ID_WIN_TOP, x + bw + 6.0, y, bw, "Always on Top", false);
        button(ui, ID_WIN_MINALL, x + 2.0 * (bw + 6.0), y, bw, "Minimize All", false);
        y + 40.0
    }

    fn draw_hotkeys_status(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        ui.text(x + 4.0, y, t("Shortcut Registration Status"), 11.0, 600, white(0x99), 0.0);
        y += 18.0;
        let rows = if self.hotkey_status.is_empty() {
            vec![
                ("Spotlight", "Alt+Space", self.cfg.spotlight_hotkey, self.cfg.spotlight_hotkey),
                ("Quick Notes", "Ctrl+Alt+N", self.cfg.hk_notes, self.cfg.hk_notes),
                ("Clipboard History", "Ctrl+Alt+V", self.cfg.hk_clipboard, self.cfg.hk_clipboard),
                ("Control Center", "Ctrl+Alt+C", self.cfg.hk_cc, self.cfg.hk_cc),
                ("Media Next", "Ctrl+Alt+Right", self.cfg.hk_media, self.cfg.hk_media),
            ]
        } else {
            self.hotkey_status.clone()
        };
        ui.fill(x, y, pw, rows.len() as f32 * 30.0, 10.0, white(0x0F));
        for (i, (name, combo, enabled, reg)) in rows.iter().enumerate() {
            let ry = y + i as f32 * 30.0;
            ui.text_mid(x + INSET, ry + 15.0, t(name), 11.5, 500, white(0xEC), pw - 190.0);
            ui.text_mid(x + pw - 175.0, ry + 15.0, combo, 10.5, 600, white(0xAA), 110.0);
            let (lbl, col) = if !enabled { ("Disabled", (0x8E, 0x8E, 0x93, 255)) } else if *reg { ("Active", (0x30, 0xD1, 0x58, 255)) } else { ("Conflict", (0xFF, 0x9F, 0x0A, 255)) };
            let tw = ui.text_w(t(lbl), 10.5, 600);
            ui.text_mid(x + pw - INSET - tw, ry + 15.0, t(lbl), 10.5, 600, col, 0.0);
        }
        y + rows.len() as f32 * 30.0 + 12.0
    }

    fn draw_about_pane(&self, ui: &mut Ui, x: f32, mut y: f32, pw: f32) -> f32 {
        ui.fill(x, y, pw, 108.0, 12.0, white(0x12));
        if let Some(icon) = app_icon() {
            ui.image(&icon, x + 16.0, y + 18.0, 72.0, 72.0);
        }
        ui.text(x + 102.0, y + 18.0, crate::update::DISPLAY_VERSION, 22.0, 700, white(0xFA), pw - 118.0);
        ui.text(x + 102.0, y + 48.0, &format!("Build version {} · Local-only Windows desktop shell", crate::update::CURRENT), 11.5, 400, white(0xAA), pw - 118.0);
        ui.text(x + 102.0, y + 70.0, "Executable: MacDock_V0.7.exe · Rust / Win32 / tiny-skia", 10.5, 400, white(0x80), pw - 118.0);
        y += 122.0;
        let bw = (pw - 10.0) / 2.0;
        button(ui, ID_RESTORE_TB, x, y, bw, t("Restore Windows Taskbar"), false);
        button(ui, ID_CHECK_UPD, x + bw + 10.0, y, bw, t("Check for Updates"), true);
        y += 40.0;
        button(ui, ID_CONFIG, x, y, bw, t("Open config.json"), false);
        button(ui, ID_RESTART, x + bw + 10.0, y, bw, t("Restart MacDock"), self.restart_due());
        y += 44.0;
        ui.fill(x, y, pw, 86.0, 10.0, white(0x0D));
        ui.text_wrap(
            x + INSET,
            y + 12.0,
            "MacDock V0.7 by DXGatik · Based on GodrezJr2/MacDock (MIT). Tuned for Intel Core i3-1115G4 / Intel UHD / 8 GB RAM. Adds Liquid Glass Dynamic Notch (adaptive artwork ambient glow, inline Prev/Play-Pause/Next, festive snow cap), Independent 22-Widget Desktop Engine with cursor hover bloom, File Drop Zone, Local App Tracker, Workspace Memory, Dynamic Wallpaper, Mission Control snap utilities, Quick Look, and Multi-Monitor Profiles. Strictly excludes AI assistants, Antigravity integration, and plugin systems.",
            10.5,
            400,
            white(0x90),
            pw - 2.0 * INSET,
        );
        y + 96.0
    }
}

fn value_of(c: &Config, k: Key) -> f64 {
    let b = |x: bool| if x { 1.0 } else { 0.0 };
    match k {
        Key::IconSize => c.icon_size,
        Key::Magnify => c.magnify,
        Key::GenieMs => c.genie_ms,
        Key::MagnifySpeed => c.magnify_speed,
        Key::HideDelay => c.hide_delay_ms,
        Key::HideSpeed => c.hide_speed,
        Key::AnimIntensity => c.anim_intensity,
        Key::ClipRetention => c.clip_retention as f64,
        Key::HotDelayMs => c.hot_delay_ms as f64,
        Key::GlassReflection => c.glass_reflection,
        Key::GlassBorder => c.glass_border,
        Key::GlassShadow => c.glass_shadow,
        Key::AudioReactiveIntensity => c.audio_reactive_intensity,
        Key::DynWallMins => c.dyn_wall_mins as f64,
        Key::MbSpacing => c.mb_spacing,
        Key::InterfaceFont => crate::gfx::interface_font_index(&c.interface_font) as f64,
        Key::Language => LANGUAGES.iter().position(|&(code, _)| code == c.language).unwrap_or(0) as f64,
        Key::LaunchpadStyle => STYLES.iter().position(|l| *l == c.launchpad_style).unwrap_or(0) as f64,
        Key::Seasonal => SEASONS.iter().position(|l| *l == c.seasonal).unwrap_or(0) as f64,
        Key::WindowPreview => PREVIEWS.iter().position(|l| *l == c.window_preview).unwrap_or(0) as f64,
        Key::PerfMode => config::PERF_MODES.iter().position(|l| *l == c.perf_mode).unwrap_or(1) as f64,
        Key::GlassPreset => config::GLASS_PRESETS.iter().position(|l| *l == c.glass_preset).unwrap_or(0) as f64,
        Key::AudioVizStyle => config::VIZ_STYLES.iter().position(|l| *l == c.audio_viz_style).unwrap_or(0) as f64,
        Key::DynWallMode => config::WALL_MODES.iter().position(|l| *l == c.dyn_wall_mode).unwrap_or(0) as f64,
        Key::HotTL => config::HOT_ACTIONS.iter().position(|l| *l == c.hot_tl).unwrap_or(0) as f64,
        Key::HotTR => config::HOT_ACTIONS.iter().position(|l| *l == c.hot_tr).unwrap_or(0) as f64,
        Key::HotBL => config::HOT_ACTIONS.iter().position(|l| *l == c.hot_bl).unwrap_or(0) as f64,
        Key::HotBR => config::HOT_ACTIONS.iter().position(|l| *l == c.hot_br).unwrap_or(0) as f64,
        Key::DockPosition => config::POSITIONS.iter().position(|l| *l == c.dock_position).unwrap_or(1) as f64,
        Key::FullscreenReveal => b(c.fullscreen_reveal),
        Key::FsHideDock => b(c.fs_hide_dock),
        Key::FsKeepAvailable => b(c.fs_keep_available),
        Key::FsAutoRestore => b(c.fs_auto_restore),
        Key::FsSeparateGames => b(c.fs_separate_games),
        Key::DisableBlur => b(c.disable_blur),
        Key::DisableTransparency => b(c.disable_transparency),
        Key::ClipEnabled => b(c.clip_enabled),
        Key::AutoGamingProfile => b(c.auto_gaming_profile),
        Key::HkNotes => b(c.hk_notes),
        Key::HkClipboard => b(c.hk_clipboard),
        Key::HkCc => b(c.hk_cc),
        Key::HkMedia => b(c.hk_media),
        Key::AudioReactiveIsland => b(c.audio_reactive_island),
        Key::AudioReactiveDock => b(c.audio_reactive_dock),
        Key::AudioReactiveWidgets => b(c.audio_reactive_widgets),
        Key::IndepWidgets => b(c.indep_widgets),
        Key::DynWallEnabled => b(c.dyn_wall_enabled),
        Key::TrackerEnabled => b(c.tracker_enabled),
        Key::MbShowCpu => b(c.mb_show_cpu),
        Key::MbShowRam => b(c.mb_show_ram),
        Key::MbShowStorage => b(c.mb_show_storage),
        Key::MbShowWorldClock => b(c.mb_show_world_clock),
        Key::WindowDots => b(c.window_dots),
        Key::ClickCycles => b(c.click_cycles),
        Key::MenuBarFullscreen => b(c.menu_bar_fullscreen),
        Key::MenuBarNowPlaying => b(c.menu_bar_now_playing),
        Key::MenuBarNotifBell => b(c.menu_bar_notif_bell),
        Key::MenuBarAutoHide => b(c.menu_bar_auto_hide),
        Key::MenuBarShowSearch => b(c.menu_bar_show_search),
        Key::MenuBarShowApps => b(c.menu_bar_show_apps),
        Key::MenuBarPrivacyDots => b(c.menu_bar_privacy_dots),
        Key::DockDnd => b(c.dock_dnd),
        Key::DockIntelliHide => b(c.dock_intelli_hide),
        Key::DockTint => config::TINTS.iter().position(|l| *l == c.dock_tint).unwrap_or(0) as f64,
        Key::DockTintColor => config::TINT_COLORS.iter().position(|(n, _)| n.eq_ignore_ascii_case(&c.dock_tint_color)).map_or(TINT_CUSTOM as f64, |i| i as f64),
        Key::DockTintStrength => c.dock_tint_strength,
        Key::DockGap => c.dock_gap,
        Key::DockRadius => c.dock_radius,
        Key::DockOpacity => c.dock_opacity,
        Key::DockIconGap => c.dock_icon_gap,
        Key::Snow => b(c.snow),
        Key::AutoHide => b(c.auto_hide),
        Key::Recents => b(c.show_recents),
        Key::WindowFan => b(c.window_fan),
        Key::Downloads => b(c.downloads_stack),
        Key::Batteries => b(c.dock_batteries),
        Key::Tiles => b(c.icon_tiles),
        Key::Badges => b(c.badges),
        Key::HideTaskbar => b(c.hide_taskbar),
        Key::MenuBar => b(c.menu_bar),
        Key::Widgets => b(c.desktop_widgets),
        Key::Switcher => b(c.app_switcher),
        Key::ThisScreen => b(c.switcher_this_screen),
        Key::PerWindow => b(c.switcher_per_window),
        Key::AltBacktick => b(c.alt_backtick),
        Key::WinSpotlight => b(c.win_spotlight),
        Key::SpotlightHotkey => b(c.spotlight_hotkey),
        Key::BatteryPct => b(c.battery_percent),
        Key::SecondaryDocks => b(c.secondary_docks),
        Key::AiUsage => b(c.ai_usage),
        Key::ClaudeOAuth => b(c.claude_usage_oauth),
        Key::TrayIcons => b(c.tray_icons),
        Key::MenuBarSolid => b(c.menu_bar_solid),
        Key::Genie => b(c.genie),
        Key::ReduceMotion => b(c.reduce_motion),
        Key::LiveGlass => b(c.live_glass),
        Key::DockBlur => b(c.dock_blur_over_windows),
        Key::LaunchBounce => b(c.launch_bounce),
        Key::BounceUntilOpened => b(c.attention_repeat),
    }
}

fn note_h(ui: &Ui, s: &str, w: f32) -> f32 {
    let lines = ui.wrapped_lines(s, 10.5, 400, w - 2.0 * INSET);
    lines.len() as f32 * ui.line_h(10.5, 400) + 12.0
}

const ALL: [Key; 99] = [
    Key::IconSize, Key::Magnify, Key::AutoHide, Key::Recents, Key::WindowFan, Key::Downloads, Key::Batteries, Key::Tiles, Key::Badges,
    Key::HideTaskbar, Key::MenuBar, Key::Widgets, Key::Switcher, Key::ThisScreen, Key::PerWindow, Key::AltBacktick, Key::WinSpotlight, Key::SpotlightHotkey, Key::BatteryPct, Key::AiUsage, Key::ClaudeOAuth,
    Key::TrayIcons, Key::SecondaryDocks, Key::Genie, Key::GenieMs, Key::MagnifySpeed, Key::HideDelay, Key::HideSpeed, Key::ReduceMotion,
    Key::Language, Key::InterfaceFont, Key::LaunchpadStyle, Key::Seasonal, Key::Snow, Key::LiveGlass, Key::DockBlur, Key::LaunchBounce, Key::BounceUntilOpened,
    Key::DockTint, Key::DockTintColor, Key::DockTintStrength, Key::DockGap, Key::DockRadius, Key::DockOpacity, Key::DockIconGap, Key::DockDnd, Key::DockIntelliHide, Key::DockPosition, Key::MenuBarSolid,
    Key::FullscreenReveal, Key::WindowPreview, Key::WindowDots, Key::ClickCycles, Key::MenuBarFullscreen, Key::MenuBarNowPlaying, Key::MenuBarNotifBell,
    Key::MenuBarAutoHide, Key::MenuBarShowSearch, Key::MenuBarShowApps, Key::MenuBarPrivacyDots,
    Key::FsHideDock, Key::FsKeepAvailable, Key::FsAutoRestore, Key::FsSeparateGames, Key::PerfMode, Key::DisableBlur, Key::DisableTransparency,
    Key::AnimIntensity, Key::ClipEnabled, Key::ClipRetention, Key::HotTL, Key::HotTR, Key::HotBL, Key::HotBR, Key::HotDelayMs,
    Key::AutoGamingProfile, Key::HkNotes, Key::HkClipboard, Key::HkCc,
    Key::HkMedia, Key::GlassPreset, Key::GlassReflection, Key::GlassBorder, Key::GlassShadow,
    Key::AudioReactiveIsland, Key::AudioReactiveDock, Key::AudioReactiveWidgets, Key::AudioVizStyle, Key::AudioReactiveIntensity,
    Key::IndepWidgets, Key::DynWallEnabled, Key::DynWallMins, Key::DynWallMode, Key::TrackerEnabled,
    Key::MbShowCpu, Key::MbShowRam, Key::MbShowStorage, Key::MbShowWorldClock, Key::MbSpacing,
];

fn id_of(k: Key) -> u32 { ALL.iter().position(|&x| x == k).unwrap_or(0) as u32 + 1 }

const KNOB: f32 = 9.0;

pub(crate) fn slider(ui: &mut Ui, id: u32, x: f32, y: f32, w: f32, f: f32) {
    ui.hit(id, x, y - 6.0, w, 2.0 * KNOB + 12.0);
    let cy = y + KNOB;
    ui.fill(x, cy - 2.0, w, 4.0, 2.0, white(0x33));
    let kx = x + w * f;
    ui.fill(x, cy - 2.0, (kx - x).max(4.0), 4.0, 2.0, (ACCENT.0, ACCENT.1, ACCENT.2, 255));
    let kx = kx.clamp(x + KNOB, x + w - KNOB);
    ui.circle(kx, cy + 1.0, KNOB, (0, 0, 0, 0x40));
    ui.circle(kx, cy, KNOB, white(255));
}

pub(crate) fn button(ui: &mut Ui, id: u32, x: f32, y: f32, w: f32, text: &str, primary: bool) {
    let hov = ui.hit(id, x, y, w, 28.0);
    let fill = match (primary, hov) {
        (true, false) => (ACCENT.0, ACCENT.1, ACCENT.2, 255),
        (true, true) => (0x30, 0x98, 0xFF, 255),
        (false, false) => white(0x1C),
        (false, true) => white(0x2A),
    };
    ui.fill(x, y, w, 28.0, 7.0, fill);
    ui.text_centre(x + w / 2.0, y + 14.0, text, 11.5, 500, white(0xF2));
}

pub(crate) fn button_red(ui: &mut Ui, id: u32, x: f32, y: f32, w: f32, text: &str) {
    let hov = ui.hit(id, x, y, w, 28.0);
    ui.fill(x, y, w, 28.0, 7.0, if hov { (0xFF, 0x4D, 0x45, 255) } else { (0xE5, 0x3E, 0x36, 255) });
    ui.text_centre(x + w / 2.0, y + 14.0, text, 11.5, 500, white(0xFF));
}

pub(crate) fn traffic_lights(ui: &mut Ui, cy: f32) {
    const R: f32 = 6.0;
    const STEP: f32 = 20.0;
    let x0 = 2.0 + R;
    let over: Vec<bool> = (0..3).map(|i| ui.hit(ID_CLOSE + i, x0 + i as f32 * STEP - R - 2.0, cy - R - 3.0, 2.0 * R + 4.0, 2.0 * R + 6.0)).collect();
    let hov = over.iter().any(|&h| h);
    let colors = [(0xFF, 0x5F, 0x57, 255), (0xFE, 0xBC, 0x2E, 255), (0x28, 0xC8, 0x40, 255)];
    let mark = (0x4D, 0x00, 0x00, 0xCC);
    for (i, c) in colors.iter().enumerate() {
        let cx = x0 + i as f32 * STEP;
        ui.circle(cx, cy, R, *c);
        if !hov { continue; }
        let d = 2.6;
        match i {
            0 => { ui.line(cx - d, cy - d, cx + d, cy + d, 1.2, mark); ui.line(cx - d, cy + d, cx + d, cy - d, 1.2, mark); }
            1 => ui.line(cx - 3.2, cy, cx + 3.2, cy, 1.2, mark),
            _ => { ui.line(cx - 3.2, cy, cx + 3.2, cy, 1.2, mark); ui.line(cx, cy - 3.2, cx, cy + 3.2, 1.2, mark); }
        }
    }
}

impl Content for Settings {
    fn width(&self) -> f32 { W }
    fn padding(&self) -> (f32, f32) { (20.0, 14.0) }
    fn drag_area(&self, _x: f32, y: f32) -> bool { y < TITLE_H + 4.0 }
    fn redraw_on_move(&self) -> bool { false }
    fn period_ms(&self) -> u32 { if self.pane == 4 || self.pane == 14 { 1500 } else { 0 } }
    fn char(&mut self, c: char) -> Cmd {
        if c == '\u{08}' { self.search.pop(); }
        else if !c.is_control() && self.search.chars().count() < 32 { self.search.push(c); }
        Cmd::None
    }
    fn key(&mut self, vk: u32) -> Cmd {
        if vk == 0x1B {
            if !self.search.is_empty() { self.search.clear(); return Cmd::None; }
            return Cmd::Close;
        }
        Cmd::None
    }

    fn draw(&mut self, ui: &mut Ui) -> f32 {
        let cw = ui.w;
        traffic_lights(ui, TITLE_H / 2.0);
        let ver = crate::update::DISPLAY_VERSION;
        let vw = ui.text_w(ver, 11.5, 500);
        ui.text_mid(cw - vw, TITLE_H / 2.0, ver, 11.5, 500, white(0x78), 0.0);

        let top = TITLE_H + 10.0;
        ui.fill(0.0, top, SIDE_W, 24.0, 7.0, white(0x16));
        ui.glyph(11.0, top + 12.0, '\u{E721}', 10.0, white(0x80));
        if self.search.is_empty() {
            ui.text_mid(23.0, top + 12.0, t("Search settings…"), 11.0, 400, white(0x66), SIDE_W - 30.0);
        } else {
            ui.text_mid(23.0, top + 12.0, &self.search, 11.0, 500, white(0xF0), SIDE_W - 42.0);
            ui.hit(ID_SEARCH_CLEAR, SIDE_W - 22.0, top, 22.0, 24.0);
            ui.text_centre(SIDE_W - 11.0, top + 12.0, "×", 12.0, 500, white(0x99));
        }

        // 19 panes at 22 px pitch = 418 px (generous breathing room inside 680 px height)
        let mut sy = top + 30.0;
        for (i, &(name, icon, (r, g, b))) in PANES.iter().enumerate() {
            let hov = ui.hit(ID_PANE + i as u32, 0.0, sy, SIDE_W, 21.0);
            let sel = self.search.is_empty() && i == self.pane;
            if sel { ui.fill(0.0, sy, SIDE_W, 21.0, 5.5, (ACCENT.0, ACCENT.1, ACCENT.2, 255)); }
            else if hov { ui.fill(0.0, sy, SIDE_W, 21.0, 5.5, white(0x14)); }
            ui.fill(5.0, sy + 3.0, 15.0, 15.0, 4.0, (r, g, b, 255));
            ui.glyph(12.5, sy + 10.5, icon, 8.5, white(0xFF));
            ui.text_mid(26.0, sy + 10.5, t(name), 11.0, if sel { 600 } else { 400 }, white(if sel { 0xFF } else { 0xE0 }), SIDE_W - 30.0);
            sy += 22.0;
        }

        let due = self.restart_due();
        let bottom = top + PANE_H;
        if due {
            let msg = t("Restart MacDock to apply startup changes.");
            let mh = ui.wrapped_lines(msg, 10.5, 400, SIDE_W - 8.0).len() as f32 * ui.line_h(10.5, 400);
            ui.text_wrap(4.0, bottom - 34.0 - mh - 6.0, msg, 10.5, 400, white(0xD9), SIDE_W - 8.0);
            button(ui, ID_RESTART, 0.0, bottom - 28.0, SIDE_W, t("Restart MacDock"), true);
        }

        let x = SIDE_W + COL_GAP;
        let pw = cw - x;

        if !self.search.trim().is_empty() {
            let q = self.search.trim().to_ascii_lowercase();
            ui.text(x + 4.0, top - 2.0, &format!("Search: \"{}\"", self.search.trim()), 18.0, 700, white(0xF2), pw);
            let mut y = top + 28.0;
            let mut matches: Vec<Row> = Vec::new();
            for p in 0..PANES.len() {
                for (_, rows) in pane_groups(p, &self.cfg) {
                    for r in rows {
                        let hit = match r {
                            Row::Switch(_, l) | Row::Slider(_, l, _, _) | Row::Choice(_, l, _) | Row::Menu(_, l, _) | Row::Swatches(_, l) => {
                                l.to_ascii_lowercase().contains(&q) || PANES[p].0.to_ascii_lowercase().contains(&q)
                            }
                            Row::Dropdown(Key::Language) => "language".contains(&q),
                            Row::Dropdown(Key::InterfaceFont) => "font".contains(&q),
                            _ => false,
                        };
                        if hit && matches.len() < 11 { matches.push(r); }
                    }
                }
            }
            if matches.is_empty() {
                ui.fill(x, y, pw, 50.0, 10.0, white(0x0E));
                ui.text_mid(x + INSET, y + 25.0, t("No matching settings found."), 12.0, 400, white(0x88), pw - 24.0);
                y += 60.0;
            } else {
                y = self.group(ui, x, y, pw, "Matching Settings", &matches) + 12.0;
            }
            return y.max(bottom);
        }

        ui.text(x + 4.0, top - 2.0, t(PANES[self.pane].0), 18.5, 700, white(0xF2), 0.0);
        let mut y = top + 30.0;
        let groups = pane_groups(self.pane, &self.cfg.clone());
        for (title, rows) in groups {
            y = self.group(ui, x, y, pw, title, &rows) + 12.0;
        }
        let bw = (pw - 10.0) / 2.0;
        match self.pane {
            0 => {
                button(ui, ID_RESTART, x, y, bw, t("Restart MacDock"), due);
                button(ui, ID_CONFIG, x + bw + 10.0, y, bw, t("Open config.json"), false);
                y += 36.0;
                button(ui, ID_EXPORT, x, y, bw, t("Export Backup…"), false);
                button(ui, ID_IMPORT, x + bw + 10.0, y, bw, t("Import Backup…"), false);
                y += 36.0;
                button(ui, ID_RESTORE_TB, x, y, bw, t("Restore Windows Taskbar"), false);
                if self.confirm_reset { button_red(ui, ID_RESET_ALL, x + bw + 10.0, y, bw, t("Click again to reset")); }
                else { button(ui, ID_RESET_ALL, x + bw + 10.0, y, bw, t("Reset to Defaults"), false); }
                y += 38.0;
            }
            4 => {
                button(ui, ID_NOTES_OPEN, x, y, pw, t("Open Quick Notes… (Ctrl+Alt+N)"), true);
                y += 38.0;
                y = self.draw_battery_card(ui, x, y, pw);
            }
            5 => { y = self.draw_widget_manager(ui, x, y, pw); }
            7 => { button(ui, ID_RESET, x, y, bw, t("Reset Performance"), false); y += 36.0; }
            9 => { y = self.draw_clipboard_pane(ui, x, y, pw); }
            11 => { y = self.draw_audio_pane(ui, x, y, pw); }
            12 => { y = self.draw_workspaces_pane(ui, x, y, pw); }
            13 => {
                let folder_lbl = if self.cfg.dyn_wall_folder.is_empty() { "No folder selected".to_string() } else { self.cfg.dyn_wall_folder.clone() };
                ui.fill(x, y, pw, 32.0, 8.0, white(0x0E));
                ui.text_mid(x + INSET, y + 16.0, &folder_lbl, 11.0, 400, white(0xCC), pw - 24.0);
                y += 40.0;
                let b3 = (pw - 12.0) / 3.0;
                button(ui, ID_WALL_FOLDER, x, y, b3, "Choose Folder…", true);
                button(ui, ID_WALL_NEXT, x + b3 + 6.0, y, b3, "Switch Now", false);
                button(ui, ID_WALL_PAUSE, x + 2.0 * (b3 + 6.0), y, b3, if crate::dyn_wallpaper::is_paused() { "Resume" } else { "Pause" }, false);
                y += 36.0;
                button(ui, ID_WALL_RESTORE, x, y, pw, "Restore Previous Wallpaper", false);
                y += 38.0;
            }
            14 => { y = self.draw_tracker_pane(ui, x, y, pw); }
            15 => { y = self.draw_monitors_pane(ui, x, y, pw); }
            16 => {
                let bw2 = (pw - 10.0) / 2.0;
                button(ui, ID_UTIL_DROP, x, y, bw2, "Toggle File Drop Zone", true);
                button(ui, ID_NOTES_OPEN, x + bw2 + 10.0, y, bw2, "Open Quick Notes", false);
                y += 36.0;
                button(ui, ID_UTIL_CALC, x, y, bw2, "Floating Calculator", false);
                button(ui, ID_UTIL_PICK, x + bw2 + 10.0, y, bw2, "Colour Picker → Hex", false);
                y += 36.0;
                button(ui, ID_UTIL_SHOT, x, y, bw2, "Screenshot Tool (Win+Shift+S)", false);
                button(ui, ID_UTIL_REC, x + bw2 + 10.0, y, bw2, "Screen Recorder (Win+Alt+R)", false);
                y += 36.0;
                button(ui, ID_UTIL_BIN, x, y, bw2, "Open Recycle Bin", false);
                y += 38.0;
            }
            17 => { y = self.draw_hotkeys_status(ui, x, y, pw); }
            18 => { y = self.draw_about_pane(ui, x, y, pw); }
            _ => {}
        }
        y.max(bottom)
    }

    fn press(&mut self, id: u32, fx: f32) { self.slide(id, fx, false); }
    fn drag(&mut self, id: u32, fx: f32) { self.slide(id, fx, false); }
    fn release(&mut self, id: u32, fx: f32) { self.slide(id, fx, true); }

    fn click_at(&mut self, id: u32, fx: f32, owner: HWND, anchor: (i32, i32)) -> Cmd {
        let (key, options): (Key, Vec<&str>) = match id {
            ID_LANGUAGE => (Key::Language, LANGUAGES.iter().map(|&(_, name)| t(name)).collect()),
            ID_DOCK_POS => (Key::DockPosition, POS_NAMES.iter().copied().map(t).collect()),
            ID_FONT => (Key::InterfaceFont, (0..crate::gfx::interface_fonts().len()).map(font_name).collect()),
            _ if id == ID_CHOICE + 10 * CHOICES.iter().position(|&k| k == Key::DockTintColor).unwrap() as u32 + TINT_CUSTOM as u32 => {
                if let Some(rgb) = pick_colour(owner, config::tint_rgb(&self.cfg.dock_tint_color).unwrap_or((10, 132, 255))) {
                    self.set(Key::DockTintColor, CUSTOM_RGB + ((rgb.0 as u32) << 16 | (rgb.1 as u32) << 8 | rgb.2 as u32) as f64, true);
                }
                return Cmd::None;
            }
            _ => return self.click(id, fx),
        };
        let selected = self.value(key) as usize;
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return Cmd::None };
            for (index, name) in options.iter().enumerate() {
                let label = crate::shell::wide(name);
                let flags = if index == selected { MF_STRING | MF_CHECKED } else { MF_STRING };
                if AppendMenuW(menu, flags, index + 1, PCWSTR(label.as_ptr())).is_err() {
                    let _ = DestroyMenu(menu);
                    return Cmd::None;
                }
            }
            let mut flags = TPM_RETURNCMD | TPM_NONOTIFY;
            let mut y = anchor.1;
            if id == ID_FONT {
                let dpi = GetDpiForWindow(owner).max(96);
                let monitor = MonitorFromPoint(POINT { x: anchor.0, y }, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                let height = if GetMonitorInfoW(monitor, &mut mi).as_bool() {
                    let (edge, height, upwards) = font_menu_layout(y, mi.rcWork.top, mi.rcWork.bottom, dpi);
                    y = edge;
                    if upwards { flags |= TPM_BOTTOMALIGN; }
                    height
                } else { 280 * dpi / 96 };
                let info = MENUINFO { cbSize: std::mem::size_of::<MENUINFO>() as u32, fMask: MIM_MAXHEIGHT, cyMax: height, ..Default::default() };
                if SetMenuInfo(menu, &info).is_err() {
                    let _ = DestroyMenu(menu);
                    return Cmd::None;
                }
            }
            let choice = TrackPopupMenu(menu, flags, anchor.0, y, 0, owner, None).0;
            let _ = DestroyMenu(menu);
            if choice > 0 { self.set(key, (choice - 1) as f64, true); }
        }
        Cmd::None
    }

    fn click(&mut self, id: u32, _fx: f32) -> Cmd {
        let confirming = std::mem::take(&mut self.confirm_reset);
        match id {
            ID_RESET_ALL if !confirming => self.confirm_reset = true,
            ID_RESET_ALL => {
                for (k, v) in defaults_differing(&self.cfg) { apply(&mut self.cfg, k, v); }
                crate::i18n::set(&self.cfg.language);
                push(Ev::Settings(Change::ResetAll));
            }
            ID_CLOSE => return Cmd::Close,
            ID_MIN => return Cmd::Minimize,
            ID_ZOOM => return Cmd::Zoom,
            ID_RESTART => push(Ev::Settings(Change::Restart)),
            ID_SEARCH_CLEAR => self.search.clear(),
            _ if (ID_PANE..ID_PANE + PANES.len() as u32).contains(&id) => {
                self.search.clear();
                self.set_pane((id - ID_PANE) as usize);
            }
            ID_CONFIG => push(Ev::Settings(Change::OpenConfig)),
            ID_EXPORT => push(Ev::Settings(Change::ExportConfig)),
            ID_IMPORT => push(Ev::Settings(Change::ImportConfig)),
            ID_RESTORE_TB => push(Ev::Settings(Change::RestoreTaskbar)),
            ID_CHECK_UPD => push(Ev::Settings(Change::CheckUpdates)),
            ID_NOTES_OPEN => push(Ev::Settings(Change::OpenNotes)),
            ID_UTIL_DROP => push(Ev::Settings(Change::ToggleDropZone)),
            ID_UTIL_CALC => push(Ev::Settings(Change::OpenCalc)),
            ID_UTIL_PICK => push(Ev::Settings(Change::PickColourClip)),
            ID_UTIL_SHOT => crate::menubar::key(&[0x5B, 0x10, b'S']),
            ID_UTIL_REC => crate::menubar::key(&[0x5B, 0x12, b'R']),
            ID_UTIL_BIN => crate::shell::launch("shell:RecycleBinFolder"),
            ID_CLIP_SPOT => push(Ev::Settings(Change::OpenClipboardInSpotlight)),
            ID_CLIP_CLEAR => crate::spotlight::clear_clipboard(true),
            ID_CLIP_CLEAR_ALL => crate::spotlight::clear_clipboard(false),
            ID_AUDIO_REFRESH => self.audio_sessions = crate::audio_mixer::list_sessions(),
            ID_WALL_FOLDER => push(Ev::Settings(Change::PickWallFolder)),
            ID_WALL_NEXT => push(Ev::Settings(Change::WallNext)),
            ID_WALL_PAUSE => crate::dyn_wallpaper::set_paused(!crate::dyn_wallpaper::is_paused()),
            ID_WALL_RESTORE => push(Ev::Settings(Change::WallRestore)),
            ID_TRK_PAUSE => crate::app_tracker::set_paused(!crate::app_tracker::is_paused()),
            ID_TRK_CLEAR => crate::app_tracker::clear_history(),
            ID_WG_EXPORT => push(Ev::Settings(Change::ExportWidgets)),
            ID_WG_IMPORT => push(Ev::Settings(Change::ImportWidgets)),
            ID_WG_RESET => crate::indep_widgets::restore_defaults(),
            ID_RESCUE_WG => push(Ev::Settings(Change::RescueWidgets)),
            ID_MON_SAVE => push(Ev::Settings(Change::SaveMonProfile("default".into()))),
            ID_MON_APPLY => push(Ev::Settings(Change::ApplyMonProfile("default".into()))),
            ID_WIN_NEXTMON => push(Ev::Settings(Change::MoveWinNextMon)),
            ID_WIN_TOP => push(Ev::Settings(Change::ToggleWinTop)),
            ID_WIN_MINALL => push(Ev::Settings(Change::MinimizeAllWins)),
            _ if (ID_SNAP..ID_SNAP + 6).contains(&id) => push(Ev::Settings(Change::SnapWin((id - ID_SNAP) as u8))),
            _ if (ID_WG_ADD..ID_WG_ADD + crate::indep_widgets::WIDGET_LIB.len() as u32).contains(&id) => {
                let kind = crate::indep_widgets::WIDGET_LIB[(id - ID_WG_ADD) as usize].0;
                crate::indep_widgets::add_widget(kind);
            }
            _ if (ID_WG_VIS..ID_WG_VIS + 20).contains(&id) => {
                if let Some(wg) = crate::indep_widgets::list_configs().get((id - ID_WG_VIS) as usize) {
                    crate::indep_widgets::toggle_visible(wg.id);
                }
            }
            _ if (ID_WG_LOCK..ID_WG_LOCK + 20).contains(&id) => {
                if let Some(wg) = crate::indep_widgets::list_configs().get((id - ID_WG_LOCK) as usize) {
                    crate::indep_widgets::toggle_lock(wg.id);
                }
            }
            _ if (ID_WG_DUP..ID_WG_DUP + 20).contains(&id) => {
                if let Some(wg) = crate::indep_widgets::list_configs().get((id - ID_WG_DUP) as usize) {
                    crate::indep_widgets::duplicate_widget(wg.id);
                }
            }
            _ if (ID_WG_DEL..ID_WG_DEL + 20).contains(&id) => {
                if let Some(wg) = crate::indep_widgets::list_configs().get((id - ID_WG_DEL) as usize) {
                    crate::indep_widgets::remove_widget(wg.id);
                }
            }
            _ if (ID_WS_RESTORE..ID_WS_RESTORE + 4).contains(&id) => {
                let name = crate::workspaces::PRESETS[(id - ID_WS_RESTORE) as usize].to_string();
                push(Ev::Settings(Change::RestoreWorkspace(name)));
            }
            _ if (ID_WS_SAVE..ID_WS_SAVE + 4).contains(&id) => {
                let name = crate::workspaces::PRESETS[(id - ID_WS_SAVE) as usize].to_string();
                push(Ev::Settings(Change::SaveWorkspace(name)));
            }
            _ if (ID_CLIP_COPY..ID_CLIP_COPY + 50).contains(&id) => {
                if let Some((txt, _)) = crate::spotlight::clipboard_entries().get((id - ID_CLIP_COPY) as usize) { crate::shell::copy_text(txt); }
            }
            _ if (ID_CLIP_PIN..ID_CLIP_PIN + 50).contains(&id) => crate::spotlight::pin_clipboard((id - ID_CLIP_PIN) as usize),
            _ if (ID_CLIP_DEL..ID_CLIP_DEL + 50).contains(&id) => crate::spotlight::remove_clipboard((id - ID_CLIP_DEL) as usize),
            _ if (ID_AUDIO_MUTE..ID_AUDIO_MUTE + 20).contains(&id) => {
                let i = (id - ID_AUDIO_MUTE) as usize;
                if let Some(s) = self.audio_sessions.get_mut(i) { s.muted = !s.muted; crate::audio_mixer::set_app_mute(s.pid, s.muted); }
            }
            _ if (ID_PROFILE_APPLY..ID_PROFILE_APPLY + 4).contains(&id) => {
                let name = config::PROFILES[(id - ID_PROFILE_APPLY) as usize].to_string();
                crate::profiles::apply(&name, &mut self.cfg);
                push(Ev::Settings(Change::ApplyProfile(name)));
            }
            _ if (ID_PROFILE_SAVE..ID_PROFILE_SAVE + 4).contains(&id) => {
                let name = config::PROFILES[(id - ID_PROFILE_SAVE) as usize].to_string();
                crate::profiles::save_current(&name, &self.cfg);
                push(Ev::Settings(Change::SaveProfile(name)));
            }
            ID_WIDGETS => push(Ev::Settings(Change::EditWidgets(usize::MAX))),
            ID_RESET => { reset_animations(&mut self.cfg); push(Ev::Settings(Change::ResetAnimations)); }
            _ if (ID_CHOICE..ID_CHOICE + 10 * CHOICES.len() as u32).contains(&id) => {
                let offset = id - ID_CHOICE;
                self.set(CHOICES[(offset / 10) as usize], (offset % 10) as f64, true);
            }
            _ => {
                if let Some(k) = Self::key_of(id).filter(|&k| Self::range(k).is_none()) {
                    let v = if self.value(k) >= 0.5 { 0.0 } else { 1.0 };
                    self.set(k, v, true);
                }
            }
        }
        Cmd::None
    }
}

fn app_icon() -> Option<std::sync::Arc<tiny_skia::Pixmap>> {
    static ICON: std::sync::OnceLock<Option<std::sync::Arc<tiny_skia::Pixmap>>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        const BYTES: &[u8] = include_bytes!("../assets/macdock_icon.png");
        crate::gfx::image_bytes(BYTES, 128).map(std::sync::Arc::new)
    })
    .clone()
}

fn pick_colour(owner: HWND, start: (u8, u8, u8)) -> Option<(u8, u8, u8)> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
    thread_local! {
        static SLOTS: std::cell::RefCell<[COLORREF; 16]> = const { std::cell::RefCell::new([COLORREF(0xFFFFFF); 16]) };
    }
    let bgr = |(r, g, b): (u8, u8, u8)| COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16);
    SLOTS.with(|slots| {
        let mut slots = slots.borrow_mut();
        let mut cc = CHOOSECOLORW {
            lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner,
            rgbResult: bgr(start),
            lpCustColors: slots.as_mut_ptr(),
            Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
            ..Default::default()
        };
        unsafe { ChooseColorW(&mut cc) }.as_bool().then(|| {
            let c = cc.rgbResult.0;
            ((c & 0xFF) as u8, (c >> 8 & 0xFF) as u8, (c >> 16 & 0xFF) as u8)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_an_id() {
        for (i, k) in ALL.iter().enumerate() {
            assert_eq!(id_of(*k), i as u32 + 1);
            assert_eq!(Settings::key_of(i as u32 + 1), Some(*k));
        }
        assert!(ALL.len() < ID_RESTART as usize);
    }

    #[test]
    fn reset_all_brings_every_setting_back() {
        let mut c = Config::default();
        assert!(defaults_differing(&c).is_empty());
        apply(&mut c, Key::IconSize, 80.0);
        apply(&mut c, Key::GlassPreset, 3.0);
        apply(&mut c, Key::ReduceMotion, 1.0);
        let diff = defaults_differing(&c);
        assert_eq!(diff.len(), 3);
        for (k, v) in diff { apply(&mut c, k, v); }
        assert!(defaults_differing(&c).is_empty());
    }

    #[test]
    fn no_antigravity_pane_exists() {
        assert!(!PANES.iter().any(|p| p.0.to_ascii_lowercase().contains("antigravity")));
    }

    #[test]
    #[ignore]
    fn snapshot() {
        for (pane, file) in [(1, "settings_v07_glass"), (5, "settings_v07_widgets"), (8, "settings_v07_island"), (12, "settings_v07_workspaces"), (18, "settings_v07_about")] {
            crate::i18n::set("en");
            let mut s = Settings::new(&Config::default());
            s.set_pane(pane);
            let (w, h, px) = crate::flyout::snapshot(&mut s, 1.25);
            let path = format!(r"{}\target\{file}.png", env!("CARGO_MANIFEST_DIR"));
            assert!(crate::gfx::save_png(&path, w, h, &px));
        }
    }
}
