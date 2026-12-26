//! Block capitals and figures as flat strokes, for what is painted on things.

use mira::prelude::*;

use super::shape::{Shape, Skin};

/// A letter's strokes on a grid 4 across and 6 up, corners cut as sign painters' block letters
/// are. Each stroke is a run of points.
fn strokes(letter: char) -> &'static [&'static [(f32, f32)]] {
    const O: &[(f32, f32)] = &[(2.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.0, 5.0), (1.0, 6.0), (3.0, 6.0), (4.0, 5.0), (4.0, 1.0), (3.0, 0.0), (2.0, 0.0)];
    const S: &[(f32, f32)] = &[(0.0, 1.0), (1.0, 0.0), (3.0, 0.0), (4.0, 1.0), (4.0, 2.2), (3.2, 3.0), (0.8, 3.0), (0.0, 3.8), (0.0, 5.0), (1.0, 6.0), (3.0, 6.0), (4.0, 5.0)];
    const BOWL: &[(f32, f32)] = &[(0.0, 6.0), (3.0, 6.0), (4.0, 5.2), (4.0, 3.6), (3.2, 2.8), (0.0, 2.8)];
    const POST: &[(f32, f32)] = &[(0.0, 0.0), (0.0, 6.0)];
    match letter {
        'A' => &[&[(0.0, 0.0), (0.0, 4.6), (1.2, 6.0), (2.8, 6.0), (4.0, 4.6), (4.0, 0.0)], &[(0.0, 2.6), (4.0, 2.6)]],
        'B' => &[&[(0.0, 0.0), (3.2, 0.0), (4.0, 0.8), (4.0, 2.4), (3.3, 3.1), (0.0, 3.1)], &[(3.3, 3.1), (4.0, 3.9), (4.0, 5.2), (3.2, 6.0), (0.0, 6.0), (0.0, 0.0)]],
        'C' => &[&[(4.0, 1.2), (4.0, 1.0), (3.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.0, 5.0), (1.0, 6.0), (3.0, 6.0), (4.0, 5.0), (4.0, 4.8)]],
        'D' => &[&[(0.0, 0.0), (0.0, 6.0), (3.0, 6.0), (4.0, 5.0), (4.0, 1.0), (3.0, 0.0), (0.0, 0.0)]],
        'E' => &[&[(4.0, 0.0), (0.0, 0.0), (0.0, 6.0), (4.0, 6.0)], &[(0.0, 3.0), (3.2, 3.0)]],
        'F' => &[&[(0.0, 0.0), (0.0, 6.0), (4.0, 6.0)], &[(0.0, 3.0), (3.2, 3.0)]],
        'G' => &[&[(2.4, 2.8), (4.0, 2.8), (4.0, 1.0), (3.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.0, 5.0), (1.0, 6.0), (3.0, 6.0), (4.0, 5.0)]],
        'H' => &[POST, &[(4.0, 0.0), (4.0, 6.0)], &[(0.0, 3.0), (4.0, 3.0)]],
        'I' => &[&[(2.0, 0.0), (2.0, 6.0)]],
        'L' => &[&[(0.0, 6.0), (0.0, 0.0), (4.0, 0.0)]],
        'N' => &[&[(0.0, 0.0), (0.0, 6.0), (4.0, 0.0), (4.0, 6.0)]],
        'O' | '0' => &[O],
        'P' => &[POST, BOWL],
        'R' => &[POST, BOWL, &[(2.2, 2.8), (4.0, 0.0)]],
        'S' | '5' => &[S],
        'T' => &[&[(0.0, 6.0), (4.0, 6.0)], &[(2.0, 6.0), (2.0, 0.0)]],
        'U' => &[&[(0.0, 6.0), (0.0, 1.0), (1.0, 0.0), (3.0, 0.0), (4.0, 1.0), (4.0, 6.0)]],
        'W' => &[&[(-0.3, 6.0), (0.8, 0.0), (2.0, 4.4), (3.2, 0.0), (4.3, 6.0)]],
        'Y' => &[&[(0.0, 6.0), (2.0, 3.0), (4.0, 6.0)], &[(2.0, 3.0), (2.0, 0.0)]],
        '1' => &[&[(0.8, 4.8), (2.0, 6.0), (2.0, 0.0)]],
        '2' => &[&[(0.0, 5.0), (1.0, 6.0), (3.0, 6.0), (4.0, 5.0), (4.0, 3.8), (0.0, 0.0), (4.0, 0.0)]],
        '3' => &[&[(0.0, 5.0), (1.0, 6.0), (3.0, 6.0), (4.0, 5.0), (4.0, 3.9), (3.0, 3.1), (1.5, 3.1)], &[(3.0, 3.1), (4.0, 2.3), (4.0, 1.0), (3.0, 0.0), (1.0, 0.0), (0.0, 1.0)]],
        '4' => &[&[(3.0, 0.0), (3.0, 6.0), (0.0, 2.0), (4.2, 2.0)]],
        '7' => &[&[(0.0, 6.0), (4.0, 6.0), (1.6, 0.0)]],
        _ => &[],
    }
}

