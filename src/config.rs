//! %APPDATA%\MacDock\config.json, shared with the C# build (same keys, same defaults as Config.cs).

use serde_json::{json, Map, Value};

#[derive(Clone)]
pub struct Config {
    pub pinned: Vec<String>,
    pub icon_size: f64,
    pub magnify: f64,
    /// Gap between the dock and the screen edge it sits on, in DIPs (0: the plate touches the edge).
    pub dock_gap: f64,
    /// Which screen edge the dock sits on: "left", "bottom" or "right".
    pub dock_position: String,
    pub hide_taskbar: bool,
    pub menu_bar: bool,
    pub genie: bool,
    /// Put every app icon on a macOS-style squircle tile.
    pub icon_tiles: bool,
    /// Slide the dock away until the pointer touches the bottom edge (no space reserved for it).
    pub auto_hide: bool,
    /// Red unread badges from window titles and Action Center toasts.
    pub badges: bool,
    /// Host the notification-area icons behind a ^ item in the menu bar.
    pub tray_icons: bool,
    /// A maximized window under the menu bar turns the bar solid (dark or light by theme), as macOS does; off keeps
    /// the bar as it is over every window.
    pub menu_bar_solid: bool,
    /// Claude Code / Codex token burn and limits in the menu bar, read from their local logs.
    pub ai_usage: bool,
    /// Tokens per 5-hour Claude block that count as 100% (Claude Code logs no limit itself). None = no %.
    pub claude_limit_5h: Option<u64>,
    /// Ask Anthropic's usage endpoint (with Claude Code's own login) for Claude's real 5-hour / weekly limits.
    pub claude_usage_oauth: bool,
    /// Dock item key → image or exe the user picked as its icon (right-click → Change Icon…).
    pub icon_overrides: Map<String, Value>,
    /// Up to 3 apps that ran unpinned and quit, newest first, shown after a divider like macOS
    /// ({Key, Launch, Exe, Aumid, Name}).
    pub recent: Vec<Value>,
    pub show_recents: bool,
    /// Ask GitHub for a newer MacDock release at start and every 6 hours (nothing installs without a click).
    pub update_check: bool,
    /// Hovering an app with two or more windows fans their snapshots out above its icon.
    pub window_fan: bool,
    /// A tap of the Windows key opens Spotlight instead of Start.
    pub win_spotlight: bool,
    /// Alt+Space opens Spotlight. On by default as it always was; off leaves the key to launchers such as Flow Launcher.
    pub spotlight_hotkey: bool,
    /// Christmas touches (snow, festive dock dots, calendar countdown): "auto" (December only), "on", "off"
    pub seasonal: String,
    /// snow drifting through the menu bar while the Christmas theme is on
    pub snow: bool,
    /// A Downloads folder item before the Trash; click lists the newest files.
    pub downloads_stack: bool,
    /// A Batteries tile before Downloads: the charge of wireless mice, keyboards and headsets (wireless.rs).
    pub dock_batteries: bool,
    /// The battery percentage next to the battery icon (off like macOS; still shown at 20% or less).
    pub battery_percent: bool,
    /// Show a dock on secondary monitors, in addition to the primary monitor.
    pub secondary_docks: bool,
    /// macOS-style widgets on the desktop (clock, date, battery, system).
    pub desktop_widgets: bool,
    // the widget layout is its own "Widgets" object (widget_cfg.rs), written by the widget window
    /// macOS-style Alt+Tab: one icon per app in a frosted panel (replaces the Windows switcher).
    pub app_switcher: bool,
    /// Alt+Tab lists only the windows on the monitor it opens on (and the current virtual desktop always).
    pub switcher_this_screen: bool,
    /// Alt+Tab lists each window on its own (titled, in Z-order) instead of one icon per app.
    pub switcher_per_window: bool,
    /// Alt+` cycles through the windows of the app in front while the Alt+Tab switcher is on (Alt+Shift+` goes back).
    pub alt_backtick: bool,
    /// How long the Genie minimize takes, in ms (restoring takes a little less).
    pub genie_ms: f64,
    /// Multiplier on how fast icons grow and shrink under the pointer.
    pub magnify_speed: f64,
    /// How long a hidden dock lingers after the pointer leaves, in ms.
    pub hide_delay_ms: f64,
    /// Multiplier on how fast an auto-hiding dock slides in and out.
    pub hide_speed: f64,
    /// Snap instead of animating: magnification, auto-hide and a very short minimize.
    pub reduce_motion: bool,
    /// The dock's glass shows the app windows behind it, captured live (backdrop.rs). Off: the wallpaper only,
    /// for GPUs or drivers that struggle with window capture.
    pub live_glass: bool,
    /// Keep the live glass heavily frosted/blurred when sitting over app windows (#24).
    pub dock_blur_over_windows: bool,
    /// An app's icon bounces while it starts, as on macOS (#18: some want it still).
    pub launch_bounce: bool,
    /// An app asking for attention (a new message) keeps bouncing until it is opened, instead of five times (#32).
    pub attention_repeat: bool,
    /// A colour laid over the dock's glass: "none" (clear, the default), "auto" (dark in Windows dark mode,
    /// light otherwise), "dark", "light" or "color" (dock_tint_color).
    pub dock_tint: String,
    /// For "color": blue, purple, pink, orange, green, or any "#RRGGBB".
    pub dock_tint_color: String,
    /// How strong the tint is, 0 to 1.
    pub dock_tint_strength: f64,
    /// Interface language: "auto" (follow Windows), "en", "id" or "zh-CN".
    pub language: String,
    pub interface_font: String,
    /// All apps: "apps" (the macOS 26 Apps window, the default) or "classic" (the full-screen Launchpad).
    pub launchpad_style: String,
    /// While a full-screen app is in front (a browser in F11, a video, a borderless game), resting the pointer on
    /// the bottom edge slides the dock up over it, as on macOS. Off (the default): the dock stays away until that
    /// app leaves.
    pub fullscreen_reveal: bool,
    /// What hovering an app with several windows shows: "fan" (the hand of cards, the default) or "picker" (a row
    /// of live previews with titles and close buttons).
    pub window_preview: String,
    /// An app with two windows gets two running dots, with three or more three (off, the default: always one, as
    /// on macOS).
    pub window_dots: bool,
    /// Clicking the icon of the app in front goes to its next window when it has several (off, the default: the
    /// click minimizes them all, as it does for an app with one window).
    pub click_cycles: bool,
    /// The menu bar stays where it is, on top, while a full-screen app is in front (off, the default: it goes
    /// away with the dock until that app leaves). Exclusive full screen, which nothing can be drawn over, still
    /// sends it away.
    pub menu_bar_fullscreen: bool,
    /// Show the Dynamic Island Now Playing pill (mini album art + animated equalizer) in the menu bar center.
    pub menu_bar_now_playing: bool,
    /// Show a Notifications bell button in the menu bar that opens Windows Action Center (Win+N).
    pub menu_bar_notif_bell: bool,
    /// Dock plate corner radius in DIPs (PR #40).
    pub dock_radius: f64,
    /// Dock glass opacity, 0.25 to 1.0 (#41).
    pub dock_opacity: f64,
    /// Extra gap override between dock icons in DIPs (0 = auto 14% of icon size).
    pub dock_icon_gap: f64,
    /// Do Not Disturb: hide unread notification badges on the dock.
    pub dock_dnd: bool,
    /// Smart auto-hide (IntelliHide): hide the dock only when the active window overlaps it.
    pub dock_intelli_hide: bool,
    /// Auto-hide the menu bar when a window is maximized under it; reveal on top-edge hover.
    pub menu_bar_auto_hide: bool,
    /// Show the Spotlight search magnifier icon in the menu bar.
    pub menu_bar_show_search: bool,
    /// Show the Apps grid icon in the menu bar.
    pub menu_bar_show_apps: bool,
    /// Show orange/green privacy dots when microphone or camera is actively in use.
    pub menu_bar_privacy_dots: bool,
    // --- Fullscreen & Overlay behavior ---
    pub fs_hide_dock: bool,
    pub fs_keep_available: bool,
    pub fs_auto_restore: bool,
    pub fs_separate_games: bool,
    // --- Performance (low-end laptop friendly) ---
    pub perf_mode: String, // "low", "balanced", "high"
    pub disable_blur: bool,
    pub disable_transparency: bool,
    pub anim_intensity: f64, // 0.25..=1.0
    // --- Clipboard History ---
    pub clip_enabled: bool,
    pub clip_retention: u32, // 5..=50
    // --- Hot Corners ---
    pub hot_tl: String,
    pub hot_tr: String,
    pub hot_bl: String,
    pub hot_br: String,
    pub hot_delay_ms: u32,
    // --- Profiles ---
    pub active_profile: String, // "work", "gaming", "study", "minimal"
    pub auto_gaming_profile: bool,
    // --- Extra Custom Shortcuts ---
    pub hk_notes: bool,
    pub hk_clipboard: bool,
    pub hk_cc: bool,
    pub hk_media: bool,
    // --- Liquid Glass 2.0 ---
    pub glass_preset: String, // "liquid", "frosted", "clear", "solid"
    pub glass_reflection: f64,
    pub glass_border: f64,
    pub glass_shadow: f64,
    // --- Dynamic Island 2.0 & Audio Reactive ---
    pub media_preferred_app: String,
    pub audio_reactive_island: bool,
    pub audio_reactive_dock: bool,
    pub audio_reactive_widgets: bool,
    pub audio_viz_style: String, // "bars", "wave", "pulse"
    pub audio_reactive_intensity: f64,
    pub notch_style: String,   // "pill", "flush", "compact"
    pub notch_show_time: bool, // show -1:42 remaining time on the Dynamic Notch
    // --- Independent Desktop Widgets ---
    pub indep_widgets: bool,
    // --- Dynamic Wallpaper ---
    pub dyn_wall_enabled: bool,
    pub dyn_wall_folder: String,
    pub dyn_wall_mins: u32,
    pub dyn_wall_mode: String, // "slideshow", "time_of_day"
    // --- Application Time Tracker ---
    pub tracker_enabled: bool,
    // --- Menu Bar Pro ---
    pub mb_show_cpu: bool,
    pub mb_show_ram: bool,
    pub mb_show_storage: bool,
    pub mb_show_world_clock: bool,
    pub mb_spacing: f64,
    // --- Floating Drop Zone ---
    pub drop_zone_open: bool,
    // --- Automatic macOS Tahoe App Icon Transformation ---
    pub auto_transform_icons: bool,
    pub transform_fallback_icons: bool,
    /// Keys we don't know (written by a newer build) survive a save.
    extra: Map<String, Value>,
}

