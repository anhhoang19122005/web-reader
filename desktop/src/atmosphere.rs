//! Decorative layers ported from the web reader: landscape photos with moving light, genre and
//! beast backdrops, falling leaves, and short effects for dramatic or weather passages.
//! Positions and timings follow web/src/app/globals.css and scenery-motion.css.

use std::{collections::HashMap, f32::consts::TAU};

use eframe::egui::{
    pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, FontId, Id, LayerId, Mesh,
    Order, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};

use crate::{
    prefs::Preferences,
    text::Effect,
    theme::{animated, colors, han, is_photo, mix},
};

const LEAF_SECONDS: f64 = 10.0;
/// Battle chapters can mark more than twenty paragraphs.
const EFFECT_COOLDOWN: f64 = 12.0;

macro_rules! images {
    ($folder:literal: $($name:literal),*) => {
        &[$(($name, include_bytes!(concat!("../../web/public/", $folder, "/", $name, ".webp")))),*]
    };
}
const PHOTOS: &[(&str, &[u8])] =
    images!("scenery": "rungsuong", "hoguong", "bienbinhminh", "cucquang", "nganha", "tinhvan");
const THUMBS: &[(&str, &[u8])] = images!("scenery/thumbs": "rungsuong", "hoguong", "bienbinhminh", "cucquang", "nganha", "tinhvan");
const BEASTS: &[(&str, &[u8])] = images!("beasts": "thanhlong", "bachho", "chutuoc", "huyenvu", "hondon", "cungky", "daongot", "thaothiet");

