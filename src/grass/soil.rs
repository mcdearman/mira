//! Where grass grows and what it stands on: asked of the ground, and on a plain level of what is
//! solid there. Made and asked away from the game's own thread.

use std::{collections::HashMap, sync::Arc};

use glam::{IVec2, Vec2, Vec3};

use super::styles::{GrassStyle, Growth};
use crate::{
    ecs::Entity,
    ground::{Grounds, GroundKind, Here},
    noise::{fractal2, smoothstep},
    physics::{Aabb, Iso, Shape},
};

/// Metres between the places that are asked.
pub(super) const STEP: f32 = 0.5;
/// Where the ground says nothing of grass and no size is given, a patch this far across.
pub(super) const BY_HAND: f32 = 40.0;
/// On what only the physics knows of, it goes no further across than this.
const WIDEST_FLOOR: f32 = 256.0;
/// How far above and below its entity a floor is looked for.
const FLOOR_RANGE: f32 = 60.0;
/// Things are found by squares of this size.
const SQUARE: f32 = 8.0;
/// Something solid within this of the ground is in the grass's way.
const CLEAR: f32 = 0.6;

/// Something solid that stays where it is.
#[derive(Clone, Debug)]
pub(super) struct Thing {
    pub entity: Entity,
    pub shape: Shape,
    pub iso: Iso,
    pub bounds: Aabb,
}

impl Thing {
    /// Whether it is the same, where it was.
    pub fn same(&self, other: &Self) -> bool {
        self.is(other.entity, &other.shape, &other.iso)
    }

