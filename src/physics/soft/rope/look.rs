//! What a rope looks like: a tube along its points, smoothed between them; or, for a chain, links
//! along the same line, each through the next and turned a quarter round from it.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};

use super::RopeLook;
use crate::render::{Color, Mesh, Vertex};

/// How a rope is to be drawn this frame, in its entity's own space.
pub(super) struct Drawing {
    pub look: RopeLook,
    pub radius: f32,
    /// Kilograms on its end, drawn as an iron ball.
    pub weight: f32,
    pub color: Color,
    /// How much bigger its entity's space is than the world's.
    pub scale: f32,
}

/// How many pieces each link is cut into, to smooth the line.
const PIECES: usize = 3;
/// Iron, kilograms a cubic metre.
const IRON: f32 = 7_800.0;

pub(super) fn draw(mesh: &mut Mesh, points: &[Vec3], drawing: &Drawing) {
    mesh.vertices.clear();
    mesh.indices.clear();
    if points.len() < 2 || !points.iter().all(|p| p.is_finite()) {
        return;
    }
    let line = smooth(points);
    let frames = frames(&line);
    let color = [drawing.color.r, drawing.color.g, drawing.color.b];
    match drawing.look {
        RopeLook::Rope => tube(mesh, &line, &frames, drawing.radius, 7, color),
        RopeLook::Cable => tube(mesh, &line, &frames, drawing.radius, 9, color),
        RopeLook::Chain => links(mesh, &line, &frames, drawing.radius * 2.0, color),
    }
    if drawing.weight > 0.0 {
        let radius = (3.0 * drawing.weight / (4.0 * PI * IRON)).cbrt() / drawing.scale;
        let end = line[line.len() - 1];
        let down = frames[frames.len() - 1].0;
        ball(mesh, end + down * radius * 0.9, radius, [0.06, 0.06, 0.065]);
    }
}

/// The points with more between each two, on a curve through all of them (Catmull-Rom).
fn smooth(points: &[Vec3]) -> Vec<Vec3> {
    let n = points.len();
    let at = |i: isize| points[i.clamp(0, n as isize - 1) as usize];
    let mut line = Vec::with_capacity((n - 1) * PIECES + 1);
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for k in 0..PIECES {
            let t = k as f32 / PIECES as f32;
            let (t2, t3) = (t * t, t * t * t);
            line.push(0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3));
        }
    }
    line.push(points[n - 1]);
    line
}

/// Which way the line goes at each of its points, and a side that turns along with it as little
/// as it can (carried along, not worked out afresh, so the rope doesn't seem to twist).
fn frames(line: &[Vec3]) -> Vec<(Vec3, Vec3)> {
    let n = line.len();
    let along = |i: usize| {
        let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)]);
        (b - a).normalize_or(Vec3::NEG_Y)
    };
    let first = along(0);
    let mut side = first.any_orthonormal_vector();
    let mut frames = Vec::with_capacity(n);
    let mut was = first;
    for i in 0..n {
        let now = along(i);
        side = (Quat::from_rotation_arc(was, now) * side).normalize_or(now.any_orthonormal_vector());
        // Kept square to the line, whatever rounding did.
        side = (side - now * side.dot(now)).normalize_or(now.any_orthonormal_vector());
        frames.push((now, side));
        was = now;
    }
    frames
}

fn tube(mesh: &mut Mesh, line: &[Vec3], frames: &[(Vec3, Vec3)], radius: f32, sides: u32, color: [f32; 3]) {
    let round = TAU * radius.max(1e-4);
    let mut length = 0.0;
    for (i, (&at, &(along, side))) in line.iter().zip(frames).enumerate() {
        if i > 0 {
            length += at.distance(line[i - 1]);
        }
        let other = along.cross(side);
        for k in 0..=sides {
            let angle = TAU * k as f32 / sides as f32;
            let out = side * angle.cos() + other * angle.sin();
            mesh.vertices.push(Vertex { position: (at + out * radius).into(), normal: out.into(), uv: [k as f32 / sides as f32, length / round], color });
        }
    }
    let ring = sides + 1;
    for i in 0..line.len() as u32 - 1 {
        for k in 0..sides {
            let (a, b, c, d) = (i * ring + k, i * ring + k + 1, (i + 1) * ring + k, (i + 1) * ring + k + 1);
            mesh.indices.extend([a, b, c, b, d, c]);
        }
    }
    // Its two ends closed.
    for (end, facing) in [(0, -frames[0].0), (line.len() - 1, frames[frames.len() - 1].0)] {
        let middle = mesh.vertices.len() as u32;
        mesh.vertices.push(Vertex { position: line[end].into(), normal: facing.into(), uv: [0.5, 0.5], color });
        let first = end as u32 * ring;
        for k in 0..sides {
            let (a, b) = (first + k, first + k + 1);
            match end {
                0 => mesh.indices.extend([middle, b, a]),
                _ => mesh.indices.extend([middle, a, b]),
            }
        }
    }
}

