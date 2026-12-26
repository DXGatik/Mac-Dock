//! What the desktop widgets show that takes more than a cheap call: now playing (a media session read on a
//! worker every 2 s, only while a Now Playing tile exists), the weather (Open-Meteo, no key, fetched on a worker
//! at most every 30 minutes per city), and the notes and daily tasks, which are plain text files beside
//! config.json (notes.txt, tasks.txt) so any editor can change them; they are read again only when the
//! file's time changes. Workers post WM_WIDGET_DATA to the widget window when something new arrived.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_WIDGET_DATA: u32 = WM_APP + 7;
pub const WM_BAR_MEDIA: u32 = WM_APP + 23;

static NOTIFY: AtomicIsize = AtomicIsize::new(0);
static BAR_NOTIFY: AtomicIsize = AtomicIsize::new(0);
static DOCK_NOTIFY: AtomicIsize = AtomicIsize::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
static TIMER_TOGGLE_REQ: AtomicBool = AtomicBool::new(false);

/// The widget window, told when a worker has something new.
pub fn set_notify(hwnd: HWND) {
    NOTIFY.store(hwnd.0 as isize, Ordering::Relaxed);
}

/// The menu bar window, told when now-playing media changes.
pub fn set_bar_notify(hwnd: HWND) {
    BAR_NOTIFY.store(hwnd.0 as isize, Ordering::Relaxed);
}

/// The primary dock window, woken when playing media changes (updates the colored running dot right away).
pub fn set_dock_notify(hwnd: HWND) {
    DOCK_NOTIFY.store(hwnd.0 as isize, Ordering::Relaxed);
}

/// Ask the desktop widgets to toggle Pause/Resume on the active Focus Timer or Stopwatch (called from Dynamic Island).
pub fn request_timer_toggle() {
    TIMER_TOGGLE_REQ.store(true, Ordering::Relaxed);
    notify();
}

pub fn take_timer_toggle() -> bool {
    TIMER_TOGGLE_REQ.swap(false, Ordering::Relaxed)
}

/// A game is fullscreen: the workers stop reading.
pub fn set_paused(on: bool) {
    PAUSED.store(on, Ordering::Relaxed);
}

fn notify() {
    let h = NOTIFY.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_WIDGET_DATA, WPARAM(0), LPARAM(0));
        }
    }
}

fn notify_media() {
    notify();
    let bh = BAR_NOTIFY.load(Ordering::Relaxed);
    if bh != 0 {
        unsafe {
            let _ = PostMessageW(HWND(bh as *mut _), WM_BAR_MEDIA, WPARAM(0), LPARAM(0));
        }
    }
    let dh = DOCK_NOTIFY.load(Ordering::Relaxed);
    if dh != 0 {
        unsafe {
            let _ = PostMessageW(HWND(dh as *mut _), WM_BAR_MEDIA, WPARAM(0), LPARAM(0));
        }
    }
}

fn com() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }
}

// ------------------------------------------------------------------ now playing

#[derive(Clone)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub art: Option<Arc<Pixmap>>,
    pub app_id: String,
    pub accent: (u8, u8, u8),
    /// Secondary dominant RGB from artwork/thumbnail for adaptive ambient gradients.
    pub accent2: (u8, u8, u8),
    /// True when colors came from vibrant album artwork/thumbnail (false = neutral placeholder palette).
    pub has_art_color: bool,
    /// 0.0..=1.0 playback progress when the app reports a timeline.
    pub progress: Option<f32>,
    /// Elapsed / total seconds at the last GSMTC snapshot (use `live_timeline` for real-time display).
    pub pos_secs: Option<(u64, u64)>,
    pub can_seek: bool,
    /// Relative position (pos - start) in 100-ns ticks from GSMTC (or last pause/seek anchor).
    pub tl_base_ticks: i64,
    /// Total duration (end - start) in 100-ns ticks; 0 when unknown/unavailable.
    pub tl_total_ticks: i64,
    /// UTC timestamp in 100-ns ticks (1601-01-01 epoch, matching WinRT `DateTime.UniversalTime`).
    pub tl_anchor_utc: i64,
    /// Effective playback speed (`1.0` normal, `0.0` paused/loading).
    pub tl_rate: f64,
}

#[derive(Clone, Debug)]
pub struct MediaSessionInfo {
    pub app_id: String,
    pub display_name: String,
    pub title: String,
    pub playing: bool,
}

