//! The ship as those aboard know it: an egg-shaped hull thirty-four metres across, ribbed in
//! bronze, with a ring of deck round a pool of black water and the orrery hanging over it.
//! A causeway runs out from the door to the chart desk, where a place and a time are chosen.
//!
//! All of it lies behind the case's glass door and shares its floor, so one walks in off the
//! grass. See `docs/PARALLAX.md`.

use mira::{
    glam::{Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{BakeLamp, Glass, Mesh, ProbeGrid, RoomBake, RoomLight, Surface, Porthole, Within},
};

use crate::{
    case::{self, SILL},
    noise::Dice,
    shapes::{ball, bar, boxed, floored, grained, hoop, inside_out, moved, sheet, slab, smooth, stone, swept, tapered, tube, turned, vertex, PI, TAU},
    stuff::{Stuff, Stuffs},
};

/// Under the crown, at the height of the deck.
pub const MIDDLE: Vec3 = Vec3::new(0.0, 0.0, -19.5);
/// Where the orrery's lamp hangs.
pub const LAMP: Vec3 = Vec3::new(0.0, 4.4, -19.5);
/// The middle of the platform the chart desk stands round, on the floor.
pub const PLATFORM: Vec3 = Vec3::new(0.0, SILL, -12.7);
/// The monitor the ship is flown by, on the right of the platform as one faces the desk: the middle
/// of its glass, how far round that is, and how far it leans back.
const HELM: f32 = 1.6;
pub fn monitor() -> Vec3 {
    PLATFORM + out(HELM) * 1.78 + Vec3::Y * 1.36
}
const LEANS: f32 = 0.2;
/// Its glass, wide and high.
pub const SCREEN: Vec2 = Vec2::new(0.88, 0.55);

/// What the picture on it is drawn on, and the lamp that is its light in the hall.
pub struct Screen;
impl Component for Screen {}

/// Where the glass is, facing the platform's middle.
pub fn screen() -> Transform {
    let back = Quat::from_axis_angle(Vec3::Y, HELM + PI) * Quat::from_rotation_x(-LEANS);
    Transform::from_translation(monitor()).with_rotation(back)
}

/// Where the world chosen is shown, over the desk.
pub const GLOBE: Vec3 = Vec3::new(0.0, 1.88, -14.95);

const RADIUS: f32 = 17.0;
/// The deck's inner edge, where the steps go down.
const EDGE: f32 = 11.5;
const WATER: f32 = -1.86;
const RIBS: usize = 16;
/// The balcony's floor, and how far in it comes.
const GALLERY: f32 = 4.75;
const BRINK: f32 = 13.25;
/// The stair up to it, along the inside of the deck: how near the middle it comes and how far
/// out, where round the hall it begins and ends, and how many treads it has.
const STAIR: (f32, f32) = (12.15, BRINK);
const FOOT: f32 = 0.98;
const TREADS: usize = 23;
const TURN: f32 = 0.0232;
const TOP: f32 = FOOT + TREADS as f32 * TURN;
const LANDING: f32 = TOP + 0.12;
const RISER: f32 = (GALLERY - SILL) / (TREADS + 1) as f32;
/// The lookout: a round of glass let into the hull at the balcony's height, which bay it is in,
/// how far from the middle its own middle is and how high, and how wide it is.
const LOOKOUT: usize = 6;
const AWAY: f32 = 15.2;
const EYE: f32 = 6.2;
const BUBBLE: f32 = 2.5;
const LENS: f32 = 2.6;

/// How far out the hull is, and how high, a part of the way from its foot to its crown.
fn hull(t: f32) -> Vec2 {
    let (low, high) = (0.09, 1.4465);
    let (sin, cos) = (low + (high - low) * t).sin_cos();
    Vec2::new(RADIUS * cos.powf(0.9), -1.5 + 16.0 * sin)
}

fn out(angle: f32) -> Vec3 {
    Vec3::new(angle.sin(), 0.0, angle.cos())
}

/// A place in the hall by its angle from the door, its distance from the middle and its height.
fn at(angle: f32, away: f32, up: f32) -> Vec3 {
    MIDDLE + out(angle) * away + Vec3::Y * up
}

/// The angle of a bay between two ribs: nought is the door's.
fn bay(i: usize) -> f32 {
    TAU * i as f32 / RIBS as f32
}

/// Stands a thing made facing +z on the deck, facing the middle.
fn facing_in(angle: f32, away: f32, up: f32) -> Mat4 {
    Mat4::from_rotation_translation(Quat::from_rotation_y(angle + PI), at(angle, away, up))
}

/// A frame for something carried along the hull: out to a side, and inward from the wall.
fn along_hull(angle: f32, t: f32, inward: f32) -> (Vec3, Vec3, Vec3) {
    let (p, q) = (hull(t - 0.004), hull(t + 0.004));
    let way = (q - p).normalize();
    let up = out(angle) * way.x + Vec3::Y * way.y;
    let side = Vec3::Y.cross(out(angle));
    let inwards = up.cross(side);
    let inwards = if inwards.dot(out(angle)) > 0.0 { -inwards } else { inwards };
    let h = hull(t);
    (at(angle, h.x, h.y) + inwards * inward, inwards.cross(up), inwards)
}

/// Moves something round the orrery: about its own axis, so far in a second when the ship is
/// at rest.
pub struct Turning {
    pub axis: Vec3,
    pub rate: f32,
    pub start: Quat,
}
impl Component for Turning {}

/// The globe over the desk.
pub struct Globe;
impl Component for Globe {}

/// What there is to see from the lookout.
pub struct Yonder;
impl Component for Yonder {}

/// The orrery's lamp.
pub struct Heart;
impl Component for Heart {}

/// A lamp of the hall and how bright it is when it is up.
pub struct Lit(pub f32);
impl Component for Lit {}

/// One material's share of the hall.
struct Part {
    stuff: Stuff,
    mesh: Mesh,
    /// The name of the shader that draws it, where it has one of its own.
    surface: Option<&'static str>,
    /// Many small things, whose shadows nobody would miss: see `Hall::small`.
    small: bool,
}

/// The hall as it is made, before it is on the card: safe to make on another thread.
pub struct Hall {
    parts: Vec<Part>,
    lamps: Vec<(Vec3, PointLight)>,
    glass: Vec<(Mat4, Mesh)>,
    /// What is added now is small and casts no shadow: the lamp's are drawn six ways, every
    /// frame, so what goes into them is dear.
    small: bool,
}

impl Hall {
    fn add(&mut self, stuff: &Stuff, mesh: &Mesh, at: Mat4) {
        self.drawn(stuff, None, mesh, at);
    }

    fn drawn(&mut self, stuff: &Stuff, surface: Option<&'static str>, mesh: &Mesh, at: Mat4) {
        let small = self.small;
        let same = |p: &Part| p.small == small && p.surface == surface && p.stuff.color == stuff.color && p.stuff.across == stuff.across && p.stuff.material.emissive == stuff.material.emissive && p.stuff.material.base_color_texture.map(|h| h.id()) == stuff.material.base_color_texture.map(|h| h.id());
        let index = match self.parts.iter().position(same) {
            Some(i) => i,
            None => {
                self.parts.push(Part { stuff: *stuff, mesh: Mesh::default(), surface, small });
                self.parts.len() - 1
            }
        };
        self.parts[index].mesh.append(mesh, at);
    }

    pub fn make(stuffs: &Stuffs) -> Self {
        let mut hall = Self { parts: vec![], lamps: vec![], glass: vec![], small: false };
        hall.shell(stuffs);
        hall.decks(stuffs);
        hall.vestibule(stuffs);
        hall.causeway(stuffs);
        hall.desk(stuffs);
        hall.gallery(stuffs);
        hall.stair(stuffs);
        hall.lookout(stuffs);
        hall.bays(stuffs);
        hall.lanterns(stuffs);
        hall
    }

    /// The hull, its ribs and stringers, and the lens in its crown.
    fn shell(&mut self, s: &Stuffs) {
        let (around, up) = (320u32, 120u32);
        let mut skin = Mesh::default();
        let mut gone = 0.0;
        for j in 0..=up {
            let t = j as f32 / up as f32;
            let h = hull(t);
            if j > 0 {
                gone += h.distance(hull((j - 1) as f32 / up as f32));
            }
            for i in 0..=around {
                let a = TAU * i as f32 / around as f32;
                vertex(&mut skin, at(a, h.x, h.y), Vec3::Y, Vec2::new(a * 2.4 * 40.0 / TAU, gone));
            }
        }
        let row = around + 1;
        for j in 0..up {
            for i in 0..around {
                let v = j * row + i;
                // The way in.
                let middle = (0..4).map(|k| Vec3::from(skin.vertices[(v + [0, 1, row, row + 1][k]) as usize].position)).sum::<Vec3>() / 4.0;
                if middle.z > MIDDLE.z && middle.x.abs() < 1.15 && middle.y < SILL + 2.85 {
                    continue;
                }
                // And the way out to the lookout: what its frame does not hide.
                if middle.distance(lookout()) < BUBBLE + 0.1 {
                    continue;
                }
                skin.indices.extend([v, v + 1, v + row + 1, v, v + row + 1, v + row]);
            }
        }
        smooth(&mut skin);
        // The seam's two edges are one place.
        for j in 0..=up {
            let (a, b) = ((j * row) as usize, (j * row + around) as usize);
            let n = (Vec3::from(skin.vertices[a].normal) + Vec3::from(skin.vertices[b].normal)).normalize();
            (skin.vertices[a].normal, skin.vertices[b].normal) = (n.into(), n.into());
        }
        inside_out(&mut skin);
        self.add(&s.plating, &skin, Mat4::IDENTITY);

        let (mut ribs, mut strips, mut rivets) = (Mesh::default(), Mesh::default(), Mesh::default());
        for i in 0..RIBS {
            let a = bay(i) + PI / RIBS as f32;
            let line = |inward: f32| (0..=72).map(|k| along_hull(a, 0.002 + 0.985 * k as f32 / 72.0, inward)).collect::<Vec<_>>();
            // A girder: a web with a flange each side of it.
            ribs.append(&swept(&line(0.05), &bar(0.52, 0.09, 0.012)), Mat4::IDENTITY);
            ribs.append(&swept(&line(0.26), &bar(0.14, 0.4, 0.012)), Mat4::IDENTITY);
            ribs.append(&swept(&line(0.47), &bar(0.38, 0.07, 0.014)), Mat4::IDENTITY);
            strips.append(&swept(&line(0.515), &bar(0.1, 0.025, 0.006)), Mat4::IDENTITY);
            // Rivets down both flanges.
            let rivet = Mesh::uv_sphere(0.02, 7, 4);
            for k in 0..70 {
                let (p, x, y) = along_hull(a, 0.01 + 0.96 * k as f32 / 70.0, 0.5);
                for side in [-0.135, 0.135] {
                    rivets.append(&rivet, Mat4::from_translation(p + x * side + y * 0.004));
                }
            }
        }
        // Stringers from rib to rib.
        for (t, deep) in [(0.24, 0.2), (0.44, 0.17), (0.63, 0.15), (0.8, 0.13)] {
            // The lowest stops short of the lookout, whose floor is there.
            let (from, gone) = if t < 0.3 { (bay(LOOKOUT) - 0.165, TAU - 0.33) } else { (0.0, TAU) };
            let ring: Vec<_> = (0..=192)
                .map(|k| {
                    let a = from - gone * k as f32 / 192.0;
                    let (p, _, y) = along_hull(a, t, 0.1);
                    let d = Vec3::Y.cross(-out(a));
                    (p, y.cross(d), y)
                })
                .collect();
            ribs.append(&swept(&ring, &bar(deep, 0.2, 0.012)), Mat4::IDENTITY);
        }
        self.add(&s.bronze, &ribs, Mat4::IDENTITY);
        self.add(&s.brass, &strips, Mat4::IDENTITY);
        self.small = true;
        self.add(&s.brass, &rivets, Mat4::IDENTITY);
        self.small = false;

        // The crown: a ring that the ribs run into, and a lens that looks out among stars.
        let top = hull(1.0).y;
        let crown = turned(
            &[Vec2::new(LENS + 0.75, top + 0.35), Vec2::new(LENS + 0.75, top - 0.35), Vec2::new(LENS + 0.5, top - 0.5), Vec2::new(LENS + 0.12, top - 0.5), Vec2::new(LENS, top - 0.36), Vec2::new(LENS, top + 0.4)].map(|p| p).iter().rev().copied().collect::<Vec<_>>(),
            0.0,
            TAU,
            96,
        );
        self.add(&s.bronze, &crown, Mat4::from_translation(MIDDLE));
        self.add(&s.brass, &hoop(LENS + 0.02, 0.05, 96, 10), Mat4::from_translation(MIDDLE + Vec3::Y * (top - 0.42)));
        let glass = turned(&(0..=10).map(|i| 1.0 - i as f32 / 10.0).map(|r| Vec2::new(r * (LENS + 0.05), top + 0.1 + 0.55 * (1.0 - r * r))).rev().collect::<Vec<_>>(), 0.0, TAU, 64);
        let mut glass = glass;
        for v in &mut glass.vertices {
            v.uv = [v.position[0] / LENS, v.position[2] / LENS];
        }
        let mut stars = Stuff::glowing(Vec3::splat(0.01), Vec3::new(0.09, 0.12, 0.2));
        stars.material.roughness = 0.05;
        self.drawn(&stars, Some("parallax::stars"), &glass, Mat4::from_translation(MIDDLE));
        for i in 0..8 {
            let a = PI * i as f32 / 8.0;
            let half = LENS + 0.04;
            let (p, q) = (at(a, half, top - 0.02), at(a, -half, top - 0.02));
            if i % 4 == 0 {
                self.add(&s.brass, &tube(&[p, q], 0.022, 10), Mat4::IDENTITY);
            }
        }
        self.add(&s.brass, &hoop(LENS * 0.55, 0.018, 72, 8), Mat4::from_translation(MIDDLE + Vec3::Y * (top - 0.02)));
    }

    /// The ring of deck, the steps down, and the water.
    fn decks(&mut self, s: &Stuffs) {
        let mut profile = vec![Vec2::new(RADIUS + 0.1, SILL), Vec2::new(EDGE, SILL)];
        let (mut r, mut y) = (EDGE, SILL);
        let mut edges = vec![];
        for _ in 0..4 {
            edges.push(Vec2::new(r, y));
            y -= 0.45;
            profile.push(Vec2::new(r, y));
            r -= 1.05;
            profile.push(Vec2::new(r, y));
        }
        edges.push(Vec2::new(r, y));
        profile.push(Vec2::new(r, WATER - 0.9));
        profile.push(Vec2::new(0.0, WATER - 0.9));
        self.add(&s.slate, &floored(&turned(&profile, 0.0, TAU, 160)), Mat4::from_translation(MIDDLE));
        for (i, e) in edges.iter().enumerate() {
            let nose = turned(&[Vec2::new(e.x + 0.07, e.y + 0.012), Vec2::new(e.x - 0.03, e.y + 0.012), Vec2::new(e.x - 0.042, e.y), Vec2::new(e.x - 0.042, e.y - 0.05), Vec2::new(e.x + 0.004, e.y - 0.05)], 0.0, TAU, 160);
            self.add(&s.brass, &nose, Mat4::from_translation(MIDDLE));
            // A line of light under each nosing: warm on the steps, and the water's own at the
            // last, just over it.
            let light = if i < 4 { Vec3::new(1.05, 0.5, 0.185) } else { Vec3::new(0.12, 1.0, 1.1) };
            // Tall enough to be more than a point of the picture from across the hall: a finer
            // one is there in one frame and gone in the next.
            let strip = turned(&[Vec2::new(e.x - 0.002, e.y - 0.05), Vec2::new(e.x - 0.024, e.y - 0.05), Vec2::new(e.x - 0.024, e.y - 0.098), Vec2::new(e.x - 0.002, e.y - 0.098)], 0.0, TAU, 160);
            self.add(&Stuff::glowing(Vec3::splat(0.6), light), &strip, Mat4::from_translation(MIDDLE));
        }
        // Rings let into the floor.
        for (r, wide) in [(12.35, 0.05), (12.55, 0.02), (15.9, 0.06)] {
            let ring = turned(&[Vec2::new(r + wide, SILL + 0.002), Vec2::new(r, SILL + 0.002)], 0.0, TAU, 192);
            self.add(&s.brass, &ring, Mat4::from_translation(MIDDLE));
        }
        // Where the deck meets the hull.
        let skirt = turned(&[Vec2::new(16.55, SILL), Vec2::new(16.55, SILL + 0.3), Vec2::new(16.62, SILL + 0.36), Vec2::new(17.2, SILL + 0.36)].iter().rev().copied().collect::<Vec<_>>(), 0.14, TAU - 0.14, 160);
        self.add(&s.bronze, &skirt, Mat4::from_translation(MIDDLE));

        let mut water = Stuff::plain(Vec3::new(0.004, 0.012, 0.014), 0.035, 0.0);
        water.material.waves = 0.16;
        water.material.flow = Vec2::new(0.02, 0.012);
        let pool = sheet(48, 48, |u, v| (Vec3::new(u - 0.5, 0.0, 0.5 - v) * 16.0, Vec2::new(u, v) * 16.0));
        // Cut round by the basin's own wall, which stands before its corners.
        self.add(&water, &pool, Mat4::from_translation(MIDDLE + Vec3::Y * WATER));

        self.rail(s, EDGE + 0.32, SILL, 0.145, TAU - 0.145, 44);
    }

    /// A rail round part of a circle about the middle.
    fn rail(&mut self, s: &Stuffs, r: f32, floor: f32, from: f32, to: f32, posts: usize) {
        let arc = |up: f32| (0..=160).map(|i| at(from + (to - from) * i as f32 / 160.0, r, floor + up)).collect::<Vec<_>>();
        self.rail_along(s, &arc, posts);
    }

    /// A rail along a line, given by its place at each height over the floor.
    fn rail_along(&mut self, s: &Stuffs, line: &dyn Fn(f32) -> Vec<Vec3>, posts: usize) {
        self.add(&s.walnut, &grained(tube(&line(1.04), 0.034, 14)), Mat4::IDENTITY);
        for up in [0.36, 0.7] {
            self.add(&s.brass, &tube(&line(up), 0.011, 8), Mat4::IDENTITY);
        }
        let foot = line(0.0);
        let post = turned(
            &[(0.05, 0.0), (0.05, 0.018), (0.022, 0.05), (0.019, 0.33), (0.028, 0.345), (0.028, 0.375), (0.019, 0.39), (0.017, 0.67), (0.026, 0.685), (0.026, 0.715), (0.017, 0.73), (0.016, 0.95), (0.03, 0.99), (0.03, 1.02)].map(Vec2::from),
            0.0,
            TAU,
            12,
        );
        for i in 0..=posts {
            let f = i as f32 / posts as f32 * (foot.len() - 1) as f32;
            let k = (f as usize).min(foot.len() - 2);
            self.add(&s.bronze, &post, Mat4::from_translation(foot[k].lerp(foot[k + 1], f - k as f32)));
        }
    }

    /// The short passage from the glass door to the hall.
    fn vestibule(&mut self, s: &Stuffs) {
        let (half, high) = (0.9, 2.5);
        // Round the walls and over: a square with soft corners, open at the floor.
        let section = |t: f32| -> Vec2 {
            let corner = 0.45;
            let side = high - corner;
            let flat = (half - corner) * 2.0;
            let arc = corner * PI * 0.5;
            let whole = side * 2.0 + arc * 2.0 + flat;
            let d = t * whole;
            if d < side {
                Vec2::new(half, d)
            } else if d < side + arc {
                let a = (d - side) / corner;
                Vec2::new(half - corner + corner * a.cos(), side + corner * a.sin())
            } else if d < side + arc + flat {
                Vec2::new(half - corner - (d - side - arc), high)
            } else if d < side + arc * 2.0 + flat {
                let a = (d - side - arc - flat) / corner;
                Vec2::new(-(half - corner) - corner * a.sin(), side + corner * a.cos())
            } else {
                Vec2::new(-half, side - (d - side - arc * 2.0 - flat))
            }
        };
        let walls = sheet(150, 6, |u, v| {
            let p = section(1.0 - u);
            (Vec3::new(p.x, SILL + p.y, -0.01 - 3.3 * (1.0 - v)), Vec2::new(u * 7.2, v * 3.3))
        });
        let walls = if walls.vertices[0].normal[0] * walls.vertices[0].position[0] > 0.0 { let mut w = walls; inside_out(&mut w); w } else { walls };
        self.add(&s.plating, &walls, Mat4::IDENTITY);
        let floor = sheet(4, 4, |u, v| (Vec3::new((u - 0.5) * 1.96, SILL, -3.6 * v), Vec2::ZERO));
        let floor = if floor.vertices[0].normal[1] < 0.0 { let mut f = floor; inside_out(&mut f); f } else { floor };
        self.add(&s.slate, &boxed(&floor), Mat4::from_translation(Vec3::ZERO));
        // Hoops of bronze within it: at the door, where the brass outside meets them, and at
        // the hall's end, thick enough to hide where the hull was cut.
        let mut frames = Mesh::default();
        for (z, wide, deep, grow) in [(-0.075, 0.14, 0.2, -0.02), (-1.1, 0.12, 0.09, 0.0), (-2.1, 0.12, 0.09, 0.0), (-3.12, 0.5, 0.75, 0.3)] {
            let line: Vec<_> = (0..=150)
                .map(|i| {
                    let t = i as f32 / 150.0;
                    let p = section(t);
                    let q = section((t + 0.002).min(1.0)) - section((t - 0.002).max(0.0));
                    let d = Vec3::new(q.x, q.y, 0.0).normalize();
                    let y = Vec3::Z.cross(d);
                    (Vec3::new(p.x, p.y + SILL, z) - y * grow, d.cross(-y) * -1.0, y)
                })
                .collect();
            let line: Vec<_> = line.into_iter().map(|(p, _, y)| (p, Vec3::NEG_Z, y)).collect();
            frames.append(&swept(&line, &bar(wide, deep, 0.02)), Mat4::IDENTITY);
        }
        self.add(&s.bronze, &frames, Mat4::IDENTITY);
        // What the first hoop leaves open round the doorway's square corners.
        let mut jambs = Mesh::default();
        for x in [-1.0f32, 1.0] {
            slab(&mut jambs, Vec3::new(0.2, 2.6, 0.03), 0.004, Mat4::from_translation(Vec3::new(x * (case::WIDTH * 0.5 + 0.09), SILL + 1.3, -0.02)));
        }
        slab(&mut jambs, Vec3::new(2.0, 0.3, 0.03), 0.004, Mat4::from_translation(Vec3::new(0.0, SILL + case::TALL + 0.14, -0.02)));
        self.add(&s.brass, &boxed(&jambs), Mat4::IDENTITY);
        for z in [-0.6, -1.6, -2.6] {
            let mut strip = Mesh::default();
            slab(&mut strip, Vec3::new(0.7, 0.02, 0.05), 0.008, Mat4::from_translation(Vec3::new(0.0, SILL + high - 0.008, z)));
            self.add(&Stuff::glowing(Vec3::splat(0.8), Vec3::new(9.0, 5.4, 2.6)), &strip, Mat4::IDENTITY);
        }
        self.lamps.push((Vec3::new(0.0, SILL + 2.3, -1.6), PointLight { color: Color::rgb(1.0, 0.93, 0.84), intensity: 1.6, range: 6.0, shadows: false }));
    }

    /// The way out over the steps, and the platform at its end.
    fn causeway(&mut self, s: &Stuffs) {
        let half = 1.4;
        let (near, far) = (MIDDLE.z + EDGE + 0.4, PLATFORM.z);
        let mut stone_work = Mesh::default();
        slab(&mut stone_work, Vec3::new(half * 2.0, 0.16, near - far), 0.012, Mat4::from_translation(Vec3::new(0.0, SILL - 0.078, (near + far) * 0.5)));
        let drum = turned(&[(1.9, -0.24), (2.3, -0.16), (2.3, -0.012), (2.288, 0.0), (0.0, 0.0)].map(Vec2::from), 0.0, TAU, 72);
        stone_work.append(&drum, Mat4::from_translation(PLATFORM + Vec3::Y * 0.004));
        self.add(&s.slate, &boxed(&stone_work), Mat4::IDENTITY);
        // Bronze edges, and girders bowed beneath.
        let mut metal = Mesh::default();
        for x in [-half, half] {
            slab(&mut metal, Vec3::new(0.07, 0.24, near - far - 1.7), 0.01, Mat4::from_translation(Vec3::new(x, SILL - 0.1, (near + far + 1.7) * 0.5)));
            let bow: Vec<_> = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0;
                    (Vec3::new(x * 0.7, SILL - 0.3 - 1.5 * (1.0 - t).powi(2), far - 0.6 + (near - far - 0.8) * (1.0 - t)), Vec3::X, Vec3::Y)
                })
                .collect();
            metal.append(&swept(&bow, &bar(0.14, 0.26, 0.012)), Mat4::IDENTITY);
        }
        metal.append(&hoop(2.32, 0.045, 96, 8), Mat4::from_translation(PLATFORM - Vec3::Y * 0.09));
        let leg = turned(&[(0.5, -2.6), (0.34, -2.3), (0.2, -1.6), (0.2, -0.9), (0.42, -0.5), (1.2, -0.27), (1.95, -0.24)].map(Vec2::from), 0.0, TAU, 40);
        metal.append(&leg, Mat4::from_translation(PLATFORM));
        self.add(&s.bronze, &metal, Mat4::IDENTITY);
        let inlay = turned(&[Vec2::new(1.62, 0.007), Vec2::new(1.57, 0.007)], 0.0, TAU, 96);
        self.add(&s.brass, &inlay, Mat4::from_translation(PLATFORM));

        self.helm(s);

        // Rails both sides, opening out round the platform to the ends of the desk.
        for side in [-1.0f32, 1.0] {
            let line = move |up: f32| {
                let r = 2.16;
                let join = ((half - 0.1) / r).asin();
                let mut points: Vec<Vec3> = (0..=10).map(|i| Vec3::new(side * (half - 0.1), SILL + up, near + 0.1 + (PLATFORM.z + r * join.cos() - near - 0.1) * i as f32 / 10.0)).collect();
                points.extend((1..=14).map(|i| {
                    let a = side * (join + (1.92 - join) * i as f32 / 14.0);
                    PLATFORM + out(a) * r + Vec3::Y * up
                }));
                points
            };
            self.rail_along(s, &line, 7);
        }
    }

    /// The stand the monitor is on, its case, and two grips under it.
    fn helm(&mut self, s: &Stuffs) {
        let glass = screen();
        let at = Mat4::from_rotation_translation(glass.rotation, glass.translation);
        let (w, h) = (SCREEN.x, SCREEN.y);
        let foot = PLATFORM + out(HELM) * 1.95;
        let neck = glass.translation + glass.rotation * Vec3::new(0.0, -0.1, -0.09);
        self.add(&s.brass, &tapered(&[(foot, 0.055), (foot + Vec3::Y * 0.06, 0.03), (foot.lerp(neck, 0.6), 0.024), (neck, 0.03)], 16, false), Mat4::IDENTITY);
        self.add(&s.brass, &turned(&[(0.0, 0.03), (0.13, 0.026), (0.16, 0.012), (0.165, 0.0)].map(Vec2::from), 0.0, TAU, 40), Mat4::from_translation(foot));
        // A case of walnut, deeper behind, with a brass edge round the glass.
        let mut wood = Mesh::default();
        slab(&mut wood, Vec3::new(w + 0.13, h + 0.13, 0.05), 0.012, at * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.037)));
        slab(&mut wood, Vec3::new(w * 0.72, h * 0.7, 0.07), 0.02, at * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.09)));
        self.add(&s.walnut, &boxed(&wood), Mat4::IDENTITY);
        let mut edge = Mesh::default();
        for (x, y, a, b) in [(0.0, h * 0.5 + 0.012, w + 0.05, 0.024), (0.0, -h * 0.5 - 0.012, w + 0.05, 0.024), (w * 0.5 + 0.012, 0.0, 0.024, h + 0.002), (-w * 0.5 - 0.012, 0.0, 0.024, h + 0.002)] {
            slab(&mut edge, Vec3::new(a, b, 0.026), 0.005, at * Mat4::from_translation(Vec3::new(x, y, -0.004)));
        }
        self.add(&s.brass, &boxed(&edge), Mat4::IDENTITY);
        for side in [-1.0f32, 1.0] {
            let root = Vec3::new(side * 0.27, -h * 0.5 - 0.05, -0.02);
            let line: Vec<Vec3> = [Vec3::ZERO, Vec3::new(0.0, -0.06, 0.05), Vec3::new(side * 0.02, -0.07, 0.13)].map(|p| at.transform_point3(root + p)).to_vec();
            self.add(&s.brass, &tube(&line, 0.011, 10), Mat4::IDENTITY);
            let end = root + Vec3::new(side * 0.02, -0.07, 0.17);
            self.add(&s.leather, &moved(&ball(3), Mat4::from_scale(Vec3::new(0.024, 0.024, 0.055))), at * Mat4::from_translation(end));
        }
        for k in 0..5 {
            let here = at * Mat4::from_translation(Vec3::new(-0.16 + k as f32 * 0.08, -h * 0.5 - 0.045, -0.006)) * Mat4::from_rotation_x(PI * 0.5);
            self.add(&s.brass, &Mesh::cylinder(0.013, 0.012, 20), here);
        }
    }

    /// Where the hands go at the monitor.
    pub fn grip(side: f32) -> Vec3 {
        let glass = screen();
        glass.translation + glass.rotation * Vec3::new(side * 0.29, -SCREEN.y * 0.5 - 0.12, 0.14)
    }

    /// The chart desk: a crescent of walnut and brass at the platform's end.
    fn desk(&mut self, s: &Stuffs) {
        let (from, to) = (PI + 1.08, PI - 1.08);
        const INNER: f32 = 1.5;
        let line: Vec<_> = (0..=64)
            .map(|i| {
                let a = from + (to - from) * i as f32 / 64.0;
                (PLATFORM + out(a) * INNER, out(a), Vec3::Y)
            })
            .collect();
        let body: Vec<Vec2> = [(0.1, 0.0), (0.52, 0.0), (0.56, 0.05), (0.6, 1.08), (0.56, 1.13), (0.02, 0.9), (0.0, 0.86), (0.04, 0.78), (0.13, 0.7)].map(Vec2::from).to_vec();
        let mut wood = swept(&line, &body);
        for (end, back) in [(0, false), (64, true)] {
            let (p, x, y) = line[end];
            let face = |b: Vec2| p + x * b.x + y * b.y;
            let n = if back { x.cross(y) } else { y.cross(x) };
            let middle = vertex(&mut wood, face(Vec2::new(0.3, 0.5)), n, Vec2::new(0.3, 0.5));
            for b in body.iter().chain([&body[0]]) {
                vertex(&mut wood, face(*b), n, *b);
            }
            for i in 0..body.len() as u32 {
                let (a, b) = (middle + 1 + i, middle + 2 + i);
                wood.indices.extend(if back { [middle, a, b] } else { [middle, b, a] });
            }
        }
        self.add(&s.walnut, &grained(wood), Mat4::IDENTITY);
        // Its foot and edges.
        let edge = |b: Vec2, r: f32| tube(&line.iter().map(|(p, x, y)| *p + *x * b.x + *y * b.y).collect::<Vec<_>>(), r, 8);
        for (b, r) in [((0.0, 0.88), 0.016), ((0.575, 1.125), 0.016), ((0.56, 0.05), 0.02)] {
            self.add(&s.brass, &edge(b.into(), r), Mat4::IDENTITY);
        }

        // On the slope: places by angle along the desk and by how far up it.
        let slope = |a: f32, up: f32| {
            let (low, high) = (Vec2::new(0.02, 0.9), Vec2::new(0.56, 1.13));
            let b = low.lerp(high, up);
            let x = out(PI + a);
            let away = (x * (high - low).x + Vec3::Y * (high - low).y).normalize();
            let side = away.cross(Vec3::Y).normalize();
            let normal = side.cross(away).normalize();
            let normal = if normal.y < 0.0 { -normal } else { normal };
            let p = PLATFORM + x * (INNER + b.x) + Vec3::Y * b.y;
            // Made lying flat: +y out of the desk, -z up the slope.
            Mat4::from_cols(away.cross(normal).extend(0.0), normal.extend(0.0), (-away).extend(0.0), p.extend(1.0))
        };
        // The chart itself: a dark glass set in brass, lit from within.
        let mut chart = Stuff::glowing(Vec3::splat(0.012), Vec3::new(0.35, 0.85, 1.0));
        chart.material.roughness = 0.06;
        let mut plate = Mesh::default();
        plate.push_quad(Vec3::Y * 0.004, Vec3::Y, Vec3::X * 0.52, Vec3::NEG_Z * 0.2);
        self.drawn(&chart, Some("parallax::chart"), &plate, slope(0.0, 0.5));
        let mut bezel = Mesh::default();
        for (x, z, w, d) in [(0.0, 0.212, 1.09, 0.024), (0.0, -0.212, 1.09, 0.024), (0.532, 0.0, 0.024, 0.44), (-0.532, 0.0, 0.024, 0.44)] {
            slab(&mut bezel, Vec3::new(w, 0.022, d), 0.005, Mat4::from_translation(Vec3::new(x, 0.004, z)));
        }
        self.add(&s.brass, &boxed(&bezel), slope(0.0, 0.5));
        let ivory = Stuff::plain(Vec3::new(0.66, 0.58, 0.42), 0.35, 0.0);
        let mut dice = Dice::new(77);
        let rim = |r: f32| turned(&[(r * 1.16, 0.0), (r * 1.16, 0.014), (r * 1.08, 0.024), (r, 0.02), (r, 0.008)].map(Vec2::from), 0.0, TAU, 40);
        for side in [-1.0f32, 1.0] {
            // Dials, large and small.
            for (a, up, r) in [(0.46, 0.66, 0.085), (0.6, 0.66, 0.062), (0.46, 0.24, 0.05), (0.535, 0.24, 0.05), (0.61, 0.24, 0.05), (0.97, 0.6, 0.095)] {
                let here = slope(side * a, up);
                self.add(&s.brass, &rim(r), here);
                self.add(&ivory, &Mesh::cylinder(r, 0.009, 40), here);
                let mut marks = Mesh::default();
                for k in 0..=12 {
                    let turn = Quat::from_rotation_y(-2.2 + 4.4 * k as f32 / 12.0);
                    let long = if k % 3 == 0 { 0.2 } else { 0.11 };
                    slab(&mut marks, Vec3::new(r * 0.035, 0.001, r * long), 0.0, Mat4::from_rotation_translation(turn, turn * Vec3::NEG_Z * r * (0.9 - long * 0.5) + Vec3::Y * 0.0095));
                }
                let turn = Quat::from_rotation_y(dice.between(-1.9, 1.9));
                slab(&mut marks, Vec3::new(r * 0.05, 0.0015, r * 0.95), 0.0, Mat4::from_rotation_translation(turn, turn * Vec3::NEG_Z * r * 0.3 + Vec3::Y * 0.012));
                self.add(&s.iron, &marks, here);
            }
            // Levers in slots.
            for k in 0..3 {
                let here = slope(side * (0.72 + k as f32 * 0.07), 0.45);
                let mut plate = Mesh::default();
                slab(&mut plate, Vec3::new(0.06, 0.008, 0.3), 0.003, Mat4::IDENTITY);
                self.add(&s.brass, &boxed(&plate), here);
                let lean = Quat::from_rotation_x(dice.between(-0.7, 0.7));
                self.add(&s.brass, &tapered(&[(Vec3::ZERO, 0.009), (lean * Vec3::Y * 0.15, 0.006)], 10, false), here);
                self.add(&s.leather, &moved(&ball(3), Mat4::from_scale(Vec3::new(0.024, 0.03, 0.024))), here * Mat4::from_translation(lean * Vec3::Y * 0.165));
            }
            // A row of keys, some of them lit.
            for k in 0..9 {
                let here = slope(side * (0.71 + k as f32 * 0.024), 0.86);
                self.add(&s.brass, &rim(0.014), here);
                let lit = dice.unit() > 0.55;
                let key = if lit { Stuff::glowing(Vec3::splat(0.4), Vec3::new(3.4, 1.7, 0.5)) } else { ivory };
                self.add(&key, &moved(&ball(2), Mat4::from_scale(Vec3::new(0.013, 0.01, 0.013))), here * Mat4::from_translation(Vec3::Y * 0.014));
            }
            // A reading lamp on a bent stem.
            let foot = PLATFORM + out(PI + side * 0.97) * (INNER + 0.52) + Vec3::Y * 1.12;
            let lean = (PLATFORM - foot).with_y(0.0).normalize();
            let stem: Vec<Vec3> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0;
                    foot + Vec3::Y * (0.5 * (t * 1.9).sin()) + lean * (0.34 * t * t)
                })
                .collect();
            self.add(&s.brass, &tube(&stem, 0.009, 10), Mat4::IDENTITY);
            let end = *stem.last().unwrap();
            let shade = turned(&[(0.085, -0.075), (0.08, -0.05), (0.04, 0.0), (0.015, 0.02)].map(Vec2::from), 0.0, TAU, 28);
            let mut within = shade.clone();
            inside_out(&mut within);
            self.add(&s.brass, &shade, Mat4::from_translation(end));
            self.add(&s.brass, &within, Mat4::from_translation(end) * Mat4::from_scale(Vec3::splat(0.97)));
            self.add(&Stuff::glowing(Vec3::ONE, Vec3::new(38.0, 21.0, 8.5)), &moved(&ball(2), Mat4::from_scale(Vec3::splat(0.022))), Mat4::from_translation(end - Vec3::Y * 0.035));
            self.lamps.push((end - Vec3::Y * 0.09, PointLight { color: Color::rgb(1.0, 0.62, 0.3), intensity: 0.9, range: 3.0, shadows: false }));
        }
        // The stand the globe turns in.
        let foot = Vec3::new(GLOBE.x, PLATFORM.y + 1.1, GLOBE.z + 0.18);
        let base = PLATFORM + Vec3::NEG_Z * (INNER + 0.56) + Vec3::Y * 1.08;
        self.add(&s.brass, &tapered(&[(base, 0.03), (base.lerp(foot, 0.6) + Vec3::Y * 0.05, 0.022), (GLOBE - Vec3::Y * 0.62, 0.018), (GLOBE - Vec3::Y * 0.52, 0.03)], 14, false), Mat4::IDENTITY);
    }

    /// The balcony round the hall.
    fn gallery(&mut self, s: &Stuffs) {
        let (inner, outer) = (BRINK, 16.2);
        let floor = turned(&[Vec2::new(outer, GALLERY), Vec2::new(inner, GALLERY)], 0.0, TAU, 160);
        self.add(&s.slate, &boxed(&floor), Mat4::from_translation(MIDDLE));
        let edge = turned(&[(inner + 0.06, 0.012), (inner - 0.03, 0.012), (inner - 0.03, -0.24), (inner + 0.05, -0.27), (outer, -0.27)].map(|(r, y)| Vec2::new(r, GALLERY + y)), 0.0, TAU, 160);
        self.add(&s.bronze, &edge, Mat4::from_translation(MIDDLE));
        let light = turned(&[Vec2::new(inner + 0.4, GALLERY - 0.274), Vec2::new(inner + 0.46, GALLERY - 0.274)], 0.0, TAU, 160);
        self.add(&Stuff::glowing(Vec3::splat(0.6), Vec3::new(3.0, 1.6, 0.67)), &light, Mat4::from_translation(MIDDLE));
        self.rail(s, inner + 0.1, GALLERY, LANDING, TAU + TOP, 72);
        // A bracket on each rib.
        for i in 0..RIBS {
            let a = bay(i) + PI / RIBS as f32;
            let line: Vec<_> = (0..=20)
                .map(|k| {
                    let t = k as f32 / 20.0 * PI * 0.5;
                    let p = Vec2::new(16.0 - 2.5 * (1.0 - t.cos()), GALLERY - 0.35 - 1.5 * (1.0 - t.sin()));
                    let d = (out(a) * -2.5 * t.sin() + Vec3::Y * 1.5 * t.cos()).normalize();
                    let x = Vec3::Y.cross(out(a));
                    (at(a, p.x, p.y), x, d.cross(x))
                })
                .collect();
            self.add(&s.bronze, &swept(&line, &bar(0.1, 0.16, 0.01)), Mat4::IDENTITY);
        }
    }

    /// The stair that follows the deck round and up to the balcony: open treads between two
    /// curved girders, with a rail each side.
    fn stair(&mut self, s: &Stuffs) {
        let (near, far) = STAIR;
        let middle = (near + far) * 0.5;
        let ramp = |a: f32| SILL + (a - FOOT) / TURN * RISER;
        let (mut wood, mut nosing) = (Mesh::default(), Mesh::default());
        let light = Stuff::glowing(Vec3::splat(0.6), Vec3::new(1.5, 0.75, 0.3));
        let mut lit = Mesh::default();
        for i in 0..TREADS {
            let (a, y) = (FOOT + (i as f32 + 0.5) * TURN, SILL + (i + 1) as f32 * RISER);
            let here = Mat4::from_rotation_translation(Quat::from_rotation_y(a), at(a, middle, y));
            let deep = middle * TURN;
            slab(&mut wood, Vec3::new(deep + 0.035, 0.045, far - near - 0.13), 0.006, here * Mat4::from_translation(Vec3::new(0.0, -0.0235, 0.0)));
            slab(&mut nosing, Vec3::new(0.03, 0.05, far - near - 0.125), 0.004, here * Mat4::from_translation(Vec3::new(-deep * 0.5 - 0.03, -0.0235, 0.0)));
            slab(&mut lit, Vec3::new(0.02, 0.026, far - near - 0.3), 0.0, here * Mat4::from_translation(Vec3::new(-deep * 0.5 - 0.005, -0.062, 0.0)));
        }
        self.add(&s.walnut, &boxed(&wood), Mat4::IDENTITY);
        self.add(&s.brass, &boxed(&nosing), Mat4::IDENTITY);
        self.add(&light, &lit, Mat4::IDENTITY);
        // The girders, from the deck to under the landing.
        for r in [near + 0.045, far - 0.045] {
            let line: Vec<_> = (0..=64)
                .map(|k| {
                    let a = FOOT - 0.012 + (TOP + 0.02 - FOOT + 0.012) * k as f32 / 64.0;
                    let d = (Vec3::new(a.cos(), 0.0, -a.sin()) * r * TURN + Vec3::Y * RISER).normalize();
                    // Its lower end stands on the deck.
                    let y = (ramp(a) - 0.02).max(SILL + 0.1);
                    (at(a, r, y), out(a), d.cross(out(a)))
                })
                .collect();
            self.add(&s.bronze, &swept(&line, &bar(0.05, 0.3, 0.008)), Mat4::IDENTITY);
            let bead: Vec<Vec3> = line.iter().map(|(p, _, _)| *p + Vec3::Y * 0.17).collect();
            self.add(&s.brass, &tube(&bead, 0.012, 8), Mat4::IDENTITY);
        }
        // Rails, that run on along the landing.
        for (r, on) in [(near + 0.045, LANDING - TOP), (far - 0.045, 0.0)] {
            let line = move |up: f32| {
                let mut points: Vec<Vec3> = (0..=48)
                    .map(|k| {
                        let a = FOOT + (TOP - FOOT) * k as f32 / 48.0;
                        at(a, r, ramp(a) + RISER * 0.5 + (up - 0.0) * 0.96)
                    })
                    .collect();
                let last = points.len() - 1;
                points[last].y = GALLERY + up;
                if on > 0.0 {
                    points.extend((1..=10).map(|k| at(TOP + on * k as f32 / 10.0, r, GALLERY + up)));
                }
                points
            };
            self.rail_along(s, &line, if on > 0.0 { 16 } else { 12 });
        }
        // The landing, and the rail across its end.
        self.add(&s.slate, &boxed(&sector((near, far + 0.02), (GALLERY - 0.05, GALLERY + 0.001), (TOP - 0.003, LANDING))), Mat4::IDENTITY);
        self.add(&s.bronze, &boxed(&sector((near - 0.012, far), (GALLERY - 0.25, GALLERY - 0.05), (TOP - 0.002, LANDING + 0.001))), Mat4::IDENTITY);
        let ends = move |up: f32| (0..=6).map(|k| at(LANDING - 0.004, near + 0.045 + (far + 0.1 - near - 0.045) * k as f32 / 6.0, GALLERY + up)).collect::<Vec<_>>();
        self.rail_along(s, &ends, 2);
        // Two beams under the landing, that run back beneath the balcony.
        let mut beams = Mesh::default();
        for a in [TOP + 0.022, LANDING - 0.022] {
            let (p, q) = (at(a, near + 0.06, GALLERY - 0.33), at(a, 15.4, GALLERY - 0.35));
            slab(&mut beams, Vec3::new(0.1, 0.17, p.distance(q)), 0.012, Mat4::from_rotation_translation(Quat::from_rotation_y(a), (p + q) * 0.5));
        }
        self.add(&s.bronze, &boxed(&beams), Mat4::IDENTITY);
    }

    /// The lookout: a bubble of glass beyond the hull. What is seen from it is what the ship
    /// stands in, from the height it is at: see [`window`].
    fn lookout(&mut self, s: &Stuffs) {
        let middle = lookout();
        let way = out(bay(LOOKOUT));
        let side = Vec3::Y.cross(way);
        // Its frame lies along the hull round the opening.
        let around = |inward: f32| -> Vec<(Vec3, Vec3, Vec3)> {
            let place = |k: f32| rim(TAU * k / 96.0);
            (0..=96)
                .map(|k| {
                    let (p, q) = (place(k as f32), place(k as f32 + 0.5));
                    let d = (q - p).normalize();
                    let from = (p - middle).normalize();
                    let x = d.cross(from).normalize();
                    // Toward the hall.
                    let x = if x.dot(way) > 0.0 { -x } else { x };
                    (p + from * 0.1 + x * inward, x, d.cross(x))
                })
                .collect()
        };
        self.add(&s.bronze, &swept(&around(0.0), &bar(0.6, 0.34, 0.025)), Mat4::IDENTITY);
        let ring: Vec<Vec3> = around(0.33).iter().map(|(p, _, _)| *p - (*p - middle).normalize() * 0.19).collect();
        self.add(&s.brass, &tube(&ring, 0.022, 10), Mat4::IDENTITY);

        // Bars between the panes, where they are beyond the hull.
        let beyond = |p: Vec3| {
            let sin = ((p.y + 1.5) / 16.0).clamp(-0.99, 0.99);
            (p - MIDDLE).with_y(0.0).length() > RADIUS * (1.0 - sin * sin).sqrt().powf(0.9) - 0.12 && p.y > GALLERY - 0.1
        };
        let mut bars = Mesh::default();
        let mut arc = |place: &dyn Fn(f32) -> Vec3, thick: f32| {
            let mut run: Vec<Vec3> = vec![];
            for k in 0..=120 {
                let p = place(TAU * k as f32 / 120.0);
                if beyond(p) {
                    run.push(p);
                } else if run.len() > 1 {
                    bars.append(&tube(&run, thick, 8), Mat4::IDENTITY);
                    run.clear();
                } else {
                    run.clear();
                }
            }
            if run.len() > 1 {
                bars.append(&tube(&run, thick, 8), Mat4::IDENTITY);
            }
        };
        for turn in [-0.95f32, -0.32, 0.32, 0.95] {
            let flat = way * turn.cos() + side * turn.sin();
            arc(&|c| middle + (Vec3::NEG_Y * c.cos() + flat * c.sin()) * BUBBLE, 0.028);
        }
        for up in [0.15f32, 1.5] {
            let r = (BUBBLE * BUBBLE - up * up).sqrt();
            arc(&|c| middle + Vec3::Y * up + (side * c.sin() - way * c.cos()) * r, 0.022);
        }
        self.add(&s.brass, &bars, Mat4::IDENTITY);

        // Its floor: a round of slate, with a sill of bronze where the glass meets it.
        let r = (BUBBLE * BUBBLE - (EYE - GALLERY).powi(2)).sqrt();
        let round = Mat4::from_translation(middle.with_y(GALLERY));
        self.add(&s.slate, &boxed(&turned(&[Vec2::new(r, 0.004), Vec2::new(0.0, 0.004)], 0.0, TAU, 72)), round);
        self.add(&s.bronze, &turned(&[(r + 0.03, -0.3), (r + 0.05, -0.02), (r + 0.02, 0.09), (r - 0.06, 0.09), (r - 0.08, 0.0)].map(Vec2::from), bay(LOOKOUT) - 1.5, bay(LOOKOUT) + 1.5, 72), round);
        self.add(&s.brass, &turned(&[Vec2::new(r - 0.32, 0.007), Vec2::new(r - 0.37, 0.007)], 0.0, TAU, 72), round);

        // The glass.
        let mut glass = Mesh::default();
        let (n, m) = (40u32, 24u32);
        for j in 0..=m {
            for i in 0..=n {
                let (u, v) = (i as f32 / n as f32 * 3.6 - 1.8, j as f32 / m as f32 * 2.2 - 0.62);
                let d = (way * u.cos() + side * u.sin()) * v.cos() + Vec3::Y * v.sin();
                vertex(&mut glass, d * (BUBBLE - 0.004), -d, Vec2::new(u, v) * BUBBLE);
            }
        }
        for j in 0..m {
            for i in 0..n {
                let k = j * (n + 1) + i;
                let mid = (0..4).map(|c| Vec3::from(glass.vertices[(k + [0, 1, n + 1, n + 2][c]) as usize].position)).sum::<Vec3>() / 4.0 + middle;
                if beyond(mid) {
                    glass.indices.extend([k, k + n + 1, k + n + 2, k, k + n + 2, k + 1]);
                }
            }
        }
        self.glass.push((Mat4::from_translation(middle), glass));

        // A telescope on three legs, and a bench to sit on.
        let stand = middle.with_y(GALLERY) + way * 0.95 + side * 0.75;
        let head = stand + Vec3::Y * 1.32;
        let looks = (way * 0.9 - side * 0.25 - Vec3::Y * 0.22).normalize();
        let mut brass = tapered(&[(head - looks * 0.5, 0.024), (head - looks * 0.44, 0.03), (head - looks * 0.42, 0.026), (head - looks * 0.12, 0.028), (head - looks * 0.115, 0.036), (head + looks * 0.2, 0.038), (head + looks * 0.205, 0.05), (head + looks * 0.72, 0.054), (head + looks * 0.725, 0.062), (head + looks * 0.8, 0.063)], 28, false);
        brass.append(&hoop(0.05, 0.006, 24, 8), Mat4::from_translation(head - Vec3::Y * 0.075) * Mat4::from_rotation_x(PI * 0.5));
        self.add(&s.brass, &boxed(&brass), Mat4::IDENTITY);
        for k in 0..3 {
            let a = bay(LOOKOUT) + 0.5 + TAU * k as f32 / 3.0;
            self.add(&s.walnut, &grained(tapered(&[(stand + out(a) * 0.4, 0.013), (head - Vec3::Y * 0.12 + out(a) * 0.03, 0.02)], 12, false)), Mat4::IDENTITY);
        }
        self.add(&s.bronze, &turned(&[(0.05, -0.05), (0.055, 0.0), (0.03, 0.03), (0.018, 0.06)].map(Vec2::from), 0.0, TAU, 24), Mat4::from_translation(head - Vec3::Y * 0.12));
        let bench: Vec<_> = (0..=16)
            .map(|k| {
                let a = bay(LOOKOUT) - 0.7 - 0.75 * k as f32 / 16.0;
                (middle.with_y(GALLERY) + out(a) * 1.55, out(a), Vec3::Y)
            })
            .collect();
        let seat = |x: f32, y: f32, w: f32, h: f32| bar(w, h, 0.012).into_iter().map(move |p| p + Vec2::new(x, y)).collect::<Vec<_>>();
        self.add(&s.walnut, &boxed(&swept(&bench, &seat(0.0, 0.4, 0.4, 0.05))), Mat4::IDENTITY);
        self.add(&s.leather, &boxed(&swept(&bench, &seat(0.0, 0.455, 0.36, 0.06))), Mat4::IDENTITY);
        for k in [0usize, 16] {
            // A board that closes each end.
            let (p, x, _) = bench[k];
            let mut end = Mesh::default();
            slab(&mut end, Vec3::new(0.44, 0.13, 0.035), 0.008, Mat4::from_rotation_translation(Quat::from_mat3(&mira::glam::Mat3::from_cols(x, Vec3::Y, x.cross(Vec3::Y))), p + Vec3::Y * 0.435));
            self.add(&s.walnut, &boxed(&end), Mat4::IDENTITY);
            for b in [-0.15, 0.15] {
                self.add(&s.bronze, &tube(&[p + x * b, p + x * b * 0.8 + Vec3::Y * 0.38], 0.014, 8), Mat4::IDENTITY);
            }
        }
    }

    /// What stands between the ribs.
    fn bays(&mut self, s: &Stuffs) {
        let mut dice = Dice::new(9);
        for i in 1..RIBS {
            let a = bay(i);
            match i {
                2 | 5 | 11 | 14 => self.shelves(s, a, &mut dice),
                3 | 6 | 10 | 13 => self.specimen(s, a, i as u32),
                1 | 7 | 9 | 15 => self.pipes(s, a, &mut dice),
                _ => {}
            }
        }
        // Opposite the door, the year wheel: rings of brass marked off in a thousand strokes.
        let wall = facing_in(PI, 15.3, 8.6) * Mat4::from_rotation_x(0.2);
        let mut wheel = Mesh::default();
        let upright = Mat4::from_rotation_x(PI * 0.5);
        for (r, thick) in [(2.35, 0.06), (2.0, 0.02), (1.45, 0.045), (0.9, 0.02), (0.32, 0.05)] {
            wheel.append(&hoop(r, thick, 120, 10), upright);
        }
        for k in 0..120 {
            let q = Quat::from_rotation_z(TAU * k as f32 / 120.0);
            let long = if k % 10 == 0 { 0.32 } else if k % 5 == 0 { 0.2 } else { 0.1 };
            slab(&mut wheel, Vec3::new(if k % 10 == 0 { 0.035 } else { 0.014 }, long, 0.02), 0.003, Mat4::from_rotation_translation(q, q * Vec3::Y * (2.27 - long * 0.5)));
        }
        for k in 0..6 {
            let q = Quat::from_rotation_z(TAU * k as f32 / 6.0 + 0.3);
            slab(&mut wheel, Vec3::new(0.045, 1.2, 0.03), 0.008, Mat4::from_rotation_translation(q, q * Vec3::Y * 0.88));
        }
        self.add(&s.brass, &boxed(&wheel), wall);
        let back = turned(&[Vec2::new(2.3, 0.0), Vec2::new(0.0, 0.0)], 0.0, TAU, 72);
        self.add(&s.iron, &boxed(&back), wall * Mat4::from_translation(Vec3::NEG_Z * 0.12) * upright);
        let glow = turned(&[Vec2::new(1.98, 0.0), Vec2::new(1.9, 0.0)], 0.0, TAU, 96);
        self.add(&Stuff::glowing(Vec3::splat(0.5), Vec3::new(3.2, 1.7, 0.7)), &glow, wall * Mat4::from_translation(Vec3::NEG_Z * 0.05) * upright);
    }

    /// Books, boxes and jars.
    fn shelves(&mut self, s: &Stuffs, a: f32, dice: &mut Dice) {
        let here = facing_in(a, 15.75, SILL);
        let (wide, high, deep) = (3.6, 3.4, 0.42);
        let mut wood = Mesh::default();
        let mut posts = Mesh::default();
        for x in [-wide * 0.5, -wide / 6.0, wide / 6.0, wide * 0.5] {
            slab(&mut posts, Vec3::new(0.06, high, deep), 0.006, Mat4::from_translation(Vec3::new(x, high * 0.5, 0.0)));
        }
        for k in 0..=7 {
            slab(&mut wood, Vec3::new(wide, 0.04, deep), 0.005, Mat4::from_translation(Vec3::new(0.0, 0.08 + k as f32 * 0.47, 0.0)));
        }
        slab(&mut wood, Vec3::new(wide, high, 0.02), 0.0, Mat4::from_translation(Vec3::new(0.0, high * 0.5, -deep * 0.5)));
        slab(&mut wood, Vec3::new(wide + 0.16, 0.1, deep + 0.1), 0.02, Mat4::from_translation(Vec3::new(0.0, high + 0.05, 0.0)));
        self.add(&s.walnut, &boxed(&wood), here);
        self.add(&s.walnut, &grained(boxed(&posts)), here);
        let spines = [Vec3::new(1.4, 0.75, 0.5), Vec3::new(0.5, 0.9, 0.8), Vec3::new(0.9, 0.5, 0.35), Vec3::new(0.45, 0.55, 0.9), Vec3::new(2.2, 1.9, 1.5)];
        self.small = true;
        for shelf in 0..7 {
            let floor = 0.10 + shelf as f32 * 0.47;
            for part in 0..3 {
                let (low, end) = (-wide * 0.5 + part as f32 * wide / 3.0 + 0.05, -wide * 0.5 + (part + 1) as f32 * wide / 3.0 - 0.05);
                if dice.unit() < 0.25 {
                    // Curios: bowls, jars and stones.
                    for k in 0..3 {
                        let x = low + (end - low) * (k as f32 + 0.5) / 3.0;
                        let r = dice.between(0.07, 0.13);
                        match dice.next() % 3 {
                            0 => self.add(&s.brass, &hoop(r, 0.008, 28, 6), here * Mat4::from_rotation_translation(Quat::from_rotation_x(1.2), Vec3::new(x, floor + r, 0.02))),
                            1 => self.add(&s.limestone, &boxed(&stone(2, 0.6, dice.next())), here * Mat4::from_translation(Vec3::new(x, floor + r * 0.8, 0.0)) * Mat4::from_scale(Vec3::splat(r * 2.0))),
                            _ => self.add(&s.bronze, &turned(&[(0.05, 0.0), (0.08, 0.04), (0.09, 0.12), (0.05, 0.2), (0.035, 0.24), (0.045, 0.26), (0.02, 0.26), (0.0, 0.2)].map(Vec2::from), 0.0, TAU, 24), here * Mat4::from_translation(Vec3::new(x, floor, 0.0))),
                        }
                    }
                    continue;
                }
                let mut x = low;
                while x < end - 0.05 {
                    let (thick, tall) = (dice.between(0.022, 0.06), dice.between(0.24, 0.37));
                    let depth = dice.between(0.2, 0.28);
                    let tint = spines[dice.next() as usize % spines.len()] * dice.between(0.7, 1.1);
                    let mut book = Mesh::default();
                    slab(&mut book, Vec3::new(thick, tall, depth), 0.004, Mat4::IDENTITY);
                    for v in &mut book.vertices {
                        v.color = (Vec3::from(v.color) * tint).into();
                    }
                    let lean = if dice.unit() < 0.08 { 0.12 } else { 0.0 };
                    self.add(&s.leather, &boxed(&book), here * Mat4::from_rotation_translation(Quat::from_rotation_z(lean), Vec3::new(x + thick * 0.5, floor + tall * 0.5, deep * 0.5 - depth * 0.5 - 0.03)));
                    x += thick + 0.002 + lean * 0.3;
                }
            }
        }
        self.small = false;
        let lamp = at(a, 14.7, SILL + 3.9);
        self.add(&s.brass, &tube(&[at(a, 15.6, SILL + 3.55), at(a, 15.3, SILL + 3.95), lamp], 0.012, 8), Mat4::IDENTITY);
        self.add(&Stuff::glowing(Vec3::ONE, Vec3::new(26.0, 14.0, 5.5)), &tube(&[lamp - Vec3::Y.cross(out(a)) * 0.3, lamp + Vec3::Y.cross(out(a)) * 0.3], 0.018, 10), Mat4::IDENTITY);
        self.lamps.push((lamp - Vec3::Y * 0.08, PointLight { color: Color::rgb(1.0, 0.6, 0.28), intensity: 3.0, range: 6.5, shadows: false }));
    }

    /// A piece of somewhere, under glass.
    fn specimen(&mut self, s: &Stuffs, a: f32, seed: u32) {
        let here = facing_in(a, 15.2, SILL);
        let mut wood = Mesh::default();
        slab(&mut wood, Vec3::new(1.0, 0.1, 1.0), 0.01, Mat4::from_translation(Vec3::Y * 0.05));
        slab(&mut wood, Vec3::new(0.86, 0.72, 0.86), 0.012, Mat4::from_translation(Vec3::Y * 0.44));
        slab(&mut wood, Vec3::new(1.0, 0.06, 1.0), 0.012, Mat4::from_translation(Vec3::Y * 0.83));
        self.add(&s.walnut, &boxed(&wood), here);
        let mut edges = Mesh::default();
        let (half, low, high) = (0.42, 0.87, 1.72);
        for x in [-half, half] {
            for z in [-half, half] {
                slab(&mut edges, Vec3::new(0.014, high - low, 0.014), 0.002, Mat4::from_translation(Vec3::new(x, (low + high) * 0.5, z)));
            }
            for y in [low, high] {
                slab(&mut edges, Vec3::new(0.014, 0.014, half * 2.0), 0.002, Mat4::from_translation(Vec3::new(x, y, 0.0)));
                slab(&mut edges, Vec3::new(half * 2.0, 0.014, 0.014), 0.002, Mat4::from_translation(Vec3::new(0.0, y, x)));
            }
        }
        self.add(&s.brass, &boxed(&edges), here);
        let mut panes = Mesh::default();
        let tall = (high - low) * 0.5;
        for (n, u) in [(Vec3::X, Vec3::NEG_Z), (Vec3::NEG_X, Vec3::Z), (Vec3::Z, Vec3::X), (Vec3::NEG_Z, Vec3::NEG_X)] {
            panes.push_quad(n * half, n, u * half, Vec3::Y * tall);
        }
        panes.push_quad(Vec3::Y * tall, Vec3::Y, Vec3::X * half, Vec3::NEG_Z * half);
        self.glass.push((here * Mat4::from_translation(Vec3::Y * (low + high) * 0.5), panes));
        // Crystals, standing in a broken stone.
        let mut dice = Dice::new(seed * 31);
        self.add(&s.iron, &boxed(&stone(4, 0.7, seed)), here * Mat4::from_translation(Vec3::Y * 1.0) * Mat4::from_scale(Vec3::new(0.56, 0.34, 0.5)));
        let tint = [Vec3::new(0.05, 0.3, 0.34), Vec3::new(0.32, 0.09, 0.3), Vec3::new(0.42, 0.2, 0.04), Vec3::new(0.1, 0.32, 0.12)][seed as usize % 4];
        let mut gem = Stuff::plain(tint, 0.1, 0.0);
        gem.material.subsurface = 0.6;
        gem.material.emissive = Color::rgb(tint.x * 0.35, tint.y * 0.35, tint.z * 0.35);
        for _ in 0..11 {
            let (tall, r) = (dice.between(0.12, 0.42), dice.between(0.018, 0.05));
            let lean = Quat::from_euler(EulerRot::YXZ, dice.between(0.0, TAU), dice.between(0.0, 0.75), 0.0);
            let crystal = turned(&[Vec2::new(r * 0.8, 0.0), Vec2::new(r, tall * 0.8), Vec2::new(0.0, tall)], 0.0, TAU, 6);
            let mut flat = Mesh::default();
            for t in crystal.indices.as_chunks::<3>().0 {
                let [p, q, r] = t.map(|i| Vec3::from(crystal.vertices[i as usize].position));
                let n = (q - p).cross(r - p).normalize_or(Vec3::Y);
                let first = vertex(&mut flat, p, n, Vec2::ZERO);
                vertex(&mut flat, q, n, Vec2::ZERO);
                vertex(&mut flat, r, n, Vec2::ZERO);
                flat.indices.extend([first, first + 1, first + 2]);
            }
            self.add(&gem, &flat, here * Mat4::from_rotation_translation(lean, Vec3::new(dice.between(-0.08, 0.08), 1.06, dice.between(-0.08, 0.08))));
        }
        self.lamps.push(((here * Vec3::new(0.0, high + 0.35, 0.3).extend(1.0)).truncate(), PointLight { color: Color::rgb(1.0, 0.82, 0.62), intensity: 1.8, range: 3.6, shadows: false }));
    }

    /// Pipes that climb the wall, with their valves.
    fn pipes(&mut self, s: &Stuffs, a: f32, dice: &mut Dice) {
        for k in 0..7 {
            let side = (k as f32 - 3.0) * 0.3;
            let r = [0.05, 0.085, 0.04, 0.11, 0.045, 0.07, 0.05][k];
            let end = dice.between(0.5, 0.85);
            let place = |t: f32| {
                let h = hull(t);
                along_hull(a + side / h.x.max(4.0), t, 0.16 + r).0
            };
            let points: Vec<Vec3> = (0..=40).map(|i| place(0.005 + end * i as f32 / 40.0)).collect();
            let stuff = if k % 3 == 1 { &s.bronze } else { &s.brass };
            self.add(stuff, &tube(&points, r, 14), Mat4::IDENTITY);
            for t in [0.08, 0.2, 0.34, 0.5] {
                if t < end {
                    let (p, q) = (place(t), place(t + 0.008));
                    self.add(&s.bronze, &tube(&[p, q], r * 1.35, 14), Mat4::IDENTITY);
                }
            }
            if k % 2 == 1 {
                let p = place(0.115) - out(a) * (r + 0.16);
                let turn = Quat::from_rotation_y(a) * Quat::from_rotation_x(PI * 0.5);
                self.add(&s.iron, &hoop(0.12, 0.013, 32, 8), Mat4::from_rotation_translation(turn, p));
                for q in 0..2 {
                    let d = turn * (out(q as f32 * PI * 0.5 + 0.4) * 0.12);
                    self.add(&s.iron, &tube(&[p - d, p + d], 0.008, 8), Mat4::IDENTITY);
                }
                self.add(&s.brass, &tube(&[p, p + out(a) * 0.2], 0.016, 10), Mat4::IDENTITY);
            }
        }
    }

    /// Lanterns on every other rib, and the lamps under the gallery.
    fn lanterns(&mut self, s: &Stuffs) {
        for i in (0..RIBS).step_by(2) {
            let a = bay(i) + PI / RIBS as f32;
            let p = at(a, 14.75, 3.55);
            let bracket: Vec<Vec3> = (0..=12)
                .map(|k| {
                    let t = k as f32 / 12.0;
                    at(a, 16.0 - 1.25 * t, 3.55 + 0.42 + 0.2 * (t * PI).sin())
                })
                .collect();
            self.add(&s.bronze, &tube(&bracket, 0.028, 10), Mat4::IDENTITY);
            self.add(&s.brass, &tube(&[p + Vec3::Y * 0.42, p + Vec3::Y * 0.25], 0.012, 8), Mat4::IDENTITY);
            for k in 0..3 {
                self.add(&s.brass, &hoop(0.225, 0.007, 40, 6), Mat4::from_rotation_translation(Quat::from_rotation_y(PI * k as f32 / 3.0) * Quat::from_rotation_x(PI * 0.5), p));
            }
            self.add(&s.brass, &hoop(0.225, 0.009, 40, 6), Mat4::from_translation(p));
            self.add(&s.brass, &turned(&[(0.1, 0.2), (0.06, 0.25), (0.0, 0.27)].map(Vec2::from), 0.0, TAU, 24), Mat4::from_translation(p));
            self.add(&Stuff::glowing(Vec3::ONE, Vec3::new(13.0, 7.2, 3.1)), &moved(&ball(3), Mat4::from_scale(Vec3::splat(0.165))), Mat4::from_translation(p));
            self.lamps.push((p - out(a) * 0.3, PointLight { color: Color::rgb(1.0, 0.68, 0.4), intensity: 7.0, range: 13.0, shadows: false }));
        }
    }

    /// Works the light out: a few seconds on every core.
    pub fn light(&self) -> RoomLight {
        let grid = ProbeGrid::new(Vec3::new(-16.8, -1.5, -36.3), Vec3::new(16.8, 14.0, -0.3), 1.5);
        let mut bake = RoomBake::new(grid, MIDDLE + Vec3::Y * 3.2, (14.5, 7.5));
        for part in &self.parts {
            let e = part.stuff.material.emissive;
            // The small bright bulbs are lamps of their own below: counted once.
            let glow = if e.to_vec3().max_element() > 5.0 { Color::BLACK } else { Color::rgb(e.r, e.g, e.b) };
            let c = part.stuff.color;
            // Metal gives back what falls on it as a colour too, in a mirror's way.
            bake.add(&part.mesh, Mat4::IDENTITY, Color::rgb(c.x, c.y, c.z), glow);
        }
        for (at, lamp) in &self.lamps {
            bake.lamps.push(BakeLamp { position: *at, light: lamp.color.to_vec3() * lamp.intensity, range: lamp.range, cone: None });
        }
        let heart = heart_light();
        bake.lamps.push(BakeLamp { position: LAMP, light: heart.color.to_vec3() * heart.intensity, range: heart.range, cone: None });
        bake.bake()
    }

    /// Puts it in the world.
    pub fn stand(self, commands: &mut Commands, meshes: &mut Assets<Mesh>, stuffs: &Stuffs) {
        for part in self.parts {
            let mesh = meshes.add(part.stuff.on(&part.mesh));
            let mut made = commands.spawn((Transform::IDENTITY, Mesh3d(mesh), part.stuff.material, Within::Room));
            if let Some(name) = part.surface {
                made.insert(Surface::new(name));
            }
            if part.small {
                made.insert(mira::render::NotShadowCaster);
            }
        }
        for (at, light) in self.lamps {
            commands.spawn((Transform::from_translation(at), light, Within::Room, Lit(light.intensity)));
        }
        for (at, mesh) in self.glass {
            let (scale, turn, place) = at.to_scale_rotation_translation();
            let _ = scale;
            commands.spawn((Transform::from_translation(place).with_rotation(turn), Glass { dust: 0.15, ripple: 0.05, ..Glass::new(meshes.add(mesh)) }, Within::Room));
        }
        orrery(commands, meshes, stuffs);
        let mut material = Stuff::glowing(Vec3::ZERO, Vec3::ONE).material;
        let way = out(bay(LOOKOUT));
        material.emissive = Color::rgb(way.x, 0.0, way.z);
        // Out of the way: there is none of it but on a voyage.
        commands.spawn((Transform::from_xyz(0.0, -500.0, 0.0), Mesh3d(meshes.add(veil())), material, Surface::new("parallax::yonder"), Within::Room, Yonder, mira::render::NotShadowCaster));
    }
}

