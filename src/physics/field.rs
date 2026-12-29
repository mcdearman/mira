//! Ground that is worked out and not stored: a height for every place, cut into the same
//! triangles it is drawn in, solid all the way down and without an edge.
//!
//! Nothing has to be there before something can stand on it. The heights near whatever asks are
//! worked out as they are asked for and kept a while, sixteen squares by sixteen at a time, so
//! that a car is as well off a hundred kilometres from here the moment it is put there as one
//! that has stood still.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, PoisonError, RwLock,
    },
};

use glam::{IVec2, Vec2, Vec3};

use super::{
    collide::{closest_on_triangle, reduce, Manifold, MARGIN},
    shape::{Iso, Shape},
};

/// Squares along each side of what is worked out at once.
pub const BLOCK: i32 = 16;
/// How many of those are kept: 32 by 32 of them, a kilometre each way where a square is 2 m.
const MOST_BLOCKS: usize = 1024;
/// However deep in the ground a thing is, it is pushed out as if it were no deeper than this, in
/// metres: one that the ground was changed over climbs out, and is not fired out.
const DEEPEST: f32 = 0.5;
/// How far from its middle the ground goes on being asked for, in metres. A number is no good for
/// telling one place from the next long before that, and what is flung further is over this one.
const FURTHEST: f32 = 5e8;
/// How many squares out from its middle a ball is looked for against the ground.
const WIDEST: f32 = 48.0;
/// How many squares a ray is followed over before it is taken to meet none: 16 km of them where a
/// square is 2 m. One that runs level just over the ground would go on for ever.
const MOST_CROSSED: usize = 8192;

/// The nearest place there is any ground to ask for.
pub(crate) fn within_reach(place: Vec2) -> Vec2 {
    place.clamp(Vec2::splat(-FURTHEST), Vec2::splat(FURTHEST))
}

/// Heights at the corners of squares, worked out once.
pub struct Block {
    heights: Vec<f32>,
    /// The highest of them.
    high: f32,
    used: AtomicU64,
}

impl Block {
    /// The height at a corner, counted from the block's own.
    pub fn at(&self, x: i32, z: i32) -> f32 {
        self.heights[(z * (BLOCK + 1) + x) as usize]
    }
}

/// Ground whose height is a function of the place: see the module. `Shape::Field` is made of
/// one. It can be put somewhere, and is never turned.
pub struct Field {
    step: f32,
    height: Box<dyn Fn(Vec2) -> f32 + Send + Sync>,
    /// None of it is higher than this.
    most: f32,
    /// If it is only a layer, how high what it lies on is, and none where there is none of it.
    #[allow(clippy::type_complexity)]
    lies_on: Option<Box<dyn Fn(Vec2) -> Option<f32> + Send + Sync>>,
    blocks: RwLock<HashMap<IVec2, Arc<Block>>>,
    clock: AtomicU64,
}

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Field {{ step: {} }}", self.step)
    }
}

/// One square of the ground: where its first corner is and how high its four are.
struct Square {
    corner: Vec2,
    step: f32,
    /// At the corner, along X, along Z, and at the far corner.
    high: [f32; 4],
}

impl Square {
    /// Its two triangles, cut from the far X corner to the far Z corner, facing up.
    fn triangles(&self) -> [[Vec3; 3]; 2] {
        let at = |x: f32, z: f32, n: usize| Vec3::new(self.corner.x + x, self.high[n], self.corner.y + z);
        let (a, b, c, d) = (at(0.0, 0.0, 0), at(self.step, 0.0, 1), at(0.0, self.step, 2), at(self.step, self.step, 3));
        [[a, c, b], [b, c, d]]
    }

    /// The height at a place in it, given as parts of its sides, on the triangle asked for: the
    /// one with its first corner, or the one across from it.
    fn high(&self, u: f32, v: f32, far: bool) -> f32 {
        let [a, b, c, d] = self.high;
        if far { d + (c - d) * (1.0 - u) + (b - d) * (1.0 - v) } else { a + (b - a) * u + (c - a) * v }
    }

    /// Which way that triangle faces.
    fn up(&self, far: bool) -> Vec3 {
        let [a, b, c, d] = self.high;
        (if far { Vec3::new(c - d, self.step, b - d) } else { Vec3::new(a - b, self.step, a - c) }).normalize()
    }
}

impl Field {
    /// Ground as high as `height` says, in metres, cut into squares `step` metres wide. What
    /// comes back as no number is taken as nought.
    pub fn new(step: f32, height: impl Fn(Vec2) -> f32 + Send + Sync + 'static) -> Self {
        let step = if step.is_finite() { step.clamp(0.01, 1e4) } else { 1.0 };
        Self { step, height: Box::new(height), most: f32::INFINITY, lies_on: None, blocks: RwLock::default(), clock: AtomicU64::new(0) }
    }