static MEDIA: Mutex<Option<Media>> = Mutex::new(None);
static MEDIA_SESSIONS: Mutex<Vec<MediaSessionInfo>> = Mutex::new(Vec::new());
static PREFERRED_APP: Mutex<String> = Mutex::new(String::new());
static MEDIA_GEN: AtomicU64 = AtomicU64::new(0);
static MEDIA_WANT_WIDGET: AtomicBool = AtomicBool::new(false);
static MEDIA_WANT_BAR: AtomicBool = AtomicBool::new(false);
static MEDIA_KICK: AtomicBool = AtomicBool::new(false);
static MEDIA_STARTED: OnceLock<()> = OnceLock::new();
/// Holds an optimistic Play/Pause toggle briefly so stale GSMTC polls never bounce start->pause->start.
static CMD_EXPECT: Mutex<Option<(bool, Instant)>> = Mutex::new(None);
/// Holds an optimistic seek target briefly while browsers commit `TryChangePlaybackPositionAsync`.
static SEEK_EXPECT: Mutex<Option<(String, i64, i64, Instant)>> = Mutex::new(None);
static MISS_COUNT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Current UTC time in 100-ns FILETIME ticks (exact epoch used by WinRT `DateTime.UniversalTime`).
pub fn now_utc_100ns() -> i64 {
    unsafe {
        let ft = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        (((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)) as i64
    }
}

/// Pure single-source-of-truth playback timeline evaluator.
/// Returns `Some((progress_0_to_1, elapsed_secs, total_secs))` when duration is known (> 1 s).
pub fn compute_timeline(
    playing: bool,
    base_ticks: i64,
    total_ticks: i64,
    anchor_utc: i64,
    rate: f64,
    now_utc: i64,
) -> Option<(f32, u64, u64)> {
    if total_ticks <= 10_000_000 {
        return None;
    }
    let eff_rate = if playing && rate.is_finite() && rate > 0.0 {
        rate.clamp(0.1, 8.0)
    } else {
        0.0
    };
    let elapsed_ticks = if eff_rate > 0.0 && anchor_utc > 0 && now_utc > anchor_utc {
        ((now_utc.saturating_sub(anchor_utc) as f64) * eff_rate) as i64
    } else {
        0
    };
    let cur = base_ticks
        .saturating_add(elapsed_ticks)
        .clamp(0, total_ticks);
    let prog = (cur as f64 / total_ticks as f64).clamp(0.0, 1.0) as f32;
    Some((
        prog,
        (cur / 10_000_000) as u64,
        (total_ticks / 10_000_000) as u64,
    ))
}

/// Real-time playback timeline synchronized from GSMTC's `Position` + `LastUpdatedTime` anchor.
/// Never runs an independent fake clock — pauses, seeks, track changes, and playback rate all derive directly from `m`.
pub fn live_timeline(m: &Media) -> Option<(f32, u64, u64)> {
    compute_timeline(
        m.playing,
        m.tl_base_ticks,
        m.tl_total_ticks,
        m.tl_anchor_utc,
        m.tl_rate,
        now_utc_100ns(),
    )
}

pub fn set_preferred_media_app(app_id: &str) {
    *PREFERRED_APP.lock().unwrap_or_else(|e| e.into_inner()) = app_id.to_string();
    MEDIA_KICK.store(true, Ordering::Relaxed);
}

pub fn preferred_media_app() -> String {
    PREFERRED_APP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn media_sessions() -> Vec<MediaSessionInfo> {
    MEDIA_SESSIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[allow(dead_code)]
pub fn kick_media() {
    start_media_worker();
    MEDIA_KICK.store(true, Ordering::Relaxed);
}

/// Extract a matching two-stop RGB gradient palette from album artwork or video thumbnails.
/// Returns a clean neutral slate-silver palette when artwork is unavailable or monochrome.
fn art_palette(art: Option<&Arc<Pixmap>>) -> ((u8, u8, u8), (u8, u8, u8), bool) {
    let neutral = ((0xD6, 0xDA, 0xE4), (0x7E, 0x86, 0x98), false);
    let Some(pm) = art else { return neutral };
    let (w, h) = (pm.width(), pm.height());
    if w == 0 || h == 0 {
        return neutral;
    }
    let lift = |mut r: f32, mut g: f32, mut b: f32, target: f32| -> (u8, u8, u8) {
        let peak = r.max(g).max(b).max(1.0);
        if peak < target {
            let sc = target / peak;
            r = (r * sc).min(255.0);
            g = (g * sc).min(255.0);
            b = (b * sc).min(255.0);
        }
        (r.round() as u8, g.round() as u8, b.round() as u8)
    };
    // 12-sector hue histogram so two-tone covers (e.g. red + blue) never average into muddy purple.
    let mut bins = [(0f32, 0f32, 0f32, 0f32); 12];
    let mut total_w = 0f32;
    let sx = (w / 14).max(1);
    let sy = (h / 14).max(1);
    let mut y = sy / 2;
    while y < h {
        let mut x = sx / 2;
        while x < w {
            if let Some(p) = pm.pixel(x, y) {
                if p.alpha() > 200 {
                    // tiny-skia surfaces hold BGRA in memory -> read channels via accessors
                    let (r, g, b) = (p.blue() as f32, p.green() as f32, p.red() as f32);
                    let max = r.max(g).max(b);
                    let min = r.min(g).min(b);
                    let delta = max - min;
                    let sat = if max > 1.0 { delta / max } else { 0.0 };
                    if sat > 0.16 && max > 36.0 {
                        let hue = if delta <= 0.001 {
                            0.0
                        } else if max == r {
                            ((g - b) / delta).rem_euclid(6.0)
                        } else if max == g {
                            (b - r) / delta + 2.0
                        } else {
                            (r - g) / delta + 4.0
                        };
                        let bin = ((hue * 2.0) as usize).min(11);
                        let weight = sat * sat + 0.05;
                        bins[bin].0 += r * weight;
                        bins[bin].1 += g * weight;
                        bins[bin].2 += b * weight;
                        bins[bin].3 += weight;
                        total_w += weight;
                    }
                }
            }
            x += sx;
        }
        y += sy;
    }
    if total_w < 0.25 {
        return ((0xE2, 0xE6, 0xEE), (0x86, 0x8E, 0x9E), false);
    }
    let best = (0..12)
        .max_by(|&a, &b| bins[a].3.total_cmp(&bins[b].3))
        .unwrap_or(0);
    let (pr, pg, pb, pw) = (
        bins[best].0 / bins[best].3,
        bins[best].1 / bins[best].3,
        bins[best].2 / bins[best].3,
        bins[best].3,
    );
    let c1 = lift(pr, pg, pb, 225.0);
    // Pick the strongest hue sector at least 60 degrees (2 bins) away on the wheel.
    let second = (0usize..12)
        .filter(|&i| {
            let d = i.abs_diff(best);
            d.min(12 - d) >= 2 && bins[i].3 > pw * 0.12
        })
        .max_by(|&a, &b| bins[a].3.total_cmp(&bins[b].3));
    let c2 = if let Some(si) = second {
        let b2 = bins[si];
        lift(b2.0 / b2.3, b2.1 / b2.3, b2.2 / b2.3, 195.0)
    } else {
        lift(
            pr * 0.72 + pb * 0.28,
            pg * 0.78 + pr * 0.12,
            pb * 0.80 + pg * 0.20,
            185.0,
        )
    };
    (c1, c2, true)
}

/// True when a dock item matches the currently playing GSMTC SourceAppUserModelId.
pub fn app_matches(app_id: &str, exe: Option<&str>, name: &str) -> bool {
    if app_id.is_empty() {
        return false;
    }
    let id = app_id.to_ascii_lowercase();
    if let Some(e) = exe {
        let file = e
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(e)
            .to_ascii_lowercase();
        let stem = file.strip_suffix(".exe").unwrap_or(&file);
        if !stem.is_empty() && (id == file || id == stem || id.contains(stem)) {
            return true;
        }
    }
    let n = name.trim().to_ascii_lowercase();
    !n.is_empty() && n.len() >= 3 && id.contains(&n)
}

fn read_media(prev: Option<&Media>) -> Option<Media> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback;
    use windows::Storage::Streams::DataReader;
    let s = crate::fly_cc::session()?;
    let p = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = p.Title().ok()?.to_string();
    if title.is_empty() {
        return None;
    }
    let app_id = s
        .SourceAppUserModelId()
        .map(|a| a.to_string())
        .unwrap_or_default();
    let mut artist = p.Artist().map(|a| a.to_string()).unwrap_or_default();
    if artist.is_empty() && !app_id.is_empty() {
        artist = crate::shell::friendly_name(None, Some(&app_id), &app_id);
    }
    let raw_status = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus());
    let mut playing = match raw_status {
        Ok(Playback::Playing) => true,
        Ok(Playback::Changing) => prev.is_some_and(|m| m.playing), // keep state during buffering/track transitions
        Ok(_) => false,
        Err(_) => prev.is_some_and(|m| m.playing),
    };
    if let Ok(mut exp) = CMD_EXPECT.lock() {
        if let Some((want, until)) = *exp {
            if Instant::now() < until {
                if raw_status
                    .as_ref()
                    .is_ok_and(|&st| st != Playback::Changing)
                    && playing == want
                {
                    *exp = None; // player confirmed the command
                } else {
                    playing = want; // hold until Windows catches up
                }
            } else {
                *exp = None;
            }
        }
    }
    let can_seek = s
        .GetPlaybackInfo()
        .and_then(|i| i.Controls())
        .and_then(|c| c.IsPlaybackPositionEnabled())
        .unwrap_or(false);
    let raw_rate = s
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackRate())
        .ok()
        .and_then(|r| r.Value().ok())
        .unwrap_or(1.0);
    let is_changing = raw_status.is_ok_and(|st| st == Playback::Changing);
    let tl_rate = if playing && !is_changing && raw_rate.is_finite() && raw_rate > 0.0 {
        raw_rate.clamp(0.1, 8.0)
    } else {
        0.0
    };
    let now_utc = now_utc_100ns();
    let same_track_prev =
        prev.filter(|m| m.title == title && m.artist == artist && m.app_id == app_id);
    let (mut tl_base_ticks, tl_total_ticks, mut tl_anchor_utc) = s
        .GetTimelineProperties()
        .ok()
        .and_then(|tl| {
            let start = tl.StartTime().ok()?.Duration;
            let end = tl.EndTime().ok()?.Duration;
            let pos = tl.Position().ok()?.Duration;
            let total = end.saturating_sub(start);
            if total <= 10_000_000 {
                return None;
            }
            let base = pos.saturating_sub(start).clamp(0, total);
            let raw_updated = tl
                .LastUpdatedTime()
                .ok()
                .map(|dt| dt.UniversalTime)
                .unwrap_or(0);
            let plausible_updated = raw_updated > 0
                && raw_updated <= now_utc.saturating_add(5 * 10_000_000)
                && now_utc.saturating_sub(raw_updated) <= 24 * 3600 * 10_000_000;
            let anchor = if let Some(pm) = same_track_prev {
                if pm.tl_total_ticks == total && pm.tl_base_ticks == base && pm.playing && playing {
                    // Browser has not pushed a new Position snapshot yet: keep the active anchor so progress advances smoothly!
                    if plausible_updated && raw_updated > pm.tl_anchor_utc {
                        raw_updated
                    } else {
                        pm.tl_anchor_utc
                    }
                } else if pm.tl_total_ticks == total && pm.tl_base_ticks == base && !playing {
                    now_utc
                } else if plausible_updated {
                    raw_updated
                } else {
                    now_utc
                }
            } else if plausible_updated {
                raw_updated
            } else {
                now_utc
            };
            Some((base, total, anchor))
        })
        .unwrap_or((0, 0, now_utc));

    // Apply optimistic seek lock briefly until the media player commits the new position (reset immediately on track change).
    if let Ok(mut se) = SEEK_EXPECT.lock() {
        if let Some((ref track, target, exp_total, until)) = *se {
            if track != &title || Instant::now() >= until || exp_total != tl_total_ticks {
                *se = None;
            } else if (tl_base_ticks - target).abs() <= 25_000_000 {
                *se = None; // player caught up
            } else {
                tl_base_ticks = target.clamp(0, tl_total_ticks);
                tl_anchor_utc = now_utc;
            }
        }
    }
    // Transitioning Playing -> Paused: freeze at the exact computed position instead of snapping back to the browser's old snapshot.
    if let Some(pm) = same_track_prev {
        if pm.playing
            && !playing
            && tl_total_ticks == pm.tl_total_ticks
            && tl_base_ticks == pm.tl_base_ticks
        {
            if compute_timeline(
                true,
                pm.tl_base_ticks,
                pm.tl_total_ticks,
                pm.tl_anchor_utc,
                pm.tl_rate,
                now_utc,
            )
            .is_some()
            {
                let elapsed =
                    ((now_utc.saturating_sub(pm.tl_anchor_utc) as f64) * pm.tl_rate) as i64;
                tl_base_ticks = pm
                    .tl_base_ticks
                    .saturating_add(elapsed)
                    .clamp(0, tl_total_ticks);
                tl_anchor_utc = now_utc;
            }
        }
    }
    let (progress, pos_secs) = match compute_timeline(
        playing && !is_changing,
        tl_base_ticks,
        tl_total_ticks,
        tl_anchor_utc,
        tl_rate,
        now_utc,
    ) {
        Some((p, cur, tot)) => (Some(p), Some((cur, tot))),
        None => (None, None),
    };
    // Only reuse cached artwork when we actually have it; retry GSMTC thumbnail while missing (never use app logos).
    let (art, accent, accent2, has_art_color) =
        match prev.filter(|m| m.title == title && m.artist == artist && m.art.is_some()) {
            Some(m) => (m.art.clone(), m.accent, m.accent2, m.has_art_color),
            None => {
                let art = (|| -> Option<Arc<Pixmap>> {
                    let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
                    let size = stream.Size().ok()? as u32;
                    if size == 0 || size > 8 << 20 {
                        return None;
                    }
                    let r = DataReader::CreateDataReader(&stream).ok()?;
                    r.LoadAsync(size).ok()?.get().ok()?;
                    let mut buf = vec![0u8; size as usize];
                    r.ReadBytes(&mut buf).ok()?;
                    crate::gfx::image_bytes(&buf, 256).map(Arc::new)
                })();
                let (accent, accent2, has_art_color) = art_palette(art.as_ref());
                (art, accent, accent2, has_art_color)
            }
        };
    Some(Media {
        title,
        artist,
        playing,
        art,
        app_id,
        accent,
        accent2,
        has_art_color,
        progress,
        pos_secs,
        can_seek,
        tl_base_ticks,
        tl_total_ticks,
        tl_anchor_utc,
        tl_rate,
    })
}

