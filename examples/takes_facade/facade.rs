//! The façade: a three-bay section of a Paris stone front, laid course by course in ashlar blocks
//! round its openings, with a balcony ledge over the shop floor and a cornice at the top; and
//! each block cut beforehand into a few convex pieces (Voronoi cells of points drawn from the
//! run's seeded random numbers), so nothing has to break while the take is baked: the pieces are
//! only let go.

use mira::{
    glam::{Quat, Vec3},
    physics::{
        convex::{box_polygons, clip_solid, Polygon},
        Aabb, ConvexHull,
    },
    sim::SimRng,
};

/// How big the section is, and how it is divided.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Bays across, each `bay` metres wide.
    pub bays: usize,
    pub bay: f32,
    /// How thick the wall is; its front face is at z = `thick / 2`, facing the street (+Z).
    pub thick: f32,
    /// The shop floor: how high, and how wide and high its openings are.
    pub ground: f32,
    pub shop: (f32, f32),
    /// The balcony ledge over it: how thick, and how far it stands out from the front.
    pub ledge: (f32, f32),
    /// The first floor: how high, and its French windows (from the ledge up).
    pub upper: f32,
    pub window: (f32, f32),
    /// The cornice: how thick, and how far out.
    pub cornice: (f32, f32),
    /// About how long and high each block is.
    pub block: (f32, f32),
    /// How many pieces each block is cut into, at least and at most.
    pub pieces: (u32, u32),
}

impl Plan {
    /// The film's façade: three bays of two metres, seven metres high.
    pub fn film() -> Self {
        Self { bays: 3, bay: 2.0, thick: 0.45, ground: 3.6, shop: (1.2, 2.8), ledge: (0.2, 0.6), upper: 3.0, window: (1.0, 2.2), cornice: (0.3, 0.35), block: (0.9, 0.45), pieces: (2, 4) }
    }

    /// One bay, lower and in bigger blocks, for tests in a debug build.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn small() -> Self {
        Self { bays: 1, bay: 2.0, thick: 0.4, ground: 2.4, shop: (1.0, 1.6), ledge: (0.2, 0.5), upper: 1.6, window: (0.8, 1.0), cornice: (0.25, 0.3), block: (1.0, 0.6), pieces: (2, 3) }
    }

    pub fn width(&self) -> f32 {
        self.bays as f32 * self.bay
    }

    pub fn height(&self) -> f32 {
        self.ground + self.ledge.0 + self.upper + self.cornice.0
    }

    /// The openings, as (x from, x to, y from, y to).
    pub fn openings(&self) -> Vec<(f32, f32, f32, f32)> {
        let left = -self.width() * 0.5;
        let above_ledge = self.ground + self.ledge.0;
        let mut out = Vec::new();
        for i in 0..self.bays {
            let middle = left + (i as f32 + 0.5) * self.bay;
            out.push((middle - self.shop.0 * 0.5, middle + self.shop.0 * 0.5, 0.0, self.shop.1));
            out.push((middle - self.window.0 * 0.5, middle + self.window.0 * 0.5, above_ledge, above_ledge + self.window.1));
        }
        out
    }

    /// Every block, as the box it fills, in the order they are laid: course by course from
    /// the bottom, left to right.
    pub fn blocks(&self) -> Vec<Aabb> {
        let (width, half_thick) = (self.width(), self.thick * 0.5);
        let left = -width * 0.5;
        // The courses: (bottom, top, how far the front stands out).
        let mut courses = Vec::new();
        let lay = |from: f32, to: f32, out: f32, courses: &mut Vec<(f32, f32, f32)>| {
            let n = ((to - from) / self.block.1).round().max(1.0) as usize;
            let high = (to - from) / n as f32;
            for k in 0..n {
                courses.push((from + k as f32 * high, from + (k + 1) as f32 * high, out));
            }
        };
        lay(0.0, self.ground, 0.0, &mut courses);
        courses.push((self.ground, self.ground + self.ledge.0, self.ledge.1));
        let top = self.ground + self.ledge.0 + self.upper;
        lay(self.ground + self.ledge.0, top, 0.0, &mut courses);
        courses.push((top, top + self.cornice.0, self.cornice.1));

        let openings = self.openings();
        let mut out = Vec::new();
        for (row, &(bottom, top, stands_out)) in courses.iter().enumerate() {
            // What of the course is wall: the whole width less the openings it crosses.
            let mut runs = vec![(left, left + width)];
            // An opening takes the courses whose middles it spans, so its head is a bed joint.
            let middle = (bottom + top) * 0.5;
            for &(x0, x1, y0, y1) in &openings {
                if y0 < middle && y1 > middle {
                    runs = runs.into_iter().flat_map(|(a, b)| [(a, b.min(x0)), (a.max(x1), b)]).filter(|(a, b)| b - a > 1e-3).collect();
                }
            }
            // Joints half a block over from the course below.
            let stagger = if row % 2 == 0 { 0.0 } else { self.block.0 * 0.5 };
            for (a, b) in runs {
                let mut cuts = vec![a];
                let mut x = left + stagger;
                while x < b {
                    if x > a + self.block.0 * 0.3 && x < b - self.block.0 * 0.3 {
                        cuts.push(x);
                    }
                    x += self.block.0;
                }
                cuts.push(b);
                for pair in cuts.windows(2) {
                    // A few millimetres between blocks side by side, so none holds another up.
                    let gap = 0.002;
                    out.push(Aabb { min: Vec3::new(pair[0] + gap, bottom, -half_thick), max: Vec3::new(pair[1] - gap, top, half_thick + stands_out) });
                }
            }
        }
        out
    }
}