    /// Says that none of it is higher than this, so that a ray that has risen past it is done.
    pub fn no_higher_than(mut self, most: f32) -> Self {
        self.most = most;
        self
    }

    /// Says that it is only a layer on something that is so high, as a bank of earth is on a floor,
    /// and where there is none of it: what is lower than that floor is beneath it and not in it.
    pub(crate) fn lying_on(mut self, height: impl Fn(Vec2) -> Option<f32> + Send + Sync + 'static) -> Self {
        self.lies_on = Some(Box::new(height));
        self
    }

    /// Whether there is any of it at a place that is on it or under it.
    fn is_at(&self, at: Vec3) -> bool {
        self.lies_on.as_ref().is_none_or(|height| height(Vec2::new(at.x, at.z)).is_some_and(|high| at.y > high - 0.05))
    }

    /// How wide its squares are, in metres.
    pub fn step(&self) -> f32 {
        self.step
    }

    /// The heights over one block, worked out if they are not there. Blocks are counted in
    /// their own size, and may be asked for from any thread, ahead of need.
    pub fn block(&self, at: IVec2) -> Arc<Block> {
        let now = self.clock.fetch_add(1, Ordering::Relaxed);
        if let Some(block) = self.blocks.read().unwrap_or_else(PoisonError::into_inner).get(&at) {
            block.used.store(now, Ordering::Relaxed);
            return block.clone();
        }
        let heights: Vec<f32> = (0..(BLOCK + 1) * (BLOCK + 1))
            .map(|n| {
                // Counted from the middle of the world and not from this block, so that a corner
                // two of them share has the same number in both.
                let corner = at * BLOCK + IVec2::new(n % (BLOCK + 1), n / (BLOCK + 1));
                let high = (self.height)(corner.as_vec2() * self.step);
                if high.is_finite() { high } else { 0.0 }
            })
            .collect();
        let high = heights.iter().copied().fold(f32::MIN, f32::max);
        let made = Arc::new(Block { heights, high, used: AtomicU64::new(now) });
        let mut blocks = self.blocks.write().unwrap_or_else(PoisonError::into_inner);
        if blocks.len() >= MOST_BLOCKS {
            // The half longest out of use goes at once, so that this is seldom done.
            let mut ages: Vec<u64> = blocks.values().map(|block| block.used.load(Ordering::Relaxed)).collect();
            let middle = ages.len() / 2;
            let old = *ages.select_nth_unstable(middle).1;
            blocks.retain(|_, block| block.used.load(Ordering::Relaxed) > old);
        }
        blocks.insert(at, made.clone());
        made
    }

    /// The height at one corner of the squares, counted from the middle.
    pub fn corner(&self, at: IVec2) -> f32 {
        let own = at.rem_euclid(IVec2::splat(BLOCK));
        self.block(at.div_euclid(IVec2::splat(BLOCK))).at(own.x, own.y)
    }

    /// The square a place is in, and where in it, as parts of its sides.
    fn square(&self, place: Vec2) -> (Square, Vec2) {
        let cells = place / self.step;
        let at = self.cell(place);
        (self.square_at(at), (cells - at.as_vec2()).clamp(Vec2::ZERO, Vec2::ONE))
    }

    /// Which square a place is in, counted from the middle.
    fn cell(&self, place: Vec2) -> IVec2 {
        (within_reach(place) / self.step).floor().clamp(Vec2::splat(-1e9), Vec2::splat(1e9)).as_ivec2()
    }

    fn square_at(&self, at: IVec2) -> Square {
        let block = self.block(at.div_euclid(IVec2::splat(BLOCK)));
        Self::square_of(&block, at, self.step)
    }