/// Scene colour, drawn width in share of the window and in points, hue shift, saturation,
/// brightness, and whether the art is a line mask filled with the scene colour.
type Art = (&'static str, u32, (f32, f32), f32, f32, f32, bool);
#[rustfmt::skip]
const ART: &[Art] = &[
    ("thanhlong", 0x5fe0c0, (0.54, 780.0), 135.0, 1.15, 1.0, false),
    ("bachho",    0xe0b030, (0.54, 780.0),   0.0, 0.3,  1.2, false),
    ("chutuoc",   0xff8a3d, (0.32, 480.0), -16.0, 1.7,  1.0, false),
    ("huyenvu",   0x7db4ff, (0.54, 780.0), 180.0, 1.2,  1.0, false),
    ("hondon",    0xc39bff, (0.38, 520.0),   0.0, 1.0,  1.0, true),
    ("cungky",    0xffd34d, (0.32, 480.0),   0.0, 1.0,  1.0, true),
    ("daongot",   0xff5a3c, (0.32, 480.0),   0.0, 1.0,  1.0, true),
    ("thaothiet", 0xd9a05b, (0.34, 480.0),   0.0, 1.0,  1.0, false),
];

const EMBLEMS: &[(&str, [&str; 2])] = &[
    ("thanhlong", ["青", "龍"]),
    ("bachho", ["白", "虎"]),
    ("chutuoc", ["朱", "雀"]),
    ("huyenvu", ["玄", "武"]),
    ("hondon", ["混", "沌"]),
    ("cungky", ["窮", "奇"]),
    ("daongot", ["檮", "杌"]),
    ("thaothiet", ["饕", "餮"]),
];
const RUNES: [&str; 9] = ["天", "道", "玄", "靈", "符", "陣", "劍", "命", "天"];
const BOLT: [(f32, f32); 6] = [
    (0.6, 0.0),
    (0.42, 0.32),
    (0.58, 0.355),
    (0.3, 0.682),
    (0.48, 0.709),
    (0.2, 1.0),
];

#[derive(Default)]
pub struct Atmosphere {
    textures: HashMap<String, TextureHandle>,
    /// Start time and side of the leaf now falling.
    leaf: Option<(f64, bool)>,
    next_leaf: f64,
    effect: Option<(Effect, f64)>,
}

/// Deterministic placement; `d` starts each particle in mid-cycle.
#[derive(Clone, Copy)]
struct Particle {
    x: f32,
    y: f32,
    seconds: f32,
    delay: f32,
    size: f32,
    drift: f32,
}

fn scatter(count: usize, seconds: f32) -> impl Iterator<Item = Particle> {
    (0..count).map(move |i| {
        let seconds = seconds * (0.7 + ((i * 7) % 6) as f32 / 10.0);
        Particle {
            x: ((i * 37 + 11) % 100) as f32 / 100.0,
            y: ((i * 53 + 7) % 90) as f32 / 100.0,
            seconds,
            delay: ((i * 13) % 10) as f32 / 10.0 * seconds,
            size: 0.6 + ((i * 11) % 7) as f32 / 10.0,
            drift: ((i * 29) % 60) as f32 - 30.0,
        }
    })
}

impl Particle {
    /// Progress 0..1 of the cycle playing at `time`.
    fn at(&self, time: f32) -> f32 {
        ((time + self.delay) / self.seconds).fract()
    }
}

/// Linear interpolation between keyframes, like a CSS animation.
fn keys(progress: f32, frames: &[(f32, f32)]) -> f32 {
    for pair in frames.windows(2) {
        let ((from, a), (to, b)) = (pair[0], pair[1]);
        if progress <= to {
            return a + (b - a) * ((progress - from) / (to - from).max(1e-6)).clamp(0.0, 1.0);
        }
    }
    frames.last().map_or(0.0, |frame| frame.1)
}

/// 0 → 1 → 0 over one cycle.
fn wave(progress: f32) -> f32 {
    (1.0 - (progress * TAU).cos()) / 2.0
}

fn hex(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn spin(offset: Vec2, angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    vec2(
        offset.x * cos - offset.y * sin,
        offset.x * sin + offset.y * cos,
    )
}

/// A soft ellipse: `color` in the middle, nothing at the edge.
fn glow(painter: &Painter, center: Pos2, radius: Vec2, color: Color32) {
    if !painter
        .clip_rect()
        .intersects(Rect::from_center_size(center, radius * 2.0))
    {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    // More rings where the banding of a coarse gradient would show.
    let (sides, rings): (u32, &[(f32, f32)]) = if radius.max_elem() > 60.0 {
        (
            48,
            &[(0.2, 0.9), (0.4, 0.65), (0.6, 0.35), (0.8, 0.1), (1.0, 0.0)],
        )
    } else {
        (14, &[(0.5, 0.45), (1.0, 0.0)])
    };
    for (ring, &(share, strength)) in rings.iter().enumerate() {
        let start = 1 + ring as u32 * sides;
        for i in 0..sides {
            let (sin, cos) = (i as f32 / sides as f32 * TAU).sin_cos();
            let point = center + vec2(cos * radius.x, sin * radius.y) * share;
            mesh.colored_vertex(point, color.gamma_multiply(strength));
            let (a, b) = (start + i, start + (i + 1) % sides);
            if ring == 0 {
                mesh.add_triangle(0, a, b);
            } else {
                mesh.add_triangle(a, b, a - sides);
                mesh.add_triangle(b, a - sides, b - sides);
            }
        }
    }
    painter.add(mesh);
}

/// A bright point with a halo.
fn spark(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    glow(
        painter,
        center,
        Vec2::splat(radius * 3.2),
        color.gamma_multiply(0.5),
    );
    painter.circle_filled(center, radius, color);
}

/// A line that fades out at both ends.
fn streak(painter: &Painter, from: Pos2, to: Pos2, width: f32, color: Color32) {
    let side = (to - from).normalized().rot90() * width / 2.0;
    let middle = from.lerp(to, 0.5);
    let mut mesh = Mesh::default();
    for (point, color) in [
        (from, Color32::TRANSPARENT),
        (middle, color),
        (to, Color32::TRANSPARENT),
    ] {
        mesh.colored_vertex(point - side, color);
        mesh.colored_vertex(point + side, color);
    }
    for i in [0, 2] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    painter.add(mesh);
}

fn leaf(painter: &Painter, center: Pos2, size: Vec2, angle: f32, color: Color32) {
    let points = (0..12)
        .map(|i| {
            let t = i as f32 / 12.0 * TAU;
            // Pointed at both ends, round at the sides.
            let offset = vec2(t.sin() * t.sin().abs() * size.x, -t.cos() * size.y) / 2.0;
            center + spin(offset, angle)
        })
        .collect();
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// A vertical gradient from `top` to `bottom`.
fn gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(mesh);
}

/// Shade behind the text column of photo themes, soft at both sides.
pub fn veil(painter: &Painter, column: Rect) {
    let shade = Color32::from_black_alpha(112);
    let edge = 170.0;
    let mut mesh = Mesh::default();
    for (x, color) in [
        (column.left() - edge, Color32::TRANSPARENT),
        (column.left() - edge * 0.5, shade.gamma_multiply(0.4)),
        (column.left(), shade),
        (column.right(), shade),
        (column.right() + edge * 0.5, shade.gamma_multiply(0.4)),
        (column.right() + edge, Color32::TRANSPARENT),
    ] {
        mesh.colored_vertex(pos2(x, column.top()), color);
        mesh.colored_vertex(pos2(x, column.bottom()), color);
    }
    for i in [0, 2, 4, 6, 8] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    painter.add(mesh);
}

/// Light on the window edges that fades towards the text.
fn vignette(painter: &Painter, rect: Rect, depth: f32, color: Color32) {
    let inner = rect.shrink(depth);
    let mut mesh = Mesh::default();
    for (rect, color) in [(rect, color), (inner, Color32::TRANSPARENT)] {
        for corner in [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ] {
            mesh.colored_vertex(corner, color);
        }
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        mesh.add_triangle(i, j, i + 4);
        mesh.add_triangle(j, i + 4, j + 4);
    }
    painter.add(mesh);
}

/// Rays around a centre, solid near it and gone at `radius`.
fn rays(painter: &Painter, center: Pos2, radius: f32, count: u32, angle: f32, color: Color32) {
    let mut mesh = Mesh::default();
    for i in 0..count {
        let start = angle + i as f32 / count as f32 * TAU;
        let point = |angle: f32| center + vec2(angle.cos(), angle.sin()) * radius;
        let index = mesh.vertices.len() as u32;
        mesh.colored_vertex(center, color);
        mesh.colored_vertex(point(start), Color32::TRANSPARENT);
        mesh.colored_vertex(
            point(start + TAU / count as f32 * 0.4),
            Color32::TRANSPARENT,
        );
        mesh.add_triangle(index, index + 1, index + 2);
    }
    painter.add(mesh);
}

fn bolt(painter: &Painter, rect: Rect, drawn: f32, color: Color32, halo: Color32) {
    let count = ((BOLT.len() as f32 * drawn).ceil() as usize).max(2);
    let points: Vec<_> = BOLT[..count.min(BOLT.len())]
        .iter()
        .map(|&(x, y)| rect.lerp_inside(vec2(x, y)))
        .collect();
    for (width, color) in [
        (16.0_f32, halo.gamma_multiply(0.15)),
        (8.0, halo.gamma_multiply(0.35)),
        (2.5, color),
    ] {
        painter.add(Shape::line(points.clone(), Stroke::new(width, color)));
    }
}

impl Atmosphere {
    fn texture(
        &mut self,
        ctx: &Context,
        name: &str,
        load: impl FnOnce() -> Option<ColorImage>,
    ) -> Option<TextureHandle> {
        if let Some(texture) = self.textures.get(name) {
            return Some(texture.clone());
        }
        let texture = ctx.load_texture(name, load()?, TextureOptions::LINEAR);
        self.textures.insert(name.to_owned(), texture.clone());
        Some(texture)
    }

    /// Small preview of a landscape theme.
    pub fn thumbnail(&mut self, ctx: &Context, theme: &str) -> Option<TextureHandle> {
        self.texture(ctx, &format!("thumb-{theme}"), || {
            decode(find(THUMBS, theme)?, 256)
        })
    }

    /// Paints the page background; everything else is drawn on top of it.
    /// `calm` leaves out the moving scene.
    pub fn background(
        &mut self,
        ctx: &Context,
        preferences: &Preferences,
        reading: bool,
        calm: bool,
    ) {
        let painter = ctx.layer_painter(LayerId::background());
        let screen = ctx.screen_rect();
        let palette = colors();
        painter.rect_filled(screen, 0, palette.paper);
        let moving = animated(ctx);
        let time = ctx.input(|input| input.time) as f32;
        let mut busy = false;
        if is_photo(&preferences.theme) {
            busy |= self.landscape(ctx, &painter, screen, preferences, moving, time);
            if !reading {
                // Labels sit all over these pages; the reader only shades its text column.
                painter.rect_filled(screen, 0, Color32::from_black_alpha(125));
            }
        } else if !reading {
            // A soft light at the top of the library pages.
            let light = palette.accent.gamma_multiply(0.14);
            let radius = vec2(screen.width() * 0.6, 420.0);
            glow(&painter, screen.center_top(), radius, light);
        }
        if let Some((_, [first, second])) = find_emblem(&preferences.theme) {
            let size = (screen.width() * 0.3).min(260.0);
            let alpha = if moving {
                0.06 + 0.05 * wave(time / 9.0)
            } else {
                0.06
            };
            let color = palette.accent.gamma_multiply(alpha);
            let font = FontId::new(size, han());
            let corner = screen.right_bottom() - vec2(16.0, 16.0);
            painter.text(corner, Align2::RIGHT_BOTTOM, second, font.clone(), color);
            let above = corner - vec2(0.0, size);
            painter.text(above, Align2::RIGHT_BOTTOM, first, font, color);
            busy |= moving;
        }
        if preferences.scene != "off" && !calm && moving {
            self.scene(ctx, &painter, screen, preferences, time);
            busy = true;
        }
        if busy {
            // Slow decoration does not need the full frame rate.
            ctx.request_repaint_after_secs(1.0 / 30.0);
        }
    }

    fn landscape(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        screen: Rect,
        preferences: &Preferences,
        moving: bool,
        time: f32,
    ) -> bool {
        let theme = preferences.theme.as_str();
        let side = ctx.input(|input| input.max_texture_side) as u32;
        // Only one full-size photo stays in video memory.
        self.textures
            .retain(|name, _| !name.starts_with("photo-") || name[6..] == *theme);
        let Some(photo) = self.texture(ctx, &format!("photo-{theme}"), || {
            decode(find(PHOTOS, theme)?, side)
        }) else {
            return false;
        };
        let moving = moving && preferences.motion;
        let size = vec2(16.0, 9.0);
        let scale = (screen.width() / size.x).max(screen.height() / size.y);
        let camera = if moving { wave(time / 72.0) } else { 0.0 };
        let zoom = if moving { 1.04 + 0.1 * camera } else { 1.0 };
        let pan = if moving {
            vec2(
                screen.width() * (-0.01 + 0.03 * camera),
                screen.height() * (-0.005 + 0.017 * camera),
            )
        } else {
            Vec2::ZERO
        };
        let stage = Rect::from_center_size(screen.center() + pan, size * scale * zoom);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.image(photo.id(), stage, uv, Color32::WHITE);
        if moving {
            landscape_light(painter, stage, screen, theme, time);
        }
        moving
    }

    fn scene(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        screen: Rect,
        preferences: &Preferences,
        time: f32,
    ) {
        let kind = preferences.scene.as_str();
        if let Some(art) = ART.iter().find(|art| art.0 == kind) {
            self.beast(ctx, painter, screen, art, time);
        }
        draw_scene(painter, screen, kind, time);
    }

    fn beast(&mut self, ctx: &Context, painter: &Painter, screen: Rect, art: &Art, time: f32) {
        let &(kind, color, (share, widest), hue, saturation, brightness, mask) = art;
        // On light pages the gold-on-dark art would vanish, so it turns into dark ink.
        let dark = colors().dark;
        let name = format!("beast-{kind}-{dark}");
        let Some(texture) = self.texture(ctx, &name, || {
            let mut image = decode(find(BEASTS, kind)?, 1024)?;
            let (light, contrast) = if dark { (1.3, 1.0) } else { (0.38, 1.35) };
            for pixel in &mut image.pixels {
                *pixel = if mask {
                    let tint = if dark {
                        mix(hex(color), Color32::WHITE, 0.12)
                    } else {
                        mix(hex(color), Color32::BLACK, 0.4)
                    };
                    tint.gamma_multiply_u8(pixel.a())
                } else {
                    filter(*pixel, hue, saturation, brightness * light, contrast)
                };
            }
            Some(image)
        }) else {
            return;
        };
        let size = texture.size_vec2();
        let width = (screen.width() * share).min(widest) * (1.0 + 0.025 * wave(time / 9.0));
        let height = width * size.y / size.x;
        let rect = Rect::from_min_size(
            pos2(screen.left(), screen.bottom() - height),
            vec2(width, height),
        );
        let strength = 0.6 * (0.78 + 0.22 * wave(time / 14.0));
        // Fades towards the text column.
        let mut mesh = Mesh::with_texture(texture.id());
        for (x, alpha) in [(0.0, 1.0), (0.45, 1.0), (1.0, 0.0)] {
            for y in [0.0, 1.0] {
                mesh.vertices.push(eframe::egui::epaint::Vertex {
                    pos: rect.lerp_inside(vec2(x, y)),
                    uv: pos2(x, y),
                    color: Color32::WHITE.gamma_multiply(alpha * strength),
                });
            }
        }
        for i in [0, 2] {
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 2, i + 3);
        }
        painter.add(mesh);
    }

    /// Plays an effect unless one played recently.
    pub fn trigger(&mut self, ctx: &Context, effect: Effect) {
        let now = ctx.input(|input| input.time);
        let ready = self
            .effect
            .is_none_or(|(_, since)| now - since > EFFECT_COOLDOWN);
        if ready && animated(ctx) {
            self.effect = Some((effect, now));
        }
    }

    /// Leaves and passage effects, above the page but below open panels.
    pub fn overlay(&mut self, ctx: &Context, leaves: bool) {
        let layer = LayerId::new(Order::Middle, Id::new("atmosphere"));
        let painter = ctx.layer_painter(layer);
        let screen = ctx.screen_rect();
        let now = ctx.input(|input| input.time);
        if leaves && animated(ctx) {
            self.falling_leaf(ctx, &painter, screen, now);
        } else {
            (self.leaf, self.next_leaf) = (None, 0.0);
        }
        if let Some((effect, since)) = self.effect {
            let length = if effect as u8 >= Effect::Snow as u8 {
                4.5
            } else {
                2.6
            };
            let progress = ((now - since) / length) as f32;
            if progress < 1.0 {
                draw_effect(&painter, screen, effect, progress, (now - since) as f32);
                ctx.request_repaint();
            }
        }
    }

    fn falling_leaf(&mut self, ctx: &Context, painter: &Painter, screen: Rect, now: f64) {
        // Varies between 12 and 25 seconds without a random number generator.
        let wait = |seed: f64| 12.0 + (seed * 7919.0).fract().abs() * 13.0;
        if self.next_leaf == 0.0 {
            self.next_leaf = now + wait(now);
        }
        if now >= self.next_leaf {
            self.leaf = Some((now, (now * 1000.0) as u64 % 2 == 0));
            self.next_leaf = now + wait(now);
        }
        let Some((since, left)) = self.leaf else {
            ctx.request_repaint_after_secs((self.next_leaf - now) as f32);
            return;
        };
        let progress = ((now - since) / LEAF_SECONDS) as f32;
        if progress >= 1.0 {
            self.leaf = None;
            return;
        }
        let edge = (screen.width() * 0.02).clamp(4.0, 28.0) + 8.0;
        let x = keys(
            progress,
            &[(0.0, 0.0), (0.4, 12.0), (0.75, -3.0), (1.0, 8.0)],
        );
        let y = keys(
            progress,
            &[(0.0, -0.05), (0.4, 0.4), (0.75, 0.75), (1.0, 1.05)],
        );
        let turn = keys(
            progress,
            &[(0.0, -25.0), (0.4, 70.0), (0.75, 130.0), (1.0, 190.0)],
        );
        let alpha = keys(
            progress,
            &[(0.0, 0.0), (0.1, 0.6), (0.75, 0.45), (1.0, 0.0)],
        );
        let start = if left {
            screen.left() + edge
        } else {
            screen.right() - edge
        };
        let center = pos2(start + x, screen.top() + y * screen.height());
        let color = colors().leaf.gamma_multiply(alpha);
        leaf(painter, center, vec2(13.0, 24.0), turn.to_radians(), color);
        ctx.request_repaint();
    }
}

fn find(images: &'static [(&str, &[u8])], name: &str) -> Option<&'static [u8]> {
    images.iter().find(|image| image.0 == name).map(|i| i.1)
}

fn find_emblem(theme: &str) -> Option<&'static (&'static str, [&'static str; 2])> {
    EMBLEMS.iter().find(|emblem| emblem.0 == theme)
}

/// Decodes a book cover or bundled picture, no larger than `side` points either way.
pub fn decode(bytes: &[u8], side: u32) -> Option<ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    // Covers come from untrusted books.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut image = reader.decode().ok()?;
    if image.width() > side || image.height() > side {
        image = image.thumbnail(side, side);
    }
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// CSS `hue-rotate() saturate() brightness() contrast()` for one premultiplied pixel.
fn filter(pixel: Color32, hue: f32, saturation: f32, brightness: f32, contrast: f32) -> Color32 {
    let [r, g, b, a] = pixel.to_srgba_unmultiplied();
    let (sin, cos) = hue.to_radians().sin_cos();
    let color = [r, g, b].map(|channel| f32::from(channel) / 255.0);
    let apply = |rows: [[f32; 3]; 3], c: [f32; 3]| {
        rows.map(|row| (row[0] * c[0] + row[1] * c[1] + row[2] * c[2]).clamp(0.0, 1.0))
    };
    let turned = apply(
        [
            [
                0.213 + cos * 0.787 - sin * 0.213,
                0.715 - cos * 0.715 - sin * 0.715,
                0.072 - cos * 0.072 + sin * 0.928,
            ],
            [
                0.213 - cos * 0.213 + sin * 0.143,
                0.715 + cos * 0.285 + sin * 0.14,
                0.072 - cos * 0.072 - sin * 0.283,
            ],
            [
                0.213 - cos * 0.213 - sin * 0.787,
                0.715 - cos * 0.715 + sin * 0.715,
                0.072 + cos * 0.928 + sin * 0.072,
            ],
        ],
        color,
    );
    let gray = 0.213 * turned[0] + 0.715 * turned[1] + 0.072 * turned[2];
    let [r, g, b] = turned.map(|channel| {
        let value = (gray + (channel - gray) * saturation).clamp(0.0, 1.0);
        let value = (value * brightness).clamp(0.0, 1.0);
        (((value - 0.5) * contrast + 0.5).clamp(0.0, 1.0) * 255.0) as u8
    });
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn stars(painter: &Painter, stage: Rect, count: usize, height: f32, time: f32) {
    for p in scatter(count, 4.0) {
        let alpha = wave(p.at(time));
        let center = stage.lerp_inside(vec2(p.x, p.y / 0.9 * height));
        let color = Color32::WHITE.gamma_multiply(0.05 + 0.9 * alpha);
        spark(painter, center, p.size * 1.5 * (0.5 + 0.7 * alpha), color);
    }
}

/// A short streak across the sky, then a long wait.
fn meteor(painter: &Painter, stage: Rect, (x, y): (f32, f32), seconds: f32, delay: f32, time: f32) {
    let progress = ((time + delay) / seconds).fract() / 0.09;
    if progress < 1.0 {
        let length = stage.width() * 0.14;
        let along = spin(vec2(-length, 0.0), -0.49);
        let head = stage.lerp_inside(vec2(x, y)) + along * 2.6 * progress;
        let alpha = keys(progress, &[(0.0, 0.0), (0.1, 1.0), (1.0, 0.0)]);
        streak(
            painter,
            head - along,
            head + along * 0.1,
            2.0,
            Color32::WHITE.gamma_multiply(alpha),
        );
    }
}

fn fog(painter: &Painter, stage: Rect, y: f32, height: f32, seconds: f32, delay: f32, time: f32) {
    let progress = ((time + delay) / seconds).fract();
    let x = -0.33 + 1.68 * progress;
    let color = Color32::from_rgb(230, 238, 234).gamma_multiply(0.45);
    let radius = vec2(stage.width() * 0.275, stage.height() * height / 2.0);
    glow(
        painter,
        stage.lerp_inside(vec2(x, y + height / 2.0)),
        radius,
        color,
    );
}

fn birds(painter: &Painter, stage: Rect, count: usize, seconds: f32, right: f32, time: f32) {
    for p in scatter(count, seconds) {
        let progress = p.at(time);
        let alpha = keys(
            progress,
            &[(0.0, 0.0), (0.05, 0.8), (0.95, 0.8), (1.0, 0.0)],
        );
        let start = stage.lerp_inside(vec2(p.x * right, 0.06 + p.y / 0.9 * 0.26));
        let center = start + vec2(stage.width() * 0.75, stage.height() * -0.08) * progress;
        let wing = vec2(
            p.size * 10.0,
            p.size * 8.0 * (0.3 + 0.7 * wave(progress * 5.0)),
        );
        let points = vec![center - wing, center, center + vec2(wing.x, -wing.y)];
        let stroke = Stroke::new(1.8_f32, hex(0x1c1410).gamma_multiply(alpha));
        painter.add(Shape::line(points, stroke));
    }
}

fn glints(
    painter: &Painter,
    stage: Rect,
    (count, seconds): (usize, f32),
    (left, right): (f32, f32),
    (top, bottom): (f32, f32),
    color: Color32,
    time: f32,
) {
    for p in scatter(count, seconds) {
        let light = wave(p.at(time));
        let x = left + p.x * (right - left);
        let y = top + p.y / 0.9 * (bottom - top);
        let center = stage.lerp_inside(vec2(x, y)) + vec2(p.drift * light, 0.0);
        let half = vec2(p.size * 13.0 * (0.3 + 0.85 * light), 0.0);
        streak(
            painter,
            center - half,
            center + half,
            2.0,
            color.gamma_multiply(light),
        );
    }
}

fn motes(painter: &Painter, stage: Rect, count: usize, seconds: f32, top: f32, time: f32) {
    for p in scatter(count, seconds) {
        let progress = p.at(time);
        let alpha = keys(progress, &[(0.0, 0.0), (0.2, 0.9), (0.8, 0.5), (1.0, 0.0)]);
        let start = stage.lerp_inside(vec2(p.x, top + p.y / 0.9 * (0.94 - top)));
        let center = start + vec2(p.drift * 3.0, stage.height() * -0.34) * progress;
        spark(
            painter,
            center,
            p.size * 2.2,
            hex(0xffd9a0).gamma_multiply(alpha),
        );
    }
}

/// Coloured light that breathes; additive, like `mix-blend-mode: screen`.
fn breath(
    painter: &Painter,
    stage: Rect,
    at: (f32, f32),
    size: (f32, f32),
    color: Color32,
    t: f32,
) {
    let light = wave(t);
    let radius = vec2(stage.width() * size.0, stage.height() * size.1) / 2.0;
    let color = color.gamma_multiply(0.45 + 0.55 * light).additive();
    glow(
        painter,
        stage.lerp_inside(at.into()),
        radius * (0.85 + 0.35 * light),
        color,
    );
}

/// Effects sit on the landmarks of each photo, given as shares of the picture.
fn landscape_light(painter: &Painter, stage: Rect, screen: Rect, theme: &str, time: f32) {
    let light = |r, g, b, alpha: f32| Color32::from_rgb(r, g, b).gamma_multiply(alpha);
    match theme {
        "rungsuong" => {
            for (x, delay) in [(0.22, 0.0), (0.46, 6.0)] {
                let sway = wave((time + delay) / 24.0);
                let angle = (14.0 + 10.0 * sway).to_radians();
                let top = stage.lerp_inside(vec2(x + 0.065, -0.1));
                let down = spin(vec2(0.0, stage.height() * 0.85), angle);
                let side = spin(vec2(stage.width() * 0.065, 0.0), angle);
                let color = light(255, 250, 220, 0.42 * (0.15 + 0.75 * sway)).additive();
                let mut mesh = Mesh::default();
                mesh.colored_vertex(top, color);
                mesh.colored_vertex(top + down, Color32::TRANSPARENT);
                for side in [-side, side] {
                    mesh.colored_vertex(top + side, Color32::TRANSPARENT);
                    mesh.colored_vertex(top + down + side, Color32::TRANSPARENT);
                }
                for i in [2, 4] {
                    mesh.add_triangle(0, 1, i);
                    mesh.add_triangle(1, i, i + 1);
                }
                painter.add(mesh);
            }
            for (y, seconds, delay) in [(0.24, 34.0, 0.0), (0.4, 46.0, 17.0), (0.54, 40.0, 31.0)] {
                fog(painter, stage, y, 0.24, seconds, delay, time);
            }
            for p in scatter(26, 9.0) {
                let progress = p.at(time);
                let alpha = keys(
                    progress,
                    &[
                        (0.0, 0.0),
                        (0.25, 1.0),
                        (0.5, 0.25),
                        (0.75, 1.0),
                        (1.0, 0.0),
                    ],
                );
                let x = keys(
                    progress,
                    &[
                        (0.0, 0.0),
                        (0.25, 1.0),
                        (0.5, -0.6),
                        (0.75, 0.8),
                        (1.0, 0.0),
                    ],
                );
                let y = keys(
                    progress,
                    &[
                        (0.0, 0.0),
                        (0.25, -26.0),
                        (0.5, -52.0),
                        (0.75, -24.0),
                        (1.0, 0.0),
                    ],
                );
                let start = stage.lerp_inside(vec2(0.02 + p.x * 0.96, 0.52 + p.y / 0.9 * 0.42));
                let center = start + vec2(p.drift * x, y);
                spark(
                    painter,
                    center,
                    p.size * 2.6,
                    hex(0xe8ff80).gamma_multiply(alpha),
                );
            }
            for p in scatter(10, 16.0) {
                let progress = p.at(time);
                let alpha = keys(progress, &[(0.0, 0.0), (0.1, 0.85), (1.0, 0.0)]);
                let x = keys(progress, &[(0.0, 0.0), (0.5, p.drift), (1.0, -p.drift)]);
                let start = stage.lerp_inside(vec2(p.x, p.y / 0.9 * 0.4));
                let center = start + vec2(x, screen.height() * 0.72 * progress);
                let size = vec2(p.size * 7.0, p.size * 11.0);
                leaf(
                    painter,
                    center,
                    size,
                    progress * 9.4,
                    hex(0xb9cf7c).gamma_multiply(alpha),
                );
            }
        }
        "hoguong" => {
            fog(painter, stage, 0.34, 0.11, 52.0, 9.0, time);
            fog(painter, stage, 0.37, 0.11, 38.0, 27.0, time);
            let area = ((0.04, 0.94), (0.47, 0.96));
            glints(
                painter,
                stage,
                (40, 4.5),
                area.0,
                area.1,
                Color32::WHITE,
                time,
            );
            for p in scatter(4, 9.0) {
                let progress = p.at(time);
                let center = stage.lerp_inside(vec2(0.12 + p.x * 0.68, 0.58 + p.y / 0.9 * 0.32));
                let width = stage.width() * 0.045 * p.size * (0.1 + 1.7 * progress);
                let stroke = Stroke::new(1.5_f32, light(225, 242, 255, 0.75 * (1.0 - progress)));
                painter.add(Shape::ellipse_stroke(
                    center,
                    vec2(width, width / 5.0),
                    stroke,
                ));
            }
            birds(painter, stage, 5, 26.0, 0.1, time);
        }
        "bienbinhminh" => {
            let sun = stage.lerp_inside(vec2(0.395, 0.173));
            let ray = light(255, 226, 150, 0.17).additive();
            rays(
                painter,
                sun,
                stage.width() * 0.35,
                16,
                time / 90.0 * TAU,
                ray,
            );
            let size = (0.2, 0.2 * 16.0 / 9.0);
            breath(
                painter,
                stage,
                (0.395, 0.173),
                size,
                light(255, 235, 170, 0.8),
                time / 14.0,
            );
            let gold = hex(0xffe9a8);
            glints(
                painter,
                stage,
                (34, 3.0),
                (0.355, 0.435),
                (0.46, 0.66),
                gold,
                time,
            );
            glints(
                painter,
                stage,
                (18, 5.0),
                (0.03, 0.97),
                (0.47, 0.57),
                gold,
                time,
            );
            birds(painter, stage, 6, 24.0, 0.14, time);
            motes(painter, stage, 14, 12.0, 0.45, time);
        }
        "cucquang" => {
            for (top, seconds, colors) in [
                (
                    0.5,
                    22.0,
                    [light(80, 255, 170, 0.38), light(120, 255, 200, 0.22)],
                ),
                (
                    0.46,
                    34.0,
                    [light(90, 230, 255, 0.26), light(190, 90, 255, 0.22)],
                ),
            ] {
                let sway = wave(time / seconds);
                for i in 0..22 {
                    let x = 0.06 + i as f32 / 22.0 * 0.88;
                    // Bright in the middle of the horizon, gone at the sides.
                    let strength = (1.0 - ((x - 0.5) / 0.46).powi(2)) * (0.35 + 0.65 * sway);
                    let color = colors[i % 2].gamma_multiply(strength.max(0.0)).additive();
                    let base = stage.lerp_inside(vec2(x + 0.06 * sway - 0.03, top + 0.24));
                    let rise = stage.height() * (0.18 + 0.1 * wave(time / 7.0 + x * 5.0));
                    glow(
                        painter,
                        base - vec2(0.0, rise / 2.0),
                        vec2(stage.width() * 0.014, rise),
                        color,
                    );
                }
            }
            breath(
                painter,
                stage,
                (0.5, 0.72),
                (0.6, 0.34),
                light(70, 255, 160, 0.4),
                time / 18.0,
            );
            breath(
                painter,
                stage,
                (0.5, 0.55),
                (0.6, 0.34),
                light(220, 40, 120, 0.3),
                time / 26.0,
            );
            stars(painter, stage, 60, 0.55, time);
            meteor(painter, stage, (0.7, 0.08), 13.0, 4.0, time);
        }
        "nganha" => {
            breath(
                painter,
                stage,
                (0.44, 0.28),
                (0.6, 0.6),
                light(150, 165, 255, 0.22),
                time / 30.0,
            );
            stars(painter, stage, 90, 0.74, time);
            for (at, seconds, delay) in [
                ((0.64, 0.06), 9.0, 2.0),
                ((0.86, 0.2), 14.0, 9.0),
                ((0.38, 0.12), 19.0, 5.0),
            ] {
                meteor(painter, stage, at, seconds, delay, time);
            }
        }
        "tinhvan" => {
            breath(
                painter,
                stage,
                (0.28, 0.52),
                (0.6, 0.34),
                light(255, 140, 70, 0.35),
                time / 18.0,
            );
            breath(
                painter,
                stage,
                (0.66, 0.2),
                (0.6, 0.34),
                light(70, 150, 255, 0.35),
                time / 24.0,
            );
            // The bright diffraction stars of the photo.
            let bright = [
                (0.364, 0.097, 1.0),
                (0.406, 0.186, 1.4),
                (0.87, 0.23, 1.5),
                (0.755, 0.31, 0.9),
                (0.45, 0.375, 0.8),
                (0.21, 0.83, 1.0),
                (0.925, 0.95, 1.3),
            ];
            for (i, (x, y, size)) in bright.into_iter().enumerate() {
                let light = wave((time + i as f32 * 1.1) / (4.0 + (i % 3) as f32 * 1.4));
                let center = stage.lerp_inside(vec2(x, y));
                let radius = stage.width() * 0.035 * size * (0.5 + 0.7 * light);
                let color = Color32::WHITE.gamma_multiply(0.1 + 0.9 * light).additive();
                glow(painter, center, Vec2::splat(radius * 0.4), color);
                for angle in [0.2 * light, 0.2 * light + TAU / 4.0] {
                    let half = spin(vec2(radius, 0.0), angle);
                    streak(painter, center - half, center + half, 1.6, color);
                }
            }
            stars(painter, stage, 45, 0.4, time);
            motes(painter, stage, 28, 18.0, 0.35, time);
            meteor(painter, stage, (0.8, 0.04), 17.0, 8.0, time);
        }
        _ => {}
    }
}

/// Everything a scene shares: rising lights, clouds, petals and watching eyes.
struct SceneBrush<'a> {
    painter: &'a Painter,
    screen: Rect,
    time: f32,
}

impl SceneBrush<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.screen.lerp_inside(vec2(x, y))
    }

    /// Particles that rise from the bottom edge.
    fn rising(&self, count: usize, seconds: f32, draw: impl Fn(Pos2, f32, f32)) {
        for p in scatter(count, seconds) {
            let progress = p.at(self.time);
            let alpha = keys(
                progress,
                &[(0.0, 0.0), (0.12, 0.9), (0.85, 0.5), (1.0, 0.0)],
            );
            let center = self.at(p.x, 1.02 - 1.08 * progress) + vec2(p.drift * progress, 0.0);
            draw(center, p.size, alpha * 0.6);
        }
    }

    fn sparks(&self, count: usize, seconds: f32, color: Color32) {
        self.rising(count, seconds, |center, size, alpha| {
            spark(
                self.painter,
                center,
                size * 2.5,
                color.gamma_multiply(alpha),
            );
        });
    }

    fn clouds(&self, count: usize, seconds: f32, top: f32, step: f32, color: Color32) {
        for (i, p) in scatter(count, seconds).enumerate() {
            let x = -0.16 + 1.7 * p.at(self.time);
            let radius = vec2(self.screen.width() * 0.17, self.screen.height() * 0.06);
            glow(
                self.painter,
                self.at(x, top + i as f32 * step + 0.045),
                radius,
                color,
            );
        }
    }

    fn petals(&self, count: usize, seconds: f32, color: Color32) {
        for p in scatter(count, seconds) {
            let progress = p.at(self.time);
            let alpha = keys(progress, &[(0.0, 0.0), (0.1, 0.85), (1.0, 0.0)]) * 0.6;
            let center = self.at(p.x + 0.28 * progress, -0.04 + 1.08 * progress);
            let size = vec2(p.size * 8.0, p.size * 12.0);
            leaf(
                self.painter,
                center,
                size,
                progress * 9.4,
                color.gamma_multiply(alpha),
            );
        }
    }

    fn eyes(&self, count: usize, seconds: f32, color: Color32) {
        for p in scatter(count, seconds) {
            let progress = p.at(self.time);
            let alpha = keys(
                progress,
                &[
                    (0.0, 0.0),
                    (0.4, 0.0),
                    (0.45, 0.6),
                    (0.56, 0.6),
                    (0.7, 0.0),
                    (1.0, 0.0),
                ],
            );
            let open = keys(
                progress,
                &[
                    (0.0, 1.0),
                    (0.52, 1.0),
                    (0.54, 0.1),
                    (0.56, 1.0),
                    (1.0, 1.0),
                ],
            );
            for side in [-1.0, 1.0] {
                let center = self.at(p.x, p.y) + vec2(side * p.size * 14.0, 0.0);
                let radius = vec2(9.0, 9.0 * open);
                glow(self.painter, center, radius, color.gamma_multiply(alpha));
                let pupil =
                    Shape::ellipse_filled(center, radius / 3.0, color.gamma_multiply(alpha));
                self.painter.add(pupil);
            }
        }
    }

    /// A slowly turning formation in the bottom right corner.
    fn formation(&self, color: Color32) {
        let unit = self.screen.width().min(self.screen.height());
        let center = self.screen.right_bottom() - Vec2::splat(unit * 0.18);
        let radius = unit * 0.32;
        let turn = self.time / 80.0 * TAU;
        let stroke = Stroke::new(1.5_f32, color.gamma_multiply(0.35));
        glow(
            self.painter,
            center,
            Vec2::splat(radius),
            color.gamma_multiply(0.1),
        );
        for i in 0..36 {
            let arc = |share: f32| {
                let angle = turn + (i as f32 + share) / 36.0 * TAU;
                center + vec2(angle.cos(), angle.sin()) * radius
            };
            self.painter.line_segment([arc(0.0), arc(0.55)], stroke);
        }
        self.painter.circle_stroke(center, radius * 0.76, stroke);
        for offset in [0.0, TAU / 8.0] {
            let square = (0..4)
                .map(|i| {
                    let angle = turn + offset + i as f32 * TAU / 4.0;
                    center + vec2(angle.cos(), angle.sin()) * radius * 0.7
                })
                .collect();
            self.painter.add(Shape::closed_line(square, stroke));
        }
    }

    fn gusts(&self, count: usize, seconds: f32) {
        for p in scatter(count, seconds) {
            gust(self.painter, self.screen, 0.1 + p.y, p.at(self.time), 0.5);
        }
    }
}

fn gust(painter: &Painter, screen: Rect, y: f32, progress: f32, alpha: f32) {
    let x = -0.3 + 1.5 * progress * progress;
    let from = screen.lerp_inside(vec2(x, y));
    let to = from + vec2(screen.width() * 0.3, 0.0);
    let color = Color32::from_rgb(140, 168, 192).gamma_multiply(alpha);
    streak(painter, from, to, 3.0, color);
}

fn draw_scene(painter: &Painter, screen: Rect, kind: &str, time: f32) {
    let brush = SceneBrush {
        painter,
        screen,
        time,
    };
    let (width, height) = (screen.width(), screen.height());
    let unit = width.min(height);
    let color = ART
        .iter()
        .find(|art| art.0 == kind)
        .map_or(hex(0xffc450), |art| hex(art.1));
    let accent = colors().accent;
    match kind {
        "tutien" => {
            brush.formation(color);
            brush.rising(22, 16.0, |center, size, alpha| {
                let radius = Vec2::splat(size * 9.0);
                glow(painter, center, radius, hex(0xffdf90).gamma_multiply(alpha));
            });
        }
        "tienhiep" => {
            let ridge = [
                (0.0, 0.62),
                (0.07, 0.42),
                (0.15, 0.64),
                (0.25, 0.3),
                (0.35, 0.6),
                (0.47, 0.2),
                (0.59, 0.62),
                (0.71, 0.34),
                (0.83, 0.6),
                (0.92, 0.4),
                (1.0, 0.64),
            ];
            let mut mesh = Mesh::default();
            for (x, y) in ridge {
                let top = brush.at(x, 0.72 + 0.28 * y);
                mesh.colored_vertex(top, accent.gamma_multiply(0.18 * (1.0 - y)));
                mesh.colored_vertex(brush.at(x, 1.0), accent.gamma_multiply(0.2));
            }
            for i in (0..ridge.len() as u32 * 2 - 2).step_by(2) {
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i + 1, i + 2, i + 3);
            }
            painter.add(mesh);
            let light = if colors().dark { 0.12 } else { 0.4 };
            brush.clouds(5, 70.0, 0.06, 0.16, Color32::WHITE.gamma_multiply(light));
            brush.petals(12, 14.0, hex(0xf7b6cb));
            let flight = ((time + 20.0) / 24.0).fract() / 0.14;
            if flight < 1.0 {
                let head = brush.at(-0.1 + 1.3 * flight, 0.18 + 0.12 * flight);
                let tail = head - spin(vec2(width * 0.18, 0.0), 0.12);
                streak(painter, tail, head, 4.0, hex(0x9fdcff).gamma_multiply(0.8));
                spark(painter, head, 1.5, Color32::WHITE);
            }
        }
        "huyenhuyen" => {
            for (y, seconds, first, second) in [
                (0.1, 40.0, 0x46f0be, 0x8c64ff),
                (0.26, 54.0, 0xff6ebe, 0x50aaff),
            ] {
                let sway = wave(time / seconds);
                let strength = 0.16 * (0.5 + 0.45 * sway);
                let radius = vec2(width * 0.42, height * 0.24);
                for (x, color) in [(0.32, first), (0.66, second)] {
                    let center = brush.at(x + 0.14 * sway - 0.07, y);
                    glow(painter, center, radius, hex(color).gamma_multiply(strength));
                }
            }
            for p in scatter(34, 4.0) {
                let light = wave(p.at(time));
                let color = accent.gamma_multiply(0.6 * (0.15 + 0.8 * light));
                spark(
                    painter,
                    brush.at(p.x, p.y),
                    p.size * 1.5 * (0.7 + 0.6 * light),
                    color,
                );
            }
            for (i, p) in scatter(8, 22.0).enumerate() {
                let progress = p.at(time);
                let alpha = keys(
                    progress,
                    &[(0.0, 0.0), (0.15, 0.5), (0.8, 0.25), (1.0, 0.0)],
                );
                let center = brush.at(p.x, 1.06 - 0.95 * progress);
                let color = mix(accent, hex(0x8a6bff), 0.45).gamma_multiply(alpha);
                let font = FontId::new((p.size * 26.0).round(), han());
                painter.text(center, Align2::CENTER_CENTER, RUNES[i], font, color);
            }
        }
        "thanhlong" => {
            brush.clouds(4, 60.0, 0.14, 0.2, hex(0x6ee1c3).gamma_multiply(0.22));
            brush.petals(12, 13.0, color);
            // A ribbon of light coils across the page.
            let path = |share: f32| {
                let x = -0.05 + 1.1 * share;
                brush.at(x, 0.5 + 0.2 * (share * TAU * 1.1 + 2.4).sin())
            };
            let trail = (0..=60).map(|i| path(i as f32 / 60.0)).collect();
            painter.add(Shape::line(
                trail,
                Stroke::new(2.0_f32, color.gamma_multiply(0.1)),
            ));
            let head = (time / 16.0).fract() * 1.2;
            for i in 0..24 {
                let share = head - i as f32 * 0.007;
                if (0.0..=1.0).contains(&share) {
                    let alpha = 0.55 * (1.0 - i as f32 / 24.0);
                    let size = 4.5 - i as f32 * 0.12;
                    spark(
                        painter,
                        path(share),
                        size,
                        hex(0x96ffe1).gamma_multiply(alpha),
                    );
                }
            }
        }
        "bachho" => {
            let ink = colors().ink;
            for i in 0..(height / 34.0) as usize {
                let y = i as f32 * 34.0;
                for (edge, side) in [(screen.left(), 1.0), (screen.right(), -1.0)] {
                    let from = pos2(edge - side * width * 0.12, y);
                    let to = pos2(edge + side * width * 0.12, y + 22.0);
                    streak(painter, from, to, 9.0, ink.gamma_multiply(0.1));
                }
            }
            for (i, p) in scatter(3, 13.0).enumerate() {
                let progress = p.at(time);
                let alpha = keys(
                    progress,
                    &[
                        (0.0, 0.0),
                        (0.86, 0.0),
                        (0.88, 0.6),
                        (0.95, 0.55),
                        (1.0, 0.0),
                    ],
                );
                if alpha > 0.0 {
                    let corner = brush.at(0.15 + i as f32 * 0.28, 0.18 + (i % 2) as f32 * 0.34);
                    for line in 0..3 {
                        let from = corner + vec2(unit * (0.08 + line as f32 * 0.06), 0.0);
                        let to = from + vec2(unit * -0.08, unit * 0.22);
                        streak(painter, from, to, 6.0, hex(0xffe082).gamma_multiply(alpha));
                    }
                }
            }
            brush.sparks(16, 12.0, color);
        }
        "chutuoc" => {
            let heat = 0.36 + 0.24 * wave(time / 6.4);
            let radius = vec2(width * 0.6, height * 0.32 * (0.9 + 0.22 * wave(time / 6.4)));
            glow(
                painter,
                screen.center_bottom(),
                radius,
                hex(0xff6428).gamma_multiply(heat),
            );
            brush.sparks(28, 6.0, color);
        }
        "huyenvu" => {
            let blue = hex(0x6ea0e6);
            // A tortoise-shell lattice that fades upwards.
            let rise = height * 0.36;
            for i in -8..(width / 44.0) as i32 + 8 {
                let foot = pos2(screen.left() + i as f32 * 44.0, screen.bottom());
                for lean in [-0.577, 0.577] {
                    let mut mesh = Mesh::default();
                    for (share, alpha) in [(0.0, 0.2), (1.0, 0.0)] {
                        let point = foot + vec2(rise * lean, -rise) * share;
                        mesh.colored_vertex(point, blue.gamma_multiply(alpha));
                        mesh.colored_vertex(point + vec2(1.2, 0.0), blue.gamma_multiply(alpha));
                    }
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(1, 2, 3);
                    painter.add(mesh);
                }
            }
            for (i, p) in scatter(3, 7.0).enumerate() {
                let progress = ((time + p.delay) / 7.0).fract();
                let radius = unit * 0.15 * (0.1 + 3.1 * progress);
                let stroke = Stroke::new(2.0_f32, blue.gamma_multiply(0.35 * (1.0 - progress)));
                let center = brush.at(0.3 + i as f32 * 0.28, 1.0);
                painter.add(Shape::ellipse_stroke(
                    center,
                    vec2(radius, radius / 2.0),
                    stroke,
                ));
            }
            brush.rising(14, 16.0, |center, size, alpha| {
                let stroke = Stroke::new(1.5_f32, color.gamma_multiply(alpha));
                painter.circle_stroke(center, size * 7.0, stroke);
            });
        }
        "hondon" => {
            let center = brush.at(1.0, 0.0) + vec2(unit * -0.25, unit * 0.35);
            let turn = time / 45.0 * TAU;
            for arm in 0..3 {
                for i in 0..26 {
                    let share = i as f32 / 26.0;
                    let angle = turn + arm as f32 * TAU / 3.0 + share * 3.6;
                    let point =
                        center + vec2(angle.cos(), angle.sin()) * unit * (0.08 + 0.34 * share);
                    let tint = [hex(0x9b5cff), hex(0x60a5fa), hex(0xec4899)][arm];
                    let radius = Vec2::splat(unit * (0.03 + 0.07 * share));
                    glow(
                        painter,
                        point,
                        radius,
                        tint.gamma_multiply(0.16 * (1.0 - share * 0.6)),
                    );
                }
            }
            brush.clouds(4, 55.0, 0.1, 0.22, hex(0x7846be).gamma_multiply(0.3));
            brush.sparks(18, 18.0, color);
        }
        "cungky" => {
            let progress = (time / 11.0).fract();
            let flash = keys(
                progress,
                &[
                    (0.0, 0.0),
                    (0.02, 0.0),
                    (0.03, 1.0),
                    (0.04, 0.15),
                    (0.05, 0.85),
                    (0.08, 0.0),
                    (1.0, 0.0),
                ],
            ) * 0.6;
            if flash > 0.0 {
                let radius = vec2(width * 0.6, height * 0.6);
                glow(
                    painter,
                    brush.at(0.7, 0.0),
                    radius,
                    hex(0xfff0aa).gamma_multiply(flash * 0.6),
                );
                let size = vec2((width * 0.2).min(160.0), height * 0.62);
                let rect = Rect::from_min_size(brush.at(0.62, 0.0), size);
                bolt(
                    painter,
                    rect,
                    1.0,
                    hex(0xfff6c0).gamma_multiply(flash),
                    color.gamma_multiply(flash),
                );
            }
            brush.gusts(6, 1.4);
            brush.sparks(14, 5.0, color);
        }
        "daongot" => {
            let heat = 0.18 + 0.4 * wave(time / 8.0);
            let crack = [
                (0.0, 0.94),
                (0.1, 0.91),
                (0.175, 0.936),
                (0.3, 0.88),
                (0.375, 0.916),
                (0.525, 0.86),
                (0.6, 0.904),
                (0.75, 0.876),
                (0.825, 0.92),
                (1.0, 0.89),
            ];
            let branches: [&[(f32, f32)]; 3] = [
                &crack,
                &[(0.3, 0.88), (0.275, 0.83), (0.325, 0.8)],
                &[(0.525, 0.86), (0.5625, 0.82)],
            ];
            for branch in branches {
                let points: Vec<_> = branch.iter().map(|&(x, y)| brush.at(x, y)).collect();
                for (size, alpha) in [(9.0_f32, 0.25), (2.0, 1.0)] {
                    let stroke = Stroke::new(size, hex(0xff6a2a).gamma_multiply(heat * alpha));
                    painter.add(Shape::line(points.clone(), stroke));
                }
            }
            for p in scatter(30, 14.0) {
                let progress = p.at(time);
                let alpha = keys(progress, &[(0.0, 0.0), (0.1, 0.5), (1.0, 0.0)]);
                let center = brush.at(p.x, -0.03 + 1.08 * progress) + vec2(p.drift * progress, 0.0);
                let ash = Color32::from_rgb(190, 180, 165).gamma_multiply(alpha);
                painter.circle_filled(center, p.size * 1.8, ash);
            }
            brush.eyes(3, 11.0, color);
        }
        "thaothiet" => {
            brush.formation(color);
            brush.eyes(3, 12.0, color);
            brush.sparks(14, 14.0, color);
        }
        _ => {}
    }
}