/// Allowed ranges (min, max) of the numeric settings.
pub const ICON_SIZE: (f64, f64) = (16.0, 128.0);
pub const MAGNIFY: (f64, f64) = (1.0, 3.0);
pub const GENIE_MS: (f64, f64) = (150.0, 1500.0);
pub const HIDE_DELAY_MS: (f64, f64) = (0.0, 2000.0);
pub const SPEED: (f64, f64) = (0.25, 4.0);
/// Settings slider range for the gap under the dock, in DIPs
pub const DOCK_GAP: (f64, f64) = (0.0, 24.0);
/// Settings slider range for the dock corner radius, in DIPs
pub const DOCK_RADIUS: (f64, f64) = (0.0, 36.0);
/// Settings slider range for the dock glass opacity
pub const DOCK_OPACITY: (f64, f64) = (0.25, 1.0);
/// Settings slider range for dock icon spacing (0 = auto)
pub const DOCK_ICON_GAP: (f64, f64) = (0.0, 16.0);
pub const ANIM_INTENSITY: (f64, f64) = (0.25, 1.0);
pub const PERF_MODES: [&str; 3] = ["low", "balanced", "high"];
pub const NOTCH_STYLES: [&str; 3] = ["pill", "flush", "compact"];
pub const HOT_ACTIONS: [&str; 6] = ["off", "desktop", "cc", "widgets", "switcher", "notes"];
pub const PROFILES: [&str; 4] = ["work", "gaming", "study", "minimal"];
pub const GLASS_PRESETS: [&str; 10] = [
    "liquid", "frosted", "clear", "solid", "obsidian", "aurora", "amber", "emerald", "rose",
    "slate",
];
pub const GLASS_PRESET_NAMES: [&str; 10] = [
    "Liquid Glass",
    "Frosted Glass",
    "Clear Glass",
    "Solid Minimal",
    "Obsidian Tint",
    "Aurora Iridescent",
    "Warm Amber",
    "Emerald Mist",
    "Rose Quartz",
    "Slate Graphite",
];

#[derive(Clone, Copy, Debug)]
pub struct GlassTheme {
    pub opacity_mult: f32,
    pub wash_top: (u8, u8, u8, u8),
    pub wash_bot: (u8, u8, u8, u8),
    pub rim: (u8, u8, u8),
    pub aurora: bool,
    pub opaque: bool,
}

/// Shared visual palette for all 10 Liquid Glass presets (Dock, Dynamic Notch, Settings preview).
pub fn glass_theme(preset: &str) -> GlassTheme {
    match preset {
        "frosted" => GlassTheme {
            opacity_mult: 0.92,
            wash_top: (0xF6, 0xF8, 0xFF, 0x36),
            wash_bot: (0xE2, 0xE8, 0xF4, 0x1E),
            rim: (0xFF, 0xFF, 0xFF),
            aurora: false,
            opaque: false,
        },
        "clear" => GlassTheme {
            opacity_mult: 0.72,
            wash_top: (0xFF, 0xFF, 0xFF, 0x14),
            wash_bot: (0xFF, 0xFF, 0xFF, 0x05),
            rim: (0xFF, 0xFF, 0xFF),
            aurora: false,
            opaque: false,
        },
        "solid" => GlassTheme {
            opacity_mult: 1.0,
            wash_top: (0x24, 0x24, 0x28, 0xF6),
            wash_bot: (0x1A, 0x1A, 0x1E, 0xF8),
            rim: (0xB0, 0xB4, 0xBC),
            aurora: false,
            opaque: true,
        },
        "obsidian" => GlassTheme {
            opacity_mult: 0.96,
            wash_top: (0x10, 0x16, 0x28, 0x86),
            wash_bot: (0x08, 0x0C, 0x18, 0xA6),
            rim: (0x78, 0xA6, 0xFF),
            aurora: false,
            opaque: false,
        },
        "aurora" => GlassTheme {
            opacity_mult: 0.88,
            wash_top: (0x28, 0x9C, 0xD8, 0x3C),
            wash_bot: (0x8A, 0x3C, 0xD6, 0x34),
            rim: (0x78, 0xEE, 0xFF),
            aurora: true,
            opaque: false,
        },
        "amber" => GlassTheme {
            opacity_mult: 0.90,
            wash_top: (0xFF, 0xB8, 0x62, 0x38),
            wash_bot: (0xC8, 0x68, 0x3A, 0x2C),
            rim: (0xFF, 0xD8, 0x9C),
            aurora: false,
            opaque: false,
        },
        "emerald" => GlassTheme {
            opacity_mult: 0.90,
            wash_top: (0x2C, 0xB8, 0x98, 0x38),
            wash_bot: (0x10, 0x5C, 0x54, 0x32),
            rim: (0x84, 0xF2, 0xCF),
            aurora: false,
            opaque: false,
        },
        "rose" => GlassTheme {
            opacity_mult: 0.90,
            wash_top: (0xFF, 0x8C, 0xB4, 0x38),
            wash_bot: (0xB6, 0x4C, 0x82, 0x2C),
            rim: (0xFF, 0xC6, 0xDC),
            aurora: false,
            opaque: false,
        },
        "slate" => GlassTheme {
            opacity_mult: 0.94,
            wash_top: (0x5C, 0x64, 0x74, 0x48),
            wash_bot: (0x2E, 0x34, 0x40, 0x54),
            rim: (0xCE, 0xD6, 0xE2),
            aurora: false,
            opaque: false,
        },
        _ => GlassTheme {
            opacity_mult: 1.0,
            wash_top: (0xFF, 0xFF, 0xFF, 0x20),
            wash_bot: (0xFF, 0xFF, 0xFF, 0x08),
            rim: (0xFF, 0xFF, 0xFF),
            aurora: false,
            opaque: false,
        },
    }
}