    fn square_of(block: &Block, at: IVec2, step: f32) -> Square {
        let own = at.rem_euclid(IVec2::splat(BLOCK));
        let high = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| block.at(own.x + x, own.y + z));
        Square { corner: at.as_vec2() * step, step, high }
    }

    /// How high it is at a place, and which way it faces there: on the triangles that are drawn.
    pub fn at(&self, place: Vec2) -> (f32, Vec3) {
        if !place.is_finite() {
            return (0.0, Vec3::Y);
        }
        let (square, part) = self.square(place);
        let far = part.x + part.y > 1.0;
        (square.high(part.x, part.y, far), square.up(far))
    }

    /// How high it is at a place, if there is any of it there.
    pub(crate) fn there(&self, place: Vec2) -> Option<f32> {
        let high = self.at(place).0;
        self.is_at(Vec3::new(place.x, high, place.y)).then_some(high)
    }

    /// Where a ray first comes down onto it, and which way it faces there. One that begins in
    /// the ground is met at once.
    pub(super) fn ray(&self, origin: Vec3, dir: Vec3, most: f32) -> Option<(f32, Vec3)> {
        if !origin.is_finite() || !dir.is_finite() {
            return None;
        }
        let place = |t: f32| Vec2::new(origin.x + dir.x * t, origin.z + dir.z * t);
        // From where it is low enough to meet any of it, to where it no longer is.
        let (mut from, mut until) = (0.0f32, most);
        if origin.y > self.most {
            if dir.y >= 0.0 {
                return None;
            }
            from = (self.most - origin.y) / dir.y;
        } else if dir.y > 0.0 {
            until = until.min((self.most - origin.y) / dir.y);
        }
        if from > until {
            return None;
        }
        let (high, up) = self.at(place(from));
        let mut over = (origin.y + dir.y * from - high) * up.y;
        // Begun on the ground and leaving it, it may be a hair below by rounding.
        if over < 0.0 && (over < -0.05 || dir.dot(up) <= 0.0) && self.is_at(origin + dir * from) {
            return Some((from, up));
        }
        let level = Vec2::new(dir.x, dir.z);
        let each = level.abs().recip() * self.step;
        let mut cell = self.cell(place(from));
        // Straight down, or as good as: only the one square.
        let straight = level.length() * (until - from) < 1e-6;
        let next = |cell: i32, origin: f32, dir: f32| if dir > 0.0 { ((cell + 1) as f32 * self.step - origin) / dir } else if dir < 0.0 { (cell as f32 * self.step - origin) / dir } else { f32::INFINITY };
        let mut cross = Vec2::new(next(cell.x, origin.x, dir.x), next(cell.y, origin.z, dir.z));
        let mut t = from;
        let mut held: Option<(IVec2, Arc<Block>)> = None;
        for _ in 0..MOST_CROSSED {
            let leaves = if straight { until } else { cross.min_element().clamp(t, until) };
            let which = cell.div_euclid(IVec2::splat(BLOCK));
            if held.as_ref().is_none_or(|(at, _)| *at != which) {
                held = Some((which, self.block(which)));
            }
            let block = &held.as_ref()?.1;
            if (origin.y + dir.y * t).min(origin.y + dir.y * leaves) <= block.high {
                let square = Self::square_of(block, cell, self.step);
                let part = |t: f32| ((place(t) - square.corner) / self.step).clamp(Vec2::ZERO, Vec2::ONE);
                let (a, b) = (part(t), part(leaves));
                let (sum, last) = (a.x + a.y, b.x + b.y);
                // Where it goes over the cut from one triangle to the other, if it does.
                let cut = if (sum - 1.0) * (last - 1.0) < 0.0 { t + (leaves - t) * (1.0 - sum) / (last - sum) } else { leaves };
                for (begin, end) in [(t, cut), (cut, leaves)] {
                    if end < begin || (end == begin && !straight && begin > t) {
                        continue;
                    }
                    let middle = part((begin + end) * 0.5);
                    let far = middle.x + middle.y > 1.0;
                    let above = |t: f32| {
                        let at = part(t);
                        origin.y + dir.y * t - square.high(at.x, at.y, far)
                    };
                    let (first, then) = (above(begin), above(end));
                    if then < 0.0 && over >= 0.0 {
                        let t = if first <= 0.0 { begin } else { begin + (end - begin) * first / (first - then) };
                        if self.is_at(origin + dir * t) {
                            return Some((t, square.up(far)));
                        }
                    }
                    over = then;
                }
            } else {
                over = 1.0;
            }
            if leaves >= until {
                return None;
            }
            t = leaves;
            if cross.x <= cross.y {
                cell.x += if dir.x > 0.0 { 1 } else { -1 };
                cross.x += each.x;
            } else {
                cell.y += if dir.z > 0.0 { 1 } else { -1 };
                cross.y += each.y;
            }
        }
        None
    }

    /// A ball against it: how deep, where and which way the ground faces there, for each side of
    /// the ground it touches.
    fn ball(&self, middle: Vec3, radius: f32, touch: &mut Vec<(Vec3, Vec3, f32)>) {
        let (high, up) = self.at(Vec2::new(middle.x, middle.z));
        let over = (middle.y - high) * up.y;
        if over <= 0.0 {
            if self.is_at(middle) {
                touch.push((up, middle - up * over, (radius - over).min(radius.max(DEEPEST))));
            }
            return;
        }
        let reach = radius + MARGIN;
        // Of a ball as large as a hill, the part that could be against anything.
        let wide = reach.min(self.step * WIDEST);
        let low = self.cell(Vec2::new(middle.x, middle.z) - wide);
        let far = self.cell(Vec2::new(middle.x, middle.z) + wide);
        let mut deepest = f32::MIN;
        let from = touch.len();
        let mut edges: Vec<(Vec3, Vec3, f32)> = Vec::new();
        for z in low.y..=far.y {
            for x in low.x..=far.x {
                let square = self.square_at(IVec2::new(x, z));
                if square.high.iter().copied().fold(f32::MIN, f32::max) < middle.y - reach {
                    continue;
                }
                for (n, [a, b, c]) in square.triangles().into_iter().enumerate() {
                    let on = closest_on_triangle(middle, a, b, c);
                    let (away, faces) = (middle - on, square.up(n == 1));
                    let far = away.length();
                    if radius - far < -MARGIN || far < 1e-6 || !self.is_at(on) {
                        continue;
                    }
                    // Whether it rests on the face of it, or against its edge.
                    if away.dot(faces) > far * 0.9999 {
                        deepest = deepest.max(radius - far);
                        touch.push((faces, on, radius - far));
                    } else {
                        edges.push((away / far, on, radius - far));
                    }
                }
            }
        }
        // An edge is only met where nothing beside it is met sooner: along a ridge. Anywhere else
        // it is where two triangles join, and there is nothing there to trip over.
        if let Some(edge) = edges.into_iter().max_by(|a, b| a.2.total_cmp(&b.2)).filter(|edge| edge.2 > deepest + 1e-4) {
            touch.push(edge);
        }
        // The deepest first, and one for each way the ground faces.
        touch[from..].sort_by(|a, b| b.2.total_cmp(&a.2));
    }
}