/// Close round the outside of the lookout's glass, all of it: what one sees of space on the way
/// is drawn on this, and between voyages it is not there and the outside is seen.
fn veil() -> Mesh {
    let window = window();
    let mut mesh = sheet(48, 32, |u, v| {
        let (a, b) = (bay(LOOKOUT) + (0.5 - u) * TAU, (v - 0.5) * PI);
        ((out(a) * b.cos() + Vec3::Y * b.sin()) * (BUBBLE + 0.05), Vec2::new(u, v))
    });
    let kept: Vec<u32> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|corners| {
            corners.iter().any(|&i| {
                let p = Vec3::from(mesh.vertices[i as usize].position);
                p.dot(window.way) > window.wall - 0.2 && p.y + EYE > window.floor
            })
        })
        .flatten()
        .copied()
        .collect();
    mesh.indices = kept;
    mesh
}

/// Where the hull is met by the ball that the lookout's glass is part of: a place on that rim,
/// so far round it.
fn rim(turn: f32) -> Vec3 {
    let middle = lookout();
    let side = Vec3::Y.cross(out(bay(LOOKOUT)));
    let mut p = middle + (side * turn.cos() + Vec3::Y * turn.sin()) * (BUBBLE - 0.03);
    for _ in 0..6 {
        let h = p.y.clamp(-1.0, 13.0);
        let sin = ((h + 1.5) / 16.0).clamp(-0.99, 0.99);
        let r = RADIUS * (1.0 - sin * sin).sqrt().powf(0.9);
        let flat = (p - MIDDLE).with_y(0.0).normalize();
        let on = MIDDLE + flat * r + Vec3::Y * p.y;
        // Kept as far from its middle as the glass is.
        p = middle + (on - middle).normalize() * (BUBBLE - 0.03);
    }
    p
}

