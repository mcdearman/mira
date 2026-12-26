//! Everything that is seen but the land: the vehicles, the flag's pole, what is laid on roads
//! and what stands beside them. All of it is worked out here when the game starts; nothing is
//! loaded.
//!
//! A thing is a few [`Pieces`], each a mesh and its look, and so a draw each: what differs
//! only in colour is one mesh, coloured by its corners.

mod armour;
mod bus;
mod common;
mod farm;
pub mod gear;
mod letters;
mod patrol;
mod people;
mod shape;
mod things;
pub mod view;

use mira::prelude::*;

pub use farm::{bale, barn, fence, house, leaf_picture, leafed, silo, tree};
pub use shape::dent;
pub use things::{debris, flag_picture, flag_pole, flare, officer, pole, sign, spike_strip};

/// Meshes and how each looks, every one a draw.
pub type Pieces = Vec<(Mesh, Material)>;

/// A vehicle, about the point on the ground under the middle of its weight, facing -Z.
pub struct Car {
    /// Always four pieces, in this order: 0 the paint and what is painted on it, 1 trim,
    /// rubber and the underside, 2 the windows' glass (dark, with nothing to be seen behind
    /// it, so a broken window is this piece with another look), 3 lamps and bright metal.
    pub body: Pieces,
    /// About its hub, its axle along X and its outer face towards +X: 0 the tyre, 1 the rim.
    /// Turn it half round the upright for the left side.
    pub wheel: Pieces,
    /// The two tyres of a doubled wheel, about the middle between them.
    pub wheel_twin: Option<Pieces>,
    pub beacons: Vec<Beacon>,
    /// The faces of the lamps, right then left.
    pub lamps_front: [Vec3; 2],
    #[cfg(test)]
    pub lamps_rear: [Vec3; 2],
}

/// Where a flashing light sits on the light bar: a [`beacon_lens`] goes there, stretched to
/// `half`.
#[derive(Clone, Copy, Debug)]
pub struct Beacon {
    pub at: Vec3,
    pub half: Vec3,
    /// Red, or else blue.
    pub red: bool,
}

/// A lens for a [`Beacon`], reaching one metre each way from its middle: set its scale to the
/// beacon's `half`. It is dark until its material's `emissive` is raised.
pub fn beacon_lens(red: bool) -> (Mesh, Material) {
    let color = if red { Color::hex(0xc01218) } else { Color::hex(0x1a49d6) };
    let mut mesh = Mesh::rounded_box(Vec3::splat(2.0), 0.3);
    for v in &mut mesh.vertices {
        v.uv = [0.0; 2];
    }
    (mesh, Material { color, roughness: 0.15, ..Default::default() })
}

/// Where the gun's shots leave it, from the turret's own origin.
pub const MUZZLE: Vec3 = Vec3::new(0.0, 0.44, -1.62);
/// Where the turret goes on the armoured truck's roof.
pub const TURRET_AT: Vec3 = Vec3::new(0.0, 2.58, 0.3);
/// Where the wires are tied, from a telegraph pole's foot: its cross-arm goes along X.
pub const WIRE_AT: [Vec3; 2] = [Vec3::new(-1.02, 8.52, 0.13), Vec3::new(1.02, 8.52, 0.13)];

