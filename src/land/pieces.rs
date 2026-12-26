//! Ground in square pieces round whoever looks: fine ones near, in the very triangles things
//! stand on, and coarser the further off, each twice the size of the last with the same number
//! of squares. A piece too coarse for where it is, is swapped for its four quarters once all
//! four are made, and not before, so there is never a hole.
//!
//! Nothing here knows what shape the ground is or how it is drawn. [`mesh`] cuts any height into
//! a piece, and [`Pieces`] says which pieces there should be, and keeps whatever was made of
//! each. [`Cut`] is every number there is to it.

use std::collections::{HashMap, HashSet};

use glam::{IVec2, Vec2, Vec3};

use crate::render::{Mesh, Vertex};

/// How ground is cut into pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// How wide the finest squares are, in metres.
    pub step: f32,
    /// Squares along each side of a piece, however large it is.
    pub squares: i32,
    /// For each size, how near a place must be to be drawn finer than that size draws it, in
    /// metres. The first, the finest, has nothing finer.
    pub nearer_than: Vec<f32>,
    /// Ground is made out to here.
    pub reach: f32,
    /// How many pieces are made at once, and how many are taken in each frame.
    pub making: usize,
    pub taken_a_frame: usize,
    /// How far the skirt round a piece dips at the least: this, and this part of a square. Pieces
    /// of different fineness do not meet exactly, and it covers the crack.
    pub skirt: (f32, f32),
    /// For how many frames a piece is kept that nothing has wanted.
    pub kept_for: u64,
}

impl Default for Cut {
    /// Squares of 2 m, in pieces from 128 m a side to 2048 m, out to 2.6 km.
    fn default() -> Self {
        Self { step: 2.0, squares: 64, nearer_than: vec![0.0, 120.0, 270.0, 560.0, 1200.0], reach: 2600.0, making: 10, taken_a_frame: 3, skirt: (0.1, 0.03), kept_for: 240 }
    }
}

impl Cut {
    /// Out to `reach`, with squares of `step`, and so many sizes that few of the largest are
    /// needed. `fine` is how small a square looks before it is made: 1 as [`Cut::default`] has
    /// it, 2 for squares half that size in the eye.
    pub fn out_to(reach: f32, step: f32, fine: f32) -> Self {
        let like = Self::default();
        let size = step * like.squares as f32;
        // In pieces of their own size: a piece is cut finer when nearer than its quarters are wide.
        let mut nearer_than = vec![0.0];
        while nearer_than.len() < 12 && size * (1 << (nearer_than.len() - 1)) as f32 * 1.2 < reach {
            let half = size * (1 << (nearer_than.len() - 1)) as f32;
            nearer_than.push(half * fine);
        }
        Self { step, nearer_than, reach, ..like }
    }

    pub fn levels(&self) -> u32 {
        self.nearer_than.len() as u32
    }
}

/// One piece: how many times it is twice the finest size, and where it is, counted in its own
/// size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub level: u32,
    pub at: IVec2,
}

impl Piece {
    pub fn step(self, cut: &Cut) -> f32 {
        cut.step * (1u32 << self.level) as f32
    }

    pub fn size(self, cut: &Cut) -> f32 {
        self.step(cut) * cut.squares as f32
    }

    pub fn corner(self, cut: &Cut) -> Vec2 {
        self.at.as_vec2() * self.size(cut)
    }

    fn quarters(self) -> [Piece; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| Piece { level: self.level - 1, at: self.at * 2 + IVec2::new(x, y) })
    }

    /// How far a place is from the nearest of it.
    pub fn away(self, cut: &Cut, from: Vec2) -> f32 {
        let (low, high) = (self.corner(cut), self.corner(cut) + self.size(cut));
        (from - from.clamp(low, high)).length()
    }
}

/// What a corner of the ground is drawn with, besides where it is.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    /// Which way it faces.
    pub up: Vec3,
    pub color: [f32; 3],
    pub uv: [f32; 2],
}

/// The number of the corner `i` along X and `j` along Z in a piece's mesh, from nought to
/// [`Cut::squares`]; the skirt's are one before and one after.
pub fn corner(cut: &Cut, i: i32, j: i32) -> usize {
    ((j + 1) * (cut.squares + 3) + i + 1) as usize
}