/// The lookout as the engine knows it: through its glass the outside is seen, as through the
/// door. Its edges are behind the bronze of the frame and the sill.
pub fn window() -> Porthole {
    let middle = lookout();
    let ring: Vec<Vec3> = (0..64).map(|k| rim(TAU * k as f32 / 64.0) - middle).collect();
    let heart = ring.iter().sum::<Vec3>() / ring.len() as f32;
    let way = (0..64).map(|k| (ring[(k + 1) % 64] - heart).cross(ring[k] - heart)).sum::<Vec3>().normalize();
    let way = if way.dot(out(bay(LOOKOUT))) < 0.0 { -way } else { way };
    let wall = heart.dot(way);
    let hole = ring.iter().map(|p| p.distance(way * wall)).fold(0.0, f32::max);
    Porthole { middle, radius: BUBBLE + 0.1, way, wall: wall - 0.1, hole: hole + 0.15, floor: GALLERY - 0.12, ledge: 1.9 }
}

fn heart_light() -> PointLight {
    PointLight { color: Color::rgb(1.0, 0.9, 0.76), intensity: 44.0, range: 34.0, shadows: true }
}

/// The middle of the lookout.
pub fn lookout() -> Vec3 {
    at(bay(LOOKOUT), AWAY, EYE)
}

