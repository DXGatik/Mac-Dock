//! Christmas snow lying on the dock: a drift along the plate's top edge that the pointer ploughs like a
//! snowplough on a road, pushing it into a bank ahead until it falls off the dock's ends. The ploughed road
//! slowly snows over again, so there is always snow to play with.
//!
//! Light on purpose: the drift is part of the dock's cached icon layer and only changes when it is wiped, while
//! flakes fall (a second or so, while the pointer is on the dock and it is drawing anyway) and in steps of
//! GROW_S while it grows back (a timer wakes the dock for those, so it sleeps in between).

use std::time::{Duration, Instant};

use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform};

/// across the plate, whatever its width (the drift stretches with magnification)
const COLS: usize = 240;
/// a step of growing back, and how much of a full drift each step adds
pub const GROW_MS: u32 = 700;
const GROW: f32 = 0.12;
const MAX_FLAKES: usize = 220;
/// DIPs per second squared: snow is light, it drifts down rather than drops
const GRAVITY: f32 = 240.0;
/// the brush: how near the pointer has to be to the drift (DIPs)
const REACH_X: f32 = 9.0;
const REACH_Y: (f32, f32) = (14.0, 9.0);
/// the brush's soft edge (DIPs)
const SOFT: f32 = 6.0;
/// how high a ploughed bank can heap up, in full drifts
const BANK: f32 = 4.0;
/// fresh snow packs down to this much as it is pushed, so a long stroke's bank stays a bank
const PACK: f32 = 0.4;

struct Flake {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    phase: f32,
    crystal: bool,
}

pub struct Pile {
    /// how full each column is, 0..=1 of its resting depth
    fill: Vec<f32>,
    /// columns holding ploughed (already packed) snow, which moves whole when pushed again
    banked: Vec<bool>,
    flakes: Vec<Flake>,
    /// delicate ambient flakes drifting softly across the dock plate while snowing
    ambient: Vec<Flake>,
    /// animation clock driving drifting sway and crystalline sparkles along the snow drift
    sparkle_t: f32,
    /// wall-clock timestamp of the last ambient snow step (independent of dock `dt`, which resets on wake)
    last_ambient: Option<Instant>,
    /// top of the ambient snowfall band in window DIPs (for soft top fade-in)
    ambient_top: f32,
    /// bumped whenever the lying snow drift changes (brush/regrow)
    pub gen: u64,
    /// bumped whenever falling ambient/spilled flakes move (lets dock reuse cached plate/icons layer!)
    pub flake_gen: u64,
    last_mouse: Option<(f32, f32)>,
    last_grow: Instant,
    rng: u64,
    /// active interval (ms) of the dock's snow timer, or 0 when stopped
    pub timer_ms: u32,
    /// active monthly seasonal theme (`None` = disabled, `Jan`/`Dec` = snow + drift cap)
    season: Option<crate::config::Season>,
}

/// The plate as the drift sees it (DIPs, window space).
#[derive(Clone, Copy)]
pub struct Plate {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub radius: f32,
}

impl Plate {
    fn span(&self) -> (f32, f32) {
        (
            self.left + self.radius * 0.22,
            self.left + self.width - self.radius * 0.22,
        )
    }

    /// the plate's top edge at x, following its rounded corners
    fn edge(&self, x: f32) -> f32 {
        let r = self.radius;
        let dx = (x - self.left).min(self.left + self.width - x);
        if dx >= r {
            self.top
        } else {
            let k = r - dx;
            self.top + r - (r * r - k * k).max(0.0).sqrt()
        }
    }

    fn taper(&self, x: f32) -> f32 {
        let (x0, x1) = self.span();
        let d = ((x - x0).min(x1 - x) / (self.radius * 1.5)).clamp(0.0, 1.0);
        d.sqrt() * (2.0 - d).min(1.0)
    }

    /// a full drift's depth at x: soft mounds that stay put as the dock grows (slow waves in plate-local x)
    fn depth(&self, x: f32) -> f32 {
        let u = x - self.left;
        (4.4 + 1.5 * (u * 0.043 + 1.3).sin()
            + 0.8 * (u * 0.11 + 0.4).sin()
            + 0.25 * (u * 0.31 + 2.1).sin())
        .max(2.2)
            * self.taper(x)
    }

    fn col_x(&self, i: usize) -> f32 {
        let (x0, x1) = self.span();
        x0 + (x1 - x0) * i as f32 / (COLS - 1) as f32
    }
}

impl Default for Pile {
    fn default() -> Self {
        Self::new()
    }
}