/// A piece's surface, its corner at the origin, with its skirt. `height` is asked about places
/// in metres, always the same ones for a corner that pieces share; `paint` about a place and its
/// height, and which way the ground faces there by the squares round it.
pub fn mesh(piece: Piece, cut: &Cut, height: &dyn Fn(Vec2) -> f32, paint: &dyn Fn(Vec3, Vec3) -> Paint) -> Mesh {
    let (step, last) = (piece.step(cut), cut.squares);
    // Counted from the world's middle, not this piece's corner, so that every piece has the same
    // number for the same place.
    let place = |i: f32, j: f32| ((piece.at * last).as_vec2() + Vec2::new(i, j)) * step;
    // One row more all round, for which way the surface faces at the edge, and for the skirt.
    let side = last + 3;
    let heights: Vec<f32> = (0..side * side).map(|n| height(place((n % side - 1) as f32, (n / side - 1) as f32))).collect();
    let at = |i: i32, j: i32| heights[corner(cut, i, j)];

    // How far the ground of the next size finer, or the next two coarser, strays from this along
    // the edges.
    let mut strays = 0.0f32;
    for edge in 0..4 {
        let along = |n: i32| match edge {
            0 => (n, 0),
            1 => (n, last),
            2 => (0, n),
            _ => (last, n),
        };
        let high = |n: i32| at(along(n).0, along(n).1);
        for n in 0..last {
            if piece.level > 0 {
                let ((i, j), (k, l)) = (along(n), along(n + 1));
                let between = height(place((i + k) as f32 * 0.5, (j + l) as f32 * 0.5));
                strays = strays.max((between - (high(n) + high(n + 1)) * 0.5).abs());
            }
            for wide in [2, 4] {
                let from = n / wide * wide;
                if from + wide <= last {
                    let part = (n - from) as f32 / wide as f32;
                    strays = strays.max((high(n) - high(from) * (1.0 - part) - high(from + wide) * part).abs());
                }
            }
        }
    }
    let deep = cut.skirt.0 + step * cut.skirt.1 + strays * 1.3;

    // The skirt goes on from the edge for one square more, dipping below the ground as it goes. A
    // piece beside this one covers it, but for where that one lies lower: there it is a short
    // slope from one to the other, which is lit as the ground is, where a hem hanging straight
    // down would show as a dark line.
    let mut mesh = Mesh::default();
    mesh.vertices.reserve((side * side) as usize);
    mesh.indices.reserve(((side - 1) * (side - 1) * 6) as usize);
    for j in -1..=last + 1 {
        for i in -1..=last + 1 {
            let (k, l) = (i.clamp(0, last), j.clamp(0, last));
            if (k, l) != (i, j) {
                // As the edge beside it is, once that is there.
                mesh.vertices.push(Vertex::new(Vec3::new(i as f32 * step, at(i, j) - deep, j as f32 * step), Vec3::Y, Vec2::ZERO));
                continue;
            }
            let up = Vec3::new(at(i - 1, j) - at(i + 1, j), 2.0 * step, at(i, j - 1) - at(i, j + 1)).normalize();
            let over = place(i as f32, j as f32);
            let paint = paint(Vec3::new(over.x, at(i, j), over.y), up);
            let mut vertex = Vertex::new(Vec3::new(i as f32 * step, at(i, j), j as f32 * step), paint.up, paint.uv.into());
            vertex.color = paint.color;
            mesh.vertices.push(vertex);
        }
    }
    for j in -1..=last + 1 {
        for i in -1..=last + 1 {
            let beside = corner(cut, i.clamp(0, last), j.clamp(0, last));
            if beside != corner(cut, i, j) {
                mesh.vertices[corner(cut, i, j)] = Vertex { position: mesh.vertices[corner(cut, i, j)].position, ..mesh.vertices[beside] };
            }
        }
    }
    for j in -1..=last {
        for i in -1..=last {
            let [a, b, c, d] = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].map(|(i, j)| corner(cut, i, j) as u32);
            // Cut from the far X corner to the far Z corner, as `physics::Field` is.
            mesh.indices.extend([a, c, b, b, c, d]);
        }
    }
    mesh
}

/// Somewhere the ground is wanted fine: a place, and how high over the ground it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub at: Vec2,
    pub up: f32,
}

struct Kept<T> {
    made: T,
    /// The frame it was last wanted on.
    wanted: u64,
}

/// Every piece of a stretch of ground there is, and what was made of each.
pub struct Pieces<T> {
    cut: Cut,
    kept: HashMap<Piece, Kept<T>>,
    making: HashSet<Piece>,
    /// Whether everything wanted has been made at least once.
    ready: bool,
    frame: u64,
}

