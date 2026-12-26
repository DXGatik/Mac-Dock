//! Original macOS Tahoe-inspired vector icon library & multi-resolution ICO encoder.
//!
//! All icons are synthesized programmatically at runtime with `tiny-skia` superellipse squircles,
//! layered gradients, glass specular highlights, and original vector artwork — zero copyrighted Apple
//! assets are downloaded or bundled. Unsupported apps are framed via `crate::tile::make` to preserve
//! each application's real identity inside a cohesive Tahoe squircle tile.

use std::path::{Path, PathBuf};

use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint,
    PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, SpreadMode, Stroke, Transform,
};

pub const LIB_VERSION: u32 = 5;
const MASTER: u32 = 256;
const BODY_XY: f32 = 15.0;
const BODY_SZ: f32 = 226.0;
const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

#[derive(Clone, Copy)]
pub struct IconMeta {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

pub const LIBRARY: &[IconMeta] = &[
    // Browsers
    IconMeta {
        id: "chrome",
        label: "Chrome (Tahoe)",
        category: "browser",
    },
    IconMeta {
        id: "edge",
        label: "Edge (Tahoe)",
        category: "browser",
    },
    IconMeta {
        id: "firefox",
        label: "Firefox (Tahoe)",
        category: "browser",
    },
    IconMeta {
        id: "brave",
        label: "Brave (Tahoe)",
        category: "browser",
    },
    IconMeta {
        id: "opera",
        label: "Opera (Tahoe)",
        category: "browser",
    },
    // System
    IconMeta {
        id: "finder",
        label: "Finder (File Explorer)",
        category: "system",
    },
    IconMeta {
        id: "settings",
        label: "System Settings",
        category: "system",
    },
    IconMeta {
        id: "trash_empty",
        label: "Trash (Empty)",
        category: "system",
    },
    IconMeta {
        id: "trash_full",
        label: "Trash (Full)",
        category: "system",
    },
    IconMeta {
        id: "this_pc",
        label: "This PC (Mac Display)",
        category: "system",
    },
    IconMeta {
        id: "terminal",
        label: "Terminal",
        category: "system",
    },
    IconMeta {
        id: "task_manager",
        label: "Activity Monitor",
        category: "system",
    },
    IconMeta {
        id: "control_panel",
        label: "Control Panel",
        category: "system",
    },
    IconMeta {
        id: "calculator",
        label: "Calculator",
        category: "system",
    },
    IconMeta {
        id: "notepad",
        label: "Notes (Notepad)",
        category: "system",
    },
    IconMeta {
        id: "paint",
        label: "Studio Paint",
        category: "system",
    },
    IconMeta {
        id: "photos",
        label: "Photos",
        category: "system",
    },
    IconMeta {
        id: "mail",
        label: "Mail",
        category: "system",
    },
    IconMeta {
        id: "calendar",
        label: "Calendar",
        category: "system",
    },
    IconMeta {
        id: "clock",
        label: "Clock",
        category: "system",
    },
    IconMeta {
        id: "store",
        label: "App Store",
        category: "system",
    },
    IconMeta {
        id: "camera",
        label: "Camera",
        category: "system",
    },
    // Dev & Apps
    IconMeta {
        id: "vscode",
        label: "VS Code (Tahoe)",
        category: "dev",
    },
    IconMeta {
        id: "github",
        label: "GitHub Desktop",
        category: "dev",
    },
    IconMeta {
        id: "antigravity",
        label: "Antigravity IDE",
        category: "dev",
    },
    IconMeta {
        id: "gemini",
        label: "Gemini",
        category: "app",
    },
    IconMeta {
        id: "discord",
        label: "Discord",
        category: "app",
    },
    IconMeta {
        id: "slack",
        label: "Slack",
        category: "app",
    },
    IconMeta {
        id: "telegram",
        label: "Telegram",
        category: "app",
    },
    IconMeta {
        id: "whatsapp",
        label: "WhatsApp",
        category: "app",
    },
    IconMeta {
        id: "spotify",
        label: "Spotify",
        category: "app",
    },
    IconMeta {
        id: "vlc",
        label: "VLC Media",
        category: "app",
    },
    IconMeta {
        id: "obs",
        label: "OBS Studio",
        category: "app",
    },
    IconMeta {
        id: "zoom",
        label: "Zoom",
        category: "app",
    },
    IconMeta {
        id: "steam",
        label: "Steam",
        category: "app",
    },
    IconMeta {
        id: "notion",
        label: "Notion",
        category: "app",
    },
    IconMeta {
        id: "obsidian",
        label: "Obsidian",
        category: "app",
    },
    IconMeta {
        id: "archive",
        label: "Archiver (7-Zip/WinRAR)",
        category: "utility",
    },
    IconMeta {
        id: "blender",
        label: "Blender",
        category: "app",
    },
    IconMeta {
        id: "figma",
        label: "Figma",
        category: "app",
    },
    // Folders & Utility fallback
    IconMeta {
        id: "folder",
        label: "Folder (Tahoe)",
        category: "folder",
    },
    IconMeta {
        id: "utility",
        label: "Utility (Fallback)",
        category: "utility",
    },
];

pub fn lib_dir() -> PathBuf {
    PathBuf::from(format!("{}\\tahoe_icons", crate::config::dir()))
}

pub fn ico_path(id: &str) -> PathBuf {
    lib_dir().join(format!("{id}.ico"))
}

pub fn is_library_ico(path: &str) -> bool {
    let dir = lib_dir().to_string_lossy().to_ascii_lowercase();
    let norm = path.trim().trim_matches('"').to_ascii_lowercase();
    !dir.is_empty() && norm.starts_with(&dir)
}

pub fn meta(id: &str) -> Option<&'static IconMeta> {
    LIBRARY.iter().find(|m| m.id == id)
}

/// RGB -> MacDock premultiplied BGRA Color.
#[inline]
fn col(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(b, g, r, a)
}

fn paint_col(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Default::default()
    };
    p.set_color(col(r, g, b, a));
    p
}