/// `progress` covers the whole effect; `time` is in seconds since it started.
fn draw_effect(painter: &Painter, screen: Rect, effect: Effect, progress: f32, time: f32) {
    let life = keys(progress, &[(0.0, 0.0), (0.08, 1.0), (0.7, 1.0), (1.0, 0.0)]);
    let (width, height) = (screen.width(), screen.height());
    let at = |x: f32, y: f32| screen.lerp_inside(vec2(x, y));
    let motes = |color: Color32| {
        for i in 0..16 {
            let delay = (i as f32 * 0.13) % 0.9;
            let rise = ((time - delay) / 2.3).clamp(0.0, 1.0);
            let alpha = keys(rise, &[(0.0, 0.0), (0.15, 0.9), (1.0, 0.0)]) * life;
            let drift = ((i * 29) % 60) as f32 - 30.0;
            let x = ((i * 37 + 11) % 100) as f32 / 100.0;
            let center = at(x, 1.0 - 0.7 * rise) + vec2(drift * rise, 0.0);
            spark(painter, center, 3.0, color.gamma_multiply(alpha));
        }
    };
    match effect {
        // A storm borrows the lightning strike.
        Effect::Thunder | Effect::Storm => {
            let flash = keys(
                time / 1.2,
                &[
                    (0.0, 0.0),
                    (0.05, 0.95),
                    (0.12, 0.1),
                    (0.2, 0.7),
                    (0.4, 0.0),
                    (1.0, 0.0),
                ],
            );
            let sky = Color32::from_rgb(200, 216, 255).gamma_multiply(flash * 0.8);
            glow(
                painter,
                screen.center_top(),
                vec2(width * 0.75, height * 0.8),
                sky,
            );
            let fade = keys(time, &[(0.0, 1.0), (0.7, 1.0), (1.7, 0.0)]);
            let half = (width * 0.19).min(130.0);
            let rect = Rect::from_min_max(
                pos2(screen.center().x - half, screen.top()),
                pos2(screen.center().x + half, screen.top() + height * 0.55),
            );
            let drawn = ((time - 0.04) / 0.35).clamp(0.0, 1.0);
            bolt(
                painter,
                rect,
                drawn,
                hex(0xf4f8ff).gamma_multiply(fade),
                hex(0x6f8cff).gamma_multiply(fade),
            );
        }
        Effect::Breakthrough => {
            let grow = (time / 2.4).min(1.0);
            let alpha = keys(grow, &[(0.0, 0.0), (0.25, 0.5), (1.0, 0.0)]);
            let radius = Vec2::splat(height * 0.5 * (0.4 + 1.2 * grow));
            glow(
                painter,
                at(0.5, 0.55),
                radius,
                hex(0xffd666).gamma_multiply(alpha),
            );
            let ring = (time / 1.8).min(1.0);
            let ring = 1.0 - (1.0 - ring) * (1.0 - ring);
            let stroke = Stroke::new(
                3.0 + 6.0 * ring,
                hex(0xffdc78).gamma_multiply(0.9 * (1.0 - ring)),
            );
            painter.circle_stroke(at(0.5, 0.55), 20.0 + 340.0 * ring, stroke);
            motes(hex(0xffd66b));
        }
        Effect::Sword => {
            for i in 0..3 {
                let slash = ((time - 0.05 - i as f32 * 0.2) / 0.7).clamp(0.0, 1.0);
                if slash > 0.0 && slash < 1.0 {
                    let eased = 1.0 - (1.0 - slash).powi(3);
                    let along = spin(vec2(width * 1.4, 0.0), -0.314);
                    let center = at(0.5, 0.3 + i as f32 * 0.18) + along * (eased * 2.0 - 1.0) * 0.8;
                    let color = hex(0x2882d2);
                    for (size, alpha) in [(16.0, 0.3), (5.0, 0.95)] {
                        let color = color.gamma_multiply(alpha);
                        streak(
                            painter,
                            center - along / 2.0,
                            center + along / 2.0,
                            size,
                            color,
                        );
                    }
                    streak(
                        painter,
                        center - along / 8.0,
                        center + along / 8.0,
                        2.5,
                        Color32::WHITE,
                    );
                }
            }
        }
        Effect::Flame => {
            let flicker = keys(
                time / 2.4,
                &[
                    (0.0, 0.0),
                    (0.15, 1.0),
                    (0.3, 0.6),
                    (0.45, 1.0),
                    (0.6, 0.7),
                    (1.0, 0.0),
                ],
            );
            vignette(
                painter,
                screen,
                150.0,
                hex(0xff6e28).gamma_multiply(0.5 * flicker),
            );
            motes(hex(0xff8a3d));
        }
        Effect::Blood => {
            let beat = keys(
                time / 2.4,
                &[
                    (0.0, 0.0),
                    (0.12, 1.0),
                    (0.22, 0.4),
                    (0.32, 0.9),
                    (1.0, 0.0),
                ],
            );
            vignette(
                painter,
                screen,
                180.0,
                hex(0xaa0a28).gamma_multiply(0.55 * beat),
            );
        }
        Effect::Rain => {
            let shade = Color32::from_rgb(40, 70, 110);
            gradient(
                painter,
                screen,
                shade.gamma_multiply(0.22 * life),
                shade.gamma_multiply(0.04 * life),
            );
            for p in scatter(44, 0.9) {
                let fall = p.at(time);
                let head = at(p.x + 0.12 - 0.12 * fall, -0.08 + 1.12 * fall);
                let color = hex(0x82afeb).gamma_multiply(0.9 * life);
                streak(painter, head, head + vec2(-5.0, 24.0), 1.8, color);
            }
        }
        Effect::Snow => {
            let shade = Color32::from_rgb(190, 215, 240).gamma_multiply(0.25 * life);
            gradient(painter, screen, shade, Color32::TRANSPARENT);
            for p in scatter(30, 3.2) {
                let fall = p.at(time);
                let x = keys(fall, &[(0.0, 0.0), (0.5, p.drift), (1.0, p.drift * -0.5)]);
                let center = at(p.x, -0.03 + 1.08 * fall) + vec2(x, 0.0);
                glow(
                    painter,
                    center,
                    Vec2::splat(p.size * 8.0),
                    hex(0x78aae6).gamma_multiply(0.7 * life),
                );
                painter.circle_filled(center, p.size * 3.0, Color32::WHITE.gamma_multiply(life));
            }
        }
        Effect::Wind => {
            for p in scatter(7, 1.1) {
                gust(painter, screen, 0.1 + p.y, p.at(time), 0.9 * life);
            }
            for p in scatter(8, 2.0) {
                let fly = p.at(time);
                let y = keys(fly, &[(0.0, 0.0), (0.5, -0.06), (1.0, 0.08)]);
                let center = at(-0.04 + 1.12 * fly * fly.sqrt(), p.y + y);
                let color = colors().leaf.gamma_multiply(0.8 * life);
                leaf(
                    painter,
                    center,
                    vec2(p.size * 11.0, p.size * 20.0),
                    fly * 9.8,
                    color,
                );
            }
        }
        Effect::Fog => {
            for (i, p) in scatter(3, 4.0).enumerate() {
                let x = -0.15 + 1.5 * ((time + p.delay) / (p.seconds + 1.0)).fract();
                let color = Color32::from_rgb(190, 198, 208).gamma_multiply(0.75 * life);
                glow(
                    painter,
                    at(x, 0.23 + i as f32 * 0.28),
                    vec2(width * 0.34, height * 0.18),
                    color,
                );
            }
        }
        Effect::Sun => {
            let center = at(0.85, 0.08);
            let radius = Vec2::splat(width.max(height) * 0.55);
            glow(
                painter,
                center,
                radius,
                hex(0xffd66e).gamma_multiply(0.55 * life),
            );
            let color = hex(0xffd778).gamma_multiply(0.4 * life);
            rays(
                painter,
                center,
                width.min(height) * 0.6,
                22,
                time / 12.0 * TAU,
                color,
            );
        }
    }
}