/// What there is to do for the pieces in a frame.
pub struct Round<T> {
    /// Those to draw, and no others: over every place that is near, one and only one.
    pub draw: Vec<Piece>,
    /// Those to begin making, the most wanted first.
    pub make: Vec<Piece>,
    /// Those that are let go of.
    pub gone: Vec<(Piece, T)>,
}

impl<T> Pieces<T> {
    pub fn new(cut: Cut) -> Self {
        Self { cut, kept: HashMap::new(), making: HashSet::new(), ready: false, frame: 0 }
    }

    pub fn cut(&self) -> &Cut {
        &self.cut
    }

    /// Whether everything that is wanted has been there at once since it was begun.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Has [`ready`](Self::ready) wait for all of it once more, for one who is about to be put
    /// somewhere else.
    pub fn begin_again(&mut self) {
        self.ready = false;
    }

    /// How many are being made.
    pub fn making(&self) -> usize {
        self.making.len()
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub fn get(&self, piece: Piece) -> Option<&T> {
        self.kept.get(&piece).map(|kept| &kept.made)
    }

    pub fn get_mut(&mut self, piece: Piece) -> Option<&mut T> {
        self.kept.get_mut(&piece).map(|kept| &mut kept.made)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Piece, &T)> {
        self.kept.iter().map(|(piece, kept)| (*piece, &kept.made))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Piece, &mut T)> {
        self.kept.iter_mut().map(|(piece, kept)| (*piece, &mut kept.made))
    }

    /// Takes in one that was asked for. What comes back is what was there in its place.
    pub fn came(&mut self, piece: Piece, made: T) -> Option<T> {
        self.making.remove(&piece);
        self.kept.insert(piece, Kept { made, wanted: self.frame }).map(|old| old.made)
    }

    /// Lets go of all of it.
    pub fn into_all(self) -> impl Iterator<Item = (Piece, T)> {
        self.kept.into_iter().map(|(piece, kept)| (piece, kept.made))
    }

    /// How far a piece is from the nearest of those who look.
    fn distance(&self, piece: Piece, eyes: &[Eye]) -> f32 {
        eyes.iter().map(|eye| piece.away(&self.cut, eye.at).hypot(eye.up.max(0.0) * 0.8)).fold(f32::INFINITY, f32::min)
    }

    /// The pieces to draw, largest cut into quarters wherever it is near and the quarters
    /// are made. Adds to `wants` what should be made and is not.
    fn choose(&self, piece: Piece, eyes: &[Eye], draw: &mut Vec<Piece>, wants: &mut Vec<(f32, Piece)>, touched: &mut Vec<Piece>) -> bool {
        let away = self.distance(piece, eyes);
        let made = self.kept.contains_key(&piece);
        touched.push(piece);
        if piece.level > 0 && away < self.cut.nearer_than[piece.level as usize] {
            let from = draw.len();
            let mut whole = true;
            for quarter in piece.quarters() {
                whole &= self.choose(quarter, eyes, draw, wants, touched);
            }
            if whole {
                // Made too, when there is nothing else to do: it is what will be drawn once
                // this is left behind.
                if !made {
                    wants.push((away + self.cut.reach * 2.0, piece));
                }
                return true;
            }
            // Some of it is still being made: this stands in for all four until it is.
            draw.truncate(from);
            if made {
                draw.push(piece);
                return true;
            }
            // Not made either, so its own sort is wanted first, the largest before the rest: it is
            // there sooner.
            wants.push((away - self.cut.reach * (2 + piece.level) as f32, piece));
            return false;
        }
        if made {
            draw.push(piece);
            return true;
        }
        wants.push((away, piece));
        // Four quarters left from when it was near will do until it is made.
        if piece.level > 0 && piece.quarters().iter().all(|quarter| self.kept.contains_key(quarter)) {
            draw.extend(piece.quarters());
            touched.extend(piece.quarters());
            return true;
        }
        false
    }

    /// One frame's round of it, for those who look. Quick: the work is the caller's to hand to
    /// others.
    pub fn round(&mut self, eyes: &[Eye]) -> Round<T> {
        self.frame += 1;
        let level = self.cut.levels() - 1;
        let size = Piece { level, at: IVec2::ZERO }.size(&self.cut);
        let mut tops = HashSet::new();
        for eye in eyes {
            let low = ((eye.at - self.cut.reach) / size).floor().as_ivec2();
            let high = ((eye.at + self.cut.reach) / size).floor().as_ivec2();
            tops.extend((low.y..=high.y).flat_map(|y| (low.x..=high.x).map(move |x| Piece { level, at: IVec2::new(x, y) })).filter(|piece| piece.away(&self.cut, eye.at) < self.cut.reach));
        }
        let (mut draw, mut wants, mut touched) = (Vec::new(), Vec::new(), Vec::new());
        for piece in tops {
            self.choose(piece, eyes, &mut draw, &mut wants, &mut touched);
        }
        for piece in &touched {
            if let Some(kept) = self.kept.get_mut(piece) {
                kept.wanted = self.frame;
            }
        }
        // Those that will be wanted once this is left behind are not waited for.
        if !eyes.is_empty() && wants.iter().all(|(away, _)| *away >= self.cut.reach * 2.0) {
            self.ready = true;
        }
        // The nearest first, and no more at once than leaves the threads free for a frame.
        wants.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut make = Vec::new();
        for (_, piece) in wants {
            if self.making.len() >= self.cut.making {
                break;
            }
            if self.making.insert(piece) {
                make.push(piece);
            }
        }
        let old: Vec<Piece> = self.kept.iter().filter(|(_, kept)| kept.wanted + self.cut.kept_for < self.frame).map(|(piece, _)| *piece).collect();
        let gone = old.into_iter().filter_map(|piece| self.kept.remove(&piece).map(|kept| (piece, kept.made))).collect();
        Round { draw, make, gone }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{noise::{fractal2, Dice}, physics::Field};

    fn high(p: Vec2) -> f32 {
        fractal2(p / 90.0, 0, 4, 0.5, 4) * 30.0
    }

    fn plain(_: Vec3, up: Vec3) -> Paint {
        Paint { up, color: [1.0; 3], uv: [0.0; 2] }
    }

    fn cut(piece: Piece) -> Mesh {
        mesh(piece, &Cut::default(), &high, &plain)
    }

    /// How high a mesh is over a place, and which way that triangle faces.
    fn over(mesh: &Mesh, x: f32, z: f32) -> Option<(f32, Vec3)> {
        mesh.indices.as_chunks::<3>().0.iter().find_map(|triangle| {
            let [a, b, c] = triangle.map(|n| Vec3::from(mesh.vertices[n as usize].position));
            let normal = (b - a).cross(c - a);
            if normal.y <= 1e-3 {
                return None;
            }
            let side = |p: Vec3, q: Vec3| (q.z - p.z) * (x - p.x) - (q.x - p.x) * (z - p.z);
            let inside = side(a, b) >= -1e-3 && side(b, c) >= -1e-3 && side(c, a) >= -1e-3;
            inside.then(|| (a.y - (normal.x * (x - a.x) + normal.z * (z - a.z)) / normal.y, normal.normalize()))
        })
    }

    #[test]
    fn the_finest_pieces_are_the_ground_that_is_stood_on() {
        let field = Field::new(2.0, high);
        let mut dice = Dice::new(1);
        for at in [IVec2::ZERO, IVec2::new(-3, 2), IVec2::new(91, -40)] {
            let piece = Piece { level: 0, at };
            let (mesh, corner) = (cut(piece), piece.corner(&Cut::default()));
            for _ in 0..400 {
                let (x, z) = (dice.between(0.0, 128.0), dice.between(0.0, 128.0));
                let (high, up) = over(&mesh, x, z).expect("no hole in a piece");
                let (want, faces) = field.at(corner + Vec2::new(x, z));
                assert!((high - want).abs() < 0.004, "{high} drawn and {want} stood on, at {x} {z} in {at}");
                assert!(up.dot(faces) > 0.999);
            }
        }
    }

    #[test]
    fn pieces_that_meet_agree_along_the_edge() {
        let (one, two) = (cut(Piece { level: 0, at: IVec2::new(4, -7) }), cut(Piece { level: 0, at: IVec2::new(5, -7) }));
        for j in 0..65 {
            let (p, q) = (one.vertices[corner(&Cut::default(), 64, j)], two.vertices[corner(&Cut::default(), 0, j)]);
            assert_eq!((p.position[1], p.normal), (q.position[1], q.normal));
        }
    }

    #[test]
    fn a_skirt_covers_the_crack_beside_a_piece_of_another_size() {
        let rules = Cut::default();
        for coarser in [0, 1, 2] {
            for level in coarser.max(1)..5 {
                // The fine one's far Z edge lies along the first of the coarse one's near edge.
                let coarse = Piece { level, at: IVec2::new(1, -2) };
                let fine = Piece { level: level - coarser, at: IVec2::new(1 << coarser, (-2 << coarser) - 1) };
                let (a, b) = (cut(coarse), cut(fine));
                // How far below the ground a skirt has gone by its end.
                let dips = |mesh: &Mesh, piece: Piece| high(piece.corner(&rules) + Vec2::new(5.0, -1.0) * piece.step(&rules)) - mesh.vertices[corner(&rules, 5, -1)].position[1];
                let deep = [dips(&a, coarse), dips(&b, fine)];
                for n in 0..=64 {
                    let own = b.vertices[corner(&rules, n, 64)].position;
                    let x = (own[0] + fine.corner(&rules).x - coarse.corner(&rules).x) / coarse.step(&rules);
                    let (i, part) = (x.floor() as i32, x.fract());
                    let along = |i: i32| a.vertices[corner(&rules, i.min(64), 0)].position[1];
                    let gap = own[1] - (along(i) * (1.0 - part) + along(i + 1) * part);
                    // Where the finer one is higher its own skirt covers it; where the coarser one
                    // is, the coarser one's.
                    assert!(gap < deep[1] && (coarser > 1 || -gap < deep[0]), "a crack of {gap} at level {level}: {deep:?}");
                }
            }
        }
    }

    #[test]
    fn a_skirt_lies_under_the_piece_beside_it() {
        let rules = Cut::default();
        for level in 0..5 {
            let one = cut(Piece { level, at: IVec2::new(3, 3) });
            let two = cut(Piece { level, at: IVec2::new(4, 3) });
            for j in 0..=64 {
                let (skirt, ground) = (one.vertices[corner(&rules, 65, j)].position[1], two.vertices[corner(&rules, 1, j)].position[1]);
                assert!(skirt < ground - 0.1, "{skirt} {ground}");
            }
        }
    }

    #[test]
    fn every_triangle_faces_up() {
        let mesh = cut(Piece { level: 2, at: IVec2::new(-1, 1) });
        assert_eq!(mesh.indices.len(), 66 * 66 * 6);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|n| Vec3::from(mesh.vertices[n as usize].position));
            assert!((b - a).cross(c - a).y > 0.5, "{a} {b} {c}");
        }
    }

