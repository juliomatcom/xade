//! The mouse pointer and its click ring, painted onto a video frame (the app renders neither).

use egui::{pos2, vec2, Pos2, Vec2};

/// An arrow in points, its tip at the origin.
const ARROW: [Vec2; 7] = [
    vec2(0.0, 0.0),
    vec2(0.0, 17.0),
    vec2(4.0, 13.2),
    vec2(6.8, 19.4),
    vec2(9.8, 18.1),
    vec2(7.1, 12.1),
    vec2(12.3, 12.1),
];
const OUTLINE: f32 = 1.2;
const RING: [f32; 3] = [52.0, 211.0, 153.0];
/// Samples per pixel along each axis.
const SAMPLES: usize = 4;

fn inside(p: Pos2) -> bool {
    let mut inside = false;
    for (i, a) in ARROW.iter().enumerate() {
        let b = ARROW[(i + 1) % ARROW.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

fn edge_distance(p: Pos2) -> f32 {
    let p = p.to_vec2();
    (0..ARROW.len())
        .map(|i| {
            let (a, b) = (ARROW[i], ARROW[(i + 1) % ARROW.len()]);
            let t = ((p - a).dot(b - a) / (b - a).length_sq()).clamp(0.0, 1.0);
            (p - a - (b - a) * t).length()
        })
        .fold(f32::MAX, f32::min)
}

fn blend(frame: &mut [u8], width: usize, x: usize, y: usize, color: [f32; 3], alpha: f32) {
    let at = (y * width + x) * 4;
    for (c, value) in color.iter().enumerate() {
        let old = f32::from(frame[at + c]);
        frame[at + c] = (old + (value - old) * alpha).round() as u8;
    }
}

/// The pixels of an RGBA frame within `reach` of `at`.
fn around(
    frame: &[u8],
    width: usize,
    at: Pos2,
    reach: f32,
) -> impl Iterator<Item = (usize, usize)> {
    let height = frame.len() / (width * 4);
    let span = move |center: f32, limit: usize| {
        let from = (center - reach).floor().max(0.0) as usize;
        let to = ((center + reach).ceil().max(0.0) as usize).min(limit);
        from..to
    };
    let columns = span(at.x, width);
    span(at.y, height).flat_map(move |y| columns.clone().map(move |x| (x, y)))
}

/// A ring spreading from a click at `at` (pixels); `age` runs from 0 to 1.
pub fn ring(frame: &mut [u8], width: usize, at: Pos2, scale: f32, age: f32) {
    let radius = (6.0 + 16.0 * age) * scale;
    let half = 1.5 * scale;
    for (x, y) in around(frame, width, at, radius + half + 1.0) {
        let distance = (pos2(x as f32 + 0.5, y as f32 + 0.5) - at).length();
        let cover = (half + 0.5 - (distance - radius).abs()).clamp(0.0, 1.0);
        if cover > 0.0 {
            blend(frame, width, x, y, RING, cover * (1.0 - age));
        }
    }
}

/// The arrow with its tip at `at` (pixels), `scale` pixels to the point.
pub fn arrow(frame: &mut [u8], width: usize, at: Pos2, scale: f32) {
    for (x, y) in around(frame, width, at, 21.0 * scale) {
        let (mut fill, mut edge) = (0, 0);
        for sy in 0..SAMPLES {
            for sx in 0..SAMPLES {
                let step = |n: usize| (n as f32 + 0.5) / SAMPLES as f32;
                let sample = pos2(x as f32 + step(sx), y as f32 + step(sy));
                let p = ((sample - at) / scale).to_pos2();
                if inside(p) {
                    if edge_distance(p) < OUTLINE {
                        edge += 1;
                    } else {
                        fill += 1;
                    }
                }
            }
        }
        if fill + edge > 0 {
            let shade = 255.0 * edge as f32 / (fill + edge) as f32;
            let alpha = (fill + edge) as f32 / (SAMPLES * SAMPLES) as f32;
            blend(frame, width, x, y, [shade; 3], alpha);
        }
    }
}