/// Paints a cover or thumbnail inside `rect` without distorting it.
pub fn contain(painter: &Painter, texture: &TextureHandle, rect: Rect) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let target = Rect::from_center_size(rect.center(), size * scale);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(texture.id(), target, uv, Color32::WHITE);
    let line = Stroke::new(1.0_f32, colors().line);
    painter.rect_stroke(target, CornerRadius::same(2), line, StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs;
    use eframe::egui::RawInput;

    #[test]
    fn every_scene_landscape_and_effect_draws() {
        let ctx = Context::default();
        crate::theme::setup(&ctx);
        let mut atmosphere = Atmosphere::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        for time in [0.0, 1.3, 7.7, 40.0] {
            let input = RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let painter = ctx.layer_painter(LayerId::background());
                for (scene, _) in &prefs::SCENES[1..] {
                    let preferences = Preferences {
                        scene: (*scene).into(),
                        ..Default::default()
                    };
                    atmosphere.scene(ctx, &painter, screen, &preferences, time as f32);
                }
                for (theme, _) in PHOTOS {
                    assert!(atmosphere.thumbnail(ctx, theme).is_some());
                    landscape_light(&painter, screen, screen, theme, time as f32);
                }
                for effect in [
                    Effect::Thunder,
                    Effect::Breakthrough,
                    Effect::Sword,
                    Effect::Flame,
                    Effect::Blood,
                    Effect::Snow,
                    Effect::Rain,
                    Effect::Wind,
                    Effect::Fog,
                    Effect::Sun,
                ] {
                    draw_effect(&painter, screen, effect, 0.5, time as f32);
                }
            });
        }
        assert_eq!(
            atmosphere
                .textures
                .keys()
                .filter(|name| name.starts_with("beast"))
                .count(),
            8
        );
    }

    #[test]
    fn untrusted_covers_do_not_panic() {
        assert!(decode(b"<svg/>", 100).is_none());
        let small = decode(PHOTOS[0].1, 100).unwrap();
        assert_eq!(small.size, [100, 56]);
    }
}