    #[test]
    fn a_long_way_out_takes_few_large_pieces() {
        for (reach, step, fine) in [(6000.0, 2.0, 1.0), (6000.0, 2.0, 2.0), (300.0, 0.5, 1.0), (50_000.0, 4.0, 1.4), (100.0, 2.0, 1.0)] {
            let cut = Cut::out_to(reach, step, fine);
            assert!(cut.nearer_than.windows(2).all(|two| two[0] < two[1]) && cut.nearer_than[0] == 0.0);
            let mut pieces = Pieces::new(cut);
            for _ in 0..4000 {
                for piece in pieces.round(&[Eye { at: Vec2::new(33.0, -7.0), up: 2.0 }]).make {
                    pieces.came(piece, ());
                }
                if pieces.ready() {
                    break;
                }
            }
            assert!(pieces.ready());
            let drawn = pieces.round(&[Eye { at: Vec2::new(33.0, -7.0), up: 2.0 }]).draw.len();
            assert!(drawn < 90.0f32.max(130.0 * fine * fine) as usize, "{drawn} drawn out to {reach} at {fine}");
        }
    }

    /// Whether each of some places near is drawn once and once only.
    fn covered(cut: &Cut, draw: &[Piece], round: Vec2, dice: &mut Dice) {
        for _ in 0..60 {
            let way = Vec2::from_angle(dice.between(0.0, std::f32::consts::TAU)) * dice.unit().sqrt() * cut.reach * 0.999;
            let place = round + way;
            let over = draw.iter().filter(|piece| ((place / piece.size(cut)).floor().as_ivec2()) == piece.at).count();
            assert_eq!(over, 1, "{over} pieces over {place}");
        }
    }