pub const SEASON_MODES: [&str; 14] = [
    "auto", "off", "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov",
    "dec",
];
pub const SEASON_MODE_NAMES: [&str; 14] = [
    "Auto (Current Month)",
    "Off",
    "January · Winter Frost",
    "February · Valentine Blossom",
    "March · Spring Sakura",
    "April · April Meadow",
    "May · Golden Breeze",
    "June · Summer Sun",
    "July · Firefly Nights",
    "August · Monsoon Rain",
    "September · Early Autumn",
    "October · Autumn Maple",
    "November · Harvest Lanterns",
    "December · Festive Holiday",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Season {
    Jan = 1,
    Feb = 2,
    Mar = 3,
    Apr = 4,
    May = 5,
    Jun = 6,
    Jul = 7,
    Aug = 8,
    Sep = 9,
    Oct = 10,
    Nov = 11,
    Dec = 12,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ParticleKind {
    Snow,
    HeartPetal,
    SakuraPetal,
    Firefly,
    Rain,
    MapleLeaf,
    Ember,
}

impl Season {
    pub fn from_month(m: u16) -> Self {
        match m {
            1 => Self::Jan,
            2 => Self::Feb,
            3 => Self::Mar,
            4 => Self::Apr,
            5 => Self::May,
            6 => Self::Jun,
            7 => Self::Jul,
            8 => Self::Aug,
            9 => Self::Sep,
            10 => Self::Oct,
            11 => Self::Nov,
            _ => Self::Dec,
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        match k {
            "jan" => Some(Self::Jan),
            "feb" => Some(Self::Feb),
            "mar" => Some(Self::Mar),
            "apr" => Some(Self::Apr),
            "may" => Some(Self::May),
            "jun" => Some(Self::Jun),
            "jul" => Some(Self::Jul),
            "aug" => Some(Self::Aug),
            "sep" => Some(Self::Sep),
            "oct" => Some(Self::Oct),
            "nov" => Some(Self::Nov),
            "dec" | "on" => Some(Self::Dec),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jan => "Winter Frost",
            Self::Feb => "Valentine Blossom",
            Self::Mar => "Spring Sakura",
            Self::Apr => "April Meadow",
            Self::May => "Golden Breeze",
            Self::Jun => "Summer Sun",
            Self::Jul => "Firefly Nights",
            Self::Aug => "Monsoon Rain",
            Self::Sep => "Early Autumn",
            Self::Oct => "Autumn Maple",
            Self::Nov => "Harvest Lanterns",
            Self::Dec => "Festive Holiday",
        }
    }

    pub fn particle(self) -> ParticleKind {
        match self {
            Self::Jan | Self::Dec => ParticleKind::Snow,
            Self::Feb => ParticleKind::HeartPetal,
            Self::Mar | Self::Apr => ParticleKind::SakuraPetal,
            Self::May | Self::Jun | Self::Jul => ParticleKind::Firefly,
            Self::Aug => ParticleKind::Rain,
            Self::Sep | Self::Oct => ParticleKind::MapleLeaf,
            Self::Nov => ParticleKind::Ember,
        }
    }

    pub fn has_snow_cap(self) -> bool {
        matches!(self, Self::Jan | Self::Dec)
    }

    /// Three RGB accent colours used for seasonal dock indicator lights & falling particles.
    pub fn palette(self) -> [(u8, u8, u8); 3] {
        match self {
            Self::Jan => [(0xA8, 0xDA, 0xFF), (0xFF, 0xFF, 0xFF), (0x72, 0xBF, 0xFF)],
            Self::Feb => [(0xFF, 0x4F, 0x7B), (0xFF, 0xB3, 0xC6), (0xFF, 0x75, 0x8F)],
            Self::Mar => [(0xFF, 0xB7, 0xCE), (0xFF, 0xE5, 0xEC), (0xFF, 0x8F, 0xAB)],
            Self::Apr => [(0xFF, 0xC8, 0xDD), (0xA8, 0xEC, 0xDC), (0xFF, 0xAF, 0xCC)],
            Self::May => [(0xFF, 0xF3, 0xB0), (0xD8, 0xFF, 0xC4), (0xFF, 0xFF, 0xFF)],
            Self::Jun => [(0xFF, 0xD1, 0x66), (0xFF, 0xF3, 0xB0), (0xFF, 0x9F, 0x1C)],
            Self::Jul => [(0xE9, 0xFF, 0x70), (0xFF, 0xD1, 0x66), (0x70, 0xE0, 0x40)],
            Self::Aug => [(0x8E, 0xCA, 0xE6), (0xCA, 0xF0, 0xF8), (0x48, 0xCA, 0xE4)],
            Self::Sep => [(0xF4, 0xA2, 0x61), (0xFF, 0xD1, 0x66), (0xE9, 0xC4, 0x6A)],
            Self::Oct => [(0xE7, 0x6F, 0x51), (0xD6, 0x28, 0x28), (0xF4, 0xA2, 0x61)],
            Self::Nov => [(0xFF, 0x9F, 0x1C), (0xFF, 0xBF, 0x69), (0xE7, 0x6F, 0x51)],
            Self::Dec => [(0xE8, 0x3A, 0x3A), (0x2E, 0xB8, 0x58), (0xF5, 0xC4, 0x40)],
        }
    }
}

pub const VIZ_STYLES: [&str; 3] = ["bars", "wave", "pulse"];
pub const WALL_MODES: [&str; 2] = ["slideshow", "time_of_day"];

/// `DockPosition` values, in the order Settings shows them.
pub const POSITIONS: [&str; 3] = ["left", "bottom", "right"];

/// Screen edge the dock sits on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockEdge {
    Left,
    Bottom,
    Right,
}

impl DockEdge {
    pub fn parse(s: &str) -> Self {
        match s {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Bottom,
        }
    }

    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Bottom => "bottom",
            Self::Right => "right",
        }
    }

    /// Icons stack vertically on a side edge.
    pub fn vertical(self) -> bool {
        !matches!(self, Self::Bottom)
    }

    /// Which way magnification grows: left is +X, right is −X, bottom is −Y (up).
    #[allow(dead_code)]
    pub fn cross_sign(self) -> f64 {
        match self {
            Self::Left => 1.0,
            Self::Right | Self::Bottom => -1.0,
        }
    }
}

/// Centers of items laid out along the dock, in DIPs from the start of the content.
#[allow(dead_code)]
pub fn along_centers(widths: &[f64], gap: f64) -> Vec<f64> {
    let mut x = 0.0;
    let mut out = Vec::with_capacity(widths.len());
    for &w in widths {
        out.push(x + w / 2.0);
        x += w + gap;
    }
    out
}

/// Cross-axis position of an icon's top-left (x on a side dock, y on the bottom).
/// `outer` is the plate edge that touches the screen side: the bottom, the left, or the right.
/// A larger icon stays on that edge and grows inward (`cross_sign`).
pub fn icon_cross(edge: DockEdge, outer: f64, pad: f64, size: f64, bounce: f64) -> f64 {
    match edge {
        DockEdge::Left => outer + pad + bounce,
        DockEdge::Right | DockEdge::Bottom => outer - pad - size - bounce,
    }
}

impl Config {
    /// Per-frame smoothing factor for a rate (1/s) scaled by a speed setting; 1 = jump there now.
    pub fn ease(&self, dt: f64, rate: f64, speed: f64) -> f64 {
        if self.reduce_motion {
            1.0
        } else {
            let intensity = self
                .anim_intensity
                .clamp(ANIM_INTENSITY.0, ANIM_INTENSITY.1);
            let boost = if self.perf_mode == "low" { 1.8 } else { 1.0 };
            1.0 - (-dt * rate * speed * boost / intensity).exp()
        }
    }

    pub fn backdrop_fps(&self) -> f64 {
        match self.perf_mode.as_str() {
            "low" => 10.0,
            "high" => 30.0,
            _ => 20.0, // tuned for 2C/4T i3-1115G4 + Intel UHD (128 MB) + 8 GB RAM
        }
    }

    #[allow(dead_code)]
    pub fn island_ms(&self) -> u32 {
        match self.perf_mode.as_str() {
            "low" => 250,
            "high" => 16,
            _ => 33,
        }
    }

    pub fn effective_blur(&self) -> bool {
        !self.disable_blur && self.perf_mode != "low"
    }

    pub fn effective_transparency(&self) -> bool {
        !self.disable_transparency
    }

    /// Resolved monthly/seasonal theme (`None` when disabled).
    pub fn active_season(&self) -> Option<Season> {
        match self.seasonal.as_str() {
            "off" => None,
            "auto" => Some(Season::from_month(
                unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wMonth,
            )),
            k => Season::from_key(k),
        }
    }

    /// Any seasonal theme (Jan–Dec) is active right now.
    pub fn seasonal_on(&self) -> bool {
        self.active_season().is_some()
    }

    /// Christmas touches (Dec holiday calendar countdown): strictly December or legacy "on".
    pub fn festive(&self) -> bool {
        matches!(self.active_season(), Some(Season::Dec))
    }

    /// Seasonal falling particles are active: a season is on, effects are wanted, and motion is not reduced.
    pub fn snowing(&self) -> bool {
        self.snow && !self.reduce_motion && self.seasonal_on()
    }

    pub fn genie_secs(&self, restore: bool) -> f64 {
        let base = if self.reduce_motion {
            0.15
        } else {
            self.genie_ms / 1000.0
                * self
                    .anim_intensity
                    .clamp(ANIM_INTENSITY.0, ANIM_INTENSITY.1)
        };
        let s = base.max(0.12);
        if restore {
            s * 0.5 / 0.56
        } else {
            s
        }
    }
}

pub fn dir() -> String {
    // A test build keeps to a folder of its own: Config::from_value saves a config that has no AppsInDock yet, so
    // a round-trip test would otherwise replace the config.json of whoever runs `cargo test`, and the dock they
    // have running would pick that up (seen.json, the logs and the widget notes live here too).
    if cfg!(test) {
        return std::env::temp_dir()
            .join(format!("macdock-test-{}", std::process::id()))
            .to_string_lossy()
            .into_owned();
    }
    format!("{}\\MacDock", std::env::var("APPDATA").unwrap_or_default())
}

pub fn path() -> String {
    format!("{}\\config.json", dir())
}