fn lin_grad(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    c0: (u8, u8, u8, u8),
    c1: (u8, u8, u8, u8),
) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Default::default()
    };
    if let Some(lg) = LinearGradient::new(
        Point::from_xy(x0, y0),
        Point::from_xy(x1, y1),
        vec![
            GradientStop::new(0.0, col(c0.0, c0.1, c0.2, c0.3)),
            GradientStop::new(1.0, col(c1.0, c1.1, c1.2, c1.3)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        p.shader = lg;
    } else {
        p.set_color(col(c0.0, c0.1, c0.2, c0.3));
    }
    p
}

fn rad_grad(
    cx: f32,
    cy: f32,
    r: f32,
    c0: (u8, u8, u8, u8),
    c1: (u8, u8, u8, u8),
) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Default::default()
    };
    if let Some(rg) = RadialGradient::new(
        Point::from_xy(cx, cy),
        Point::from_xy(cx, cy),
        r.max(1.0),
        vec![
            GradientStop::new(0.0, col(c0.0, c0.1, c0.2, c0.3)),
            GradientStop::new(1.0, col(c1.0, c1.1, c1.2, c1.3)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        p.shader = rg;
    } else {
        p.set_color(col(c0.0, c0.1, c0.2, c0.3));
    }
    p
}

/// Superellipse squircle |x|^5 + |y|^5 = 1 matching macOS continuous corners.
fn squircle(x: f32, y: f32, w: f32, h: f32) -> Option<tiny_skia::Path> {
    const N: usize = 160;
    const E: f64 = 5.0;
    let (cx, cy, a, b) = (
        (x + w / 2.0) as f64,
        (y + h / 2.0) as f64,
        (w / 2.0) as f64,
        (h / 2.0) as f64,
    );
    let mut pb = PathBuilder::new();
    for i in 0..N {
        let t = std::f64::consts::TAU * i as f64 / N as f64;
        let (c, s) = (t.cos(), t.sin());
        let px = cx + a * c.signum() * c.abs().powf(2.0 / E);
        let py = cy + b * s.signum() * s.abs().powf(2.0 / E);
        if i == 0 {
            pb.move_to(px as f32, py as f32);
        } else {
            pb.line_to(px as f32, py as f32);
        }
    }
    pb.close();
    pb.finish()
}

fn fill_squircle_base(
    top: (u8, u8, u8),
    bot: (u8, u8, u8),
) -> Option<(Pixmap, Mask, tiny_skia::Path)> {
    let mut pm = Pixmap::new(MASTER, MASTER)?;
    let (tx, ty, sz) = (BODY_XY, BODY_XY - 2.0, BODY_SZ);
    let shape = squircle(tx, ty, sz, sz)?;
    // Soft Tahoe contact shadow
    if let Some(sh_path) = shape.clone().transform(Transform::from_translate(0.0, 5.0)) {
        if let Some((sh, ox, oy)) = crate::gfx::shadow(&sh_path, 9.5, (0, 0, 0, 0x5C)) {
            pm.draw_pixmap(
                ox.round() as i32,
                oy.round() as i32,
                sh.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    let bg = lin_grad(
        0.0,
        ty,
        0.0,
        ty + sz,
        (top.0, top.1, top.2, 255),
        (bot.0, bot.1, bot.2, 255),
    );
    pm.fill_path(&shape, &bg, FillRule::Winding, Transform::identity(), None);
    let mut mask = Mask::new(MASTER, MASTER)?;
    mask.fill_path(&shape, FillRule::Winding, true, Transform::identity());
    Some((pm, mask, shape))
}

fn finish_glass(pm: &mut Pixmap, mask: &Mask, shape: &tiny_skia::Path, dark_tile: bool) {
    // Top specular Liquid Glass sheen
    let ty = BODY_XY - 2.0;
    if let Some(sheen) = squircle(BODY_XY + 3.0, ty + 2.0, BODY_SZ - 6.0, BODY_SZ * 0.56) {
        let sp = lin_grad(
            0.0,
            ty,
            0.0,
            ty + BODY_SZ * 0.56,
            (255, 255, 255, if dark_tile { 0x3C } else { 0x58 }),
            (255, 255, 255, 0x00),
        );
        pm.fill_path(
            &sheen,
            &sp,
            FillRule::Winding,
            Transform::identity(),
            Some(mask),
        );
    }
    // Crisp glass Fresnel rim
    let rim_a = if dark_tile { 0x4A } else { 0x8C };
    pm.stroke_path(
        shape,
        &lin_grad(
            0.0,
            ty,
            0.0,
            ty + BODY_SZ,
            (255, 255, 255, rim_a),
            (255, 255, 255, 0x1E),
        ),
        &Stroke {
            width: 2.2,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
    // Subtle dark outer edge for separation on bright wallpapers
    pm.stroke_path(
        shape,
        &paint_col(0, 0, 0, if dark_tile { 0x44 } else { 0x1E }),
        &Stroke {
            width: 1.0,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
}

fn stroke_round(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }
}

fn arc_sector(
    cx: f32,
    cy: f32,
    r_in: f32,
    r_out: f32,
    a0_deg: f32,
    a1_deg: f32,
) -> Option<tiny_skia::Path> {
    let steps = 48usize;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let a = (a0_deg + (a1_deg - a0_deg) * (i as f32 / steps as f32)).to_radians();
        let (x, y) = (cx + a.cos() * r_out, cy + a.sin() * r_out);
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    for i in (0..=steps).rev() {
        let a = (a0_deg + (a1_deg - a0_deg) * (i as f32 / steps as f32)).to_radians();
        pb.line_to(cx + a.cos() * r_in, cy + a.sin() * r_in);
    }
    pb.close();
    pb.finish()
}

fn draw_line(pm: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, paint: &Paint) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, paint, &stroke_round(w), Transform::identity(), None);
    }
}

fn draw_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, paint: &Paint) {
    if let Some(c) = PathBuilder::from_circle(cx, cy, r) {
        pm.fill_path(&c, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_rr(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, paint: &Paint) {
    if let Some(p) = crate::gfx::rrect(x, y, w, h, r) {
        pm.fill_path(&p, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn embedded_png(which: &str) -> Option<Pixmap> {
    let bytes: &[u8] = match which {
        "trash_empty" => include_bytes!("../assets/tahoe_trash_empty.png"),
        "trash_full" => include_bytes!("../assets/tahoe_trash_full.png"),
        "this_pc" => include_bytes!("../assets/tahoe_this_pc.png"),
        "antigravity" => include_bytes!("../assets/tahoe_antigravity.png"),
        "github" => include_bytes!("../assets/tahoe_github.png"),
        "discord" => include_bytes!("../assets/tahoe_discord.png"),
        "notepad" => include_bytes!("../assets/tahoe_notepad.png"),
        "gemini" => include_bytes!("../assets/tahoe_gemini.png"),
        _ => return None,
    };
    crate::gfx::image_bytes(bytes, MASTER)
}

/// Crisp photorealistic macOS Tahoe frosted-glass Trash icon scaled to `px` for the Dock.
pub fn dock_trash_pixmap(full: bool, px: u32) -> Option<Pixmap> {
    let id = if full { "trash_full" } else { "trash_empty" };
    let master = embedded_png(id)?;
    let target = px.max(16);
    if master.width() == target && master.height() == target {
        return Some(master);
    }
    let mut out = Pixmap::new(target, target)?;
    let k = target as f32 / master.width().max(1) as f32;
    out.draw_pixmap(
        0,
        0,
        master.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_scale(k, k),
        None,
    );
    Some(out)
}

/// Synthesize a crisp 256×256 premultiplied BGRA master pixmap for any built-in icon ID.
pub fn render(id: &str) -> Option<Pixmap> {
    // Use studio high-res PNG renders for curated hero icons (Trash Empty/Full, This PC, Antigravity,
    // GitHub, Discord, Notepad, Gemini). Trash PNGs already include a calibrated grounded shadow.
    if let Some(hero) = embedded_png(id) {
        return Some(hero);
    }
    let cx = 128.0f32;
    let cy = 126.0f32;
    let (mut pm, mask, shape, dark) = match id {
        "chrome" => {
            let (mut pm, m, s) = fill_squircle_base((250, 252, 255), (225, 232, 244))?;
            if let Some(red) = arc_sector(cx, cy, 34.0, 74.0, -150.0, -30.0) {
                pm.fill_path(
                    &red,
                    &lin_grad(
                        60.0,
                        52.0,
                        196.0,
                        120.0,
                        (242, 76, 61, 255),
                        (218, 45, 38, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if let Some(yel) = arc_sector(cx, cy, 34.0, 74.0, -30.0, 90.0) {
                pm.fill_path(
                    &yel,
                    &lin_grad(
                        190.0,
                        110.0,
                        128.0,
                        200.0,
                        (255, 214, 51, 255),
                        (242, 174, 18, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if let Some(grn) = arc_sector(cx, cy, 34.0, 74.0, 90.0, 210.0) {
                pm.fill_path(
                    &grn,
                    &lin_grad(
                        66.0,
                        190.0,
                        110.0,
                        70.0,
                        (52, 199, 89, 255),
                        (24, 148, 66, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            draw_circle(&mut pm, cx, cy, 38.0, &paint_col(255, 255, 255, 255));
            draw_circle(
                &mut pm,
                cx,
                cy,
                29.0,
                &rad_grad(
                    cx - 8.0,
                    cy - 10.0,
                    38.0,
                    (78, 174, 255, 255),
                    (14, 98, 224, 255),
                ),
            );
            (pm, m, s, false)
        }
        "edge" => {
            let (mut pm, m, s) = fill_squircle_base((246, 252, 255), (218, 236, 248))?;
            if let Some(ring1) = arc_sector(cx, cy, 26.0, 74.0, -170.0, 100.0) {
                pm.fill_path(
                    &ring1,
                    &lin_grad(
                        60.0,
                        60.0,
                        196.0,
                        170.0,
                        (56, 224, 176, 255),
                        (12, 146, 228, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if let Some(ring2) = arc_sector(cx, cy, 32.0, 74.0, 50.0, 220.0) {
                pm.fill_path(
                    &ring2,
                    &lin_grad(
                        160.0,
                        190.0,
                        72.0,
                        100.0,
                        (14, 112, 224, 255),
                        (18, 72, 186, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            draw_circle(
                &mut pm,
                cx + 6.0,
                cy + 4.0,
                27.0,
                &paint_col(240, 249, 255, 255),
            );
            draw_circle(
                &mut pm,
                cx + 6.0,
                cy + 4.0,
                16.0,
                &rad_grad(cx, cy - 4.0, 24.0, (92, 232, 200, 180), (14, 122, 228, 0)),
            );
            (pm, m, s, false)
        }
        "firefox" => {
            let (mut pm, m, s) = fill_squircle_base((44, 24, 96), (24, 14, 62))?;
            draw_circle(
                &mut pm,
                cx,
                cy,
                42.0,
                &rad_grad(
                    cx - 10.0,
                    cy - 12.0,
                    54.0,
                    (124, 92, 255, 255),
                    (38, 62, 186, 255),
                ),
            );
            if let Some(swirl) = arc_sector(cx, cy, 36.0, 72.0, -40.0, 255.0) {
                pm.fill_path(
                    &swirl,
                    &lin_grad(
                        60.0,
                        60.0,
                        190.0,
                        190.0,
                        (255, 202, 40, 255),
                        (255, 68, 72, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            draw_circle(
                &mut pm,
                cx + 22.0,
                cy - 18.0,
                22.0,
                &rad_grad(
                    cx + 18.0,
                    cy - 22.0,
                    26.0,
                    (255, 238, 130, 240),
                    (255, 118, 32, 0),
                ),
            );
            (pm, m, s, true)
        }
        "brave" => {
            let (mut pm, m, s) = fill_squircle_base((255, 120, 48), (214, 38, 56))?;
            let mut pb = PathBuilder::new();
            pb.move_to(cx, 54.0);
            pb.line_to(184.0, 78.0);
            pb.line_to(170.0, 152.0);
            pb.line_to(cx, 198.0);
            pb.line_to(86.0, 152.0);
            pb.line_to(72.0, 78.0);
            pb.close();
            if let Some(sh) = pb.finish() {
                pm.fill_path(
                    &sh,
                    &lin_grad(
                        0.0,
                        54.0,
                        0.0,
                        198.0,
                        (255, 255, 255, 246),
                        (255, 226, 212, 240),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                pm.stroke_path(
                    &sh,
                    &paint_col(160, 24, 38, 100),
                    &stroke_round(4.0),
                    Transform::identity(),
                    None,
                );
            }
            draw_line(
                &mut pm,
                cx,
                92.0,
                104.0,
                118.0,
                10.0,
                &paint_col(232, 68, 42, 255),
            );
            draw_line(
                &mut pm,
                cx,
                92.0,
                152.0,
                118.0,
                10.0,
                &paint_col(232, 68, 42, 255),
            );
            draw_circle(&mut pm, cx, 148.0, 12.0, &paint_col(224, 52, 46, 255));
            (pm, m, s, false)
        }
        "opera" => {
            let (mut pm, m, s) = fill_squircle_base((255, 58, 72), (168, 14, 32))?;
            if let Some(outer) = PathBuilder::from_circle(cx, cy, 68.0) {
                pm.stroke_path(
                    &outer,
                    &lin_grad(
                        0.0,
                        58.0,
                        0.0,
                        194.0,
                        (255, 255, 255, 248),
                        (255, 212, 218, 220),
                    ),
                    &Stroke {
                        width: 26.0,
                        ..Default::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, true)
        }
        "finder" => {
            let (mut pm, m, s) = fill_squircle_base((46, 168, 255), (14, 106, 232))?;
            let mut right = PathBuilder::new();
            right.move_to(132.0, BODY_XY - 4.0);
            right.line_to(BODY_XY + BODY_SZ + 2.0, BODY_XY - 4.0);
            right.line_to(BODY_XY + BODY_SZ + 2.0, BODY_XY + BODY_SZ + 4.0);
            right.line_to(122.0, BODY_XY + BODY_SZ + 4.0);
            right.cubic_to(108.0, 160.0, 114.0, 114.0, 134.0, 88.0);
            right.line_to(120.0, 88.0);
            right.cubic_to(124.0, 62.0, 128.0, 38.0, 132.0, BODY_XY - 4.0);
            right.close();
            if let Some(rp) = right.finish() {
                pm.fill_path(
                    &rp,
                    &lin_grad(
                        120.0,
                        20.0,
                        230.0,
                        230.0,
                        (244, 250, 255, 244),
                        (206, 226, 248, 242),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    Some(&m),
                );
            }
            let dark_ink = paint_col(16, 48, 96, 230);
            draw_line(&mut pm, 82.0, 86.0, 82.0, 116.0, 13.0, &dark_ink);
            draw_line(&mut pm, 174.0, 86.0, 174.0, 116.0, 13.0, &dark_ink);
            let mut smile = PathBuilder::new();
            smile.move_to(64.0, 152.0);
            smile.quad_to(cx, 206.0, 192.0, 152.0);
            if let Some(sp) = smile.finish() {
                pm.stroke_path(
                    &sp,
                    &dark_ink,
                    &stroke_round(13.0),
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, false)
        }
        "settings" => {
            let (mut pm, m, s) = fill_squircle_base((188, 194, 206), (112, 118, 132))?;
            // Precision anodized gear teeth
            for i in 0..10 {
                let a = (i as f32 * 36.0).to_radians();
                let (x0, y0) = (cx + a.cos() * 52.0, cy + a.sin() * 52.0);
                let (x1, y1) = (cx + a.cos() * 76.0, cy + a.sin() * 76.0);
                draw_line(&mut pm, x0, y0, x1, y1, 20.0, &paint_col(42, 46, 56, 230));
            }
            draw_circle(
                &mut pm,
                cx,
                cy,
                62.0,
                &lin_grad(
                    0.0,
                    64.0,
                    0.0,
                    190.0,
                    (242, 245, 250, 255),
                    (156, 162, 176, 255),
                ),
            );
            draw_circle(
                &mut pm,
                cx,
                cy,
                44.0,
                &lin_grad(0.0, 80.0, 0.0, 172.0, (68, 72, 84, 255), (36, 40, 48, 255)),
            );
            draw_circle(
                &mut pm,
                cx,
                cy,
                24.0,
                &lin_grad(
                    0.0,
                    102.0,
                    0.0,
                    150.0,
                    (226, 230, 238, 255),
                    (132, 138, 152, 255),
                ),
            );
            (pm, m, s, false)
        }
        "trash_empty" | "trash_full" => {
            // Freestanding translucent frosted-glass macOS Tahoe tapered wastebasket (no squircle card behind it).
            let mut pm = Pixmap::new(MASTER, MASTER)?;
            // Grounded soft shadow beneath the glass base
            if let Some(base_sh) = PathBuilder::from_circle(cx, 224.0, 56.0) {
                if let Some(oval) =
                    base_sh.transform(Transform::from_row(1.0, 0.0, 0.0, 0.22, 0.0, 178.0))
                {
                    if let Some((sh, ox, oy)) = crate::gfx::shadow(&oval, 10.0, (0, 0, 0, 0x64)) {
                        pm.draw_pixmap(
                            ox.round() as i32,
                            oy.round() as i32,
                            sh.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
            // Back rim / dark interior recess
            let mut back_rim = PathBuilder::new();
            back_rim.move_to(50.0, 66.0);
            back_rim.cubic_to(50.0, 50.0, 206.0, 50.0, 206.0, 66.0);
            back_rim.cubic_to(206.0, 82.0, 50.0, 82.0, 50.0, 66.0);
            back_rim.close();
            if let Some(br) = back_rim.finish() {
                pm.fill_path(
                    &br,
                    &lin_grad(
                        0.0,
                        50.0,
                        0.0,
                        82.0,
                        (142, 150, 168, 220),
                        (88, 96, 114, 210),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Crumpled colorful papers inside the basket when Full (drawn behind the front translucent wall!)
            if id == "trash_full" {
                // Silver-gray crumpled sheet (left)
                let mut p1 = PathBuilder::new();
                p1.move_to(62.0, 74.0);
                p1.line_to(78.0, 44.0);
                p1.line_to(104.0, 50.0);
                p1.line_to(116.0, 38.0);
                p1.line_to(130.0, 66.0);
                p1.line_to(112.0, 88.0);
                p1.line_to(70.0, 88.0);
                p1.close();
                if let Some(pp) = p1.finish() {
                    pm.fill_path(
                        &pp,
                        &lin_grad(
                            62.0,
                            38.0,
                            130.0,
                            88.0,
                            (242, 244, 248, 255),
                            (124, 130, 142, 255),
                        ),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pm.stroke_path(
                        &pp,
                        &paint_col(84, 90, 102, 120),
                        &stroke_round(2.0),
                        Transform::identity(),
                        None,
                    );
                }
                // Warm golden-yellow crumpled sheet (center-left)
                let mut p2 = PathBuilder::new();
                p2.move_to(102.0, 72.0);
                p2.line_to(116.0, 52.0);
                p2.line_to(136.0, 58.0);
                p2.line_to(146.0, 46.0);
                p2.line_to(156.0, 76.0);
                p2.line_to(122.0, 92.0);
                p2.close();
                if let Some(pp) = p2.finish() {
                    pm.fill_path(
                        &pp,
                        &lin_grad(
                            102.0,
                            46.0,
                            156.0,
                            92.0,
                            (255, 224, 58, 255),
                            (218, 158, 16, 255),
                        ),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                // Vibrant magenta-cyan-blue tilted card (center-right)
                let mut p3 = PathBuilder::new();
                p3.move_to(126.0, 74.0);
                p3.line_to(146.0, 42.0);
                p3.line_to(184.0, 58.0);
                p3.line_to(170.0, 90.0);
                p3.close();
                if let Some(pp) = p3.finish() {
                    pm.fill_path(
                        &pp,
                        &lin_grad(
                            130.0,
                            42.0,
                            180.0,
                            88.0,
                            (255, 86, 178, 255),
                            (36, 198, 255, 255),
                        ),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                    pm.stroke_path(
                        &pp,
                        &paint_col(255, 255, 255, 200),
                        &stroke_round(3.0),
                        Transform::identity(),
                        None,
                    );
                }
                // Sky-blue crumpled edge (right)
                let mut p4 = PathBuilder::new();
                p4.move_to(162.0, 72.0);
                p4.line_to(184.0, 50.0);
                p4.line_to(196.0, 70.0);
                p4.line_to(182.0, 88.0);
                p4.close();
                if let Some(pp) = p4.finish() {
                    pm.fill_path(
                        &pp,
                        &lin_grad(
                            162.0,
                            50.0,
                            196.0,
                            88.0,
                            (82, 202, 255, 255),
                            (22, 118, 224, 255),
                        ),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
            // Tapered frosted glass outer wall
            let mut wall = PathBuilder::new();
            wall.move_to(50.0, 66.0);
            wall.line_to(206.0, 66.0);
            wall.line_to(188.0, 206.0);
            wall.quad_to(184.0, 228.0, 160.0, 228.0);
            wall.line_to(96.0, 228.0);
            wall.quad_to(72.0, 228.0, 68.0, 206.0);
            wall.close();
            if let Some(wp) = wall.finish() {
                let wall_alpha = if id == "trash_full" { 208 } else { 196 };
                pm.fill_path(
                    &wp,
                    &lin_grad(
                        50.0,
                        66.0,
                        206.0,
                        228.0,
                        (238, 244, 255, wall_alpha),
                        (168, 178, 198, wall_alpha + 24),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                let mut wmask = Mask::new(MASTER, MASTER)?;
                wmask.fill_path(&wp, FillRule::Winding, true, Transform::identity());
                // Soft vertical frosted center highlight + left/right depth edges
                if let Some(hl) = crate::gfx::rrect(58.0, 74.0, 140.0, 146.0, 28.0) {
                    pm.fill_path(
                        &hl,
                        &lin_grad(
                            58.0,
                            0.0,
                            198.0,
                            0.0,
                            (255, 255, 255, 92),
                            (108, 118, 138, 48),
                        ),
                        FillRule::Winding,
                        Transform::identity(),
                        Some(&wmask),
                    );
                }
                if let Some(center_gl) = crate::gfx::rrect(88.0, 80.0, 80.0, 142.0, 32.0) {
                    pm.fill_path(
                        &center_gl,
                        &lin_grad(
                            0.0,
                            80.0,
                            0.0,
                            222.0,
                            (255, 255, 255, 68),
                            (226, 232, 244, 18),
                        ),
                        FillRule::Winding,
                        Transform::identity(),
                        Some(&wmask),
                    );
                }
                // Crisp outer glass Fresnel edge
                pm.stroke_path(
                    &wp,
                    &lin_grad(
                        0.0,
                        66.0,
                        0.0,
                        228.0,
                        (255, 255, 255, 224),
                        (255, 255, 255, 118),
                    ),
                    &stroke_round(3.5),
                    Transform::identity(),
                    None,
                );
                pm.stroke_path(
                    &wp,
                    &paint_col(90, 100, 120, 72),
                    &stroke_round(1.4),
                    Transform::identity(),
                    None,
                );
            }
            // Crisp bright oval top lip (rim ring framing the opening)
            let mut rim = PathBuilder::new();
            rim.move_to(50.0, 66.0);
            rim.cubic_to(50.0, 50.0, 206.0, 50.0, 206.0, 66.0);
            rim.cubic_to(206.0, 82.0, 50.0, 82.0, 50.0, 66.0);
            rim.close();
            if let Some(rp) = rim.finish() {
                pm.stroke_path(
                    &rp,
                    &lin_grad(
                        0.0,
                        50.0,
                        0.0,
                        82.0,
                        (255, 255, 255, 235),
                        (218, 226, 242, 245),
                    ),
                    &stroke_round(6.0),
                    Transform::identity(),
                    None,
                );
                pm.stroke_path(
                    &rp,
                    &paint_col(108, 118, 138, 95),
                    &stroke_round(1.4),
                    Transform::identity(),
                    None,
                );
            }
            // Return immediately — freestanding Tahoe glass bin needs no square card behind it!
            return Some(pm);
        }
        "this_pc" => {
            let (mut pm, m, s) = fill_squircle_base((240, 244, 250), (194, 202, 216))?;
            // Stand
            draw_rr(
                &mut pm,
                108.0,
                170.0,
                40.0,
                24.0,
                4.0,
                &lin_grad(
                    0.0,
                    170.0,
                    0.0,
                    194.0,
                    (180, 188, 202, 255),
                    (126, 134, 148, 255),
                ),
            );
            draw_rr(
                &mut pm,
                88.0,
                190.0,
                80.0,
                10.0,
                5.0,
                &paint_col(138, 146, 162, 255),
            );
            // Bezel & Aurora Screen
            draw_rr(
                &mut pm,
                48.0,
                64.0,
                160.0,
                112.0,
                14.0,
                &paint_col(32, 36, 46, 255),
            );
            draw_rr(
                &mut pm,
                55.0,
                71.0,
                146.0,
                88.0,
                9.0,
                &lin_grad(
                    55.0,
                    71.0,
                    201.0,
                    159.0,
                    (54, 156, 255, 255),
                    (138, 72, 246, 255),
                ),
            );
            draw_circle(
                &mut pm,
                154.0,
                112.0,
                44.0,
                &rad_grad(154.0, 112.0, 44.0, (92, 244, 214, 170), (92, 244, 214, 0)),
            );
            draw_rr(
                &mut pm,
                55.0,
                159.0,
                146.0,
                10.0,
                3.0,
                &paint_col(224, 230, 240, 240),
            );
            (pm, m, s, false)
        }
        "terminal" => {
            let (mut pm, m, s) = fill_squircle_base((44, 48, 58), (18, 20, 26))?;
            let prompt = paint_col(84, 236, 168, 255);
            draw_line(&mut pm, 66.0, 92.0, 102.0, 122.0, 14.0, &prompt);
            draw_line(&mut pm, 102.0, 122.0, 66.0, 152.0, 14.0, &prompt);
            draw_line(
                &mut pm,
                118.0,
                154.0,
                180.0,
                154.0,
                14.0,
                &paint_col(232, 238, 248, 240),
            );
            (pm, m, s, true)
        }
        "task_manager" => {
            let (mut pm, m, s) = fill_squircle_base((30, 38, 52), (16, 20, 30))?;
            for gy in [86.0, 126.0, 166.0] {
                draw_line(
                    &mut pm,
                    48.0,
                    gy,
                    208.0,
                    gy,
                    2.0,
                    &paint_col(255, 255, 255, 28),
                );
            }
            let mut pb = PathBuilder::new();
            pb.move_to(48.0, 142.0);
            pb.line_to(84.0, 142.0);
            pb.line_to(102.0, 90.0);
            pb.line_to(126.0, 174.0);
            pb.line_to(148.0, 74.0);
            pb.line_to(170.0, 142.0);
            pb.line_to(208.0, 142.0);
            if let Some(wave) = pb.finish() {
                pm.stroke_path(
                    &wave,
                    &paint_col(48, 224, 148, 92),
                    &stroke_round(18.0),
                    Transform::identity(),
                    None,
                );
                pm.stroke_path(
                    &wave,
                    &paint_col(84, 246, 176, 255),
                    &stroke_round(9.0),
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, true)
        }
        "control_panel" => {
            let (mut pm, m, s) = fill_squircle_base((118, 126, 148), (68, 76, 98))?;
            draw_rr(
                &mut pm,
                60.0,
                82.0,
                136.0,
                38.0,
                19.0,
                &paint_col(255, 255, 255, 210),
            );
            draw_circle(&mut pm, 174.0, 101.0, 15.0, &paint_col(10, 132, 255, 255));
            draw_rr(
                &mut pm,
                60.0,
                136.0,
                136.0,
                38.0,
                19.0,
                &paint_col(255, 255, 255, 110),
            );
            draw_circle(&mut pm, 82.0, 155.0, 15.0, &paint_col(255, 255, 255, 246));
            (pm, m, s, true)
        }
        "calculator" => {
            let (mut pm, m, s) = fill_squircle_base((62, 64, 72), (30, 32, 38))?;
            draw_rr(
                &mut pm,
                58.0,
                56.0,
                140.0,
                36.0,
                10.0,
                &paint_col(24, 26, 32, 255),
            );
            for (gx, gy, c) in [
                (62.0, 108.0, (148, 152, 162)),
                (108.0, 108.0, (148, 152, 162)),
                (154.0, 108.0, (255, 159, 10)),
                (62.0, 154.0, (108, 112, 122)),
                (108.0, 154.0, (108, 112, 122)),
                (154.0, 154.0, (255, 159, 10)),
            ] {
                draw_rr(
                    &mut pm,
                    gx,
                    gy,
                    38.0,
                    38.0,
                    11.0,
                    &paint_col(c.0, c.1, c.2, 255),
                );
            }
            (pm, m, s, true)
        }
        "notepad" => {
            let (mut pm, m, s) = fill_squircle_base((255, 253, 244), (242, 236, 214))?;
            if let Some(hdr) =
                crate::gfx::rrect(BODY_XY - 2.0, BODY_XY - 4.0, BODY_SZ + 4.0, 62.0, 0.0)
            {
                pm.fill_path(
                    &hdr,
                    &lin_grad(
                        0.0,
                        13.0,
                        0.0,
                        75.0,
                        (255, 208, 48, 255),
                        (244, 168, 18, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    Some(&m),
                );
            }
            for ly in [104.0, 134.0, 164.0, 194.0] {
                draw_line(
                    &mut pm,
                    54.0,
                    ly,
                    202.0,
                    ly,
                    4.0,
                    &paint_col(204, 196, 174, 210),
                );
            }
            (pm, m, s, false)
        }
        "paint" => {
            let (mut pm, m, s) = fill_squircle_base((252, 248, 255), (228, 224, 246))?;
            draw_circle(
                &mut pm,
                cx,
                cy,
                70.0,
                &lin_grad(
                    60.0,
                    60.0,
                    196.0,
                    196.0,
                    (255, 255, 255, 255),
                    (234, 228, 242, 255),
                ),
            );
            for (dx, dy, c) in [
                (-30.0, -24.0, (255, 69, 58)),
                (14.0, -34.0, (255, 204, 0)),
                (38.0, 4.0, (48, 209, 88)),
                (8.0, 38.0, (10, 132, 255)),
                (-34.0, 18.0, (191, 90, 242)),
            ] {
                draw_circle(
                    &mut pm,
                    cx + dx,
                    cy + dy,
                    16.0,
                    &paint_col(c.0, c.1, c.2, 255),
                );
            }
            (pm, m, s, false)
        }
        "photos" => {
            let (mut pm, m, s) = fill_squircle_base((255, 255, 255), (238, 242, 248))?;
            let colors = [
                (255, 149, 0),
                (255, 204, 0),
                (48, 209, 88),
                (50, 173, 230),
                (10, 132, 255),
                (191, 90, 242),
                (255, 45, 85),
                (255, 94, 58),
            ];
            for (i, c) in colors.iter().enumerate() {
                let a = (i as f32 * 45.0).to_radians();
                let (px, py) = (cx + a.cos() * 34.0, cy + a.sin() * 34.0);
                draw_circle(&mut pm, px, py, 26.0, &paint_col(c.0, c.1, c.2, 188));
            }
            (pm, m, s, false)
        }
        "mail" => {
            let (mut pm, m, s) = fill_squircle_base((62, 178, 255), (14, 102, 238))?;
            draw_rr(
                &mut pm,
                54.0,
                78.0,
                148.0,
                100.0,
                14.0,
                &paint_col(255, 255, 255, 246),
            );
            let mut flap = PathBuilder::new();
            flap.move_to(62.0, 86.0);
            flap.line_to(cx, 136.0);
            flap.line_to(194.0, 86.0);
            if let Some(fp) = flap.finish() {
                pm.stroke_path(
                    &fp,
                    &paint_col(20, 118, 240, 200),
                    &stroke_round(9.0),
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, false)
        }
        "calendar" => {
            let (mut pm, m, s) = fill_squircle_base((255, 255, 255), (232, 236, 244))?;
            if let Some(hdr) =
                crate::gfx::rrect(BODY_XY - 2.0, BODY_XY - 4.0, BODY_SZ + 4.0, 66.0, 0.0)
            {
                pm.fill_path(
                    &hdr,
                    &lin_grad(0.0, 13.0, 0.0, 79.0, (255, 74, 64, 255), (226, 38, 46, 255)),
                    FillRule::Winding,
                    Transform::identity(),
                    Some(&m),
                );
            }
            // Minimal geometric grid representing calendar days
            for r in 0..3 {
                for c in 0..4 {
                    let gx = 68.0 + c as f32 * 33.0;
                    let gy = 104.0 + r as f32 * 31.0;
                    let hot = r == 1 && c == 2;
                    draw_rr(
                        &mut pm,
                        gx,
                        gy,
                        21.0,
                        20.0,
                        6.0,
                        &paint_col(
                            if hot { 255 } else { 58 },
                            if hot { 69 } else { 64 },
                            if hot { 58 } else { 78 },
                            if hot { 255 } else { 68 },
                        ),
                    );
                }
            }
            (pm, m, s, false)
        }
        "clock" => {
            let (mut pm, m, s) = fill_squircle_base((34, 36, 44), (16, 18, 24))?;
            draw_circle(&mut pm, cx, cy, 74.0, &paint_col(248, 250, 254, 255));
            draw_line(
                &mut pm,
                cx,
                cy,
                cx - 22.0,
                cy - 30.0,
                9.0,
                &paint_col(28, 30, 38, 255),
            );
            draw_line(
                &mut pm,
                cx,
                cy,
                cx + 38.0,
                cy - 22.0,
                6.5,
                &paint_col(28, 30, 38, 255),
            );
            draw_line(
                &mut pm,
                cx,
                cy + 12.0,
                cx + 12.0,
                cy + 46.0,
                3.5,
                &paint_col(255, 149, 0, 255),
            );
            draw_circle(&mut pm, cx, cy, 7.0, &paint_col(255, 149, 0, 255));
            (pm, m, s, true)
        }
        "store" => {
            let (mut pm, m, s) = fill_squircle_base((54, 184, 255), (20, 108, 232))?;
            if let Some(h) = PathBuilder::from_circle(cx, 92.0, 26.0) {
                pm.stroke_path(
                    &h,
                    &paint_col(255, 255, 255, 244),
                    &stroke_round(10.0),
                    Transform::identity(),
                    None,
                );
            }
            draw_rr(
                &mut pm,
                66.0,
                90.0,
                124.0,
                102.0,
                16.0,
                &paint_col(255, 255, 255, 248),
            );
            for (gx, gy, c) in [
                (98.0, 118.0, (242, 80, 34)),
                (132.0, 118.0, (127, 186, 0)),
                (98.0, 152.0, (0, 164, 239)),
                (132.0, 152.0, (255, 185, 0)),
            ] {
                draw_rr(
                    &mut pm,
                    gx,
                    gy,
                    26.0,
                    26.0,
                    5.0,
                    &paint_col(c.0, c.1, c.2, 255),
                );
            }
            (pm, m, s, false)
        }
        "camera" => {
            let (mut pm, m, s) = fill_squircle_base((188, 192, 200), (124, 128, 138))?;
            draw_circle(&mut pm, cx, cy, 62.0, &paint_col(36, 40, 48, 255));
            draw_circle(
                &mut pm,
                cx,
                cy,
                46.0,
                &rad_grad(
                    cx - 12.0,
                    cy - 14.0,
                    52.0,
                    (66, 138, 232, 255),
                    (18, 28, 56, 255),
                ),
            );
            draw_circle(
                &mut pm,
                cx - 12.0,
                cy - 14.0,
                11.0,
                &paint_col(255, 255, 255, 175),
            );
            draw_circle(&mut pm, 186.0, 72.0, 8.0, &paint_col(255, 204, 0, 255));
            (pm, m, s, false)
        }
        "vscode" => {
            let (mut pm, m, s) = fill_squircle_base((30, 38, 56), (14, 18, 30))?;
            draw_line(
                &mut pm,
                168.0,
                62.0,
                168.0,
                192.0,
                24.0,
                &lin_grad(
                    168.0,
                    62.0,
                    168.0,
                    192.0,
                    (74, 192, 255, 255),
                    (10, 118, 224, 255),
                ),
            );
            draw_line(
                &mut pm,
                72.0,
                152.0,
                166.0,
                74.0,
                22.0,
                &lin_grad(
                    72.0,
                    152.0,
                    166.0,
                    74.0,
                    (14, 138, 238, 255),
                    (72, 198, 255, 255),
                ),
            );
            draw_line(
                &mut pm,
                72.0,
                102.0,
                166.0,
                180.0,
                22.0,
                &lin_grad(
                    72.0,
                    102.0,
                    166.0,
                    180.0,
                    (24, 148, 246, 255),
                    (6, 98, 206, 255),
                ),
            );
            (pm, m, s, true)
        }
        "github" => {
            let (mut pm, m, s) = fill_squircle_base((118, 72, 228), (52, 26, 128))?;
            draw_circle(&mut pm, cx, cy, 62.0, &paint_col(248, 246, 255, 248));
            draw_line(
                &mut pm,
                106.0,
                94.0,
                106.0,
                162.0,
                11.0,
                &paint_col(68, 36, 156, 255),
            );
            draw_line(
                &mut pm,
                152.0,
                106.0,
                106.0,
                142.0,
                10.0,
                &paint_col(68, 36, 156, 255),
            );
            draw_circle(&mut pm, 106.0, 92.0, 13.0, &paint_col(68, 36, 156, 255));
            draw_circle(&mut pm, 152.0, 106.0, 13.0, &paint_col(118, 72, 228, 255));
            draw_circle(&mut pm, 106.0, 162.0, 13.0, &paint_col(68, 36, 156, 255));
            (pm, m, s, true)
        }
        "antigravity" => {
            let (mut pm, m, s) = fill_squircle_base((24, 28, 64), (10, 14, 34))?;
            draw_circle(
                &mut pm,
                cx,
                cy,
                78.0,
                &rad_grad(cx, cy - 16.0, 82.0, (68, 178, 255, 110), (140, 68, 255, 0)),
            );
            let mut arch = PathBuilder::new();
            arch.move_to(74.0, 176.0);
            arch.cubic_to(96.0, 66.0, 160.0, 66.0, 182.0, 176.0);
            if let Some(ap) = arch.finish() {
                pm.stroke_path(
                    &ap,
                    &lin_grad(
                        74.0,
                        70.0,
                        182.0,
                        176.0,
                        (92, 232, 255, 255),
                        (176, 108, 255, 255),
                    ),
                    &stroke_round(22.0),
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, true)
        }
        "discord" => {
            // Vivid Discord blurple Tahoe squircle with sculpted Clyde controller silhouette
            let (mut pm, m, s) = fill_squircle_base((104, 118, 255), (64, 78, 232))?;
            // Soft outer glow under emblem
            draw_circle(
                &mut pm,
                cx,
                cy,
                86.0,
                &rad_grad(cx, cy - 12.0, 86.0, (148, 162, 255, 90), (88, 101, 242, 0)),
            );
            let mut clyde = PathBuilder::new();
            // Authentic sculpted Discord Clyde contour (ear horns, arched brow, curved sides, bottom chin indent)
            clyde.move_to(98.0, 74.0);
            clyde.cubic_to(90.0, 74.0, 79.0, 77.0, 73.0, 82.0);
            clyde.cubic_to(60.0, 102.0, 54.0, 129.0, 55.0, 156.0);
            clyde.cubic_to(64.0, 164.0, 77.0, 171.0, 91.0, 174.0);
            clyde.line_to(99.0, 161.0);
            clyde.cubic_to(94.0, 159.0, 89.0, 157.0, 84.0, 154.0);
            clyde.cubic_to(110.0, 167.0, 146.0, 167.0, 172.0, 154.0);
            clyde.cubic_to(167.0, 157.0, 162.0, 159.0, 157.0, 161.0);
            clyde.line_to(165.0, 174.0);
            clyde.cubic_to(179.0, 171.0, 192.0, 164.0, 201.0, 156.0);
            clyde.cubic_to(202.0, 129.0, 196.0, 102.0, 183.0, 82.0);
            clyde.cubic_to(177.0, 77.0, 166.0, 74.0, 158.0, 74.0);
            clyde.line_to(154.0, 82.0);
            clyde.cubic_to(138.0, 78.0, 118.0, 78.0, 102.0, 82.0);
            clyde.close();
            if let Some(cp) = clyde.finish() {
                if let Some((sh, ox, oy)) = crate::gfx::shadow(&cp, 6.0, (24, 28, 120, 0x80)) {
                    pm.draw_pixmap(
                        ox.round() as i32,
                        (oy + 3.0).round() as i32,
                        sh.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
                pm.fill_path(
                    &cp,
                    &lin_grad(
                        0.0,
                        74.0,
                        0.0,
                        174.0,
                        (255, 255, 255, 255),
                        (226, 232, 255, 250),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Expressive oval eyes
            for ex in [103.0f32, 153.0f32] {
                if let Some(eye) = PathBuilder::from_circle(ex, 126.0, 14.5) {
                    if let Some(oval) = eye.transform(
                        Transform::from_scale(0.92, 1.12).post_translate(ex * 0.08, -126.0 * 0.12),
                    ) {
                        pm.fill_path(
                            &oval,
                            &lin_grad(
                                0.0,
                                110.0,
                                0.0,
                                144.0,
                                (82, 94, 240, 255),
                                (56, 68, 214, 255),
                            ),
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
            (pm, m, s, true)
        }
        "slack" => {
            let (mut pm, m, s) = fill_squircle_base((252, 250, 255), (236, 230, 244))?;
            draw_rr(
                &mut pm,
                98.0,
                58.0,
                24.0,
                62.0,
                12.0,
                &paint_col(54, 197, 240, 255),
            );
            draw_rr(
                &mut pm,
                134.0,
                98.0,
                62.0,
                24.0,
                12.0,
                &paint_col(46, 182, 125, 255),
            );
            draw_rr(
                &mut pm,
                134.0,
                134.0,
                24.0,
                62.0,
                12.0,
                &paint_col(236, 178, 46, 255),
            );
            draw_rr(
                &mut pm,
                60.0,
                134.0,
                62.0,
                24.0,
                12.0,
                &paint_col(224, 30, 90, 255),
            );
            (pm, m, s, false)
        }
        "telegram" => {
            let (mut pm, m, s) = fill_squircle_base((58, 186, 248), (22, 134, 214))?;
            let mut pb = PathBuilder::new();
            pb.move_to(188.0, 74.0);
            pb.line_to(64.0, 124.0);
            pb.line_to(110.0, 140.0);
            pb.line_to(128.0, 184.0);
            pb.line_to(150.0, 148.0);
            pb.close();
            if let Some(p) = pb.finish() {
                pm.fill_path(
                    &p,
                    &paint_col(255, 255, 255, 250),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, false)
        }
        "whatsapp" => {
            // Vivid WhatsApp emerald Tahoe squircle with crisp speech bubble + sculpted handset silhouette
            let (mut pm, m, s) = fill_squircle_base((58, 232, 118), (18, 162, 78))?;
            // Speech bubble body + clean lower-left tail
            let mut bubble = PathBuilder::new();
            bubble.move_to(cx, 56.0);
            bubble.cubic_to(168.0, 56.0, 196.0, 84.0, 196.0, 122.0);
            bubble.cubic_to(196.0, 160.0, 168.0, 188.0, cx, 188.0);
            bubble.cubic_to(114.0, 188.0, 102.0, 184.0, 92.0, 178.0);
            bubble.line_to(58.0, 192.0);
            bubble.line_to(70.0, 158.0);
            bubble.cubic_to(62.0, 148.0, 58.0, 136.0, 58.0, 122.0);
            bubble.cubic_to(58.0, 84.0, 88.0, 56.0, cx, 56.0);
            bubble.close();
            if let Some(bp) = bubble.finish() {
                if let Some((sh, ox, oy)) = crate::gfx::shadow(&bp, 6.0, (12, 96, 44, 0x70)) {
                    pm.draw_pixmap(
                        ox.round() as i32,
                        (oy + 3.0).round() as i32,
                        sh.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
                pm.fill_path(
                    &bp,
                    &paint_col(255, 255, 255, 252),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Inner emerald field matching gradient
            draw_circle(
                &mut pm,
                cx,
                122.0,
                54.0,
                &lin_grad(cx, 68.0, cx, 176.0, (52, 222, 112, 255), (22, 170, 84, 255)),
            );
            // Sculpted classic curved telephone handset (smooth flared earpiece & mouthpiece!)
            let mut hs = PathBuilder::new();
            hs.move_to(102.0, 89.0);
            hs.cubic_to(106.0, 88.0, 111.0, 90.0, 114.0, 95.0);
            hs.line_to(120.0, 108.0);
            hs.cubic_to(122.0, 112.0, 120.0, 116.0, 116.0, 119.0);
            hs.line_to(111.0, 123.0);
            hs.cubic_to(115.0, 132.0, 122.0, 139.0, 131.0, 143.0);
            hs.line_to(135.0, 138.0);
            hs.cubic_to(138.0, 134.0, 142.0, 133.0, 146.0, 135.0);
            hs.line_to(159.0, 141.0);
            hs.cubic_to(164.0, 144.0, 166.0, 149.0, 164.0, 154.0);
            hs.cubic_to(161.0, 162.0, 151.0, 166.0, 141.0, 164.0);
            hs.cubic_to(115.0, 158.0, 94.0, 136.0, 88.0, 111.0);
            hs.cubic_to(86.0, 101.0, 92.0, 92.0, 102.0, 89.0);
            hs.close();
            if let Some(hp) = hs.finish() {
                pm.fill_path(
                    &hp,
                    &paint_col(255, 255, 255, 255),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, false)
        }
        "spotify" => {
            let (mut pm, m, s) = fill_squircle_base((34, 218, 102), (18, 164, 72))?;
            for (dy, span, w) in [(-24.0, 56.0, 13.0), (2.0, 46.0, 11.5), (26.0, 36.0, 10.0)] {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - span, cy + dy + 6.0);
                pb.quad_to(cx, cy + dy - 16.0, cx + span, cy + dy + 8.0);
                if let Some(ap) = pb.finish() {
                    pm.stroke_path(
                        &ap,
                        &paint_col(16, 22, 18, 255),
                        &stroke_round(w),
                        Transform::identity(),
                        None,
                    );
                }
            }
            (pm, m, s, false)
        }
        "vlc" => {
            let (mut pm, m, s) = fill_squircle_base((255, 162, 34), (228, 98, 16))?;
            let mut cone = PathBuilder::new();
            cone.move_to(cx, 54.0);
            cone.line_to(176.0, 182.0);
            cone.line_to(80.0, 182.0);
            cone.close();
            if let Some(cp) = cone.finish() {
                pm.fill_path(
                    &cp,
                    &paint_col(255, 255, 255, 246),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            draw_rr(
                &mut pm,
                64.0,
                178.0,
                128.0,
                18.0,
                9.0,
                &paint_col(255, 255, 255, 240),
            );
            draw_rr(
                &mut pm,
                96.0,
                118.0,
                64.0,
                22.0,
                6.0,
                &paint_col(242, 112, 18, 255),
            );
            (pm, m, s, false)
        }
        "obs" => {
            let (mut pm, m, s) = fill_squircle_base((44, 48, 60), (18, 20, 28))?;
            draw_circle(&mut pm, cx, cy, 68.0, &paint_col(236, 240, 248, 240));
            draw_circle(&mut pm, cx, cy, 56.0, &paint_col(22, 26, 36, 255));
            for a0 in [20.0f32, 140.0, 260.0] {
                let rad = a0.to_radians();
                let (bx, by) = (cx + rad.cos() * 24.0, cy + rad.sin() * 24.0);
                draw_circle(&mut pm, bx, by, 23.0, &paint_col(242, 246, 255, 238));
                let rad2 = (a0 + 38.0).to_radians();
                let (hx, hy) = (cx + rad2.cos() * 25.0, cy + rad2.sin() * 25.0);
                draw_circle(&mut pm, hx, hy, 18.0, &paint_col(22, 26, 36, 255));
            }
            (pm, m, s, true)
        }
        "zoom" => {
            let (mut pm, m, s) = fill_squircle_base((62, 166, 255), (28, 108, 246))?;
            draw_rr(
                &mut pm,
                60.0,
                92.0,
                98.0,
                72.0,
                18.0,
                &paint_col(255, 255, 255, 248),
            );
            let mut tri = PathBuilder::new();
            tri.move_to(164.0, 114.0);
            tri.line_to(198.0, 94.0);
            tri.line_to(198.0, 162.0);
            tri.line_to(164.0, 142.0);
            tri.close();
            if let Some(tp) = tri.finish() {
                pm.fill_path(
                    &tp,
                    &paint_col(255, 255, 255, 248),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, false)
        }
        "steam" => {
            let (mut pm, m, s) = fill_squircle_base((28, 62, 118), (16, 24, 48))?;
            draw_line(
                &mut pm,
                72.0,
                154.0,
                152.0,
                102.0,
                24.0,
                &paint_col(240, 246, 255, 248),
            );
            draw_circle(&mut pm, 156.0, 100.0, 28.0, &paint_col(240, 246, 255, 250));
            draw_circle(&mut pm, 156.0, 100.0, 14.0, &paint_col(22, 46, 92, 255));
            draw_circle(&mut pm, 82.0, 154.0, 18.0, &paint_col(240, 246, 255, 250));
            (pm, m, s, true)
        }
        "notion" => {
            let (mut pm, m, s) = fill_squircle_base((255, 255, 255), (234, 232, 228))?;
            draw_rr(
                &mut pm,
                68.0,
                62.0,
                120.0,
                132.0,
                16.0,
                &paint_col(255, 255, 255, 255),
            );
            let ink = paint_col(28, 28, 32, 255);
            draw_line(&mut pm, 96.0, 166.0, 96.0, 90.0, 15.0, &ink);
            draw_line(&mut pm, 96.0, 90.0, 160.0, 166.0, 15.0, &ink);
            draw_line(&mut pm, 160.0, 166.0, 160.0, 90.0, 15.0, &ink);
            (pm, m, s, false)
        }
        "obsidian" => {
            let (mut pm, m, s) = fill_squircle_base((62, 34, 118), (24, 16, 48))?;
            let mut cry = PathBuilder::new();
            cry.move_to(cx, 54.0);
            cry.line_to(176.0, 112.0);
            cry.line_to(156.0, 194.0);
            cry.line_to(96.0, 184.0);
            cry.line_to(82.0, 108.0);
            cry.close();
            if let Some(cp) = cry.finish() {
                pm.fill_path(
                    &cp,
                    &lin_grad(
                        82.0,
                        54.0,
                        176.0,
                        194.0,
                        (192, 132, 255, 255),
                        (108, 48, 214, 255),
                    ),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            (pm, m, s, true)
        }
        "archive" => {
            let (mut pm, m, s) = fill_squircle_base((248, 196, 68), (218, 142, 20))?;
            draw_rr(
                &mut pm,
                114.0,
                32.0,
                28.0,
                188.0,
                6.0,
                &paint_col(255, 255, 255, 92),
            );
            for i in 0..5 {
                let zy = 58.0 + i as f32 * 26.0;
                draw_rr(
                    &mut pm,
                    118.0,
                    zy,
                    20.0,
                    12.0,
                    4.0,
                    &paint_col(255, 255, 255, 240),
                );
            }
            draw_rr(
                &mut pm,
                108.0,
                180.0,
                40.0,
                24.0,
                8.0,
                &paint_col(72, 46, 12, 220),
            );
            (pm, m, s, false)
        }
        "blender" => {
            let (mut pm, m, s) = fill_squircle_base((255, 168, 62), (228, 102, 22))?;
            draw_circle(
                &mut pm,
                cx + 8.0,
                cy + 10.0,
                52.0,
                &paint_col(255, 255, 255, 248),
            );
            draw_circle(
                &mut pm,
                cx + 8.0,
                cy + 10.0,
                26.0,
                &paint_col(36, 118, 224, 255),
            );
            draw_line(
                &mut pm,
                68.0,
                82.0,
                134.0,
                96.0,
                14.0,
                &paint_col(255, 255, 255, 248),
            );
            (pm, m, s, false)
        }
        "figma" => {
            let (mut pm, m, s) = fill_squircle_base((38, 40, 46), (20, 22, 26))?;
            draw_rr(
                &mut pm,
                88.0,
                56.0,
                40.0,
                44.0,
                20.0,
                &paint_col(242, 78, 30, 255),
            );
            draw_rr(
                &mut pm,
                128.0,
                56.0,
                40.0,
                44.0,
                20.0,
                &paint_col(255, 114, 98, 255),
            );
            draw_rr(
                &mut pm,
                88.0,
                100.0,
                40.0,
                44.0,
                20.0,
                &paint_col(162, 89, 255, 255),
            );
            draw_circle(&mut pm, 148.0, 122.0, 21.0, &paint_col(26, 188, 254, 255));
            draw_rr(
                &mut pm,
                88.0,
                144.0,
                40.0,
                44.0,
                20.0,
                &paint_col(10, 207, 131, 255),
            );
            (pm, m, s, true)
        }
        "folder" => {
            let (mut pm, m, s) = fill_squircle_base((242, 248, 255), (212, 228, 248))?;
            draw_rr(
                &mut pm,
                50.0,
                74.0,
                72.0,
                32.0,
                10.0,
                &paint_col(42, 152, 244, 255),
            );
            draw_rr(
                &mut pm,
                50.0,
                90.0,
                156.0,
                106.0,
                16.0,
                &lin_grad(
                    50.0,
                    90.0,
                    50.0,
                    196.0,
                    (112, 206, 255, 255),
                    (38, 142, 242, 255),
                ),
            );
            (pm, m, s, false)
        }
        _ => {
            // "utility" fallback
            let (mut pm, m, s) = fill_squircle_base((104, 142, 196), (54, 78, 126))?;
            draw_line(
                &mut pm,
                86.0,
                168.0,
                168.0,
                86.0,
                20.0,
                &paint_col(255, 255, 255, 240),
            );
            draw_circle(&mut pm, 168.0, 86.0, 20.0, &paint_col(255, 255, 255, 240));
            draw_circle(&mut pm, 174.0, 80.0, 9.0, &paint_col(72, 104, 156, 255));
            (pm, m, s, true)
        }
    };
    finish_glass(&mut pm, &mask, &shape, dark);
    Some(pm)
}

/// Encode a 256×256 master pixmap into a Windows `.ico` file containing PNG frames at 16..=256 px.
pub fn encode_ico(master: &Pixmap) -> Option<Vec<u8>> {
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(ICO_SIZES.len());
    for &sz in &ICO_SIZES {
        let pm = if master.width() == sz && master.height() == sz {
            master.clone()
        } else {
            let mut scaled = Pixmap::new(sz, sz)?;
            let k = sz as f32 / master.width().max(1) as f32;
            scaled.draw_pixmap(
                0,
                0,
                master.as_ref(),
                &PixmapPaint {
                    quality: FilterQuality::Bicubic,
                    ..Default::default()
                },
                Transform::from_scale(k, k),
                None,
            );
            scaled
        };
        let png = crate::gfx::encode_png_bgra(sz, sz, pm.data())?;
        frames.push((sz, png));
    }
    let count = frames.len();
    let mut out =
        Vec::with_capacity(6 + 16 * count + frames.iter().map(|(_, b)| b.len()).sum::<usize>());
    // ICONDIR header: reserved=0, type=1 (icon), count
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    let mut offset = (6 + 16 * count) as u32;
    for (sz, png) in &frames {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0); // palette colors
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &frames {
        out.extend_from_slice(png);
    }
    Some(out)
}

fn write_atomic_bytes(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("ico.tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Ensure all curated macOS Tahoe icons exist on disk for the current `LIB_VERSION`.
pub fn ensure_library() -> Result<usize, String> {
    let dir = lib_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ver_file = dir.join("version.txt");
    let up_to_date = std::fs::read_to_string(&ver_file)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        == Some(LIB_VERSION);
    let mut written = 0usize;
    for meta in LIBRARY {
        let p = ico_path(meta.id);
        if up_to_date && p.exists() {
            continue;
        }
        if let Some(pm) = render(meta.id) {
            if let Some(ico) = encode_ico(&pm) {
                write_atomic_bytes(&p, &ico)?;
                written += 1;
            }
        }
    }
    let idx: Vec<serde_json::Value> = LIBRARY
        .iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "label": m.label,
                "category": m.category,
                "path": ico_path(m.id).to_string_lossy(),
            })
        })
        .collect();
    let _ = std::fs::write(
        dir.join("index.json"),
        serde_json::to_string_pretty(&idx).unwrap_or_default(),
    );
    let _ = std::fs::write(&ver_file, LIB_VERSION.to_string());
    Ok(written)
}

/// Wrap any unsupported app's extracted icon into a cohesive Tahoe squircle tile `.ico`.
pub fn ensure_fallback_ico(key: &str, src: &Pixmap) -> Result<PathBuf, String> {
    let p = lib_dir().join(format!("app_{key}.ico"));
    if p.exists() {
        return Ok(p);
    }
    let tile = crate::tile::make(src, MASTER).ok_or_else(|| "could not frame icon".to_string())?;
    let ico = encode_ico(&tile).ok_or_else(|| "could not encode ico".to_string())?;
    write_atomic_bytes(&p, &ico)?;
    Ok(p)
}

/// Import a user-chosen `.ico`, `.png`, `.jpg`, `.jpeg`, or `.webp` file as a custom icon in `%APPDATA%\MacDock\tahoe_icons\`.
pub fn import_custom_icon(key: &str, src_path: &Path) -> Result<PathBuf, String> {
    let dest = lib_dir().join(format!("custom_{key}.ico"));
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let ext = src_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == "ico" {
        let data = std::fs::read(src_path).map_err(|e| e.to_string())?;
        if data.len() < 22 || &data[0..4] != &[0, 0, 1, 0] {
            return Err("Selected file is not a valid Windows .ico icon.".into());
        }
        write_atomic_bytes(&dest, &data)?;
        return Ok(dest);
    }
    let pm = crate::gfx::image_file(&src_path.to_string_lossy(), 256).ok_or_else(|| {
        "Could not decode image file (use .ico, .png, .jpg, or .webp).".to_string()
    })?;
    let framed = crate::tile::make(&pm, MASTER)
        .or_else(|| crate::tile::fit(&pm, MASTER))
        .ok_or_else(|| "Could not render icon from image.".to_string())?;
    let ico = encode_ico(&framed).ok_or_else(|| "Could not encode .ico file.".to_string())?;
    write_atomic_bytes(&dest, &ico)?;
    Ok(dest)
}

/// Remove generated per-app fallback icons after restoring originals (keeps library clean).
pub fn remove_fallback_icos() {
    let dir = lib_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("app_") && name.ends_with(".ico") {
            let _ = std::fs::remove_file(ent.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_encodes_all_curated_icons() {
        for m in LIBRARY {
            let pm = render(m.id).unwrap_or_else(|| panic!("render failed for {}", m.id));
            assert_eq!((pm.width(), pm.height()), (MASTER, MASTER));
            // Must contain visible pixels
            assert!(
                pm.data().chunks_exact(4).any(|px| px[3] > 200),
                "empty icon {}",
                m.id
            );
        }
        let sample = render("finder").unwrap();
        let ico = encode_ico(&sample).expect("ICO encode");
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), ICO_SIZES.len() as u16);
        // Verify PNG magic inside the first icon directory entry
        let off = u32::from_le_bytes([ico[18], ico[19], ico[20], ico[21]]) as usize;
        assert_eq!(&ico[off..off + 4], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    #[ignore]
    fn contact_sheet() {
        let cols = 7u32;
        let rows = ((LIBRARY.len() as u32) + cols - 1) / cols;
        let cell = 112u32;
        let mut sheet = Pixmap::new(cols * cell + 20, rows * cell + 20).unwrap();
        sheet.fill(Color::from_rgba8(44, 34, 28, 255)); // dark indigo-slate BGRA backdrop
        for (i, m) in LIBRARY.iter().enumerate() {
            let cx = (i as u32 % cols) * cell + 14;
            let cy = (i as u32 / cols) * cell + 14;
            if let Some(pm) = render(m.id) {
                let s = 96.0 / MASTER as f32;
                sheet.draw_pixmap(
                    0,
                    0,
                    pm.as_ref(),
                    &PixmapPaint {
                        quality: FilterQuality::Bicubic,
                        ..Default::default()
                    },
                    Transform::from_scale(s, s).post_translate(cx as f32, cy as f32),
                    None,
                );
            }
        }
        let path = format!(
            r"{}\target\tahoe_icons_sheet.png",
            env!("CARGO_MANIFEST_DIR")
        );
        assert!(crate::gfx::save_png(
            &path,
            sheet.width(),
            sheet.height(),
            sheet.data()
        ));
    }
}