    #[test]
    fn every_place_near_is_drawn_once_whoever_moves_and_however_slowly_pieces_come() {
        let cut = Cut::out_to(5000.0, 2.0, 1.3);
        // How fast, how high up, and how many frames a piece takes with how many made at once.
        for (speed, up, wait) in [(35.0, 2.0, 2), (100.0, 80.0, 2), (100.0, 5.0, 12), (0.0, 1.0, 1)] {
            let mut pieces = Pieces::new(cut.clone());
            let mut dice = Dice::new(7);
            let mut waiting: Vec<(u32, Piece)> = Vec::new();
            let mut most = 0;
            for frame in 0..3000u32 {
                let at = Vec2::new(10.0, 200.0) + Vec2::new(0.6, 0.8) * frame as f32 * speed / 60.0;
                let round = pieces.round(&[Eye { at, up }]);
                if pieces.ready() {
                    covered(&cut, &round.draw, at, &mut dice);
                    if wait < 5 {
                        let under = round.draw.iter().find(|piece| piece.away(&cut, at) == 0.0).unwrap();
                        assert_eq!(under.level, 0, "coarse ground under one on frame {frame}");
                    }
                }
                waiting.extend(round.make.into_iter().map(|piece| (frame + wait, piece)));
                let come: Vec<Piece> = waiting.iter().filter(|(when, _)| *when <= frame).map(|(_, piece)| *piece).take(cut.taken_a_frame).collect();
                waiting.retain(|(_, piece)| !come.contains(piece));
                for piece in come {
                    pieces.came(piece, ());
                }
                most = most.max(pieces.len());
            }
            assert!(pieces.ready() && most < 420, "{most} pieces kept at {speed} m/s");
        }
    }