/// A block bent round the middle: from one distance to another, one height to another and one
/// angle to another.
fn sector(r: (f32, f32), y: (f32, f32), a: (f32, f32)) -> Mesh {
    let mut mesh = Mesh::default();
    let steps = 16u32;
    let mut face = |p: &dyn Fn(f32) -> (Vec3, Vec3, Vec3)| {
        let first = mesh.vertices.len() as u32;
        for k in 0..=steps {
            let (from, to, n) = p(a.0 + (a.1 - a.0) * k as f32 / steps as f32);
            vertex(&mut mesh, from, n, Vec2::ZERO);
            vertex(&mut mesh, to, n, Vec2::ZERO);
        }
        let turns = {
            let q = |i: u32| Vec3::from(mesh.vertices[(first + i) as usize].position);
            (q(1) - q(0)).cross(q(2) - q(0)).dot(Vec3::from(mesh.vertices[first as usize].normal)) < 0.0
        };
        for k in 0..steps {
            let v = first + k * 2;
            mesh.indices.extend(if turns { [v, v + 2, v + 1, v + 1, v + 2, v + 3] } else { [v, v + 1, v + 2, v + 1, v + 3, v + 2] });
        }
    };
    face(&|a| (at(a, r.0, y.1), at(a, r.1, y.1), Vec3::Y));
    face(&|a| (at(a, r.0, y.0), at(a, r.1, y.0), Vec3::NEG_Y));
    face(&|a| (at(a, r.0, y.0), at(a, r.0, y.1), -out(a)));
    face(&|a| (at(a, r.1, y.0), at(a, r.1, y.1), out(a)));
    for (a, turn) in [(a.0, -1.0), (a.1, 1.0)] {
        let n = Vec3::new(a.cos(), 0.0, -a.sin()) * turn;
        mesh.push_quad(at(a, (r.0 + r.1) * 0.5, (y.0 + y.1) * 0.5), n, out(a) * (r.1 - r.0) * 0.5 * -turn, Vec3::Y * (y.1 - y.0) * 0.5);
    }
    mesh
}