/// The dock's Apps item (macOS 26's Launchpad icon): opens the Apps window, or the full-screen Launchpad.
pub const APPS_ITEM: &str = "macdock:apps";

/// Values of DockTint, in the order Settings shows them.
pub const TINTS: [&str; 5] = ["none", "auto", "dark", "light", "color"];
/// Named DockTintColor values, in the order Settings shows them (macOS accent colours).
pub const TINT_COLORS: [(&str, (u8, u8, u8)); 5] = [
    ("blue", (10, 132, 255)),
    ("purple", (191, 90, 242)),
    ("pink", (255, 55, 95)),
    ("orange", (255, 159, 10)),
    ("green", (48, 209, 88)),
];

#[cfg(test)]
mod tint_tests {
    use super::*;
    #[test]
    fn tint_defaults_clear_and_parses_colours() {
        let mut c = Config::default();
        assert_eq!(
            c.dock_tint_rgba(true),
            None,
            "clear glass by default, as in 0.7.0"
        );
        c.dock_tint = "auto".into();
        assert_eq!(c.dock_tint_rgba(true), Some((36, 31, 28, 89)));
        assert_eq!(c.dock_tint_rgba(false), Some((249, 247, 245, 89)));
        c.dock_tint = "color".into();
        c.dock_tint_color = "#FF8000".into();
        c.dock_tint_strength = 1.0;
        assert_eq!(c.dock_tint_rgba(false), Some((255, 128, 0, 255)));
        c.dock_tint_strength = 0.0;
        assert_eq!(c.dock_tint_rgba(false), None);
        assert_eq!(tint_rgb("Purple"), Some((191, 90, 242)));
        assert_eq!(tint_rgb("#12345"), None);
        assert_eq!(tint_rgb("nope"), None);
        let v = Config::from_value(Some(serde_json::json!({"DockTint": "dark", "DockTintColor": "#00ff00", "DockTintStrength": 3.0, "AppsInDock": true}))).unwrap();
        assert_eq!(
            (
                v.dock_tint.as_str(),
                v.dock_tint_color.as_str(),
                v.dock_tint_strength
            ),
            ("dark", "#00ff00", 1.0)
        );
        let back = Config::from_value(Some(v.to_value())).unwrap();
        assert_eq!(back.dock_tint, "dark");
    }
}

/// A DockTintColor as RGB: a name from TINT_COLORS or "#RRGGBB".
pub fn tint_rgb(s: &str) -> Option<(u8, u8, u8)> {
    if let Some(&(_, c)) = TINT_COLORS.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)) {
        return Some(c);
    }
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((p(0)?, p(2)?, p(4)?))
}

impl Config {
    /// The colour laid over the dock's glass (RGBA), or None for clear glass.
    pub fn dock_tint_rgba(&self, system_dark: bool) -> Option<(u8, u8, u8, u8)> {
        const DARK: (u8, u8, u8) = (36, 31, 28);
        const LIGHT: (u8, u8, u8) = (249, 247, 245);
        let rgb = match self.dock_tint.as_str() {
            "auto" => {
                if system_dark {
                    DARK
                } else {
                    LIGHT
                }
            }
            "dark" => DARK,
            "light" => LIGHT,
            "color" => tint_rgb(&self.dock_tint_color)?,
            _ => return None,
        };
        let a = (self.dock_tint_strength.clamp(0.0, 1.0) * 255.0).round() as u8;
        (a > 0).then_some((rgb.0, rgb.1, rgb.2, a))
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            pinned: [
                r"shell:AppsFolder\Microsoft.Windows.Explorer",
                APPS_ITEM,
                r"shell:AppsFolder\Chrome",
                r"shell:AppsFolder\Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows",
                r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
                r"shell:AppsFolder\Microsoft.VisualStudioCode",
                r"shell:AppsFolder\com.squirrel.Discord.Discord",
                r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            icon_size: 52.0,
            magnify: 1.75,
            dock_gap: 6.0,
            dock_position: "bottom".into(),
            hide_taskbar: true,
            menu_bar: true,
            genie: true,
            icon_tiles: true,
            auto_hide: false,
            badges: true,
            tray_icons: true,
            menu_bar_solid: false,
            ai_usage: true,
            claude_limit_5h: None,
            claude_usage_oauth: false,
            icon_overrides: Map::new(),
            recent: Vec::new(),
            show_recents: true,
            update_check: true,
            window_fan: true,
            win_spotlight: false,
            spotlight_hotkey: true, // as it has always been; Flow Launcher and the like can ask for the key off
            seasonal: "auto".into(),
            snow: true,
            downloads_stack: true,
            dock_batteries: true,
            desktop_widgets: true,
            app_switcher: true,
            switcher_this_screen: false, // opt in: existing multi-monitor setups keep the all-screens list
            switcher_per_window: false, // opt in: the one-icon-per-app list stays the default
            alt_backtick: true,
            battery_percent: false,
            secondary_docks: true,
            genie_ms: 560.0,
            magnify_speed: 1.0,
            hide_delay_ms: 350.0,
            hide_speed: 1.0,
            reduce_motion: false,
            live_glass: true,
            dock_blur_over_windows: false,
            launch_bounce: true,
            attention_repeat: false,
            dock_tint: "none".into(),
            dock_tint_color: "blue".into(),
            dock_tint_strength: 0.35,
            language: "auto".into(),
            interface_font: "auto".into(),
            launchpad_style: "apps".into(),
            // the window and full-screen options are opt in: an upgraded dock acts as it did until they are turned on
            fullscreen_reveal: false,
            window_preview: "fan".into(),
            window_dots: false,
            click_cycles: false,
            menu_bar_fullscreen: false, // a full-screen video keeps the whole screen unless asked
            menu_bar_now_playing: true,
            menu_bar_notif_bell: true,
            dock_radius: 24.0,
            dock_opacity: 1.0,
            dock_icon_gap: 0.0,
            dock_dnd: false,
            dock_intelli_hide: false,
            menu_bar_auto_hide: false,
            menu_bar_show_search: true,
            menu_bar_show_apps: true,
            menu_bar_privacy_dots: true,
            fs_hide_dock: true,
            fs_keep_available: false,
            fs_auto_restore: true,
            fs_separate_games: true,
            perf_mode: "balanced".into(),
            disable_blur: false,
            disable_transparency: false,
            anim_intensity: 1.0,
            clip_enabled: true,
            clip_retention: 15,
            hot_tl: "off".into(),
            hot_tr: "off".into(),
            hot_bl: "off".into(),
            hot_br: "off".into(),
            hot_delay_ms: 350,
            active_profile: "work".into(),
            auto_gaming_profile: false,
            hk_notes: true,
            hk_clipboard: true,
            hk_cc: false,
            hk_media: false,
            glass_preset: "liquid".into(),
            glass_reflection: 0.65,
            glass_border: 0.55,
            glass_shadow: 0.60,
            media_preferred_app: String::new(),
            audio_reactive_island: true,
            audio_reactive_dock: true,
            audio_reactive_widgets: true,
            audio_viz_style: "bars".into(),
            audio_reactive_intensity: 0.80,
            notch_style: "pill".into(),
            notch_show_time: true,
            indep_widgets: true,
            dyn_wall_enabled: false,
            dyn_wall_folder: String::new(),
            dyn_wall_mins: 30,
            dyn_wall_mode: "slideshow".into(),
            tracker_enabled: true,
            mb_show_cpu: false,
            mb_show_ram: false,
            mb_show_storage: false,
            mb_show_world_clock: false,
            mb_spacing: 10.0,
            drop_zone_open: false,
            auto_transform_icons: true,
            transform_fallback_icons: true,
            extra: Map::new(),
        }
    }
}

/// Write config.json through a temporary file and a rename, so a crash or power cut mid-write never leaves a
/// half-written file (which the next start would read as no config at all).
fn write_atomic(s: &str) {
    let tmp = format!("{}.tmp", path());
    if std::fs::write(&tmp, s).is_ok() && std::fs::rename(&tmp, path()).is_err() {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::write(path(), s);
    }
}

impl Config {
    pub fn load() -> Config {
        let Some(c) =
            Self::from_value(std::fs::read_to_string(path()).ok().and_then(|s| {
                serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok()
            }))
        else {
            let mut c = Config::default();
            c.extra.insert("AppsInDock".into(), Value::Bool(true));
            c.save();
            return c;
        };
        c
    }