pub fn bus() -> Car {
    bus::build()
}
pub fn cruiser() -> Car {
    patrol::cruiser()
}
pub fn pickup() -> Car {
    patrol::pickup()
}
pub fn armour() -> Car {
    armour::build()
}
/// The hatch's ring, its shield and long gun, and someone in a helmet behind it, from the
/// waist up. It turns about Y at its origin, which goes at [`TURRET_AT`].
pub fn turret() -> Pieces {
    armour::turret()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specs::{Spec, ARMOUR, BUS, CRUISER, PICKUP};

    fn triangles(pieces: &Pieces) -> usize {
        pieces.iter().map(|(m, _)| m.indices.len() / 3).sum()
    }

    fn bounds<'a>(pieces: impl IntoIterator<Item = &'a (Mesh, Material)>) -> (Vec3, Vec3) {
        let points = pieces.into_iter().flat_map(|(m, _)| m.vertices.iter().map(|v| Vec3::from(v.position)));
        points.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)))
    }

    /// What every mesh must be to be drawn: something, finite, its corners there, its normals
    /// of length one and on the side its triangles wind to.
    fn sound(name: &str, pieces: &Pieces) {
        assert!(!pieces.is_empty(), "{name} is nothing");
        for (i, (mesh, _)) in pieces.iter().enumerate() {
            assert!(!mesh.indices.is_empty(), "{name} {i} is empty");
            assert_eq!(mesh.indices.len() % 3, 0);
            for v in &mesh.vertices {
                assert!(v.position.iter().chain(&v.uv).chain(&v.color).all(|x| x.is_finite()), "{name} {i}");
                assert!((Vec3::from(v.normal).length() - 1.0).abs() < 1e-3, "{name} {i} has a normal {:?}", v.normal);
                assert!(v.color.iter().all(|c| (0.0..=1.0).contains(c)), "{name} {i} is coloured {:?}", v.color);
            }
            assert!(mesh.indices.iter().all(|&k| (k as usize) < mesh.vertices.len()), "{name} {i}");
        }
    }

    fn agree(mesh: &Mesh) -> f32 {
        let good = mesh.indices.chunks(3).filter(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]);
            let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position));
            (q - p).cross(r - p).dot(Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal)) > 0.0
        });
        good.count() as f32 / (mesh.indices.len() / 3) as f32
    }

    fn cars() -> [(Car, Spec); 4] {
        [(bus(), BUS), (cruiser(), CRUISER), (pickup(), PICKUP), (armour(), ARMOUR)]
    }

    #[test]
    fn everything_can_be_drawn() {
        for (car, spec) in cars() {
            assert_eq!(car.body.len(), 4, "{}", spec.name);
            sound(spec.name, &car.body);
            sound(spec.name, &car.wheel);
            if let Some(twin) = &car.wheel_twin {
                sound(spec.name, twin);
            }
        }
        for (name, pieces) in things() {
            sound(&name, &pieces);
        }
    }

    fn things() -> Vec<(String, Pieces)> {
        let mut all: Vec<(String, Pieces)> = [
            ("turret", turret()), ("flag pole", flag_pole().0), ("spike strip", spike_strip()), ("flare", flare()), ("officer", officer()), ("pole", pole()),
            ("bale", bale()), ("barn", barn()), ("silo", silo()), ("house", house()), ("fence", fence()), ("sign", sign()), ("lens", vec![beacon_lens(true), beacon_lens(false)]),
        ].map(|(name, p)| (name.to_owned(), p)).into();
        for kind in 0..3 {
            all.push((format!("tree {kind}"), tree(kind, false)));
            all.push((format!("far tree {kind}"), tree(kind, true)));
        }
        all.extend(debris().into_iter().enumerate().map(|(i, p)| (format!("debris {i}"), p)));
        all
    }

    #[test]
    fn vehicles_are_the_size_the_physics_takes_them_for() {
        for (car, spec) in cars() {
            // Mirrors stand out past the paint, so across goes by the paint alone.
            let (lo, hi) = bounds(&car.body);
            let (_, paint) = bounds(&car.body[..1]);
            for (what, got, want) in [("front", lo.z, spec.front), ("back", hi.z, spec.back), ("top", hi.y, spec.height), ("bottom", lo.y, spec.clearance), ("side", paint.x, spec.width * 0.5)] {
                assert!((got - want).abs() < 0.35, "{}'s {what} is at {got}, not {want}", spec.name);
            }
            assert!(lo.y > 0.1, "{} drags on the ground", spec.name);
            for lamp in car.lamps_front {
                assert!((lamp.z - spec.front).abs() < 0.45);
            }
            for lamp in car.lamps_rear {
                assert!((lamp.z - spec.back).abs() < 0.25);
            }
        }
    }

    #[test]
    fn wheels_are_the_radius_said_and_turn_true() {
        for (car, spec) in cars() {
            for wheel in [Some(&car.wheel), car.wheel_twin.as_ref()].into_iter().flatten() {
                let (lo, hi) = bounds(wheel);
                assert!((hi.y - spec.wheel_radius).abs() < 0.01 && (lo.y + spec.wheel_radius).abs() < 0.01, "{} {lo} {hi}", spec.name);
                assert!((hi.x + lo.x).abs() < 0.05, "{} {lo} {hi}", spec.name);
            }
            let (lo, hi) = bounds(&car.wheel);
            assert!((hi.x - lo.x - spec.wheel_width).abs() < 0.03, "{} {lo} {hi}", spec.name);
            assert_eq!(car.wheel_twin.is_some(), spec.axles.iter().any(|a| a.twin));
        }
    }

    #[test]
    fn budgets_are_kept() {
        for ((car, spec), most) in cars().into_iter().zip([14_000, 9_000, 9_000, 9_000]) {
            let n = triangles(&car.body);
            println!("{} {n} + {} a wheel", spec.name, triangles(&car.wheel));
            assert!(n < most, "{} is {n} triangles", spec.name);
            assert!(triangles(&car.wheel) < 900, "{}'s wheel is {}", spec.name, triangles(&car.wheel));
        }
        for (name, pieces) in things() {
            let most = match name.as_str() {
                "barn" | "house" | "silo" | "turret" => 3000,
                n if n.starts_with("tree") => 2500,
                n if n.starts_with("far") => 150,
                "spike strip" => 2500,
                _ => 1500,
            };
            let n = triangles(&pieces);
            println!("{name} {n}");
            assert!(n < most, "{name} is {n} triangles");
        }
    }

    /// A hull's paint must face away from the line down its middle, or it is seen through.
    #[test]
    fn hulls_face_outward() {
        for (car, spec) in cars() {
            let paint = &car.body[0].0;
            assert!(agree(paint) > 0.99, "{}", spec.name);
            let (mut out, mut all) = (0.0, 0.0);
            for t in paint.indices.chunks(3) {
                let [p, q, r] = [0, 1, 2].map(|k| Vec3::from(paint.vertices[t[k] as usize].position));
                let face = (q - p).cross(r - p);
                let mid = (p + q + r) / 3.0;
                // What faces ahead or behind may stand anywhere along it: a screen, a cab's back.
                if face.normalize().z.abs() > 0.7 {
                    continue;
                }
                let spine = Vec3::new(0.0, 0.8, mid.z);
                all += face.length();
                out += if face.dot(mid - spine) > 0.0 { face.length() } else { 0.0 };
            }
            // The rest are the hidden backs of things set against the sides.
            assert!(out / all > 0.92, "{} faces out over {}", spec.name, out / all);
        }
    }

    #[test]
    fn a_dented_hull_is_still_sound_and_its_pieces_still_meet() {
        let mut car = bus();
        for (mesh, _) in &mut car.body {
            dent(mesh, Vec3::new(1.2, 1.4, 2.0), Vec3::new(-0.35, 0.0, 0.1), 1.1);
        }
        sound("a dented bus", &car.body);
        // Panels are cut fine enough for the dent to have a shape.
        let paint = &car.body[0].0;
        let moved = paint.vertices.iter().filter(|v| Vec3::from(v.position).distance(Vec3::new(1.0, 1.4, 2.05)) < 0.7).count();
        assert!(moved > 30, "{moved}");
    }

    #[test]
    fn trees_are_tree_sized_and_the_far_one_stands_where_the_near_one_did() {
        for kind in 0..3 {
            let (near, far) = (bounds(&tree(kind, false)), bounds(&tree(kind, true)));
            assert!((8.0..=13.2).contains(&near.1.y), "{kind} is {} high", near.1.y);
            assert!((near.1 - far.1).abs().max_element() < 1.3, "{kind} {near:?} {far:?}");
            assert!((near.0 - far.0).abs().max_element() < 1.3, "{kind} {near:?} {far:?}");
        }
    }

    /// Mean colour of a tree's leaves in a third of its height, by how large each triangle is.
    fn leaf_colour(tree: &Pieces, third: usize) -> Vec3 {
        let (lo, hi) = bounds(&tree[1..]);
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        let mesh = &tree[1].0;
        for t in mesh.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]);
            let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position));
            let up = ((p.y + q.y + r.y) / 3.0 - lo.y) / (hi.y - lo.y);
            if ((up * 3.0) as usize).min(2) == third {
                let size = (q - p).cross(r - p).length();
                sum += (Vec3::from(a.color) + Vec3::from(b.color) + Vec3::from(c.color)) / 3.0 * size;
                all += size;
            }
        }
        sum / all
    }

    #[test]
    fn a_far_tree_is_the_colour_of_the_near_one() {
        for kind in 0..3 {
            let (near, far) = (tree(kind, false), tree(kind, true));
            for third in 0..3 {
                let (n, f) = (leaf_colour(&near, third), leaf_colour(&far, third));
                assert!((f / n - Vec3::ONE).abs().max_element() < 0.2, "tree {kind}, third {third} up: near {n:.3}, far {f:.3}");
            }
        }
    }

    #[test]
    fn a_spray_of_leaves_is_cut_out_within_the_blade_it_is_drawn_on() {
        let p = leaf_picture();
        let (w, h) = (p.width as usize, p.height as usize);
        let solid = |x: usize, y: usize| p.data[(y * w + x) * 4 + 3] > 127;
        let mut inside = 0;
        for y in 0..h {
            for x in 0..w {
                if x >= w / 2 {
                    assert!(solid(x, y));
                } else if solid(x, y) {
                    let half = 0.23 * (y as f32 / h as f32 - 0.02) / 0.96;
                    inside += 1;
                    // A leaf tip or two may be cut.
                    assert!((x as f32 / w as f32 - 0.25).abs() < half + 0.04, "{x} {y}");
                }
            }
        }
        let part = inside as f32 / (w * h / 4) as f32;
        assert!((0.35..0.8).contains(&part), "{part} of the blade is leaves");
    }

    #[test]
    fn the_flag_has_fifty_stars_and_thirteen_stripes() {
        let flag = flag_picture();
        let (w, h) = (flag.width as usize, flag.height as usize);
        let pale = |x: usize, y: usize| flag.data[(y * w + x) * 4 + 1] > 130;
        let stripes: Vec<bool> = (0..h).map(|y| pale(w - 4, y)).collect();
        assert_eq!(stripes.windows(2).filter(|p| p[0] != p[1]).count() + 1, 13);
        assert!(!stripes[0] && !stripes[h - 1]);
        // Counts the separate white patches on the blue.
        let (fw, fh) = (w * 2 / 5 - 2, h * 7 / 13 - 2);
        let mut seen = vec![false; fw * fh];
        let mut stars = 0;
        for start in 0..fw * fh {
            if seen[start] || !pale(start % fw, start / fw) {
                continue;
            }
            stars += 1;
            let mut todo = vec![start];
            while let Some(i) = todo.pop() {
                let (x, y) = (i % fw, i / fw);
                if seen[i] || !pale(x, y) {
                    continue;
                }
                seen[i] = true;
                for (nx, ny) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x as i32 + dx, y as i32 + dy))) {
                    if nx >= 0 && ny >= 0 && nx < fw as i32 && ny < fh as i32 {
                        todo.push(ny as usize * fw + nx as usize);
                    }
                }
            }
        }
        assert_eq!(stars, 50);
    }

    #[test]
    fn small_things_are_the_size_said() {
        let (lo, hi) = bounds(&spike_strip());
        assert!((hi.x - lo.x - 7.4).abs() < 0.1 && (hi.z - lo.z - 0.35).abs() < 0.05 && hi.y < 0.09 && lo.y >= 0.0, "{lo} {hi}");
        let (lo, hi) = bounds(&bale());
        assert!((hi - lo - Vec3::new(1.2, 1.5, 1.5)).abs().max_element() < 0.05 && (hi + lo).abs().max_element() < 0.05, "{lo} {hi}");
        let (lo, hi) = bounds(&fence());
        assert!((hi.x - lo.x - 4.05).abs() < 0.1, "{lo} {hi}");
        let (_, hi) = bounds(&sign());
        assert!((hi.y - 2.3).abs() < 0.05, "{hi}");
        let (lo, hi) = bounds(&officer());
        assert!((hi.y - 1.8).abs() < 0.06 && lo.y.abs() < 0.02 && hi.x > 0.6, "{lo} {hi}");
        let (_, hi) = bounds(&pole());
        assert!((hi.y - 9.0).abs() < 0.05, "{hi}");
        let (pole, foot, top) = flag_pole();
        assert!((bounds(&pole).1.y - top.y).abs() < 0.4 && foot.z > 5.5 && foot.x.abs() > 0.8);
        // The flag's lower edge clears the bus's roof.
        assert!(foot.y + top.y - 3.38 > BUS.height + 2.0);
        assert!((bounds(&turret()).0.z - MUZZLE.z).abs() < 0.02);
    }
}