    /// Whether it is of an entity and a shape, where that is.
    pub fn is(&self, entity: Entity, shape: &Shape, iso: &Iso) -> bool {
        self.entity == entity && self.iso == *iso && match (&self.shape, shape) {
            (Shape::Sphere { radius: a }, Shape::Sphere { radius: b }) => a == b,
            (Shape::Cuboid { half: a }, Shape::Cuboid { half: b }) => a == b,
            (Shape::Capsule { half_height: a, radius: r }, Shape::Capsule { half_height: b, radius: s }) => (a, r) == (b, s),
            (Shape::HalfSpace { normal: a }, Shape::HalfSpace { normal: b }) => a == b,
            (Shape::TriMesh(a), Shape::TriMesh(b)) => Arc::ptr_eq(a, b),
            (Shape::Field(a), Shape::Field(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// Whether it stands in the way of what would grow at a place from the ground up to `CLEAR`;
    /// `own` if it is the ground there too.
    fn stands_at(&self, foot: Vec3, own: bool) -> bool {
        let from = foot + Vec3::Y * CLEAR;
        let clear = if own { 0.04 } else { 0.015 };
        // From just over the grass down to just over the ground: into it, or begun within it.
        if self.shape.ray(&self.iso, from, Vec3::NEG_Y, CLEAR - clear).is_some() {
            return true;
        }
        // A ray begun in the middle part of a capsule goes on down it and meets nothing near by.
        if let Shape::Capsule { half_height, radius } = &self.shape {
            let at = self.iso.inverse_transform_point(from);
            return at.y.abs() <= *half_height && Vec2::new(at.x, at.z).length() < *radius;
        }
        let Shape::TriMesh(mesh) = &self.shape else { return false };
        // Within a closed mesh, a rock's say, an odd number of its sides is overhead. So it is under
        // a sheet, but there all of it is.
        if own || from.y < self.bounds.min.y {
            return false;
        }
        // A hair aside, or the line may run up an edge that two sides share and count both.
        let at = self.iso.inverse_transform_point(from + Vec3::new(0.0137, 0.0, 0.0071));
        let up = self.iso.rotation.inverse() * Vec3::Y;
        let line = Aabb::from_points([at, at + up * (mesh.bounds().max - mesh.bounds().min).length()]);
        let mut sides = Vec::new();
        mesh.overlapping(&line, &mut sides);
        let over = sides.iter().filter(|side| {
            let [a, b, c] = mesh.triangle(**side);
            crate::physics::ray_triangle(at, up, a, b, c).is_some()
        });
        over.count() % 2 == 1
    }
}

/// Things by where they are.
#[derive(Default)]
struct Standing {
    things: Vec<Thing>,
    by_place: HashMap<IVec2, Vec<u32>>,
    /// Those too large to be in squares.
    broad: Vec<u32>,
}

impl Standing {
    fn new(things: Vec<Thing>) -> Self {
        let mut own = Self { things, ..Default::default() };
        for (n, thing) in own.things.iter().enumerate() {
            let square = |at: Vec3| (Vec2::new(at.x, at.z) / SQUARE).floor();
            let (low, high) = (square(thing.bounds.min), square(thing.bounds.max));
            let many = (high - low + 1.0).element_product();
            if !many.is_finite() || many > 1024.0 {
                own.broad.push(n as u32);
                continue;
            }
            for z in low.y as i32..=high.y as i32 {
                for x in low.x as i32..=high.x as i32 {
                    own.by_place.entry(IVec2::new(x, z)).or_default().push(n as u32);
                }
            }
        }
        own
    }

    /// Those over or under a place.
    fn at(&self, place: Vec2) -> impl Iterator<Item = (u32, &Thing)> {
        let near = self.by_place.get(&(place / SQUARE).floor().as_ivec2()).into_iter().flatten().chain(&self.broad);
        near.map(|n| (*n, &self.things[*n as usize])).filter(move |(_, thing)| {
            let (low, high) = (thing.bounds.min, thing.bounds.max);
            place.x >= low.x && place.x <= high.x && place.y >= low.z && place.y <= high.z
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    high: f32,
    /// How far up it faces: 1 is level.
    up: f32,
    /// Whether it can be come to from the middle without a step or a wall. If not, this is as
    /// high as what is beside it.
    reached: bool,
    /// Which thing it is.
    of: u32,
}

/// The ground of a level where nothing but the physics knows of one: what is solid under the
/// middle of the patch, and all that goes on from it with no step up or down. The top of a crate
/// is not come to so, and the ground under the crate is.
struct Floor {
    /// The first cell, counted in steps from the middle of the world, and cells along a side.
    first: IVec2,
    side: i32,
    cells: Vec<Option<Cell>>,
}

impl Floor {
    fn new(standing: &Standing, middle: Vec3, across: f32) -> Self {
        let half = (across * 0.5 / STEP).ceil() as i32 + 1;
        let first = (Vec2::new(middle.x, middle.z) / STEP).round().as_ivec2() - half;
        let side = half * 2 + 1;
        let mut own = Self { first, side, cells: vec![None; (side * side) as usize] };
        // From the middle outward, each place the one of its levels that its neighbour goes on to.
        let mut next = std::collections::VecDeque::new();
        let begin = first + half;
        let levels = own.levels(standing, begin, middle.y);
        if let Some(level) = levels.into_iter().min_by(|a, b| (a.high - middle.y).abs().total_cmp(&(b.high - middle.y).abs())) {
            own.cells[(half * side + half) as usize] = Some(level);
            next.push_back(IVec2::splat(half));
        }
        while let Some(at) = next.pop_front() {
            let Some(here) = own.cells[(at.y * side + at.x) as usize] else { continue };
            for beside in [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y].map(|way| at + way) {
                if beside.min_element() < 0 || beside.max_element() >= side || own.cells[(beside.y * side + beside.x) as usize].is_some_and(|cell| cell.reached) {
                    continue;
                }
                let levels = own.levels(standing, first + beside, here.high);
                let on = levels.into_iter().min_by(|a, b| (a.high - here.high).abs().total_cmp(&(b.high - here.high).abs()));
                let on = on.filter(|level| (level.high - here.high).abs() < STEP * 1.1 && level.up > 0.6);
                let goes_on = on.is_some();
                own.cells[(beside.y * side + beside.x) as usize] = Some(on.unwrap_or(Cell { reached: false, ..here }));
                if goes_on {
                    next.push_back(beside);
                }
            }
        }
        own
    }

    /// Every level there is at a cell, near some height.
    fn levels(&self, standing: &Standing, cell: IVec2, near: f32) -> Vec<Cell> {
        let place = cell.as_vec2() * STEP;
        let mut levels = Vec::new();
        for (of, thing) in standing.at(place) {
            let mut from = near + FLOOR_RANGE;
            // A mesh may have a floor under a floor; anything else has one top.
            let most = if matches!(thing.shape, Shape::TriMesh(_)) { 8 } else { 1 };
            for _ in 0..most {
                let Some((down, up)) = thing.shape.ray(&thing.iso, Vec3::new(place.x, from, place.y), Vec3::NEG_Y, from - near + FLOOR_RANGE) else { break };
                let high = from - down;
                if up.y > 0.05 {
                    levels.push(Cell { high, up: up.y, reached: true, of });
                }
                from = high - 0.02;
            }
        }
        levels
    }

    fn at(&self, place: Vec2) -> Option<Cell> {
        let cell = (place / STEP).round().as_ivec2() - self.first;
        if cell.min_element() < 0 || cell.max_element() >= self.side {
            return None;
        }
        self.cells[(cell.y * self.side + cell.x) as usize]
    }
}

/// What is at a place, for grass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub height: f32,
    pub growth: Growth,
}

/// Everything there is to know of where one [`Grass`](super::Grass) grows.
pub(super) struct Soil {
    /// Where its entity is, and how far across its patch is: 0 for everywhere.
    pub at: Vec3,
    pub across: f32,
    pub grounds: Grounds,
    standing: Standing,
    style: Arc<dyn GrassStyle>,
    floor: Option<Floor>,
    /// The ground says nothing of grass where it was put down, so it is grown by hand: on
    /// whatever there is, within its patch.
    by_hand: bool,
}

impl Soil {
    /// Takes a while on a level with no ground that can be asked: not for the game's own thread.
    pub fn new(at: Vec3, across: f32, grounds: Grounds, things: Vec<Thing>, style: Arc<dyn GrassStyle>) -> Self {
        let under = grounds.at(Vec2::new(at.x, at.z));
        let by_hand = under.is_none_or(|here| here.kind == GroundKind::Floor && here.grass <= 0.0 && here.water.is_none());
        let standing = Standing::new(things);
        let wide = if across > 0.0 { across } else { BY_HAND };
        // No further than its floor is looked for, or it would be cut off there.
        let wide = if under.is_none() { wide.min(WIDEST_FLOOR) } else { wide };
        let floor = (by_hand && under.is_none()).then(|| Floor::new(&standing, at, wide));
        Self { at, across: if by_hand { wide } else { across }, grounds, standing, style, floor, by_hand }
    }

    /// Whether it had to be found out what is ground.
    pub fn has_floor(&self) -> bool {
        self.floor.is_some()
    }

    /// Whether any may grow in a square: quick, and yes where it is not sure.
    pub fn may_grow(&self, low: Vec2, high: Vec2) -> bool {
        let middle = Vec2::new(self.at.x, self.at.z);
        self.across <= 0.0 || (middle.clamp(low, high) - middle).length() < self.across * 0.5
    }

    /// How much of its patch there is at a place: none beyond its edge, which is a little ragged.
    fn in_patch(&self, place: Vec2) -> f32 {
        if self.across <= 0.0 {
            return 1.0;
        }
        let half = self.across * 0.5;
        let away = (place - Vec2::new(self.at.x, self.at.z)).length();
        let ragged = fractal2(place / 2.6, 0, 2, 0.5, 71) * (half * 0.07).min(1.2);
        let edge = (half * 0.18).clamp(0.2, 3.0);
        if away >= half { 0.0 } else { smoothstep(half - 0.02 - edge * 0.2, half - edge * 1.2, away + ragged) }
    }

    /// What grows at a place, and how high the ground is there. Where nothing does the height is
    /// still that of the ground beside it, as blades stand on what lies between places.
    pub fn at(&self, place: Vec2) -> Spot {
        let none = |height: f32| Spot { height, growth: Growth { thick: 0.0, ..Default::default() } };
        let patch = self.in_patch(place);
        let (here, own) = match self.grounds.at(place) {
            Some(here) => (here, None),
            None => match self.floor.as_ref().and_then(|floor| floor.at(place)) {
                Some(cell) if !cell.reached => return none(cell.high),
                Some(cell) => (Here { height: cell.high, normal: Vec3::new((1.0 - cell.up * cell.up).max(0.0).sqrt(), cell.up, 0.0), water: None, kind: GroundKind::Floor, grass: 0.0 }, Some(cell.of)),
                None => return none(self.beside(place).unwrap_or(self.at.y)),
            },
        };
        if !here.height.is_finite() {
            return none(self.at.y);
        }
        let says = if self.by_hand && here.kind == GroundKind::Floor && here.water.is_none() { 1.0 } else { here.grass };
        // Too steep to hold earth, whatever the ground says.
        let thick = says * patch * smoothstep(0.55, 0.78, here.normal.y);
        if thick <= 0.004 || !thick.is_finite() {
            return none(here.height);
        }
        let foot = Vec3::new(place.x, here.height, place.y);
        if self.standing.at(place).any(|(n, thing)| thing.stands_at(foot, own == Some(n))) {
            return none(here.height);
        }
        let growth = self.style.growth(place, &Here { grass: thick, ..here });
        Spot { height: here.height, growth: growth.sound() }
    }

    /// How high the ground is next to a place that has none, if there is any.
    fn beside(&self, place: Vec2) -> Option<f32> {
        const ROUND: [Vec2; 8] = [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y, Vec2::ONE, Vec2::NEG_ONE, Vec2::new(1.0, -1.0), Vec2::new(-1.0, 1.0)];
        ROUND.iter().find_map(|way| self.grounds.height(place + *way * STEP)).filter(|high| high.is_finite())
    }

    /// How high the ground is, for what goes over it.
    pub fn height(&self, place: Vec2) -> Option<f32> {
        self.grounds.at(place).map(|here| here.height).or_else(|| self.floor.as_ref()?.at(place).map(|cell| cell.high))
    }
}