    fn from_value(value: Option<Value>) -> Option<Config> {
        let mut c = Config::default();
        let Some(Value::Object(mut v)) = value else {
            return None;
        };
        let mut b = |k: &str, d: &mut bool| {
            if let Some(x) = v.remove(k).and_then(|x| x.as_bool()) {
                *d = x;
            }
        };
        b("HideTaskbar", &mut c.hide_taskbar);
        b("MenuBar", &mut c.menu_bar);
        b("Genie", &mut c.genie);
        b("IconTiles", &mut c.icon_tiles);
        b("AutoHide", &mut c.auto_hide);
        b("Badges", &mut c.badges);
        b("TrayIcons", &mut c.tray_icons);
        b("MenuBarSolidWhenMaximized", &mut c.menu_bar_solid);
        b("AiUsage", &mut c.ai_usage);
        b("ClaudeUsageOAuth", &mut c.claude_usage_oauth);
        b("ShowRecents", &mut c.show_recents);
        b("UpdateCheck", &mut c.update_check);
        b("WindowFan", &mut c.window_fan);
        b("WinKeySpotlight", &mut c.win_spotlight);
        b("SpotlightHotkey", &mut c.spotlight_hotkey);
        b("Snow", &mut c.snow);
        b("DownloadsStack", &mut c.downloads_stack);
        b("DockBatteries", &mut c.dock_batteries);
        b("BatteryPercent", &mut c.battery_percent);
        b("SecondaryDocks", &mut c.secondary_docks);
        b("DesktopWidgets", &mut c.desktop_widgets);
        b("AppSwitcher", &mut c.app_switcher);
        b("SwitcherThisScreen", &mut c.switcher_this_screen);
        b("SwitcherPerWindow", &mut c.switcher_per_window);
        b("AltBacktick", &mut c.alt_backtick);
        b("ReduceMotion", &mut c.reduce_motion);
        // "DockLiquidGlass" is the name people guessed for it (#12); LiveGlass wins when both are there
        b("DockLiquidGlass", &mut c.live_glass);
        b("LiveGlass", &mut c.live_glass);
        b("DockBlurOverWindows", &mut c.dock_blur_over_windows);
        b("LaunchBounce", &mut c.launch_bounce);
        b("BounceUntilOpened", &mut c.attention_repeat);
        b("FullscreenReveal", &mut c.fullscreen_reveal);
        b("WindowDots", &mut c.window_dots);
        b("ClickCycles", &mut c.click_cycles);
        b("MenuBarFullscreen", &mut c.menu_bar_fullscreen);
        b("MenuBarNowPlaying", &mut c.menu_bar_now_playing);
        b("MenuBarNotifBell", &mut c.menu_bar_notif_bell);
        b("DockDnd", &mut c.dock_dnd);
        b("DockIntelliHide", &mut c.dock_intelli_hide);
        b("MenuBarAutoHide", &mut c.menu_bar_auto_hide);
        b("MenuBarShowSearch", &mut c.menu_bar_show_search);
        b("MenuBarShowApps", &mut c.menu_bar_show_apps);
        b("MenuBarPrivacyDots", &mut c.menu_bar_privacy_dots);
        b("FsHideDock", &mut c.fs_hide_dock);
        b("FsKeepAvailable", &mut c.fs_keep_available);
        b("FsAutoRestore", &mut c.fs_auto_restore);
        b("FsSeparateGames", &mut c.fs_separate_games);
        b("DisableBlur", &mut c.disable_blur);
        b("DisableTransparency", &mut c.disable_transparency);
        b("ClipEnabled", &mut c.clip_enabled);
        b("AutoGamingProfile", &mut c.auto_gaming_profile);
        b("HotkeyNotes", &mut c.hk_notes);
        b("HotkeyClipboard", &mut c.hk_clipboard);
        b("HotkeyControlCenter", &mut c.hk_cc);
        b("HotkeyMedia", &mut c.hk_media);
        b("AudioReactiveIsland", &mut c.audio_reactive_island);
        b("AudioReactiveDock", &mut c.audio_reactive_dock);
        b("AudioReactiveWidgets", &mut c.audio_reactive_widgets);
        b("NotchShowTime", &mut c.notch_show_time);
        b("IndepWidgets", &mut c.indep_widgets);
        b("DynWallEnabled", &mut c.dyn_wall_enabled);
        b("TrackerEnabled", &mut c.tracker_enabled);
        b("MbShowCpu", &mut c.mb_show_cpu);
        b("MbShowRam", &mut c.mb_show_ram);
        b("MbShowStorage", &mut c.mb_show_storage);
        b("MbShowWorldClock", &mut c.mb_show_world_clock);
        b("DropZoneOpen", &mut c.drop_zone_open);
        b("AutoTransformIcons", &mut c.auto_transform_icons);
        b("TransformFallbackIcons", &mut c.transform_fallback_icons);
        if let Some(s) = v
            .remove("PerfMode")
            .and_then(|x| x.as_str().map(String::from))
        {
            if PERF_MODES.contains(&s.as_str()) {
                c.perf_mode = s;
            }
        }
        if let Some(x) = v.remove("AnimIntensity").and_then(|x| x.as_f64()) {
            c.anim_intensity = x.clamp(ANIM_INTENSITY.0, ANIM_INTENSITY.1);
        }
        if let Some(x) = v.remove("ClipRetention").and_then(|x| x.as_u64()) {
            c.clip_retention = (x as u32).clamp(5, 50);
        }
        let mut hc = |key: &str, slot: &mut String| {
            if let Some(s) = v.remove(key).and_then(|x| x.as_str().map(String::from)) {
                if HOT_ACTIONS.contains(&s.as_str()) {
                    *slot = s;
                }
            }
        };
        hc("HotCornerTL", &mut c.hot_tl);
        hc("HotCornerTR", &mut c.hot_tr);
        hc("HotCornerBL", &mut c.hot_bl);
        hc("HotCornerBR", &mut c.hot_br);
        if let Some(x) = v.remove("HotCornerDelayMs").and_then(|x| x.as_u64()) {
            c.hot_delay_ms = (x as u32).clamp(100, 1500);
        }
        if let Some(s) = v
            .remove("ActiveProfile")
            .and_then(|x| x.as_str().map(String::from))
        {
            if PROFILES.contains(&s.as_str()) {
                c.active_profile = s;
            }
        }
        if let Some(s) = v
            .remove("GlassPreset")
            .and_then(|x| x.as_str().map(String::from))
        {
            if GLASS_PRESETS.contains(&s.as_str()) {
                c.glass_preset = s;
            }
        }
        if let Some(x) = v.remove("GlassReflection").and_then(|x| x.as_f64()) {
            c.glass_reflection = x.clamp(0.0, 1.0);
        }
        if let Some(x) = v.remove("GlassBorder").and_then(|x| x.as_f64()) {
            c.glass_border = x.clamp(0.0, 1.0);
        }
        if let Some(x) = v.remove("GlassShadow").and_then(|x| x.as_f64()) {
            c.glass_shadow = x.clamp(0.0, 1.0);
        }
        if let Some(s) = v
            .remove("MediaPreferredApp")
            .and_then(|x| x.as_str().map(String::from))
        {
            c.media_preferred_app = s;
        }
        if let Some(s) = v
            .remove("AudioVizStyle")
            .and_then(|x| x.as_str().map(String::from))
        {
            if VIZ_STYLES.contains(&s.as_str()) {
                c.audio_viz_style = s;
            }
        }
        if let Some(s) = v
            .remove("NotchStyle")
            .and_then(|x| x.as_str().map(String::from))
        {
            if NOTCH_STYLES.contains(&s.as_str()) {
                c.notch_style = s;
            }
        }
        if let Some(x) = v.remove("AudioReactiveIntensity").and_then(|x| x.as_f64()) {
            c.audio_reactive_intensity = x.clamp(0.25, 1.0);
        }
        if let Some(s) = v
            .remove("DynWallFolder")
            .and_then(|x| x.as_str().map(String::from))
        {
            c.dyn_wall_folder = s;
        }
        if let Some(x) = v.remove("DynWallMins").and_then(|x| x.as_u64()) {
            c.dyn_wall_mins = (x as u32).clamp(5, 180);
        }
        if let Some(s) = v
            .remove("DynWallMode")
            .and_then(|x| x.as_str().map(String::from))
        {
            if WALL_MODES.contains(&s.as_str()) {
                c.dyn_wall_mode = s;
            }
        }
        if let Some(x) = v.remove("MbSpacing").and_then(|x| x.as_f64()) {
            c.mb_spacing = x.clamp(4.0, 20.0);
        }
        if let Some(s) = v
            .remove("Seasonal")
            .and_then(|x| x.as_str().map(String::from))
        {
            if s == "on" {
                c.seasonal = "dec".into();
            } else if SEASON_MODES.contains(&s.as_str()) {
                c.seasonal = s;
            }
        }
        let mut f = |k: &str, d: &mut f64, lo: f64, hi: f64| {
            if let Some(x) = v.remove(k).and_then(|x| x.as_f64()) {
                *d = x.clamp(lo, hi);
            }
        };
        f("GenieDuration", &mut c.genie_ms, GENIE_MS.0, GENIE_MS.1);
        f("MagnifySpeed", &mut c.magnify_speed, SPEED.0, SPEED.1);
        f(
            "AutoHideDelay",
            &mut c.hide_delay_ms,
            HIDE_DELAY_MS.0,
            HIDE_DELAY_MS.1,
        );
        f("AutoHideSpeed", &mut c.hide_speed, SPEED.0, SPEED.1);
        f("DockTintStrength", &mut c.dock_tint_strength, 0.0, 1.0);
        if let Some(Value::String(face)) = v.remove("InterfaceFont") {
            c.interface_font = face;
        }
        if let Some(l) = v
            .remove("Language")
            .and_then(|x| x.as_str().map(String::from))
        {
            if crate::i18n::LANGUAGES.iter().any(|&(code, _)| code == l) {
                c.language = l;
            }
        }
        if let Some(s) = v
            .remove("DockTint")
            .and_then(|x| x.as_str().map(String::from))
        {
            if TINTS.contains(&s.as_str()) {
                c.dock_tint = s;
            }
        }
        if let Some(s) = v
            .remove("DockTintColor")
            .and_then(|x| x.as_str().map(String::from))
        {
            if tint_rgb(&s).is_some() {
                c.dock_tint_color = s;
            }
        }
        if let Some(l) = v
            .remove("LaunchpadStyle")
            .and_then(|x| x.as_str().map(String::from))
        {
            if ["apps", "classic"].contains(&l.as_str()) {
                c.launchpad_style = l;
            }
        }
        if let Some(l) = v
            .remove("WindowPreview")
            .and_then(|x| x.as_str().map(String::from))
        {
            if ["picker", "fan"].contains(&l.as_str()) {
                c.window_preview = l;
            }
        }
        if let Some(l) = v
            .remove("DockPosition")
            .and_then(|x| x.as_str().map(String::from))
        {
            if POSITIONS.contains(&l.as_str()) {
                c.dock_position = l;
            }
        }
        if let Some(Value::Array(r)) = v.remove("Recent") {
            c.recent = r
                .into_iter()
                .filter(|x| x.get("Key").and_then(|k| k.as_str()).is_some())
                .collect();
        }
        c.claude_limit_5h = v
            .remove("ClaudeLimit5h")
            .and_then(|x| x.as_u64())
            .filter(|x| *x > 0);
        if let Some(Value::Object(o)) = v.remove("IconOverrides") {
            c.icon_overrides = o;
        }
        if let Some(Value::Array(p)) = v.remove("Pinned") {
            c.pinned = p
                .iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect();
        }
        if let Some(x) = v.remove("IconSize").and_then(|x| x.as_f64()) {
            c.icon_size = x.clamp(ICON_SIZE.0, ICON_SIZE.1);
        }
        if let Some(x) = v.remove("Magnify").and_then(|x| x.as_f64()) {
            c.magnify = x.clamp(MAGNIFY.0, MAGNIFY.1);
        }
        if let Some(x) = v.remove("DockGap").and_then(|x| x.as_f64()) {
            c.dock_gap = x.clamp(DOCK_GAP.0, DOCK_GAP.1);
        }
        if let Some(x) = v.remove("DockRadius").and_then(|x| x.as_f64()) {
            c.dock_radius = x.clamp(DOCK_RADIUS.0, DOCK_RADIUS.1);
        }
        if let Some(x) = v.remove("DockOpacity").and_then(|x| x.as_f64()) {
            c.dock_opacity = x.clamp(DOCK_OPACITY.0, DOCK_OPACITY.1);
        }
        if let Some(x) = v.remove("DockIconGap").and_then(|x| x.as_f64()) {
            c.dock_icon_gap = x.clamp(DOCK_ICON_GAP.0, DOCK_ICON_GAP.1);
        }
        c.extra = v;
        // docks set up before the Apps item existed get it once, after Finder (File Explorer) as on macOS;
        // removed later, it stays removed
        if !c.extra.contains_key("AppsInDock") {
            if !c.pinned.iter().any(|p| p == APPS_ITEM) {
                c.pinned.insert(c.pinned.len().min(1), APPS_ITEM.into());
            }
            c.extra.insert("AppsInDock".into(), Value::Bool(true));
            c.save();
        }
        Some(c)
    }