/// One piece of a block: its hull about its centre of mass, and where it goes.
#[derive(Clone, Debug)]
pub struct Piece {
    pub hull: ConvexHull,
    pub at: Vec3,
    pub turn: Quat,
    /// Which block it was cut from.
    pub block: usize,
}

/// Cuts every block of the plan into pieces, drawing the cuts from `random`.
pub fn cut(plan: &Plan, random: &mut SimRng) -> Vec<Piece> {
    let mut out = Vec::new();
    for (i, block) in plan.blocks().iter().enumerate() {
        let span = plan.pieces.1.saturating_sub(plan.pieces.0) + 1;
        let count = plan.pieces.0 + (random.next_u64() % u64::from(span)) as u32;
        for (hull, at, turn) in voronoi(block, count as usize, random) {
            out.push(Piece { hull, at, turn, block: i });
        }
    }
    out
}

/// A box cut into `count` Voronoi cells of points drawn inside it, each a hull about its own
/// centre of mass, shrunk by a millimetre or so all round so that neighbours don't start pressed
/// together; and where each goes.
pub fn voronoi(block: &Aabb, count: usize, random: &mut SimRng) -> Vec<(ConvexHull, Vec3, Quat)> {
    let size = block.max - block.min;
    let mut seeds: Vec<Vec3> = Vec::with_capacity(count);
    for _ in 0..count.max(1) {
        // Inside the middle three fifths, so no cell is a sliver along a face.
        let t = Vec3::new(random.next_f32(), random.next_f32(), random.next_f32()) * 0.6 + Vec3::splat(0.2);
        seeds.push(block.min + size * t);
    }
    let mut out = Vec::new();
    for (i, &si) in seeds.iter().enumerate() {
        let mut solid: Vec<Polygon> = box_polygons(*block);
        let mut kept = true;
        for (j, &sj) in seeds.iter().enumerate() {
            if i == j || sj.distance_squared(si) < 1e-10 {
                continue;
            }
            let n = (sj - si).normalize();
            match clip_solid(&solid, n, n.dot((si + sj) * 0.5)) {
                Some((cut, _)) => solid = cut,
                None => {
                    kept = false;
                    break;
                }
            }
        }
        if !kept {
            continue;
        }
        let Some(cell) = shrunk(&solid, 0.0015) else { continue };
        let Some(hull) = ConvexHull::from_polygons(&cell) else { continue };
        if hull.volume() < 1e-5 {
            continue;
        }
        let (hull, centre, turn) = hull.centred();
        out.push((hull, centre, turn));
    }
    out
}