/// Links along the line, `width` across each, every other one turned a quarter round.
fn links(mesh: &mut Mesh, line: &[Vec3], frames: &[(Vec3, Vec3)], width: f32, color: [f32; 3]) {
    // A link of wire 0.3 of its width thick, half as long again as it is wide: each sits in the
    // ends of the next.
    let wire = width * 0.15;
    let (half_wide, half_long) = (width * 0.5 - wire, width * 0.75 - wire);
    let pitch = (2.0 * half_long - 2.0 * wire).max(1e-3);
    const ROUND: usize = 10;
    const SIDES: usize = 5;
    // One link, along +Y, lying in the plane of X and Y.
    let mut shape: Vec<(Vec3, Vec3)> = Vec::with_capacity(ROUND * SIDES);
    for r in 0..ROUND {
        let angle = TAU * r as f32 / ROUND as f32;
        let centre = Vec3::new(half_wide * angle.cos(), half_long * angle.sin(), 0.0);
        // Out from the ellipse, in its plane.
        let out = Vec3::new(angle.cos() / half_wide, angle.sin() / half_long, 0.0).normalize();
        for s in 0..SIDES {
            let turn = TAU * s as f32 / SIDES as f32;
            let normal = out * turn.cos() + Vec3::Z * turn.sin();
            shape.push((centre + normal * wire, normal));
        }
    }
    // Lengths along the line, to put links at steps of the pitch.
    let mut lengths = Vec::with_capacity(line.len());
    let mut total = 0.0;
    for (i, at) in line.iter().enumerate() {
        if i > 0 {
            total += at.distance(line[i - 1]);
        }
        lengths.push(total);
    }
    let count = ((total / pitch).floor() as usize).max(1);
    let mut segment = 0;
    for k in 0..count {
        let s = (k as f32 + 0.5) * total / count as f32;
        while segment + 2 < line.len() && lengths[segment + 1] < s {
            segment += 1;
        }
        let (a, b) = (lengths[segment], lengths[segment + 1]);
        let t = if b > a { ((s - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
        let at = line[segment].lerp(line[segment + 1], t);
        let along = (line[segment + 1] - line[segment]).normalize_or(frames[segment].0);
        let side = frames[segment].1;
        let side = (side - along * side.dot(along)).normalize_or(along.any_orthonormal_vector());
        let side = if k % 2 == 0 { side } else { along.cross(side) };
        let other = side.cross(along);
        let base = mesh.vertices.len() as u32;
        for &(p, n) in &shape {
            let position = at + side * p.x + along * p.y + other * p.z;
            let normal = side * n.x + along * n.y + other * n.z;
            mesh.vertices.push(Vertex { position: position.into(), normal: normal.into(), uv: [0.0, 0.0], color });
        }
        for r in 0..ROUND {
            for s in 0..SIDES {
                let at = |r: usize, s: usize| base + ((r % ROUND) * SIDES + s % SIDES) as u32;
                let (a, b, c, d) = (at(r, s), at(r, s + 1), at(r + 1, s), at(r + 1, s + 1));
                mesh.indices.extend([a, c, b, b, c, d]);
            }
        }
    }
}

fn ball(mesh: &mut Mesh, at: Vec3, radius: f32, color: [f32; 3]) {
    let sphere = Mesh::uv_sphere(radius, 12, 8);
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend(sphere.vertices.iter().map(|v| Vertex { position: (Vec3::from(v.position) + at).into(), color, ..*v }));
    mesh.indices.extend(sphere.indices.iter().map(|i| i + base));
}