    /// A string setting this build has no field for (read-only, kept as it is on save).
    pub fn extra_str(&self, key: &str) -> Option<String> {
        self.extra
            .get(key)
            .and_then(|v| v.as_str())
            .map(String::from)
    }

    fn to_value(&self) -> Value {
        let mut m = self.extra.clone();
        let fields = json!({
            "Pinned": self.pinned,
            "IconSize": self.icon_size,
            "Magnify": self.magnify,
            "HideTaskbar": self.hide_taskbar,
            "MenuBar": self.menu_bar,
            "Genie": self.genie,
            "IconTiles": self.icon_tiles,
            "AutoHide": self.auto_hide,
            "Badges": self.badges,
            "TrayIcons": self.tray_icons,
            "AiUsage": self.ai_usage,
            "ClaudeLimit5h": self.claude_limit_5h,
            "ClaudeUsageOAuth": self.claude_usage_oauth,
            "IconOverrides": self.icon_overrides,
            "Recent": self.recent,
            "ShowRecents": self.show_recents,
            "UpdateCheck": self.update_check,
            "WindowFan": self.window_fan,
            "WinKeySpotlight": self.win_spotlight,
            "SpotlightHotkey": self.spotlight_hotkey,
            "Seasonal": self.seasonal,
            "Snow": self.snow,
            "DownloadsStack": self.downloads_stack,
            "DockBatteries": self.dock_batteries,
            "BatteryPercent": self.battery_percent,
            "SecondaryDocks": self.secondary_docks,
            "DesktopWidgets": self.desktop_widgets,
            "AppSwitcher": self.app_switcher,
            "SwitcherThisScreen": self.switcher_this_screen,
            "SwitcherPerWindow": self.switcher_per_window,
            "AltBacktick": self.alt_backtick,
            "GenieDuration": self.genie_ms,
            "MagnifySpeed": self.magnify_speed,
            "AutoHideDelay": self.hide_delay_ms,
            "AutoHideSpeed": self.hide_speed,
            "ReduceMotion": self.reduce_motion,
            "LiveGlass": self.live_glass,
            "DockBlurOverWindows": self.dock_blur_over_windows,
            "LaunchBounce": self.launch_bounce,
            "BounceUntilOpened": self.attention_repeat,
            "DockTint": self.dock_tint,
            "DockTintColor": self.dock_tint_color,
            "DockTintStrength": self.dock_tint_strength,
            "Language": self.language,
            "InterfaceFont": self.interface_font,
            "LaunchpadStyle": self.launchpad_style,
            "FullscreenReveal": self.fullscreen_reveal,
            "WindowPreview": self.window_preview,
            "WindowDots": self.window_dots,
            "ClickCycles": self.click_cycles,
            "MenuBarFullscreen": self.menu_bar_fullscreen,
            "MenuBarNowPlaying": self.menu_bar_now_playing,
            "MenuBarNotifBell": self.menu_bar_notif_bell,
            "DockRadius": self.dock_radius,
            "DockOpacity": self.dock_opacity,
            "DockIconGap": self.dock_icon_gap,
            "DockDnd": self.dock_dnd,
            "DockIntelliHide": self.dock_intelli_hide,
            "MenuBarAutoHide": self.menu_bar_auto_hide,
            "MenuBarShowSearch": self.menu_bar_show_search,
            "MenuBarShowApps": self.menu_bar_show_apps,
            "MenuBarPrivacyDots": self.menu_bar_privacy_dots,
            "FsHideDock": self.fs_hide_dock,
            "FsKeepAvailable": self.fs_keep_available,
            "FsAutoRestore": self.fs_auto_restore,
            "FsSeparateGames": self.fs_separate_games,
            "PerfMode": self.perf_mode,
            "DisableBlur": self.disable_blur,
            "DisableTransparency": self.disable_transparency,
            "AnimIntensity": self.anim_intensity,
            "ClipEnabled": self.clip_enabled,
            "ClipRetention": self.clip_retention,
            "HotCornerTL": self.hot_tl,
            "HotCornerTR": self.hot_tr,
            "HotCornerBL": self.hot_bl,
            "HotCornerBR": self.hot_br,
            "HotCornerDelayMs": self.hot_delay_ms,
            "ActiveProfile": self.active_profile,
            "AutoGamingProfile": self.auto_gaming_profile,
            "HotkeyNotes": self.hk_notes,
            "HotkeyClipboard": self.hk_clipboard,
            "HotkeyControlCenter": self.hk_cc,
        });
        if let Value::Object(f) = fields {
            m.extend(f);
        }
        // written apart: avoids json! macro recursion limit
        m.insert("DockGap".into(), json!(self.dock_gap));
        m.insert("DockPosition".into(), json!(self.dock_position));
        m.insert(
            "MenuBarSolidWhenMaximized".into(),
            json!(self.menu_bar_solid),
        );
        m.insert("HotkeyMedia".into(), json!(self.hk_media));
        m.insert("GlassPreset".into(), json!(self.glass_preset));
        m.insert("GlassReflection".into(), json!(self.glass_reflection));
        m.insert("GlassBorder".into(), json!(self.glass_border));
        m.insert("GlassShadow".into(), json!(self.glass_shadow));
        m.insert("MediaPreferredApp".into(), json!(self.media_preferred_app));
        m.insert(
            "AudioReactiveIsland".into(),
            json!(self.audio_reactive_island),
        );
        m.insert("AudioReactiveDock".into(), json!(self.audio_reactive_dock));
        m.insert(
            "AudioReactiveWidgets".into(),
            json!(self.audio_reactive_widgets),
        );
        m.insert("AudioVizStyle".into(), json!(self.audio_viz_style));
        m.insert(
            "AudioReactiveIntensity".into(),
            json!(self.audio_reactive_intensity),
        );
        m.insert("NotchStyle".into(), json!(self.notch_style));
        m.insert("NotchShowTime".into(), json!(self.notch_show_time));
        m.insert("IndepWidgets".into(), json!(self.indep_widgets));
        m.insert("DynWallEnabled".into(), json!(self.dyn_wall_enabled));
        m.insert("DynWallFolder".into(), json!(self.dyn_wall_folder));
        m.insert("DynWallMins".into(), json!(self.dyn_wall_mins));
        m.insert("DynWallMode".into(), json!(self.dyn_wall_mode));
        m.insert("TrackerEnabled".into(), json!(self.tracker_enabled));
        m.insert("MbShowCpu".into(), json!(self.mb_show_cpu));
        m.insert("MbShowRam".into(), json!(self.mb_show_ram));
        m.insert("MbShowStorage".into(), json!(self.mb_show_storage));
        m.insert("MbShowWorldClock".into(), json!(self.mb_show_world_clock));
        m.insert("MbSpacing".into(), json!(self.mb_spacing));
        m.insert("DropZoneOpen".into(), json!(self.drop_zone_open));
        m.insert(
            "AutoTransformIcons".into(),
            json!(self.auto_transform_icons),
        );
        m.insert(
            "TransformFallbackIcons".into(),
            json!(self.transform_fallback_icons),
        );
        Value::Object(m)
    }