/// Every manifold between a shape and the ground at a place: from the shape to the ground.
pub(super) fn against(shape: &Shape, iso: &Iso, field: &Field, at: Vec3, out: &mut Vec<Manifold>) {
    let middle = iso.position - at;
    if !middle.is_finite() || !iso.rotation.is_finite() {
        return;
    }
    let mut touch: Vec<(Vec3, Vec3, f32)> = Vec::new();
    // How nearly two parts of the ground face one way to be met as one.
    let mut alike = 0.99;
    match shape {
        Shape::Sphere { radius } => field.ball(middle, *radius, &mut touch),
        Shape::Capsule { half_height, radius } => {
            let along = iso.rotation * Vec3::Y * *half_height;
            // Balls along it, near enough together that no part of it is missed.
            let balls = ((half_height * 2.0 / radius.max(0.05)).ceil() as i32).clamp(1, 12);
            for n in 0..=balls {
                field.ball(middle + along * (n as f32 / balls as f32 * 2.0 - 1.0), *radius, &mut touch);
            }
            alike = 0.95;
        }
        Shape::Cuboid { half } => {
            // Places all over its sides, none further apart than half of a square.
            let most = half.x * iso.rotation.mul_vec3(Vec3::X).y.abs() + half.y * iso.rotation.mul_vec3(Vec3::Y).y.abs() + half.z * iso.rotation.mul_vec3(Vec3::Z).y.abs();
            let many = (*half * 4.0 / field.step).ceil().as_ivec3().clamp(glam::IVec3::splat(2), glam::IVec3::splat(8));
            for z in 0..=many.z {
                for y in 0..=many.y {
                    for x in 0..=many.x {
                        let sides = [x == 0 || x == many.x, y == 0 || y == many.y, z == 0 || z == many.z];
                        if !sides.contains(&true) {
                            continue;
                        }
                        let part = Vec3::new(x as f32, y as f32, z as f32) / many.as_vec3() * 2.0 - 1.0;
                        let place = middle + iso.rotation * (*half * part);
                        let (high, up) = field.at(Vec2::new(place.x, place.z));
                        // None of it is that low, for all that can be told from here.
                        let depth = (high - place.y) * up.y;
                        if depth >= -MARGIN && field.is_at(place) {
                            touch.push((up, place, depth.min(DEEPEST.max(most * 0.5))));
                        }
                    }
                }
            }
        }
        Shape::Convex(hull) => {
            let lowest = hull.aabb(iso).min.y;
            for place in super::convex::hull_places(hull, iso) {
                let place = place - at;
                let (high, up) = field.at(Vec2::new(place.x, place.z));
                let depth = (high - place.y) * up.y;
                if depth >= -MARGIN && field.is_at(place) {
                    touch.push((up, place, depth.min(DEEPEST.max((iso.position.y - lowest) * 0.5))));
                }
            }
        }
        Shape::HalfSpace { .. } | Shape::TriMesh(_) | Shape::Field(_) => return,
    }
    touch.sort_by(|a, b| b.2.total_cmp(&a.2));
    let start = out.len();
    for (up, on, depth) in touch {
        match out[start..].iter_mut().find(|had| had.normal.dot(-up) > alike) {
            Some(had) => {
                if had.points.iter().all(|(point, _)| point.distance(on + at) > 0.02) {
                    had.points.push((on + at, depth));
                }
            }
            None => out.push(Manifold { normal: -up, points: vec![(on + at, depth)] }),
        }
    }
    for met in &mut out[start..] {
        reduce(&mut met.points);
    }
}