/// The worlds in brass rings over the water, and the rod they hang from.
fn orrery(commands: &mut Commands, meshes: &mut Assets<Mesh>, s: &Stuffs) {
    let put = |commands: &mut Commands, meshes: &mut Assets<Mesh>, stuff: &Stuff, mesh: &Mesh, at: Transform, parent: Option<Entity>| -> Entity {
        let id = commands.spawn((at, Mesh3d(meshes.add(stuff.on(mesh))), stuff.material, Within::Room)).id();
        if let Some(parent) = parent {
            commands.entity(id).insert(Parent(parent));
        }
        id
    };
    let top = hull(1.0).y - 0.4;
    let rings = [5.1, 4.15, 3.25, 2.4, 1.6];
    // The rod, and the fork that holds the outermost ring at both sides.
    let mut rod = tapered(&[(Vec3::Y * top, 0.09), (Vec3::Y * (top - 0.6), 0.05), (Vec3::Y * (LAMP.y + rings[0] + 0.45), 0.05), (Vec3::Y * (LAMP.y + rings[0] + 0.3), 0.13), (Vec3::Y * (LAMP.y + rings[0]), 0.1)], 24, false);
    rod.append(&ball(3), Mat4::from_translation(Vec3::Y * (LAMP.y + rings[0] + 0.32)) * Mat4::from_scale(Vec3::splat(0.17)));
    put(commands, meshes, &s.brass, &rod, Transform::from_translation(MIDDLE), None);
    let core = commands.spawn((Transform::from_translation(LAMP), Heart)).id();
    let lamp = commands.spawn((Transform::from_translation(LAMP), heart_light(), Within::Room, Lit(heart_light().intensity))).id();
    let _ = lamp;

    // Each ring turns on pins in the one outside it.
    let mut outer = core;
    let mut dice = Dice::new(41);
    let upright = Mat4::from_rotation_x(PI * 0.5);
    for (i, r) in rings.iter().enumerate() {
        let start = Quat::from_euler(EulerRot::YXZ, if i == 0 { 0.35 } else { dice.between(-0.6, 0.6) }, 0.0, if i == 0 { 0.0 } else { dice.between(0.25, 0.6) });
        // The first hangs from its top and turns about the upright; the next, about pins at
        // its sides, and so on in turn.
        let axis = if i % 2 == 0 { Vec3::Y } else { Vec3::X };
        let mut mesh = Mesh::default();
        // Flat bands on edge, engraved.
        let line: Vec<_> = (0..=128)
            .map(|k| {
                let a = -TAU * k as f32 / 128.0;
                let o = Vec3::new(a.cos(), a.sin(), 0.0);
                (o * *r, Vec3::Z, o)
            })
            .collect();
        let thick = 0.035 + 0.008 * (5 - i) as f32;
        mesh.append(&swept(&line, &bar(0.1 + 0.02 * (5 - i) as f32, thick, 0.008)), Mat4::IDENTITY);
        for k in 0..72 {
            let q = Quat::from_rotation_z(TAU * k as f32 / 72.0);
            slab(&mut mesh, Vec3::new(0.008, thick + 0.008, if k % 6 == 0 { 0.1 } else { 0.05 }), 0.0, Mat4::from_rotation_translation(q, q * Vec3::Y * *r));
        }
        for d in [axis, -axis] {
            mesh.append(&tube(&[d * (*r - 0.12), d * (*r + 0.95).min(if i == 0 { *r + 0.1 } else { rings[i - 1] })], 0.022, 12), Mat4::IDENTITY);
            mesh.append(&ball(2), Mat4::from_translation(d * *r) * Mat4::from_scale(Vec3::splat(0.075)));
        }
        let ring = put(commands, meshes, &s.brass, &boxed(&mesh), Transform::IDENTITY.with_rotation(start), Some(outer));
        commands.entity(ring).insert(Turning { axis, rate: [0.045, -0.07, 0.1, -0.14, 0.2][i], start });
        // A world on it.
        let a = dice.between(0.6, 2.4) + PI * (i % 2) as f32;
        let place = Vec3::new(a.cos(), a.sin(), 0.0) * *r;
        let size = [0.42, 0.24, 0.31, 0.16, 0.12][i];
        let kind = [7, 4, 3, 5, 8][i];
        let world = commands.spawn((Transform::from_translation(place).with_scale(Vec3::splat(size)), Mesh3d(meshes.add(world_ball(5))), globe_material(kind), Surface::new("parallax::globe"), Within::Room, Parent(ring))).id();
        commands.entity(world).insert(Turning { axis: Vec3::new(0.2, 1.0, 0.1).normalize(), rate: 0.35, start: Quat::IDENTITY });
        outer = ring;
        let _ = upright;
    }
    // The lamp in its cage.
    let glow = Stuff::glowing(Vec3::ONE, Vec3::new(22.0, 14.5, 7.6));
    let bulb = commands.spawn((Transform::IDENTITY.with_scale(Vec3::splat(0.42)), Mesh3d(meshes.add(ball(4))), glow.material, Surface::new("parallax::sun"), Within::Room, Parent(core), mira::render::NotShadowCaster)).id();
    let _ = bulb;
    let mut cage = Mesh::default();
    for k in 0..4 {
        cage.append(&hoop(0.62, 0.012, 56, 8), Mat4::from_rotation_y(PI * k as f32 / 4.0) * upright);
    }
    cage.append(&hoop(0.62, 0.02, 56, 8), Mat4::IDENTITY);
    let cage_id = commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(s.brass.on(&cage))), s.brass.material, Within::Room, Parent(core), mira::render::NotShadowCaster)).id();
    commands.entity(cage_id).insert(Turning { axis: Vec3::Y, rate: -0.3, start: Quat::IDENTITY });

    // The globe over the desk, in a gimbal.
    commands.spawn((Transform::from_translation(GLOBE).with_scale(Vec3::splat(0.4)), Mesh3d(meshes.add(world_ball(6))), globe_material(1), Surface::new("parallax::globe"), Within::Room, Globe, Turning { axis: Vec3::Y, rate: 0.12, start: Quat::IDENTITY }));
    let mut gimbal = hoop(0.5, 0.012, 72, 10);
    gimbal.append(&hoop(0.55, 0.014, 72, 10), upright);
    for d in [Vec3::X, Vec3::NEG_X] {
        gimbal.append(&tube(&[d * 0.49, d * 0.57], 0.012, 10), Mat4::IDENTITY);
    }
    let start = Quat::from_rotation_x(0.4);
    commands.spawn((Transform::from_translation(GLOBE).with_rotation(start), Mesh3d(meshes.add(s.brass.on(&boxed(&gimbal)))), s.brass.material, Within::Room));
}