fn same(a: &Option<Media>, b: &Option<Media>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.title == b.title
                && a.artist == b.artist
                && a.playing == b.playing
                && a.art.is_some() == b.art.is_some()
                && a.accent == b.accent
                && a.accent2 == b.accent2
                && a.has_art_color == b.has_art_color
                && a.app_id == b.app_id
                && a.pos_secs == b.pos_secs
                && a.can_seek == b.can_seek
                && a.tl_base_ticks == b.tl_base_ticks
                && a.tl_total_ticks == b.tl_total_ticks
                && a.tl_anchor_utc == b.tl_anchor_utc
                && (a.tl_rate - b.tl_rate).abs() < 0.01
        }
        _ => false,
    }
}

fn start_media_worker() {
    if MEDIA_STARTED.set(()).is_ok() {
        let _ = std::thread::Builder::new()
            .name("widget-media".into())
            .spawn(media_worker);
    }
}

fn media_worker() {
    com();
    loop {
        let want =
            MEDIA_WANT_WIDGET.load(Ordering::Relaxed) || MEDIA_WANT_BAR.load(Ordering::Relaxed);
        if want && !PAUSED.load(Ordering::Relaxed) {
            MEDIA_KICK.store(false, Ordering::Relaxed);
            let prev = MEDIA.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let sessions = crate::fly_cc::list_sessions();
            *MEDIA_SESSIONS.lock().unwrap_or_else(|e| e.into_inner()) = sessions;
            let now = match read_media(prev.as_ref()) {
                Some(m) => {
                    MISS_COUNT.store(0, Ordering::Relaxed);
                    Some(m)
                }
                None => {
                    // Tolerate one transient None during track change / player seek before clearing the pill.
                    let misses = MISS_COUNT.fetch_add(1, Ordering::Relaxed).saturating_add(1);
                    if prev.is_some() && misses < 3 {
                        prev.clone()
                    } else {
                        None
                    }
                }
            };
            if !same(&prev, &now) {
                *MEDIA.lock().unwrap_or_else(|e| e.into_inner()) = now;
                MEDIA_GEN.fetch_add(1, Ordering::Relaxed);
                notify_media();
            }
        }
        // Balanced responsive polling: 450 ms playing, 750 ms idle (50 ms wake slices).
        let playing = MEDIA
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|m| m.playing);
        let slices = if playing { 9 } else { 15 };
        for _ in 0..slices {
            std::thread::sleep(Duration::from_millis(50));
            if MEDIA_KICK.load(Ordering::Relaxed) {
                break;
            }
        }
    }
}