    #[test]
    fn two_who_look_from_far_apart_both_have_ground() {
        let cut = Cut::out_to(1500.0, 2.0, 1.0);
        let mut pieces = Pieces::new(cut.clone());
        let eyes = [Eye { at: Vec2::ZERO, up: 1.0 }, Eye { at: Vec2::new(9000.0, 0.0), up: 1.0 }];
        while !pieces.ready() {
            for piece in pieces.round(&eyes).make {
                pieces.came(piece, ());
            }
        }
        let draw = pieces.round(&eyes).draw;
        let mut dice = Dice::new(2);
        eyes.iter().for_each(|eye| covered(&cut, &draw, eye.at, &mut dice));
    }

    #[test]
    fn one_who_is_put_far_away_can_wait_for_the_ground_there() {
        let mut pieces = Pieces::new(Cut::default());
        let mut wait = |at: Vec2| {
            for round in 0.. {
                let make = pieces.round(&[Eye { at, up: 1.0 }]).make;
                assert_eq!(pieces.making(), make.len());
                for piece in make {
                    pieces.came(piece, ());
                }
                if pieces.ready() {
                    pieces.begin_again();
                    return round;
                }
            }
            0
        };
        assert!(wait(Vec2::ZERO) > 3 && wait(Vec2::ZERO) == 0 && wait(Vec2::splat(20_000.0)) > 3);
    }

    /// Drives the choosing by hand with three pieces a round, from nothing.
    #[test]
    fn there_is_ground_everywhere_near_from_the_first_piece_made() {
        let mut pieces = Pieces::new(Cut::default());
        let eyes = [Eye { at: Vec2::new(130.0, -900.0), up: 0.0 }, Eye { at: Vec2::new(130.0, -880.0), up: 6.0 }];
        let top = Piece { level: 4, at: IVec2::new(0, -1) };
        for round in 0.. {
            let (mut draw, mut wants, mut touched) = (Vec::new(), Vec::new(), Vec::new());
            let whole = pieces.choose(top, &eyes, &mut draw, &mut wants, &mut touched);
            let rules = Cut::default();
            if whole {
                // Drawn over once and once only, whatever is still being made.
                let area: f32 = draw.iter().map(|piece| piece.size(&rules) * piece.size(&rules)).sum();
                assert!((area / (top.size(&rules) * top.size(&rules)) - 1.0).abs() < 1e-3, "{area}");
            }
            assert!(whole || round == 0, "one piece is enough");
            if wants.is_empty() {
                let under = draw.iter().find(|piece| piece.away(&rules, eyes[0].at) == 0.0).unwrap();
                assert_eq!(under.level, 0);
                assert!(draw.iter().all(|piece| piece.level == 0 || piece.away(&rules, eyes[0].at) > 119.0));
                break;
            }
            wants.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, piece) in wants.into_iter().take(3) {
                pieces.came(piece, ());
            }
            assert!(round < 200, "never done");
        }
    }
}