/// The polygons of a convex solid, each face moved in by `by` metres: the same solid, a little
/// smaller. None if that leaves too little.
fn shrunk(solid: &[Polygon], by: f32) -> Option<Vec<Polygon>> {
    let points: Vec<Vec3> = solid.iter().flat_map(|p| p.points.iter().copied()).collect();
    let middle = points.iter().sum::<Vec3>() / points.len().max(1) as f32;
    let bounds = Aabb::from_points(points.iter().copied());
    let least = (bounds.max - bounds.min).min_element();
    if least <= by * 4.0 {
        return None;
    }
    // Scaled about its middle: flat faces stay flat, and every face moves in by about `by`.
    let scale = 1.0 - 2.0 * by / least;
    Some(
        solid
            .iter()
            .map(|p| {
                let points: Vec<Vec3> = p.points.iter().map(|q| middle + (*q - middle) * scale).collect();
                Polygon { normal: p.normal, offset: p.normal.dot(points[0]), points }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blocks_leave_the_openings_open_and_fill_the_rest() {
        let plan = Plan::film();
        let blocks = plan.blocks();
        assert!(blocks.len() > 60 && blocks.len() < 120, "{} blocks", blocks.len());
        for (x0, x1, y0, y1) in plan.openings() {
            let middle = Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, 0.0);
            assert!(!blocks.iter().any(|b| b.contains(middle)), "an opening is filled");
        }
        // A point in a pier and one over an opening are in the wall.
        let pier = Vec3::new(-plan.width() * 0.5 + 0.1, 1.0, 0.0);
        let lintel = Vec3::new(0.0, plan.shop.1 + 0.3, 0.0);
        assert!(blocks.iter().any(|b| b.contains(pier)));
        assert!(blocks.iter().any(|b| b.contains(lintel)));
        // No two blocks overlap.
        for (i, a) in blocks.iter().enumerate() {
            for b in &blocks[i + 1..] {
                let overlap = (a.max.min(b.max) - a.min.max(b.min)).min_element();
                assert!(overlap <= 1e-4, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn a_block_cut_up_is_about_as_big_as_it_was() {
        let block = Aabb { min: Vec3::new(0.0, 0.0, -0.2), max: Vec3::new(0.9, 0.45, 0.2) };
        let whole = 0.9 * 0.45 * 0.4;
        let mut random = SimRng::new(11);
        for count in 2..=5 {
            let cells = voronoi(&block, count, &mut random);
            assert_eq!(cells.len(), count);
            let volume: f32 = cells.iter().map(|(hull, ..)| hull.volume()).sum();
            assert!((volume / whole - 1.0).abs() < 0.03, "{count} cells: {volume} of {whole}");
            for (hull, at, turn) in &cells {
                // Each piece is where it was cut from.
                for p in &hull.points {
                    assert!(block.expand(1e-3).contains(*at + *turn * *p));
                }
            }
        }
    }

    #[test]
    fn the_same_seed_cuts_the_same_pieces() {
        let plan = Plan::small();
        let (a, b) = (cut(&plan, &mut SimRng::new(5)), cut(&plan, &mut SimRng::new(5)));
        assert_eq!(a.len(), b.len());
        for (p, q) in a.iter().zip(&b) {
            assert_eq!((p.at, p.turn, p.block), (q.at, q.turn, q.block));
            assert_eq!(p.hull.points, q.hull.points);
        }
        let c = cut(&plan, &mut SimRng::new(6));
        assert!(a.iter().zip(&c).any(|(p, q)| p.at != q.at), "another seed cuts otherwise");
    }
}