/// A ball that tells `globe.wgsl` where on it each place is.
fn world_ball(splits: u32) -> Mesh {
    let mut mesh = ball(splits);
    for v in &mut mesh.vertices {
        v.color = v.position.map(|c| c * 0.5 + 0.5);
    }
    mesh
}

/// What `globe.wgsl` draws a world by: which it is.
pub fn globe_material(kind: u32) -> Material {
    Material { color: Color::WHITE, emissive: Color::rgb(0.3, 0.2, 0.25), roughness: 0.6, metallic: 0.0, flow: Vec2::new(kind as f32, 0.0), ..Default::default() }
}

/// A place on the plane as its distance from the middle and its angle from the door's, 0 to a turn.
fn round_from(p: Vec2) -> (f32, f32) {
    let q = p - Vec2::new(MIDDLE.x, MIDDLE.z);
    (q.length(), q.x.atan2(q.y).rem_euclid(TAU))
}

/// How high the stair is at an angle, as a slope that touches every nosing.
fn ramp(a: f32) -> f32 {
    SILL + ((a - FOOT) / TURN).clamp(0.0, (TREADS + 1) as f32) * RISER
}

/// Where a stretch of a ring is: how far outside it a place is; less than nought within.
fn stretch((r, a): (f32, f32), far: (f32, f32), from: f32, to: f32) -> f32 {
    let along = (from - a).max(a - to) * r;
    let d = Vec2::new((far.0 - r).max(r - far.1), along);
    d.max(Vec2::ZERO).length() + d.max_element().min(0.0)
}