/// How wide `text` is for each metre of its height, weight and all.
pub fn width(text: &str) -> f32 {
    (text.chars().count() as f32 * STEP - (STEP - 4.0)) / 6.0
}

const STEP: f32 = 5.9;
/// The most of a stroke that is painted flat, in metres.
const LENGTH: f32 = 0.16;

/// Paints `text`, its capitals `height` tall, about the middle of `at`: which is told how far
/// right and how far up, seen from the front, and gives the place. `weight` is a stroke's
/// thickness as a part of the height.
pub fn paint(shape: &mut Shape, skin: Skin, text: &str, height: f32, weight: f32, at: impl Fn(Vec2) -> Vec3) {
    // The strokes' middles are set in by half their thickness, so the letters are as tall as
    // they are said to be.
    let half = weight * height * 0.5;
    let unit = Vec2::new(height, height - 2.0 * half) / 6.0;
    let left = -width(text) * height * 0.5;
    for (i, letter) in text.chars().enumerate() {
        for run in strokes(letter) {
            let place = |&(x, y): &(f32, f32)| Vec2::new(left + (i as f32 * STEP + x) * unit.x, y * unit.y + half - height * 0.5);
            let points: Vec<Vec2> = run.iter().map(place).collect();
            let last = points.len() - 1;
            // Each point's two edges, set across the bend there so that strokes join square.
            let edges: Vec<(Vec2, Vec2)> = (0..=last)
                .map(|k| {
                    let before = (points[k] - points[k.saturating_sub(1)]).normalize_or_zero();
                    let after = (points[(k + 1).min(last)] - points[k]).normalize_or_zero();
                    let (before, after) = (if k == 0 { after } else { before }, if k == last { before } else { after });
                    let across = (before + after).normalize_or(after).perp();
                    let out = across * half / across.dot(after.perp()).max(0.45);
                    let end = if k == 0 { -after * half } else if k == last { before * half } else { Vec2::ZERO };
                    let closed = points[0] == points[last];
                    let end = if closed { Vec2::ZERO } else { end };
                    (points[k] + out + end, points[k] - out + end)
                })
                .collect();
            for pair in edges.windows(2) {
                let ((a, b), (d, c)) = (pair[0], pair[1]);
                // Cut into short lengths, to lie on what is curved.
                let parts = ((d - a).length() / LENGTH).ceil().max(1.0) as usize;
                for k in 0..parts {
                    let t = |k: usize| k as f32 / parts as f32;
                    let on = |from: Vec2, to: Vec2, k: usize| {
                        // Where strokes meet at a point the corner would run on past the
                        // letter; it is cut off level, as it would be by a mask.
                        let p = from.lerp(to, t(k));
                        at(Vec2::new(p.x, p.y.clamp(-height * 0.5, height * 0.5)))
                    };
                    shape.quad(skin, [on(b, c, k), on(b, c, k + 1), on(a, d, k + 1), on(a, d, k)]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_used_has_a_shape() {
        for letter in "HARROWCOUNTYSCHOOLSBUSPOLICESTOP0123457".chars() {
            assert!(!strokes(letter).is_empty(), "{letter}");
        }
    }

    #[test]
    fn letters_are_as_tall_as_said_in_the_middle_and_face_the_reader() {
        let mut s = Shape::default();
        paint(&mut s, Skin(0, Vec3::ONE), "HARROW 42", 0.3, 0.16, |p| p.extend(0.0));
        let mesh = s.meshes(1, 30.0, |_, _, s| s.1).remove(0);
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for v in &mesh.vertices {
            assert!(v.normal[2] > 0.99);
            lo = lo.min(v.position.into());
            hi = hi.max(v.position.into());
        }
        assert!((hi.y - 0.15).abs() < 0.01 && (lo.y + 0.15).abs() < 0.01, "{lo} {hi}");
        assert!((hi.x + lo.x).abs() < 0.06);
        assert!((hi.x - lo.x - width("HARROW 42") * 0.3).abs() < 0.08);
    }
}