    pub fn save(&self) {
        let mut val = self.to_value();
        // the widget window writes its layout on its own: keep what is on disk, not the copy read at start
        if let Some(Value::Object(disk_map)) = read_disk() {
            if let Value::Object(ref mut m) = val {
                for key in ["Widgets", "WidgetItems", "WidgetPosition", "WidgetOffset"] {
                    match disk_map.get(key) {
                        Some(v) => m.insert(key.to_string(), v.clone()),
                        None => m.remove(key),
                    };
                }
            }
        }
        let _ = std::fs::create_dir_all(dir());
        if let Ok(s) = serde_json::to_string_pretty(&val) {
            write_atomic(&s);
        }
    }
}

/// The Alt+Tab "this screen only" switch as it is on disk now (read per Alt+Tab, so it applies at once).
pub fn switcher_this_screen() -> bool {
    read_disk()
        .and_then(|v| v.get("SwitcherThisScreen").and_then(Value::as_bool))
        .unwrap_or(Config::default().switcher_this_screen)
}

/// The Alt+Tab "one entry per window" switch as it is on disk now (read per Alt+Tab, so it applies at once).
pub fn switcher_per_window() -> bool {
    read_disk()
        .and_then(|v| v.get("SwitcherPerWindow").and_then(Value::as_bool))
        .unwrap_or(Config::default().switcher_per_window)
}

/// config.json as it is on disk now.
pub fn read_disk() -> Option<Value> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
}