/// The highest floor at a place that is no more than a step above one's feet.
pub fn floor(p: Vec2, y: f32) -> f32 {
    let (r, a) = round_from(p);
    let most = y + crate::motion::STEP;
    let from_desk = p.distance(Vec2::new(PLATFORM.x, PLATFORM.z));
    let look = p.distance(Vec2::new(lookout().x, lookout().z)) < 2.1;
    // From the top down.
    if GALLERY <= most && (r > BRINK - 0.02 || look || stretch((r, a), STAIR, TOP, LANDING) < 0.0) {
        return GALLERY;
    }
    if stretch((r, a), STAIR, FOOT, TOP) < 0.0 {
        let tread = SILL + (((a - FOOT) / TURN).floor() + 1.0).clamp(1.0, TREADS as f32) * RISER;
        if tread <= most {
            return tread;
        }
    }
    if r > EDGE || from_desk < 2.3 || (p.x.abs() < 1.4 && p.y > PLATFORM.z) || p.y > -4.5 {
        return SILL;
    }
    // Down the steps, and wading.
    let step = ((EDGE - r) / 1.05).floor() + 1.0;
    if step <= 4.0 { SILL - 0.45 * step } else { WATER - 0.28 }
}

/// On the stair: the middle of the tread that is under a place, and how far apart treads are.
pub fn tread(p: Vec2, y: f32) -> Option<(Vec2, f32)> {
    let (r, a) = round_from(p);
    if stretch((r, a), (STAIR.0 - 0.1, STAIR.1), FOOT - 0.004, TOP) > 0.0 || (ramp(a) - y).abs() > 0.75 {
        return None;
    }
    let k = ((a - FOOT) / TURN).floor().clamp(0.0, TREADS as f32 - 1.0);
    let q = at(FOOT + (k + 0.46) * TURN, r.clamp(STAIR.0 + 0.16, STAIR.1 - 0.16), 0.0);
    Some((Vec2::new(q.x, q.z), r * TURN))
}

/// How far outside where one may walk a place is, for feet at a height; less than nought within.
pub fn bump(p: Vec2, y: f32) -> f32 {
    let (r, a) = round_from(p);
    let box_ = |low: Vec2, high: Vec2| {
        let d = ((p - (low + high) * 0.5).abs() - (high - low) * 0.5).max(Vec2::splat(-9.0));
        d.max(Vec2::ZERO).length() + d.x.max(d.y).min(0.0)
    };
    let mut best = f32::MAX;
    if y > GALLERY - 0.5 {
        let post = Vec2::new(lookout().x, lookout().z);
        let gallery = (BRINK + 0.37 - r).max(r - 14.2);
        best = best.min(gallery).min(p.distance(post) - 1.6).min(stretch((r, a), (STAIR.0 + 0.3, 13.9), TOP - 0.03, LANDING - 0.027));
    }
    if (ramp(a) - y).abs() < 0.7 {
        best = best.min(stretch((r, a), (STAIR.0 + 0.32, STAIR.1 - 0.32), FOOT - 0.09, TOP + 0.05));
    }
    if (SILL - 0.3..SILL + 1.6).contains(&y) {
        let mut ring = (EDGE + 0.6 - r).max(r - 14.45);
        // The stair is in the way where one would knock one's head on it.
        let low = FOOT + (1.95 / RISER) * TURN;
        ring = ring.max(-stretch((r, a), (STAIR.0 - 0.24, STAIR.1 + 0.24), FOOT - 0.006, low + 0.02));
        let way = box_(Vec2::new(-0.58, -7.2), Vec2::new(0.58, 1.0)).min(box_(Vec2::new(-0.85, -7.2), Vec2::new(0.85, -4.2)));
        let causeway = box_(Vec2::new(-0.92, PLATFORM.z - 0.2), Vec2::new(0.92, -4.6));
        let platform = p.distance(Vec2::new(PLATFORM.x, PLATFORM.z)) - 1.12;
        best = best.min(ring).min(way).min(causeway).min(platform);
    }
    if y < SILL - 0.2 {
        // The steps down to the water, and in it; not through the legs of the causeway.
        let desk = p.distance(Vec2::new(PLATFORM.x, PLATFORM.z));
        best = best.min((r - EDGE + 0.3).max(0.85 - desk).max(if p.y > PLATFORM.z { 1.5 - p.x.abs() } else { -9.0 }));
    }
    best
}