impl Pile {
    pub fn new() -> Pile {
        Pile {
            fill: vec![1.0; COLS],
            banked: vec![false; COLS],
            flakes: Vec::new(),
            ambient: Vec::new(),
            sparkle_t: 0.0,
            last_ambient: None,
            ambient_top: 0.0,
            gen: 0,
            flake_gen: 0,
            last_mouse: None,
            last_grow: Instant::now(),
            rng: 0x9E37_79B9_7F4A_7C15,
            timer_ms: 0,
            season: Some(crate::config::Season::Dec),
        }
    }

    pub fn set_season(&mut self, season: Option<crate::config::Season>) {
        if self.season != season {
            self.season = season;
            self.gen += 1;
            self.flake_gen += 1;
        }
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Flakes still falling: the dock has to keep drawing.
    pub fn falling(&self) -> bool {
        !self.flakes.is_empty()
    }

    /// Some of the drift is missing: grow it back on the timer.
    pub fn growing(&self) -> bool {
        self.fill.iter().any(|&f| f < 1.0)
    }

    /// Plough the snow the pointer passes over (pointer in window DIPs), like a snowplough on a road: the
    /// pointer clears the drift under it and pushes it ahead into a bank, and what is pushed past either end
    /// of the plate tumbles off there. A straight-down poke pushes to both sides.
    pub fn brush(&mut self, mx: f32, my: f32, p: Plate) {
        let prev = self.last_mouse.replace((mx, my));
        let Some((px, py)) = prev else { return };
        if (mx - px).abs() + (my - py).abs() < 0.3 {
            return; // a resting pointer doesn't plough
        }
        let near = |x: f32, y: f32| {
            y >= p.top - REACH_Y.0
                && y <= p.top + REACH_Y.1
                && x >= p.left - REACH_X
                && x <= p.left + p.width + REACH_X
        };
        if !near(mx, my) && !near(px, py) {
            return;
        }
        let dx = mx - px;
        let dir = if dx > 0.4 {
            1.0
        } else if dx < -0.4 {
            -1.0
        } else {
            0.0
        };
        // everything between the last and this position, so a quick swipe doesn't skip columns; the blade's
        // front edge is hard, its back edge a soft slope
        let (lo, hi) = (px.min(mx), px.max(mx));
        let (a, b) = (
            lo - REACH_X - if dir > 0.0 { SOFT } else { 0.0 },
            hi + REACH_X + if dir < 0.0 { SOFT } else { 0.0 },
        );
        let mut load = 0.0f32;
        for i in 0..COLS {
            let x = p.col_x(i);
            if x < a || x > b || self.fill[i] <= 0.02 {
                continue;
            }
            // only where the pointer is level with the drift along the way
            let t = if dx.abs() > 0.01 {
                ((x - px) / dx).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if !near(x, py + (my - py) * t) {
                continue;
            }
            let behind = if dir > 0.0 {
                lo - x
            } else if dir < 0.0 {
                x - hi
            } else {
                0.0
            };
            let keep = ((behind - (REACH_X - 2.0)) / (SOFT + 2.0)).clamp(0.0, 1.0);
            if self.fill[i] > keep {
                // fresh snow packs down as it is pushed (so a long stroke's bank stays a bank); the bank itself
                // is already packed and moves whole
                let take = self.fill[i] - keep;
                load += if self.banked[i] { take } else { take * PACK };
                self.fill[i] = keep;
                self.banked[i] = false;
            }
        }
        if load <= 0.0 {
            return;
        }
        // push the load into a bank just ahead of the blade
        let (x0, x1) = p.span();
        let col = |x: f32| ((x - x0) / (x1 - x0) * (COLS - 1) as f32).round() as i32;
        if dir == 0.0 {
            self.bank(col(mx - REACH_X - 1.0), -1, load * 0.5, p);
            self.bank(col(mx + REACH_X + 1.0), 1, load * 0.5, p);
        } else {
            self.bank(col(mx + dir * (REACH_X + 1.0)), dir as i32, load, p);
        }
        self.gen += 1;
        self.last_grow = Instant::now(); // the ploughed road stays clear a moment before it snows again
    }

    /// Heap `load` (in columns of full drift) from column `from` onwards in direction `dir`, up to a bank's
    /// height per column; whatever runs past the plate's end falls off it.
    fn bank(&mut self, from: i32, dir: i32, mut load: f32, p: Plate) {
        let mut i = from;
        while load > 0.001 {
            if i < 0 || i >= COLS as i32 {
                self.spill(if i < 0 { 0 } else { COLS - 1 }, dir as f32, load, p);
                break;
            }
            let c = i as usize;
            // the bank's profile: rises off the blade, peaks, then trails away ahead of it
            let k = (i - from).unsigned_abs() as f32;
            let cap = (1.0
                + (BANK - 1.0) * ((k + 1.0) / 5.0).min(1.0) * (-(k - 5.0).max(0.0) / 22.0).exp())
            .max(1.2);
            let room = (cap - self.fill[c]).max(0.0);
            let put = room.min(load);
            self.fill[c] += put;
            load -= put;
            i += dir;
        }
        // round the heap off (it keeps its snow: a [1 2 1] pass moves it between neighbours)
        // only at the blade's face: the profile is smooth already, and smoothing the whole bank every frame
        // of a stroke would flatten it
        let (s, e) = (
            (from - 2 * dir).min(from + 3 * dir).max(1),
            (from - 2 * dir).max(from + 3 * dir).min(COLS as i32 - 2),
        );
        let (s, e) = (s as usize, e.max(s - 1) as usize);
        for _ in 0..1 {
            let f = self.fill.clone();
            for c in s..=e {
                self.fill[c] = (f[c - 1] + 2.0 * f[c] + f[c + 1]) / 4.0;
            }
        }
        let lo = from.min(i).min(from - 3 * dir.abs()).clamp(0, COLS as i32) as usize;
        let hi = (from.max(i) + 3).clamp(0, COLS as i32) as usize;
        for c in lo..hi {
            self.banked[c] |= self.fill[c] > 0.02;
        }
    }

    /// Snow pushed off the end of the plate at column `c`: it tumbles off the edge and falls.
    fn spill(&mut self, c: usize, dir: f32, load: f32, p: Plate) {
        let x = p.col_x(c);
        let top = p.edge(x) - p.depth(x).max(3.0) * 1.2;
        let n = (load * 3.0).ceil().min(14.0) as usize;
        for _ in 0..n {
            if self.flakes.len() >= MAX_FLAKES {
                break;
            }
            let (j1, j2, j3, j4) = (self.rand(), self.rand(), self.rand(), self.rand());
            self.flakes.push(Flake {
                x: x + dir * 2.0 * j1,
                y: top + 4.0 * j2,
                vx: dir * (25.0 + 70.0 * j1),
                vy: -15.0 - 35.0 * j3,
                r: 0.9 + 1.4 * j3,
                phase: j4 * std::f32::consts::TAU,
                crystal: j3 > 0.62,
            });
        }
    }

    /// Gentle ambient falling snow + sparkling drift clock (separate from brushed/spilled `flakes`).
    /// Uses its own wall-clock timestamp (`last_ambient`) so idle `TIMER_SNOW` wakes advance at real
    /// speed even though `Dock::wake()` resets the dock's hover `last_t` to `now`.
    pub fn step_ambient(&mut self, now: Instant, p: Plate, bottom: f32) -> bool {
        let first = self.last_ambient.is_none();
        let dt = match self.last_ambient {
            Some(prev) => now.duration_since(prev).as_secs_f32().clamp(0.0, 0.25),
            None => 0.016,
        };
        if !first && dt < 0.001 {
            return false;
        }
        self.last_ambient = Some(now);
        self.ambient_top = p.top - 52.0;
        self.sparkle_t += dt;
        let want = ((p.width / 34.0).round() as usize).clamp(8, 28);
        if self.ambient.len() < want && p.width > 40.0 {
            while self.ambient.len() < want {
                let (j1, j2, j3, j4) = (self.rand(), self.rand(), self.rand(), self.rand());
                self.ambient.push(Flake {
                    x: p.left + j1 * p.width,
                    y: self.ambient_top + j2 * (bottom - self.ambient_top).max(24.0),
                    vx: (j3 - 0.5) * 20.0,
                    vy: 34.0 + 34.0 * j2,
                    r: 0.95 + 1.45 * j3,
                    phase: j4 * std::f32::consts::TAU,
                    crystal: j3 > 0.68,
                });
            }
        }
        let x_lo = p.left - 16.0;
        let x_span = (p.width + 32.0).max(1.0);
        for f in &mut self.ambient {
            f.x += (f.vx + (self.sparkle_t * 1.45 + f.phase).sin() * 14.0) * dt;
            f.x = x_lo + (f.x - x_lo).rem_euclid(x_span);
            f.y += f.vy * dt;
            if f.y - f.r > bottom {
                f.y = self.ambient_top - (f.phase * 2.5);
                f.x = p.left + ((f.x - p.left + p.width * 0.37).rem_euclid(p.width.max(1.0)));
            }
        }
        self.flake_gen += 1;
        true
    }

    /// Clear the ambient clock while hidden so revealing after a pause does not jump.
    pub fn pause_ambient(&mut self) {
        self.last_ambient = None;
    }

    /// Move the falling flakes and grow the drift back. Returns whether anything drawn changed.
    pub fn step(&mut self, dt: f32, bottom: f32, now: Instant) -> bool {
        let mut changed = false;
        let mut drift_changed = false;
        if !self.flakes.is_empty() {
            if self.last_ambient.is_none() {
                self.sparkle_t += dt;
            }
            for f in &mut self.flakes {
                f.vy += GRAVITY * dt;
                f.vx += (self.sparkle_t * 3.0 + f.phase).sin() * 24.0 * dt;
                f.vx *= (1.0 - 2.2 * dt).max(0.0);
                f.x += f.vx * dt;
                f.y += f.vy * dt;
            }
            self.flakes.retain(|f| f.y - f.r < bottom);
            changed = true;
        }
        if self.growing()
            && now.duration_since(self.last_grow) >= Duration::from_millis(GROW_MS as u64)
        {
            self.last_grow = now;
            for i in 0..COLS {
                if self.fill[i] < 1.0 {
                    let j = self.rand();
                    let v = self.fill[i] + GROW * (0.6 + 0.8 * j);
                    // snap the last sliver so regrowth always ends and the timer stops
                    self.fill[i] = if v > 0.97 { 1.0 } else { v };
                }
            }
            // soften the steps between columns so the drift fills in as a slope, not stripes
            let f = self.fill.clone();
            for i in 1..COLS - 1 {
                if f[i] < 1.0 {
                    self.fill[i] = (f[i - 1] + 2.0 * f[i] + f[i + 1]) / 4.0;
                }
            }
            drift_changed = true;
            changed = true;
        }
        if drift_changed {
            self.gen += 1;
        } else if changed {
            self.flake_gen += 1;
        }
        changed
    }

    /// Forget the pointer (it left the dock), so coming back doesn't wipe a line from where it was.
    pub fn pointer_left(&mut self) {
        self.last_mouse = None;
    }

    /// The drift as it is now, and the icicles under its full parts.
    pub fn paths(&self, p: Plate) -> Option<(Path, Option<Path>)> {
        if p.width < 4.0 * p.radius {
            return None;
        }
        let lip = |x: f32, fill: f32| p.edge(x) + 2.2 * p.taper(x) * fill.min(1.0).sqrt();
        // one closed shape per run of lying snow, so a wiped gap leaves no line behind
        let mut pb = PathBuilder::new();
        let mut i = 0;
        while i < COLS {
            if self.fill[i] <= 0.03 {
                i += 1;
                continue;
            }
            let s = i.saturating_sub(1);
            while i < COLS && self.fill[i] > 0.03 {
                i += 1;
            }
            let e = i.min(COLS - 1);
            for k in s..=e {
                let x = p.col_x(k);
                let y = p.edge(x) - p.depth(x) * self.fill[k] + 0.4;
                if k == s {
                    pb.move_to(x, y)
                } else {
                    pb.line_to(x, y)
                }
            }
            for k in (s..=e).rev() {
                let x = p.col_x(k);
                pb.line_to(x, lip(x, self.fill[k]));
            }
            pb.close();
        }
        let cap = pb.finish()?;
        // short icicles off the lip where the drift is whole, unevenly spaced and sized
        let mut db = PathBuilder::new();
        let (x0, x1) = p.span();
        let mut x = x0 + p.radius * 1.8;
        let mut n = 0u32;
        while x < x1 - p.radius * 1.8 {
            let i = (((x - x0) / (x1 - x0)) * (COLS - 1) as f32).round() as usize;
            let full = self.fill[i.min(COLS - 1)].min(1.0);
            if full > 0.6 {
                let f = (n as f32 * 1.7 + 0.3).sin() * 0.5 + 0.5;
                let (w, len) = (
                    1.3 + 0.9 * f,
                    (2.4 + 3.2 * ((n as f32 * 2.9).sin() * 0.5 + 0.5)) * (full - 0.6) / 0.4,
                );
                let y = lip(x, full) - 0.6;
                db.move_to(x - w, y);
                db.line_to(x + w, y);
                db.quad_to(x + w * 0.5, y + len * 0.6, x, y + len);
                db.quad_to(x - w * 0.5, y + len * 0.6, x - w, y);
                db.close();
            }
            x += 26.0 + 30.0 * ((n as f32 * 2.3 + 0.7).sin() * 0.5 + 0.5);
            n += 1;
        }
        Some((cap, db.finish()))
    }

    /// Draw the seasonal top cap: snow drift + icicles in Jan/Dec, soft petal/leaf garland in blossom/autumn months.
    pub fn draw(&self, pm: &mut PixmapMut, base: Transform, p: Plate, light: bool) {
        let Some(season) = self.season else { return };
        if !season.has_snow_cap() {
            use crate::config::ParticleKind;
            if matches!(
                season.particle(),
                ParticleKind::SakuraPetal | ParticleKind::HeartPetal | ParticleKind::MapleLeaf
            ) {
                let pal = season.palette();
                let (x0, x1) = p.span();
                let count = ((x1 - x0) / 38.0).round().max(4.0) as usize;
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                for k in 0..count {
                    let u = (k as f32 + 0.5) / count as f32;
                    let sx = x0 + (x1 - x0) * u;
                    let sy = p.edge(sx) + 0.6;
                    let (r, g, b) = pal[k % 3];
                    paint.set_color(Color::from_rgba8(b, g, r, 0xD8));
                    let ang = (k as f32 * 1.37).sin() * 0.7;
                    let (dx, dy) = (ang.cos() * 3.4, ang.sin() * 1.8);
                    let mut pb = PathBuilder::new();
                    pb.move_to(sx - dx, sy - dy);
                    pb.quad_to(sx, sy - 3.6, sx + dx, sy + dy);
                    pb.quad_to(sx, sy + 2.4, sx - dx, sy - dy);
                    pb.close();
                    if let Some(leaf) = pb.finish() {
                        pm.fill_path(&leaf, &paint, FillRule::Winding, base, None);
                    }
                }
            }
            return;
        }
        let Some((cap, icicles)) = self.paths(p) else {
            return;
        };
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        // a soft shadow under it
        paint.set_color(Color::from_rgba8(
            0x30,
            0x18,
            0x08,
            if light { 0x58 } else { 0x34 },
        ));
        pm.fill_path(
            &cap,
            &paint,
            FillRule::Winding,
            base.pre_translate(0.0, 0.9),
            None,
        );
        let low = if light {
            (0xE2, 0xCC, 0xB8)
        } else {
            (0xF6, 0xEA, 0xE2)
        }; // cool blue-grey underside
        if let Some(g) = tiny_skia::LinearGradient::new(
            tiny_skia::Point::from_xy(0.0, p.top - 6.0),
            tiny_skia::Point::from_xy(0.0, p.top + 2.5),
            vec![
                tiny_skia::GradientStop::new(0.0, Color::from_rgba8(0xFF, 0xFF, 0xFF, 0xFC)),
                tiny_skia::GradientStop::new(1.0, Color::from_rgba8(low.0, low.1, low.2, 0xF6)),
            ],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        ) {
            paint.shader = g;
        }
        pm.fill_path(&cap, &paint, FillRule::Winding, base, None);
        if let Some(ic) = &icicles {
            pm.fill_path(ic, &paint, FillRule::Winding, base, None);
        }
        // an outline so white snow still reads on a white wallpaper
        let mut line = Paint {
            anti_alias: true,
            ..Default::default()
        };
        line.set_color(Color::from_rgba8(
            0x50,
            0x3C,
            0x30,
            if light { 0x5C } else { 0x22 },
        ));
        let st = Stroke {
            width: if light { 0.8 } else { 0.6 },
            ..Default::default()
        };
        pm.stroke_path(&cap, &line, &st, base, None);
        if let Some(ic) = &icicles {
            pm.stroke_path(ic, &line, &st, base, None);
        }
        // Subtle animated ice-crystal sparkles twinkling along the snow drift ridge.
        let (x0, x1) = p.span();
        let count = ((x1 - x0) / 56.0).round().max(4.0) as usize;
        for k in 0..count {
            let u = (k as f32 + 0.5) / count as f32;
            let sx = x0 + (x1 - x0) * u;
            let col = ((u * (COLS - 1) as f32).round() as usize).min(COLS - 1);
            if self.fill[col] < 0.35 {
                continue;
            }
            let pulse = ((self.sparkle_t * (1.8 + (k % 3) as f32 * 0.45) + k as f32 * 1.9).sin()
                * 0.5
                + 0.5)
                .powi(3);
            if pulse < 0.35 {
                continue;
            }
            let sy = p.edge(sx) - p.depth(sx) * self.fill[col] * 0.48;
            let len = (1.8 + 1.8 * pulse) as f32;
            let mut sb = PathBuilder::new();
            sb.move_to(sx - len, sy);
            sb.line_to(sx + len, sy);
            sb.move_to(sx, sy - len);
            sb.line_to(sx, sy + len);
            if let Some(sp) = sb.finish() {
                let mut sp_paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                sp_paint.set_color(Color::from_rgba8(0xFF, 0xFF, 0xFF, (pulse * 225.0) as u8));
                let sp_st = Stroke {
                    width: 0.9,
                    line_cap: tiny_skia::LineCap::Round,
                    ..Default::default()
                };
                pm.stroke_path(&sp, &sp_paint, &sp_st, base, None);
            }
        }
    }

    /// Falling seasonal particles (snow, sakura/heart petals, golden fireflies, monsoon rain, maple leaves, embers).
    pub fn draw_flakes(&self, pm: &mut PixmapMut, base: Transform, bottom: f32, light: bool) {
        use crate::config::ParticleKind;
        let season = self.season.unwrap_or(crate::config::Season::Dec);
        let kind = season.particle();
        let pal = season.palette();
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        let ambient_iter = self.ambient.iter().enumerate().map(|(i, f)| (i, f, true));
        let spilled_iter = self.flakes.iter().enumerate().map(|(i, f)| (i, f, false));
        for (idx, f, is_ambient) in ambient_iter.chain(spilled_iter) {
            let bot_fade = ((bottom - f.y) / 18.0).clamp(0.0, 1.0);
            let top_fade = if is_ambient {
                ((f.y - self.ambient_top) / 14.0).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let a = bot_fade * top_fade;
            if a < 0.02 {
                continue;
            }
            let twinkle = 0.78 + 0.22 * (self.sparkle_t * 2.8 + f.phase * 2.0).sin();
            let alpha = (a * twinkle).clamp(0.0, 1.0);
            let (pr, pg, pb_col) = pal[idx % 3];
            match kind {
                ParticleKind::Snow => {
                    if let Some(c) =
                        PathBuilder::from_circle(f.x, f.y, f.r + if light { 0.55 } else { 0.4 })
                    {
                        paint.set_color(Color::from_rgba8(
                            0x50,
                            0x3C,
                            0x30,
                            ((if light { 0x58 } else { 0x30 }) as f32 * alpha) as u8,
                        ));
                        pm.fill_path(&c, &paint, FillRule::Winding, base, None);
                    }
                    if f.crystal {
                        let mut pb = PathBuilder::new();
                        let arm = f.r * 1.45;
                        let rot = self.sparkle_t * 0.8 + f.phase;
                        for k in 0..3 {
                            let ang = rot + k as f32 * (std::f32::consts::PI / 3.0);
                            let (dx, dy) = (ang.cos() * arm, ang.sin() * arm);
                            pb.move_to(f.x - dx, f.y - dy);
                            pb.line_to(f.x + dx, f.y + dy);
                        }
                        if let Some(star) = pb.finish() {
                            paint.set_color(Color::from_rgba8(
                                pb_col,
                                pg,
                                pr,
                                (0xF0 as f32 * alpha) as u8,
                            ));
                            let st = Stroke {
                                width: 0.75,
                                line_cap: tiny_skia::LineCap::Round,
                                ..Default::default()
                            };
                            pm.stroke_path(&star, &paint, &st, base, None);
                        }
                    } else if let Some(c) = PathBuilder::from_circle(f.x, f.y, f.r) {
                        paint.set_color(Color::from_rgba8(
                            pb_col,
                            pg,
                            pr,
                            (0xF4 as f32 * alpha) as u8,
                        ));
                        pm.fill_path(&c, &paint, FillRule::Winding, base, None);
                    }
                }
                ParticleKind::SakuraPetal | ParticleKind::HeartPetal => {
                    let rot = self.sparkle_t * 1.5 + f.phase;
                    let (ux, uy) = (rot.cos() * f.r * 1.9, rot.sin() * f.r * 1.9);
                    let (nx, ny) = (-rot.sin() * f.r * 1.1, rot.cos() * f.r * 1.1);
                    let mut p = PathBuilder::new();
                    p.move_to(f.x - ux, f.y - uy);
                    p.quad_to(f.x + nx, f.y + ny, f.x + ux, f.y + uy);
                    p.quad_to(f.x - nx, f.y - ny, f.x - ux, f.y - uy);
                    p.close();
                    if let Some(petal) = p.finish() {
                        paint.set_color(Color::from_rgba8(
                            pb_col,
                            pg,
                            pr,
                            (0xEA as f32 * alpha) as u8,
                        ));
                        pm.fill_path(&petal, &paint, FillRule::Winding, base, None);
                    }
                }
                ParticleKind::MapleLeaf => {
                    let rot = self.sparkle_t * 1.9 + f.phase;
                    let sz = f.r * 2.25;
                    let (ux, uy) = (rot.cos() * sz, rot.sin() * sz);
                    let (nx, ny) = (-rot.sin() * sz * 0.65, rot.cos() * sz * 0.65);
                    let mut p = PathBuilder::new();
                    p.move_to(f.x + ux, f.y + uy);
                    p.line_to(f.x + nx, f.y + ny);
                    p.line_to(f.x - ux * 0.85, f.y - uy * 0.85);
                    p.line_to(f.x - nx, f.y - ny);
                    p.close();
                    if let Some(leaf) = p.finish() {
                        paint.set_color(Color::from_rgba8(
                            pb_col,
                            pg,
                            pr,
                            (0xEE as f32 * alpha) as u8,
                        ));
                        pm.fill_path(&leaf, &paint, FillRule::Winding, base, None);
                    }
                }
                ParticleKind::Rain => {
                    let mut p = PathBuilder::new();
                    let len = (f.r * 4.2).max(5.5);
                    p.move_to(f.x - len * 0.24, f.y - len);
                    p.line_to(f.x, f.y);
                    if let Some(drop_s) = p.finish() {
                        paint.set_color(Color::from_rgba8(
                            pb_col,
                            pg,
                            pr,
                            (0xBE as f32 * alpha) as u8,
                        ));
                        let st = Stroke {
                            width: (0.85 * (f.r / 1.4)).clamp(0.65, 1.35),
                            line_cap: tiny_skia::LineCap::Round,
                            ..Default::default()
                        };
                        pm.stroke_path(&drop_s, &paint, &st, base, None);
                    }
                }
                ParticleKind::Firefly | ParticleKind::Ember => {
                    let glow = ((self.sparkle_t * 2.2 + f.phase * 2.7).sin() * 0.5 + 0.5).powi(2);
                    let ga = alpha * (0.35 + 0.65 * glow);
                    if let Some(halo) = PathBuilder::from_circle(f.x, f.y, f.r * (2.1 + glow * 1.1))
                    {
                        paint.set_color(Color::from_rgba8(
                            pb_col,
                            pg,
                            pr,
                            (0x52 as f32 * ga) as u8,
                        ));
                        pm.fill_path(&halo, &paint, FillRule::Winding, base, None);
                    }
                    if let Some(core) = PathBuilder::from_circle(f.x, f.y, f.r * 0.95) {
                        paint.set_color(Color::from_rgba8(
                            0xFF,
                            0xFA,
                            0xEC,
                            (0xF2 as f32 * ga) as u8,
                        ));
                        pm.fill_path(&core, &paint, FillRule::Winding, base, None);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Plate = Plate {
        left: 20.0,
        top: 40.0,
        width: 460.0,
        radius: 18.0,
    };

    #[test]
    fn ploughing_banks_spills_off_the_end_and_grows_back() {
        let mut s = Pile::new();
        s.brush(100.0, 38.0, P);
        assert!(!s.growing(), "the first position only arms the plough");
        for x in (110..=160).step_by(10) {
            s.brush(x as f32, 38.0, P);
        }
        assert!(
            s.growing() && !s.falling(),
            "mid-dock the snow is pushed, not dropped"
        );
        let wiped = s.fill.iter().filter(|&&f| f == 0.0).count();
        assert!(wiped > 20 && wiped < 60, "{wiped} columns wiped");
        let total: f32 = s.fill.iter().sum();
        assert!(
            total > COLS as f32 * 0.75,
            "the snow is moved, not lost ({total})"
        );
        assert!(
            s.fill.iter().any(|&f| f > 1.5),
            "a bank heaps up ahead of the pointer"
        );
        // a long stroke in small steps (as the dock sees a real swipe) keeps its bank instead of wearing it away
        let mut l = Pile::new();
        for k in 0..=34 {
            l.brush(60.0 + k as f32 * 8.0, 39.0, P);
        }
        let peak = l.fill.iter().cloned().fold(0.0, f32::max);
        let total: f32 = l.fill.iter().sum();
        assert!(
            peak > 2.5 && total > COLS as f32 * 0.6,
            "bank peak {peak}, total {total}"
        );
        // on to the right end: the bank tumbles off it
        for x in (170..=500).step_by(10) {
            s.brush(x as f32, 38.0, P);
        }
        assert!(s.falling());
        assert!(s.fill.iter().all(|&f| f <= BANK + 0.01));
        // far above the dock: nothing
        let mut t = Pile::new();
        t.brush(100.0, 0.0, P);
        t.brush(200.0, 0.0, P);
        assert!(!t.growing());
        // the flakes land and are gone; the drift is whole again after enough steps
        let mut now = Instant::now();
        for _ in 0..400 {
            now += Duration::from_millis(16);
            s.step(0.016, 104.0, now);
        }
        assert!(!s.falling());
        for _ in 0..40 {
            now += Duration::from_millis(GROW_MS as u64);
            s.step(0.016, 104.0, now);
        }
        assert!(!s.growing());
    }

    #[test]
    fn ambient_snow_advances_on_idle_timer_without_mouse_motion() {
        let mut s = Pile::new();
        let mut now = Instant::now();
        // First tick spawns ambient flakes even without any mouse movement.
        assert!(s.step_ambient(now, P, 104.0));
        assert!(
            !s.falling(),
            "ambient flakes stay separate from brushed/spilled flakes"
        );
        assert!(!s.ambient.is_empty());
        let g0 = s.flake_gen;
        let y0 = s.ambient[0].y;
        let t0 = s.sparkle_t;

        // Same-millisecond burst is skipped without bumping `flake_gen`.
        assert!(!s.step_ambient(now, P, 104.0));
        assert_eq!(s.flake_gen, g0);

        // Idle TIMER_SNOW ticks (25 ms apart) advance flakes & sparkle clock smoothly at real wall-clock speed.
        now += Duration::from_millis(25);
        assert!(s.step_ambient(now, P, 104.0));
        assert!(s.flake_gen > g0);
        assert!(
            s.sparkle_t > t0 + 0.02,
            "sparkle_t should advance by real dt, got {}",
            s.sparkle_t - t0
        );
        assert!(
            s.ambient[0].y > y0 + 0.6,
            "ambient flake should move noticeably on idle tick"
        );

        // Long pause (e.g. fullscreen) is clamped to 0.25 s; pause_ambient resets cleanly.
        let t1 = s.sparkle_t;
        now += Duration::from_secs(60);
        assert!(s.step_ambient(now, P, 104.0));
        assert!(
            (s.sparkle_t - t1 - 0.25).abs() < 0.001,
            "dt clamped to 0.25 s"
        );
        s.pause_ambient();
        assert!(s.last_ambient.is_none());
    }

    /// A brushed drift with flakes in the air, over a dark and a white plate (target/dock_snow.png).
    #[test]
    #[ignore]
    fn dock_snow_snapshot() {
        use tiny_skia::Pixmap;
        let sc = 3.0;
        let mut out = Pixmap::new(1500, 640).unwrap();
        for (half, (bg, plate, light)) in [
            ((0x60, 0x40, 0x30), (0x50, 0x50, 0x50), false),
            ((0xF4, 0xF4, 0xF4), (0xE8, 0xE8, 0xEA), true),
        ]
        .into_iter()
        .enumerate()
        {
            let mut pm = Pixmap::new(1500, 320).unwrap();
            pm.fill(Color::from_rgba8(bg.0, bg.1, bg.2, 255));
            let base = Transform::from_scale(sc, sc);
            let mut p = Paint {
                anti_alias: true,
                ..Default::default()
            };
            p.set_color(Color::from_rgba8(plate.0, plate.1, plate.2, 0xE0));
            pm.fill_path(
                &crate::gfx::rrect(P.left, P.top, P.width, 58.0, P.radius).unwrap(),
                &p,
                FillRule::Winding,
                base,
                None,
            );
            let mut s = Pile::new();
            // a stroke pushed off the left end, and one stopped mid-dock with its bank
            for x in (0..=14).rev() {
                s.brush(30.0 + x as f32 * 10.0, 38.0, P);
            }
            s.pointer_left();
            for x in 0..=20 {
                s.brush(210.0 + x as f32 * 6.0, 39.0, P);
            }
            let mut now = Instant::now();
            for _ in 0..12 {
                now += Duration::from_millis(16);
                s.step(0.016, 104.0, now);
            }
            s.draw(&mut pm.as_mut(), base, P, light);
            s.draw_flakes(&mut pm.as_mut(), base, 104.0, light);
            out.draw_pixmap(
                0,
                half as i32 * 320,
                pm.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        assert!(crate::gfx::save_png(
            "target/dock_snow.png",
            out.width(),
            out.height(),
            out.data()
        ));
    }
}