/// Enable or disable the menu bar's Now Playing feed independently of desktop widgets.
pub fn set_bar_media(on: bool) {
    let was = MEDIA_WANT_BAR.swap(on, Ordering::Relaxed);
    if on {
        start_media_worker();
        if !was {
            MEDIA_KICK.store(true, Ordering::Relaxed);
        }
    }
}

/// The latest cached song without waking or changing the worker demand.
pub fn current_media() -> Option<Media> {
    MEDIA.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The song playing now for the desktop widgets, and a generation number.
pub fn media(want: bool) -> (Option<Media>, u64) {
    MEDIA_WANT_WIDGET.store(want, Ordering::Relaxed);
    if want {
        start_media_worker();
    }
    (
        MEDIA.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        MEDIA_GEN.load(Ordering::Relaxed),
    )
}

/// 0 previous, 1 play / pause, 2 next.
/// Optimistically updates UI state for Play/Pause and holds it briefly with `CMD_EXPECT`
/// so stale GSMTC polls never cause a start -> pause -> start flicker.
pub fn media_cmd(which: u8) {
    if which == 0 || which == 2 {
        // Skipping tracks: drop any pending seek override immediately.
        *SEEK_EXPECT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    if which == 1 {
        let now_utc = now_utc_100ns();
        let mut new_state = None;
        if let Ok(mut guard) = MEDIA.lock() {
            if let Some(m) = guard.as_mut() {
                // Freeze the exact live playback position before toggling so pause stops cleanly and resume continues smoothly.
                if m.tl_total_ticks > 10_000_000 {
                    let elapsed = if m.playing && m.tl_rate > 0.0 && now_utc > m.tl_anchor_utc {
                        ((now_utc.saturating_sub(m.tl_anchor_utc) as f64) * m.tl_rate) as i64
                    } else {
                        0
                    };
                    m.tl_base_ticks = m
                        .tl_base_ticks
                        .saturating_add(elapsed)
                        .clamp(0, m.tl_total_ticks);
                    m.tl_anchor_utc = now_utc;
                    m.progress = Some((m.tl_base_ticks as f64 / m.tl_total_ticks as f64) as f32);
                    m.pos_secs = Some((
                        (m.tl_base_ticks / 10_000_000) as u64,
                        (m.tl_total_ticks / 10_000_000) as u64,
                    ));
                }
                m.playing = !m.playing;
                m.tl_rate = if m.playing { 1.0 } else { 0.0 };
                new_state = Some(m.playing);
            }
        }
        if let Some(want) = new_state {
            if let Ok(mut exp) = CMD_EXPECT.lock() {
                *exp = Some((want, Instant::now() + Duration::from_millis(900)));
            }
            MEDIA_GEN.fetch_add(1, Ordering::Relaxed);
            notify_media();
        }
    }
    std::thread::spawn(move || {
        com();
        if let Some(s) = crate::fly_cc::session() {
            let r = match which {
                0 => s.TrySkipPreviousAsync(),
                2 => s.TrySkipNextAsync(),
                _ => s.TryTogglePlayPauseAsync(),
            };
            if let Ok(op) = r {
                let _ = op.get();
            }
        }
        std::thread::sleep(Duration::from_millis(140));
        MEDIA_KICK.store(true, Ordering::Relaxed);
    });
}

/// Seek to `ratio` (0.0..=1.0) inside the current media session's timeline.
pub fn media_seek(ratio: f32) {
    let clamped = ratio.clamp(0.0, 1.0);
    let now_utc = now_utc_100ns();
    if let Ok(mut guard) = MEDIA.lock() {
        if let Some(m) = guard.as_mut() {
            m.progress = Some(clamped);
            if m.tl_total_ticks > 10_000_000 {
                let target = (m.tl_total_ticks as f64 * clamped as f64).round() as i64;
                m.tl_base_ticks = target.clamp(0, m.tl_total_ticks);
                m.tl_anchor_utc = now_utc;
                m.pos_secs = Some((
                    (m.tl_base_ticks / 10_000_000) as u64,
                    (m.tl_total_ticks / 10_000_000) as u64,
                ));
                *SEEK_EXPECT.lock().unwrap_or_else(|e| e.into_inner()) = Some((
                    m.title.clone(),
                    m.tl_base_ticks,
                    m.tl_total_ticks,
                    Instant::now() + Duration::from_millis(1200),
                ));
            } else if let Some((_, tot)) = m.pos_secs {
                m.pos_secs = Some(((tot as f32 * clamped).round() as u64, tot));
            }
            MEDIA_GEN.fetch_add(1, Ordering::Relaxed);
        }
    }
    notify_media();
    let ratio = clamped as f64;
    std::thread::spawn(move || {
        com();
        if let Some(s) = crate::fly_cc::session() {
            if let Ok(tl) = s.GetTimelineProperties() {
                if let (Ok(start), Ok(end)) = (tl.StartTime(), tl.EndTime()) {
                    let total = end.Duration - start.Duration;
                    if total > 10_000_000 {
                        let target = start.Duration + (total as f64 * ratio) as i64;
                        if let Ok(op) = s.TryChangePlaybackPositionAsync(target) {
                            let _ = op.get();
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(180));
        MEDIA_KICK.store(true, Ordering::Relaxed);
    });
}

// ------------------------------------------------------------------ live timer pill (from desktop Focus / Stopwatch)

#[derive(Clone, Debug, PartialEq)]
pub struct LiveTimer {
    pub label: String,
    pub text: String,
    pub progress: Option<f32>, // 0..1 remaining ratio for Focus Timer, None for Stopwatch
    pub accent: (u8, u8, u8),
}

static LIVE_TIMER: Mutex<Option<LiveTimer>> = Mutex::new(None);

pub fn set_live_timer(timer: Option<LiveTimer>) {
    let mut g = LIVE_TIMER.lock().unwrap_or_else(|e| e.into_inner());
    if *g != timer {
        *g = timer;
        drop(g);
        let bh = BAR_NOTIFY.load(Ordering::Relaxed);
        if bh != 0 {
            unsafe {
                let _ = PostMessageW(HWND(bh as *mut _), WM_BAR_MEDIA, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn live_timer() -> Option<LiveTimer> {
    LIVE_TIMER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ------------------------------------------------------------------ weather

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub place: String,
    pub temp: f64,
    /// WMO weather code
    pub code: u32,
    pub day: bool,
    pub hi: f64,
    pub lo: f64,
    /// rain falling now, mm in the last 15 minutes
    pub precip: f64,
    /// the next hour (0..=23) in the coming 12 where rain is likely (chance >= 50%), with that chance
    pub rain_at: Option<(u32, u32)>,
}

/// The first hour after the current one in which rain is likely, from Open-Meteo's hourly forecast.
fn next_rain(f: &serde_json::Value) -> Option<(u32, u32)> {
    let hour_of = |s: &str| s.get(11..13).and_then(|h| h.parse::<u32>().ok());
    let now = f["current"]["time"].as_str()?;
    let (now_day, now_h) = (now.get(..10)?, hour_of(now)?);
    let h = &f["hourly"];
    let times = h["time"].as_array()?;
    for (i, t) in times.iter().enumerate() {
        let t = t.as_str()?;
        let later = t.get(..10)? > now_day || (t.get(..10)? == now_day && hour_of(t)? > now_h);
        if !later {
            continue;
        }
        let prob = h["precipitation_probability"][i].as_u64().unwrap_or(0) as u32;
        let code = h["weather_code"][i].as_u64().unwrap_or(0);
        let mm = h["precipitation"][i].as_f64().unwrap_or(0.0);
        if prob >= 50 && (code >= 51 || mm >= 0.2) {
            return Some((hour_of(t)?, prob));
        }
    }
    None
}

type WeatherEntry = (Instant, Result<Weather, String>);
static WEATHER: Mutex<Option<HashMap<String, WeatherEntry>>> = Mutex::new(None);
static WEATHER_BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WEATHER_GEN: AtomicU64 = AtomicU64::new(0);

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn fetch_weather(city: &str, lang: &str) -> Result<Weather, String> {
    let get = |host: &str, path: &str| -> Result<serde_json::Value, String> {
        let (status, body) = crate::claude_oauth::get(host, path, "Accept: application/json\r\n")?;
        if status != 200 {
            return Err(crate::i18n::fmt!(
                "weather service answered {status}",
                "天气服务返回状态码 {status}"
            ));
        }
        serde_json::from_str(&body).map_err(|_| "bad answer".to_string())
    };
    let g = get(
        "geocoding-api.open-meteo.com",
        &format!(
            "/v1/search?name={}&count=1&language={lang}&format=json",
            enc(city.trim())
        ),
    )?;
    let r = g["results"].get(0).ok_or("city not found")?;
    let (lat, lon) = (
        r["latitude"].as_f64().ok_or("city not found")?,
        r["longitude"].as_f64().ok_or("city not found")?,
    );
    let place = r["name"].as_str().unwrap_or(city).to_string();
    let f = get(
        "api.open-meteo.com",
        &format!("/v1/forecast?latitude={lat:.3}&longitude={lon:.3}&current=temperature_2m,weather_code,is_day,precipitation&hourly=weather_code,precipitation_probability,precipitation&forecast_hours=13&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1"),
    )?;
    let c = &f["current"];
    Ok(Weather {
        place,
        temp: c["temperature_2m"].as_f64().ok_or("no reading")?,
        code: c["weather_code"].as_u64().unwrap_or(0) as u32,
        day: c["is_day"].as_u64().unwrap_or(1) == 1,
        hi: f["daily"]["temperature_2m_max"][0]
            .as_f64()
            .unwrap_or(f64::NAN),
        lo: f["daily"]["temperature_2m_min"][0]
            .as_f64()
            .unwrap_or(f64::NAN),
        precip: c["precipitation"].as_f64().unwrap_or(0.0),
        rain_at: next_rain(&f),
    })
}

/// Return the freshest cached temperature (if any weather widget already fetched one) without making a network request.
pub fn any_cached_weather() -> Option<f64> {
    let g = WEATHER.lock().ok()?;
    let map = g.as_ref()?;
    map.values()
        .filter_map(|(at, res)| res.as_ref().ok().map(|w| (*at, w.temp)))
        .max_by_key(|(at, _)| *at)
        .map(|(_, temp)| temp)
}

/// The last reading for a city (None while the first one is on its way), and a number that changes with any
/// reading. Asks again after 30 minutes, or 5 after a failure.
pub fn weather(city: &str) -> (Option<Result<Weather, String>>, u64) {
    let city = city.trim();
    let lang = if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
        "zh"
    } else {
        "en"
    };
    let gen = WEATHER_GEN.load(Ordering::Relaxed);
    if city.is_empty() {
        return (None, gen);
    }
    let key = format!("{lang}:{}", city.to_lowercase());
    let cur = WEATHER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&key).cloned());
    let stale = cur.as_ref().is_none_or(|(at, r)| {
        at.elapsed() > Duration::from_secs(if r.is_ok() { 1800 } else { 300 })
    });
    if stale && !PAUSED.load(Ordering::Relaxed) {
        let mut busy = WEATHER_BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if !busy.contains(&key) {
            busy.push(key.clone());
            let city = city.to_string();
            let _ = std::thread::Builder::new()
                .name("widget-weather".into())
                .spawn(move || {
                    let r = fetch_weather(&city, lang);
                    WEATHER
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get_or_insert_with(HashMap::new)
                        .insert(key.clone(), (Instant::now(), r));
                    WEATHER_BUSY
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .retain(|k| *k != key);
                    WEATHER_GEN.fetch_add(1, Ordering::Relaxed);
                    notify();
                });
        }
    }
    (cur.map(|c| c.1), gen)
}

/// (label, kind of picture) for a WMO code. Pictures: 0 sun, 1 sun behind a cloud, 2 cloud, 3 fog, 4 rain,
/// 5 snow, 6 thunder.
pub fn describe(code: u32) -> (&'static str, u8) {
    match code {
        0 => ("Clear", 0),
        1 => ("Mostly Clear", 1),
        2 => ("Partly Cloudy", 1),
        3 => ("Cloudy", 2),
        45 | 48 => ("Fog", 3),
        51 => ("Light Drizzle", 4),
        53 | 55 => ("Drizzle", 4),
        56 | 57 => ("Freezing Drizzle", 4),
        61 => ("Light Rain", 4),
        63 => ("Rain", 4),
        65 => ("Heavy Rain", 4),
        66 | 67 => ("Freezing Rain", 4),
        71..=77 => ("Snow", 5),
        80 => ("Light Showers", 4),
        81 => ("Showers", 4),
        82 => ("Heavy Showers", 4),
        85 | 86 => ("Snow Showers", 5),
        95..=99 => ("Thunderstorm", 6),
        _ => ("Cloudy", 2),
    }
}

// ------------------------------------------------------------------ notes and tasks

pub fn notes_path() -> String {
    format!("{}\\notes.txt", crate::config::dir())
}

pub fn tasks_path() -> String {
    format!("{}\\tasks.txt", crate::config::dir())
}

pub fn water_path() -> String {
    format!("{}\\water.txt", crate::config::dir())
}

/// Read today's logged hydration count (`YYYY-MM-DD count`), automatically resetting each morning.
pub fn water_count(today: (i32, i32, i32)) -> u32 {
    let stamp = format!("{:04}-{:02}-{:02}", today.0, today.1, today.2);
    let raw = std::fs::read_to_string(water_path()).unwrap_or_default();
    let mut parts = raw.split_whitespace();
    match (
        parts.next(),
        parts.next().and_then(|n| n.parse::<u32>().ok()),
    ) {
        (Some(d), Some(c)) if d == stamp => c.min(99),
        _ => 0,
    }
}

/// Persist today's hydration count delta (+1 or -1).
pub fn water_add(today: (i32, i32, i32), delta: i32) -> u32 {
    let cur = water_count(today) as i32;
    let next = (cur + delta).clamp(0, 99) as u32;
    let stamp = format!("{:04}-{:02}-{:02}", today.0, today.1, today.2);
    let _ = std::fs::create_dir_all(crate::config::dir());
    let _ = std::fs::write(water_path(), format!("{stamp} {next}\n"));
    next
}

fn mtime(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

type FileCache = Mutex<Option<(Option<SystemTime>, Arc<String>)>>;
static NOTES: FileCache = Mutex::new(None);
static TASKS: FileCache = Mutex::new(None);

fn cached(cache: &FileCache, path: &str) -> (Arc<String>, u64) {
    let t = mtime(path);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.as_ref().is_none_or(|(at, _)| *at != t) {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        *c = Some((t, Arc::new(text.trim_start_matches('\u{feff}').to_string())));
    }
    let Some((at, text)) = c.as_ref() else {
        return (Arc::new(String::new()), 0);
    };
    let stamp = at
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    (text.clone(), stamp)
}

/// The note's text, and a number that changes when the file does.
pub fn notes() -> (Arc<String>, u64) {
    cached(&NOTES, &notes_path())
}

/// Open a file in its editor, made first (with a first line saying what it is for) if missing.
pub fn edit_file(path: &str, first: &str) {
    if !std::path::Path::new(path).exists() {
        let _ = std::fs::create_dir_all(crate::config::dir());
        let _ = std::fs::write(path, first);
    }
    crate::shell::launch(path);
}

pub fn tasks_header() -> &'static str {
    if crate::i18n::lang() == crate::i18n::Lang::ZhCn {
        return "# 每行填写一项任务。可在桌面小组件中勾选完成，每天早晨会自动取消勾选。\r\n";
    }
    "# One task per line. Tick them on the desktop widget; MacDock unticks them every morning.\r\n"
}

/// One task line: "[x] Walk" is done, "[ ] Walk", "- Walk" and "Walk" are not; empty and "#" lines are not tasks.
fn parse_task(line: &str) -> Option<(bool, &str)> {
    let l = line.trim();
    if l.is_empty() || l.starts_with('#') {
        return None;
    }
    let l = l
        .strip_prefix("- ")
        .or_else(|| l.strip_prefix("* "))
        .unwrap_or(l)
        .trim_start();
    for (p, done) in [("[x]", true), ("[X]", true), ("[ ]", false), ("[]", false)] {
        if let Some(rest) = l.strip_prefix(p) {
            return Some((done, rest.trim()));
        }
    }
    Some((false, l))
}

pub fn parse_tasks(text: &str) -> Vec<(bool, String)> {
    text.lines()
        .filter_map(parse_task)
        .map(|(d, t)| (d, t.to_string()))
        .collect()
}

/// The same file with task number i ticked or unticked (every task when i is None, to done).
pub fn set_task(text: &str, i: Option<usize>, done: bool) -> String {
    let mut n = 0;
    let mut out = String::new();
    for line in text.lines() {
        match parse_task(line) {
            Some((_, t)) => {
                if i.is_none_or(|i| i == n) {
                    out.push_str(&format!("[{}] {t}", if done { 'x' } else { ' ' }));
                } else {
                    out.push_str(line);
                }
                n += 1;
            }
            None => out.push_str(line),
        }
        out.push_str("\r\n");
    }
    out
}

fn local_day(t: SystemTime) -> Option<(u16, u16, u16)> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let d = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let ft100 = d.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let ft = FILETIME {
        dwLowDateTime: ft100 as u32,
        dwHighDateTime: (ft100 >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some((local.wYear, local.wMonth, local.wDay))
}

/// The tasks, unticked first thing each day (the file last written on an earlier day with ticks in it).
pub fn tasks() -> (Vec<(bool, String)>, u64) {
    let path = tasks_path();
    let (text, stamp) = cached(&TASKS, &path);
    let list = parse_tasks(&text);
    if list.iter().any(|t| t.0) {
        let today = local_day(SystemTime::now());
        if mtime(&path)
            .and_then(local_day)
            .is_some_and(|d| Some(d) != today)
        {
            let _ = std::fs::write(&path, set_task(&text, None, false));
            return tasks();
        }
    }
    (list, stamp)
}

pub fn toggle_task(i: usize) {
    let path = tasks_path();
    let (text, _) = cached(&TASKS, &path);
    let Some(done) = parse_tasks(&text).get(i).map(|t| t.0) else {
        return;
    };
    let _ = std::fs::write(&path, set_task(&text, Some(i), !done));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_matches_player_id() {
        assert!(app_matches(
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            Some(r"C:\Apps\Spotify.exe"),
            "Spotify"
        ));
        assert!(app_matches(
            "Chrome",
            Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            "Google Chrome"
        ));
        assert!(!app_matches(
            "SpotifyAB.SpotifyMusic",
            Some(r"C:\Windows\notepad.exe"),
            "Notepad"
        ));
        assert!(!app_matches("", Some(r"C:\Apps\Spotify.exe"), "Spotify"));
    }

    #[test]
    fn tasks_parse_and_tick() {
        let text = "# header\r\n[x] Walk\r\n- Read\r\n\r\n[ ] Code\r\nStretch";
        let t = parse_tasks(text);
        assert_eq!(
            t,
            vec![
                (true, "Walk".into()),
                (false, "Read".into()),
                (false, "Code".into()),
                (false, "Stretch".into())
            ]
        );
        let ticked = set_task(text, Some(1), true);
        assert_eq!(parse_tasks(&ticked)[1], (true, "Read".to_string()));
        assert!(ticked.starts_with("# header\r\n[x] Walk\r\n[x] Read\r\n\r\n[ ] Code"));
        let cleared = set_task(&ticked, None, false);
        assert!(parse_tasks(&cleared).iter().all(|t| !t.0));
    }

    #[test]
    fn weather_codes_and_urls() {
        assert_eq!(describe(0).1, 0);
        assert_eq!(describe(63).0, "Rain");
        assert_eq!(describe(96).1, 6);
        assert_eq!(enc("New York"), "New%20York");
        assert_eq!(enc("São"), "S%C3%A3o");
    }

    #[test]
    fn art_palette_neutral_when_missing_and_extracts_dual_gradient() {
        let (c1, c2, has) = art_palette(None);
        assert!(!has);
        // Neutral silver-slate: low saturation (never fake bright pink).
        assert!((c1.0 as i32 - c1.2 as i32).abs() <= 20);
        assert!((c2.0 as i32 - c2.2 as i32).abs() <= 35);

        // Two-tone album cover (BGRA pixels: left half red, right half blue)
        let mut pm = Pixmap::new(28, 28).unwrap();
        for y in 0..28 {
            for x in 0..28 {
                let px = if x < 14 {
                    tiny_skia::PremultipliedColorU8::from_rgba(40, 45, 220, 255).unwrap()
                // BGRA red
                } else {
                    tiny_skia::PremultipliedColorU8::from_rgba(220, 120, 20, 255).unwrap()
                    // BGRA blue
                };
                pm.pixels_mut()[(y * 28 + x) as usize] = px;
            }
        }
        let arc = Arc::new(pm);
        let (a1, a2, has2) = art_palette(Some(&arc));
        assert!(has2);
        let dist = ((a1.0 as i32 - a2.0 as i32).pow(2)
            + (a1.1 as i32 - a2.1 as i32).pow(2)
            + (a1.2 as i32 - a2.2 as i32).pow(2)) as f32;
        assert!(
            dist.sqrt() > 80.0,
            "expected distinct dual gradient colours, got {a1:?} / {a2:?}"
        );
    }

    #[test]
    fn timeline_advances_when_playing_freezes_when_paused_and_handles_rate_and_bounds() {
        let s = 10_000_000i64;
        let total = 200 * s;
        let anchor = 1_000_000 * s;
        let (p, cur, tot) = compute_timeline(
            true,
            10 * s,
            total,
            anchor,
            1.0,
            anchor + 42 * s + 5_000_000,
        )
        .unwrap();
        assert_eq!((cur, tot), (52, 200));
        assert!((p - 0.2625).abs() < 0.001);
        let (p2, cur2, _) =
            compute_timeline(false, 52 * s, total, anchor, 0.0, anchor + 102 * s).unwrap();
        assert_eq!(cur2, 52);
        assert!((p2 - 0.26).abs() < 0.001);
        let (_, cur3, _) =
            compute_timeline(true, 52 * s, total, anchor + 102 * s, 1.5, anchor + 112 * s).unwrap();
        assert_eq!(cur3, 67);
        let (pe, cure, tote) =
            compute_timeline(true, 190 * s, total, anchor, 1.0, anchor + 50 * s).unwrap();
        assert_eq!((cure, tote, pe), (200, 200, 1.0));
        assert!(compute_timeline(true, 0, 0, anchor, 1.0, anchor + 10 * s).is_none());
    }

    /// Live check against Open-Meteo (cargo test weather_live -- --ignored --nocapture).
    #[test]
    #[ignore]
    fn weather_live() {
        let w = fetch_weather("Tangerang", "en").unwrap();
        println!("{w:?}");
        assert!(w.temp > -60.0 && w.temp < 60.0);
    }
}