/// How far a place in the hall is from what stands round it: for the camera. Less than nought
/// is in a wall.
pub fn clear(p: Vec3) -> f32 {
    let up = p.y - SILL;
    let (r, a) = round_from(Vec2::new(p.x, p.z));
    let floor = if r > EDGE { up - 0.03 } else { p.y - (SILL - (EDGE - r) * 0.45).max(WATER) };
    let mut hall = hollow(p).min(floor).min(13.6 - p.y);
    // Over the causeway and the platform one is over their floor.
    if (p.x.abs() < 1.5 && p.z > PLATFORM.z && p.z < -7.5) || Vec2::new(p.x - PLATFORM.x, p.z - PLATFORM.z).length() < 2.35 {
        hall = hall.min((up - 0.03).abs());
    }
    // The gallery's floor, the stair and the desk.
    let look = lookout();
    if r > BRINK - 0.05 || stretch((r, a), STAIR, TOP, LANDING) < 0.0 {
        hall = hall.min((p.y - GALLERY + 0.12).abs() - 0.16);
    } else if stretch((r, a), STAIR, FOOT, TOP) < 0.0 {
        hall = hall.min((p.y - ramp(a) + 0.02).abs() - 0.12);
    }
    let desk = Vec2::new(p.x - PLATFORM.x, p.z - PLATFORM.z);
    if desk.y < 0.6 && (1.45..2.15).contains(&desk.length()) {
        hall = hall.min(up - 1.2);
    }
    let bubble = (BUBBLE - 0.1 - p.distance(look)).min(p.y - GALLERY - 0.03);
    passage_in(p).min(up - 0.03).max(hall).max(bubble)
}

/// How far within the way in from the door a place is.
fn passage_in(p: Vec3) -> f32 {
    (0.86 - p.x.abs()).min(2.46 - p.y + SILL).min(p.z + 3.9).min(0.3 - p.z)
}

/// How far within the hull, less its ribs.
fn hollow(p: Vec3) -> f32 {
    let r = Vec2::new(p.x - MIDDLE.x, p.z - MIDDLE.z).length();
    let sin = ((p.y + 1.5) / 16.0).clamp(-0.999, 0.999);
    RADIUS * (1.0 - sin * sin).sqrt().powf(0.9) - 0.6 - r
}

/// How far the middle of a body in the air is from what it can't go through. Floors are not in
/// it: one comes down on those.
pub fn solid(middle: Vec3) -> f32 {
    [-0.6, 0.0, 0.6]
        .map(|up| {
            let p = middle + Vec3::Y * up;
            let (r, a) = round_from(Vec2::new(p.x, p.z));
            let look = p.distance(lookout());
            let mut free = hollow(p).min(13.4 - p.y).max(BUBBLE - 0.12 - look).max(passage_in(p));
            // From beneath, the balcony and the stair; the orrery; the desk.
            let slab = |top: f32| (top - 0.3 - p.y).max(p.y - top - 0.24);
            if up > 0.0 || p.y < GALLERY - 0.3 {
                let ring = (BRINK - r).min(stretch((r, a), STAIR, TOP, LANDING));
                free = free.min(ring.max(slab(GALLERY)));
                let stair = stretch((r, a), STAIR, FOOT, TOP);
                free = free.min(stair.max(slab(ramp(a))));
            }
            free = free.min(p.distance(LAMP) - 5.35);
            let desk = Vec2::new(p.x - PLATFORM.x, p.z - PLATFORM.z);
            if desk.y < 0.6 {
                free = free.min((1.5 - desk.length()).max(desk.length() - 2.1).max(up_from_deck(p) - 1.15));
            }
            free - 0.29
        })
        .into_iter()
        .fold(f32::MAX, f32::min)
}

fn up_from_deck(p: Vec3) -> f32 {
    p.y - SILL
}

/// The hall's own shaders.
pub const SHADERS: [(&str, &str); 7] = [("parallax::screen", include_str!("screen.wgsl")), ("parallax::yonder", include_str!("yonder.wgsl")), ("parallax::between", include_str!("between.wgsl")), ("parallax::stars", include_str!("stars.wgsl")), ("parallax::chart", include_str!("chart.wgsl")), ("parallax::globe", include_str!("globe.wgsl")), ("parallax::sun", include_str!("sun.wgsl"))];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hall_lies_behind_its_door() {
        for i in 0..=100 {
            let h = hull(i as f32 / 100.0);
            assert!(MIDDLE.z + h.x < -2.0, "the hull at {h} comes out of the doorway");
        }
        assert!((hull(1.0).x - LENS).abs() < 0.25, "{}", hull(1.0));
    }

    #[test]
    fn one_can_walk_from_the_door_to_the_desk_and_round_the_ring() {
        let mut p = Vec2::new(0.0, 0.2);
        while p.y > PLATFORM.z {
            assert!(bump(p, SILL) < 0.0, "stopped at {p}");
            p.y -= 0.05;
        }
        assert!(bump(Vec2::new(0.0, PLATFORM.z - 1.6), SILL) > 0.0, "the desk is in the way");
        assert!(bump(Vec2::new(4.0, -12.0), SILL) > 0.0, "over the rail");
        let round = (0..400).filter(|i| bump({ let q = at(TAU * *i as f32 / 400.0, 13.3, 0.0); Vec2::new(q.x, q.z) }, SILL) > 0.0).count();
        assert!(round < 40, "{round} of 400");
    }

    /// Whichever way one looks, from anywhere one can get to, there is the hall, or a way out of
    /// it that the engine knows to show the outside by; never a gap between them, where the sky
    /// of the place would stand in pieces beside something else. And on a voyage nothing at all of
    /// the place left behind is seen past what the lookout shows then.
    #[test]
    fn every_line_of_sight_meets_the_hall_or_leaves_by_an_opening() {
        use mira::physics::{Iso, Shape, TriMesh};
        let hall = Hall::make(&Stuffs::plain());
        let solid = |meshes: &[&Mesh]| {
            let mut all = Mesh::default();
            meshes.iter().for_each(|mesh| all.append(mesh, Mat4::IDENTITY));
            Shape::TriMesh(std::sync::Arc::new(TriMesh::from_mesh(&all)))
        };
        let walls = solid(&hall.parts.iter().map(|part| &part.mesh).collect::<Vec<_>>());
        let veil = solid(&[&veil()]);
        let look = lookout();
        let still = Iso::new(Vec3::ZERO, Quat::IDENTITY);
        let door = crate::case::passage();
        let room = mira::render::Passage { eye: mira::render::Space::Room, ..door };
        let way = out(bay(LOOKOUT));
        let eyes = [
            look + Vec3::Y * 0.2,
            look + way * 1.7 - Vec3::Y * 0.4,
            look - way * 0.7 + Vec3::Y * 1.2,
            look + Vec3::new(1.3, -0.9, 0.6),
            look + Vec3::Y * 2.2,
            look - way * 2.6,
            MIDDLE + Vec3::new(-6.0, 9.0, 5.0),
            MIDDLE + Vec3::new(3.0, 11.5, 0.0),
            Vec3::new(0.0, 1.9, -4.5),
            Vec3::new(-9.0, 1.7, -14.0),
        ];
        let (mut through, mut gaps) = (0, vec![]);
        for eye in eyes {
            for i in 0..6000 {
                // Evenly over all the ways there are.
                let y = 1.0 - 2.0 * (i as f32 + 0.5) / 6000.0;
                let d = (out(0.1234 + i as f32 * 2.399_963_2) * (1.0 - y * y).sqrt() + Vec3::Y * y).normalize();
                let met = walls.ray(&still, eye, d, 200.0).map_or(200.0, |(t, _)| t);
                if met < 200.0 {
                    continue;
                }
                if !room.sees(eye, eye + d * 200.0, mira::render::Space::Outside) {
                    gaps.push((eye, d));
                } else if let Some(gone) = room.window.exit(eye, eye + d * 200.0) {
                    through += 1;
                    let hung = veil.ray(&Iso::new(look, Quat::IDENTITY), eye, d, gone * 200.0);
                    assert!(hung.is_some(), "on a voyage the place left is seen from {eye} toward {d}");
                }
            }
        }
        assert!(through > 5000, "{through} went out by the glass");
        assert!(gaps.is_empty(), "{} lines leave by no opening: {:?}", gaps.len(), &gaps[..gaps.len().min(6)]);
    }

    /// From the deck up every tread to the balcony, round it, and out into the lookout; and at no
    /// place is there nothing underfoot.
    #[test]
    fn one_can_climb_to_the_lookout() {
        let mut path = vec![];
        for i in 0..=60 {
            let a = FOOT - 0.08 + (TOP + 0.05 - FOOT + 0.08) * i as f32 / 60.0;
            path.push(at(a, 12.7, 0.0));
        }
        path.extend((1..=8).map(|i| at(TOP + 0.05, 12.7 + i as f32 / 8.0 * 1.2, 0.0)));
        path.extend((0..=60).map(|i| at(TOP + 0.05 + (bay(LOOKOUT) - TOP - 0.05) * i as f32 / 60.0, 13.9, 0.0)));
        path.extend((0..=20).map(|i| at(bay(LOOKOUT), 13.9 + i as f32 / 20.0 * 2.6, 0.0)));
        let mut y = SILL;
        for pair in path.windows(2) {
            for k in 0..10 {
                let q = pair[0].lerp(pair[1], k as f32 / 10.0);
                let p = Vec2::new(q.x, q.z);
                assert!(bump(p, y) < 0.0, "stopped at {p}, {y} up");
                let next = floor(p, y);
                assert!((next - y).abs() < 0.21, "from {y} to {next} at {p}");
                y = next;
            }
        }
        assert!((y - GALLERY).abs() < 1e-3, "{y}");
    }

    /// Whatever keys are held, on foot and in the air, one stays in the hall, over a floor, and
    /// out of what is solid.
    #[test]
    fn nobody_leaves_through_a_wall() {
        use crate::motion::{Ground, Traveller, Wish};
        let ground = Ground {
            floor: &|p, y| if p.y > -3.5 { SILL } else { floor(p, y) },
            free: &|p, y| (-bump(p, y)).min(-0.42 - p.y),
            clear: &|p| solid(p).min(-0.42 - p.z),
            tread: &|p, y| if p.y < -4.0 { tread(p, y) } else { None },
            water: &|_| None,
        };
        let (mut high, mut looked, mut waded) = (0.0f32, false, false);
        for seed in 0..12 {
            let mut dice = Dice::new(seed + 1);
            let mut who = Traveller::new(Vec3::new(0.0, SILL, -5.2), PI);
            for _ in 0..160 {
                let a = dice.unit() * TAU;
                let wish = Wish { go: if dice.unit() < 0.15 { Vec2::ZERO } else { Vec2::new(a.sin(), a.cos()) }, run: dice.unit() < 0.6, leap: dice.unit() < 0.35, rise: if dice.unit() < 0.45 { 1.0 } else if dice.unit() < 0.6 { -1.0 } else { 0.0 }, in_at: false };
                for i in 0..(dice.between(0.3, 2.0) * 40.0) as usize {
                    who.step(1.0 / 40.0, Wish { leap: wish.leap && i == 0, ..wish }, &ground);
                    let p = who.at;
                    let within = hollow(p + Vec3::Y).max(BUBBLE - (p + Vec3::Y).distance(lookout())).max(passage_in(p + Vec3::Y));
                    assert!(within > -0.05 && p.y > WATER - 0.4 && p.y < 13.0, "seed {seed}: out of the hall: {}", who.tell());
                    assert!(p.y > floor(Vec2::new(p.x, p.z), p.y) - 0.5, "seed {seed}: under the floor: {}", who.tell());
                    high = high.max(p.y);
                    looked |= (p + Vec3::Y * 1.4).distance(lookout()) < 1.2;
                    waded |= p.y < WATER;
                }
                assert!(who.pose(1.0 / 40.0).iter().all(|m| m.is_finite()), "{}", who.tell());
            }
        }
        assert!(high > 9.0 && looked && waded, "it was not all tried: {high} up, lookout {looked}, water {waded}");
    }
}