/// Set one top-level key in config.json, leaving the rest as it is on disk.
pub fn save_key(key: &str, value: Value) {
    let mut disk = read_disk().unwrap_or_else(|| Config::default().to_value());
    if let Value::Object(ref mut m) = disk {
        m.insert(key.into(), value);
    }
    let _ = std::fs::create_dir_all(dir());
    if let Ok(s) = serde_json::to_string_pretty(&disk) {
        write_atomic(&s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_hotkey_and_alt_backtick_round_trip() {
        // a config from before these settings keeps Alt+Space and Alt+` on, as they were or as the feature's default
        let old = Config::from_value(Some(json!({ "AppsInDock": true }))).unwrap();
        assert!(old.spotlight_hotkey && old.alt_backtick);
        let saved = old.to_value();
        assert_eq!(saved["SpotlightHotkey"], Value::Bool(true));
        assert_eq!(saved["AltBacktick"], Value::Bool(true));

        let off = Config::from_value(Some(
            json!({ "SpotlightHotkey": false, "AltBacktick": false, "AppsInDock": true }),
        ))
        .unwrap();
        assert!(!off.spotlight_hotkey && !off.alt_backtick);
        let again = Config::from_value(Some(off.to_value())).unwrap();
        assert!(!again.spotlight_hotkey && !again.alt_backtick);
    }

    #[test]
    fn window_and_fullscreen_settings_default_off_and_round_trip() {
        // a config written before these existed (every 0.8.0 one) gets the defaults, which keep the dock as it was,
        // and keeps everything else
        let old = Config::from_value(Some(
            json!({ "AutoHide": true, "IconSize": 48.0, "AppsInDock": true }),
        ))
        .unwrap();
        assert!(
            !old.fullscreen_reveal
                && !old.window_dots
                && !old.click_cycles
                && !old.menu_bar_fullscreen
        );
        assert_eq!(old.window_preview, "fan");
        assert!(old.auto_hide);
        assert_eq!(old.icon_size, 48.0);
        let saved = old.to_value();
        assert_eq!(saved["FullscreenReveal"], Value::Bool(false));
        assert_eq!(saved["WindowDots"], Value::Bool(false));
        assert_eq!(saved["ClickCycles"], Value::Bool(false));
        assert_eq!(saved["MenuBarFullscreen"], Value::Bool(false));
        assert_eq!(saved["WindowPreview"], Value::String("fan".into()));

        // each one turned on survives a save and a load
        let set = Config::from_value(Some(json!({
            "FullscreenReveal": true, "WindowPreview": "picker", "WindowDots": true, "ClickCycles": true,
            "MenuBarFullscreen": true, "AppsInDock": true,
        }))).unwrap();
        assert!(
            set.fullscreen_reveal && set.window_dots && set.click_cycles && set.menu_bar_fullscreen
        );
        assert_eq!(set.window_preview, "picker");
        let again = Config::from_value(Some(set.to_value())).unwrap();
        assert!(
            again.fullscreen_reveal
                && again.window_dots
                && again.click_cycles
                && again.menu_bar_fullscreen
        );
        assert_eq!(again.window_preview, "picker");
        // a value this build does not know falls back to the default instead of breaking the hover
        let odd = Config::from_value(Some(json!({ "WindowPreview": "grid", "AppsInDock": true })))
            .unwrap();
        assert_eq!(odd.window_preview, "fan");
    }

    #[test]
    fn tests_never_write_the_real_config() {
        let real = format!("{}\\MacDock", std::env::var("APPDATA").unwrap_or_default())
            .to_ascii_lowercase();
        assert!(!dir().to_ascii_lowercase().starts_with(&real));
        assert!(path().starts_with(&dir()));
    }

    #[test]
    fn interface_font_round_trips() {
        let mut cfg = Config::default();
        assert_eq!(cfg.interface_font, "auto");
        cfg.interface_font = "测试字体".into();
        assert_eq!(
            Config::from_value(Some(cfg.to_value()))
                .unwrap()
                .interface_font,
            "测试字体"
        );
    }

    #[test]
    fn language_choices_round_trip() {
        for &(code, _) in crate::i18n::LANGUAGES {
            let mut cfg = Config::default();
            cfg.language = code.into();
            assert_eq!(
                Config::from_value(Some(cfg.to_value())).unwrap().language,
                code
            );
        }
    }

    #[test]
    fn secondary_docks_default_true_and_round_trip() {
        let default = Config::default();
        assert!(default.secondary_docks);
        assert_eq!(default.to_value()["SecondaryDocks"], Value::Bool(true));

        let parsed =
            Config::from_value(Some(json!({ "SecondaryDocks": false, "AppsInDock": true })))
                .unwrap();
        assert!(!parsed.secondary_docks);
        let legacy =
            Config::from_value(Some(json!({ "MenuBar": true, "AppsInDock": true }))).unwrap();
        assert!(legacy.secondary_docks);
        assert_eq!(
            Config::from_value(Some(
                json!({ "SecondaryDocks": "false", "AppsInDock": true })
            ))
            .unwrap()
            .secondary_docks,
            true
        );
        let legacy_saved = legacy.to_value();
        assert_eq!(legacy_saved["SecondaryDocks"], Value::Bool(true));
    }

    #[test]
    fn menu_bar_solid_is_off_by_default_and_saved_under_its_name() {
        assert!(!Config::default().menu_bar_solid);
        let on = Config::from_value(Some(
            json!({ "MenuBarSolidWhenMaximized": true, "AppsInDock": true }),
        ))
        .unwrap();
        assert!(on.menu_bar_solid);
        assert_eq!(
            on.to_value()["MenuBarSolidWhenMaximized"],
            Value::Bool(true)
        );
    }

    #[test]
    fn dock_position_round_trips_and_unknown_falls_back() {
        assert_eq!(Config::default().dock_position, "bottom");
        assert_eq!(DockEdge::parse("bottom").as_str(), "bottom");
        assert_eq!(
            Config::default().to_value()["DockPosition"],
            Value::String("bottom".into())
        );
        for pos in ["left", "bottom", "right"] {
            let parsed =
                Config::from_value(Some(json!({ "DockPosition": pos, "AppsInDock": true })))
                    .unwrap();
            assert_eq!(parsed.dock_position, pos);
            let again = Config::from_value(Some(parsed.to_value())).unwrap();
            assert_eq!(again.dock_position, pos);
        }
        let odd =
            Config::from_value(Some(json!({ "DockPosition": "top", "AppsInDock": true }))).unwrap();
        assert_eq!(odd.dock_position, "bottom");
        let legacy =
            Config::from_value(Some(json!({ "IconSize": 40.0, "AppsInDock": true }))).unwrap();
        assert_eq!(legacy.dock_position, "bottom");
        assert_eq!(legacy.icon_size, 40.0);
    }

    #[test]
    fn cross_axis_grows_inward() {
        assert_eq!(DockEdge::Left.cross_sign(), 1.0);
        assert_eq!(DockEdge::Right.cross_sign(), -1.0);
        assert_eq!(DockEdge::Bottom.cross_sign(), -1.0);
        assert!(
            DockEdge::Left.vertical() && DockEdge::Right.vertical() && !DockEdge::Bottom.vertical()
        );
        assert_eq!(along_centers(&[40.0, 40.0], 8.0), vec![20.0, 68.0]);
        // a bigger icon stays on the screen edge and extends inward
        let left_small = icon_cross(DockEdge::Left, 6.0, 8.0, 40.0, 0.0);
        let left_big = icon_cross(DockEdge::Left, 6.0, 8.0, 70.0, 0.0);
        assert_eq!(left_small, left_big);
        assert!(left_big + 70.0 > left_small + 40.0);
        let right_small = icon_cross(DockEdge::Right, 200.0, 8.0, 40.0, 0.0);
        let right_big = icon_cross(DockEdge::Right, 200.0, 8.0, 70.0, 0.0);
        assert!(right_big < right_small);
        assert!((right_big + 70.0 - (200.0 - 8.0)).abs() < 0.01);
        let bottom_small = icon_cross(DockEdge::Bottom, 800.0, 8.0, 40.0, 0.0);
        let bottom_big = icon_cross(DockEdge::Bottom, 800.0, 8.0, 70.0, 0.0);
        assert!(bottom_big < bottom_small);
    }

    #[test]
    fn live_glass_default_on_and_takes_the_guessed_name() {
        assert!(Config::default().live_glass);
        let off =
            Config::from_value(Some(json!({ "LiveGlass": false, "AppsInDock": true }))).unwrap();
        assert!(!off.live_glass);
        // #12 wrote "DockLiquidGlass": it now works, and is saved back under the real name
        let guessed = Config::from_value(Some(
            json!({ "DockLiquidGlass": false, "AppsInDock": true }),
        ))
        .unwrap();
        assert!(!guessed.live_glass);
        let saved = guessed.to_value();
        assert_eq!(saved["LiveGlass"], Value::Bool(false));
        assert!(saved.get("DockLiquidGlass").is_none());
        let both = Config::from_value(Some(
            json!({ "DockLiquidGlass": false, "LiveGlass": true, "AppsInDock": true }),
        ))
        .unwrap();
        assert!(both.live_glass);
        assert!(!both.dock_blur_over_windows);
        let blurred = Config::from_value(Some(
            json!({ "DockBlurOverWindows": true, "AppsInDock": true }),
        ))
        .unwrap();
        assert!(blurred.dock_blur_over_windows);
        assert_eq!(blurred.to_value()["DockBlurOverWindows"], Value::Bool(true));
        assert_eq!(Config::default().dock_radius, 24.0);
        assert_eq!(Config::default().dock_opacity, 1.0);
        assert!(Config::default().menu_bar_notif_bell);
        let custom = Config::from_value(Some(json!({ "DockRadius": 99.0, "DockOpacity": 0.1, "MenuBarNotifBell": false, "AppsInDock": true }))).unwrap();
        assert_eq!(custom.dock_radius, DOCK_RADIUS.1);
        assert_eq!(custom.dock_opacity, DOCK_OPACITY.0);
        assert!(!custom.menu_bar_notif_bell);
    }

    #[test]
    fn v07_settings_round_trip_and_perf_helpers() {
        let def = Config::default();
        assert_eq!(def.perf_mode, "balanced");
        assert_eq!(def.backdrop_fps(), 20.0);
        assert_eq!(def.island_ms(), 33);
        assert!(def.effective_blur() && def.effective_transparency());
        assert_eq!(def.glass_preset, "liquid");
        assert!(def.indep_widgets && def.tracker_enabled);
        assert!(
            def.fs_hide_dock
                && !def.fs_keep_available
                && def.fs_auto_restore
                && def.fs_separate_games
        );

        let v = Config::from_value(Some(json!({
            "PerfMode": "low",
            "DisableBlur": true,
            "DisableTransparency": true,
            "AnimIntensity": 0.1,
            "ClipEnabled": false,
            "ClipRetention": 999,
            "HotCornerTL": "notes",
            "HotCornerTR": "invalid",
            "HotCornerDelayMs": 50,
            "ActiveProfile": "gaming",
            "AutoGamingProfile": true,
            "HotkeyNotes": false,
            "HotkeyClipboard": false,
            "HotkeyControlCenter": true,
            "HotkeyMedia": true,
            "GlassPreset": "solid",
            "GlassReflection": 2.0,
            "AudioVizStyle": "pulse",
            "DynWallMode": "time_of_day",
            "DynWallMins": 2,
            "MbShowCpu": true,
            "MbSpacing": 99.0,
            "FsHideDock": false,
            "FsKeepAvailable": true,
            "FsAutoRestore": false,
            "FsSeparateGames": false,
            "AppsInDock": true
        })))
        .unwrap();
        assert_eq!(v.perf_mode, "low");
        assert_eq!(v.glass_preset, "solid");
        assert_eq!(v.glass_reflection, 1.0);
        assert_eq!(v.audio_viz_style, "pulse");
        assert_eq!(v.dyn_wall_mode, "time_of_day");
        assert_eq!(v.dyn_wall_mins, 5);
        assert!(v.mb_show_cpu && v.hk_media);
        assert_eq!(v.mb_spacing, 20.0);
        assert_eq!(v.backdrop_fps(), 10.0);
        assert_eq!(v.island_ms(), 250);
        assert!(!v.effective_blur() && !v.effective_transparency());
        assert_eq!(v.anim_intensity, ANIM_INTENSITY.0);
        assert_eq!(v.clip_retention, 50);
        assert_eq!(v.hot_tl, "notes");
        assert_eq!(v.hot_tr, "off");
        assert_eq!(v.hot_delay_ms, 100);
        assert_eq!(v.active_profile, "gaming");
        assert!(v.auto_gaming_profile);
        assert!(!v.hk_notes && !v.hk_clipboard && v.hk_cc);
        assert!(
            !v.fs_hide_dock && v.fs_keep_available && !v.fs_auto_restore && !v.fs_separate_games
        );
        let back = Config::from_value(Some(v.to_value())).unwrap();
        assert_eq!(back.perf_mode, "low");
        assert_eq!(back.glass_preset, "solid");
        assert_eq!(back.active_profile, "gaming");
        assert_eq!(back.hot_tl, "notes");
    }

    #[test]
    fn seasonal_modes_and_glass_themes_round_trip() {
        assert_eq!(GLASS_PRESETS.len(), 10);
        assert_eq!(SEASON_MODES.len(), 14);
        assert_eq!(Season::from_key("on"), Some(Season::Dec));
        assert_eq!(Season::from_key("oct"), Some(Season::Oct));
        assert_eq!(Season::Oct.particle(), ParticleKind::MapleLeaf);
        assert_eq!(Season::Aug.particle(), ParticleKind::Rain);
        assert_eq!(Season::Mar.particle(), ParticleKind::SakuraPetal);
        assert!(!Season::Jul.has_snow_cap());
        assert!(Season::Jan.has_snow_cap());
        assert!(glass_theme("aurora").aurora);
        assert!(glass_theme("solid").opaque);
        assert_eq!(NOTCH_STYLES, ["pill", "flush", "compact"]);
        assert_eq!(Config::default().notch_style, "pill");
        assert!(Config::default().notch_show_time);
    }
}
