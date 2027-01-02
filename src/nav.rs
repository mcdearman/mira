//! Finding the way.
//!
//! A [`NavGrid`] is a level as somewhere to walk: square cells laid over the ground, each
//! with the height of the ground there, or nothing where there is no standing. It is made
//! from what a level is made of, its colliders ([`NavGrid::from_physics`]) or its blocks
//! ([`NavGrid::from_voxels`]), or cell by cell.
//!
//! [`NavGrid::path`] gives the way from one place to another over it: a few points to walk
//! through in turn, round what is in the way and never up a step too high. A [`Navigator`]
//! on an entity walks it there.
//!
//! The grid is one height to a cell, so it is ground, slopes, stairs and the floors of
//! buildings seen from above: not a bridge and the road under it at once.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use glam::{IVec3, Vec2, Vec3};

use crate::{
    ecs::{Commands, Component, IntoSystems, Query, Res},
    physics::{CharacterController, PhysicsWorld},
    time::FixedTime,
    transform::{Interpolate, Parent, Placed, Transform, Within},
    voxel::{BlockRegistry, VoxelWorld},
};

/// Who is to walk: how much room they need, and what they can climb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// How tall, in metres: there must be that much clear above the ground.
    pub height: f32,
    /// The tallest step up or down between one cell and the next.
    pub step: f32,
    /// The steepest ground stood on, in radians from level.
    pub slope: f32,
}

impl Default for Walker {
    fn default() -> Self {
        Self { height: 1.8, step: 0.45, slope: 0.8 }
    }
}

/// A level as somewhere to walk.
#[derive(Clone, Debug)]
pub struct NavGrid {
    /// The corner of the first cell, across (x) and along (z).
    origin: Vec2,
    /// How wide a cell is, in metres.
    cell: f32,
    across: usize,
    along: usize,
    /// The height of the ground in each cell, or not a number where there is no standing.
    heights: Vec<f32>,
    /// The tallest step between one cell and the next.
    step: f32,
}

/// A cell of the grid: how many across and how many along.
pub type Cell = (usize, usize);

impl NavGrid {
    /// A grid with nowhere to stand yet. `origin` is the corner of the first cell.
    pub fn new(origin: Vec2, cell: f32, across: usize, along: usize) -> Self {
        Self { origin, cell: cell.max(0.01), across, along, heights: vec![f32::NAN; across * along], step: Walker::default().step }
    }

    /// Level ground everywhere, at a height: to cut holes in, or for a game on a plain.
    pub fn flat(origin: Vec2, cell: f32, across: usize, along: usize, height: f32) -> Self {
        Self { heights: vec![height; across * along], ..Self::new(origin, cell, across, along) }
    }

    /// The tallest step between one cell and the next that a path will take.
    pub fn with_step(mut self, step: f32) -> Self {
        self.step = step.max(0.0);
        self
    }

    pub fn size(&self) -> Cell {
        (self.across, self.along)
    }

    pub fn cell_size(&self) -> f32 {
        self.cell
    }

    /// Says what the ground is in a cell: its height, or none where there is no standing.
    pub fn set(&mut self, (x, z): Cell, height: Option<f32>) {
        if x < self.across && z < self.along {
            self.heights[z * self.across + x] = height.unwrap_or(f32::NAN);
        }
    }

    /// The height of the ground in a cell, if there is standing there.
    pub fn height(&self, (x, z): Cell) -> Option<f32> {
        (x < self.across && z < self.along).then(|| self.heights[z * self.across + x]).filter(|height| !height.is_nan())
    }

    /// The cell a place is over, if it is over the grid.
    pub fn cell_at(&self, place: Vec3) -> Option<Cell> {
        let at = (Vec2::new(place.x, place.z) - self.origin) / self.cell;
        (at.x >= 0.0 && at.y >= 0.0 && (at.x as usize) < self.across && (at.y as usize) < self.along).then_some((at.x as usize, at.y as usize))
    }

    /// The middle of a cell, on its ground; at nought where there is none.
    pub fn middle(&self, (x, z): Cell) -> Vec3 {
        let at = self.origin + (Vec2::new(x as f32, z as f32) + 0.5) * self.cell;
        Vec3::new(at.x, self.height((x, z)).unwrap_or(0.0), at.y)
    }

    /// The ground of a level made of colliders, between two corners: a ray is sent down the
    /// middle of each cell from the upper corner's height, and there is standing where it
    /// meets ground no steeper than the walker stands on, with the walker's height clear
    /// above it. Things that move are not ground.
    pub fn from_physics(physics: &PhysicsWorld, low: Vec3, high: Vec3, cell: f32, walker: Walker) -> Self {
        let cell = cell.max(0.01);
        let (across, along) = ((((high.x - low.x) / cell).ceil().max(0.0)) as usize, (((high.z - low.z) / cell).ceil().max(0.0)) as usize);
        let mut grid = Self::new(Vec2::new(low.x, low.z), cell, across, along).with_step(walker.step);
        let scenery = |_, moving: bool| !moving;
        for z in 0..along {
            for x in 0..across {
                let over = grid.middle((x, z));
                let Some(ground) = physics.raycast_where(Vec3::new(over.x, high.y, over.z), Vec3::NEG_Y, high.y - low.y, scenery) else { continue };
                if ground.normal.y < walker.slope.cos() {
                    continue;
                }
                // Room to stand: nothing between a little above the ground and head height.
                let clear = physics.raycast_where(ground.point + Vec3::Y * 0.1, Vec3::Y, walker.height - 0.1, scenery).is_none();
                if clear {
                    grid.set((x, z), Some(ground.point.y));
                }
            }
        }
        grid
    }

    /// The ground of a world of blocks, between two corners in blocks, a cell to a block:
    /// in each column, the highest block that is solid with `clear` blocks of air above it
    /// (two, for a walker two blocks tall). A step is one block.
    pub fn from_voxels(world: &VoxelWorld, registry: &BlockRegistry, low: IVec3, high: IVec3, clear: i32) -> Self {
        let (across, along) = ((high.x - low.x + 1).max(0) as usize, (high.z - low.z + 1).max(0) as usize);
        let mut grid = Self::new(Vec2::new(low.x as f32, low.z as f32), 1.0, across, along).with_step(1.05);
        for z in 0..along {
            for x in 0..across {
                let column = IVec3::new(low.x + x as i32, 0, low.z + z as i32);
                let standing = (low.y..=high.y).rev().find(|y| {
                    let at = column.with_y(*y);
                    world.is_solid(registry, at) && (1..=clear).all(|up| !world.is_solid(registry, at + IVec3::Y * up))
                });
                if let Some(y) = standing {
                    grid.set((x, z), Some(y as f32 + 1.0));
                }
            }
        }
        grid
    }

    /// Whether one may go from a cell straight to one beside it, or cornerwise: both must be
    /// ground, with no more than a step between them, and going cornerwise the two cells it
    /// passes between must be ground as well, so that a corner is not cut.
    fn passable(&self, from: Cell, to: Cell) -> bool {
        let (Some(a), Some(b)) = (self.height(from), self.height(to)) else { return false };
        if (a - b).abs() > self.step {
            return false;
        }
        if from.0 != to.0 && from.1 != to.1 {
            let reachable = |beside: Cell| self.height(beside).is_some_and(|h| (h - a).abs() <= self.step && (h - b).abs() <= self.step);
            return reachable((to.0, from.1)) && reachable((from.0, to.1));
        }
        true
    }

    fn neighbours(&self, (x, z): Cell) -> impl Iterator<Item = (Cell, f32)> + '_ {
        const AROUND: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];
        AROUND.iter().filter_map(move |(dx, dz)| {
            let (nx, nz) = (x as i32 + dx, z as i32 + dz);
            let to = (nx >= 0 && nz >= 0 && (nx as usize) < self.across && (nz as usize) < self.along).then_some((nx as usize, nz as usize))?;
            self.passable((x, z), to).then_some((to, if *dx != 0 && *dz != 0 { std::f32::consts::SQRT_2 } else { 1.0 }))
        })
    }

    /// The nearest cell with standing to one that may have none, looking as far as `reach`
    /// cells off. A goal inside a wall is taken to mean beside it.
    fn standing_near(&self, (x, z): Cell, reach: i32) -> Option<Cell> {
        (0..=reach)
            .flat_map(|ring| (-ring..=ring).flat_map(move |dz| (-ring..=ring).filter(move |dx| dx.abs().max(dz.abs()) == ring).map(move |dx| (dx, dz))))
            .map(|(dx, dz)| (x as i32 + dx, z as i32 + dz))
            .filter(|(nx, nz)| *nx >= 0 && *nz >= 0)
            .map(|(nx, nz)| (nx as usize, nz as usize))
            .find(|cell| self.height(*cell).is_some())
    }

    /// Whether one may walk straight from the middle of one cell to the middle of another:
    /// every cell the line passes over is gone through in turn.
    fn straight(&self, from: Cell, to: Cell) -> bool {
        let (a, b) = (Vec2::new(from.0 as f32, from.1 as f32), Vec2::new(to.0 as f32, to.1 as f32));
        let steps = ((b - a).abs().max_element() * 3.0).ceil().max(1.0) as usize;
        let mut last = from;
        for step in 1..=steps {
            let at = a + (b - a) * (step as f32 / steps as f32) + 0.5;
            let now = (at.x as usize, at.y as usize);
            if now != last {
                if !self.passable(last, now) {
                    return false;
                }
                last = now;
            }
        }
        true
    }

    /// The cells to go through from one to another, each beside the last: the shortest way
    /// there is, or none where there is no way.
    pub fn cells(&self, from: Cell, to: Cell) -> Option<Vec<Cell>> {
        self.height(from)?;
        self.height(to)?;
        #[derive(PartialEq)]
        struct Reached {
            guess: f32,
            cell: Cell,
        }
        impl Eq for Reached {}
        impl Ord for Reached {
            // The least guess first out of a heap that gives the greatest.
            fn cmp(&self, other: &Self) -> Ordering {
                other.guess.total_cmp(&self.guess).then_with(|| self.cell.cmp(&other.cell))
            }
        }
        impl PartialOrd for Reached {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        // How far it is at the least from a cell to the goal: straight and cornerwise steps.
        let at_least = |(x, z): Cell| {
            let (dx, dz) = (x.abs_diff(to.0) as f32, z.abs_diff(to.1) as f32);
            dx.max(dz) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dz)
        };
        let index = |(x, z): Cell| z * self.across + x;
        let mut cost = vec![f32::INFINITY; self.heights.len()];
        let mut came: Vec<Option<Cell>> = vec![None; self.heights.len()];
        let mut open = BinaryHeap::new();
        cost[index(from)] = 0.0;
        open.push(Reached { guess: at_least(from), cell: from });
        while let Some(Reached { guess, cell }) = open.pop() {
            if cell == to {
                let mut way = vec![to];
                while let Some(before) = came[index(*way.last().unwrap())] {
                    way.push(before);
                }
                way.reverse();
                return Some(way);
            }
            // Reached again by a shorter way since this was put in: out of date.
            if guess > cost[index(cell)] + at_least(cell) + 1e-4 {
                continue;
            }
            for (next, length) in self.neighbours(cell) {
                let reached = cost[index(cell)] + length;
                if reached < cost[index(next)] {
                    cost[index(next)] = reached;
                    came[index(next)] = Some(cell);
                    open.push(Reached { guess: reached + at_least(next), cell: next });
                }
            }
        }
        None
    }

    /// The way from one place to another: the points to walk through in turn, ending at the
    /// goal, with the corners that need not be turned left out. None where there is no way,
    /// or where either place is off the grid. A place with no standing is taken to mean the
    /// nearest standing to it.
    pub fn path(&self, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
        let start = self.standing_near(self.cell_at(from)?, 2)?;
        let goal_cell = self.cell_at(to)?;
        let goal = self.standing_near(goal_cell, 4)?;
        let cells = self.cells(start, goal)?;
        // From each point kept, straight to the furthest cell that can be walked straight to.
        let mut kept = vec![cells[0]];
        let mut at = 0;
        while at + 1 < cells.len() {
            let mut furthest = at + 1;
            for ahead in (at + 2..cells.len()).rev() {
                if self.straight(cells[at], cells[ahead]) {
                    furthest = ahead;
                    break;
                }
            }
            kept.push(cells[furthest]);
            at = furthest;
        }
        let mut way: Vec<Vec3> = kept.into_iter().skip(1).map(|cell| self.middle(cell)).collect();
        // The goal itself, and not the middle of its cell, where it is on the ground.
        if goal == goal_cell {
            let ground = self.height(goal).unwrap_or(to.y);
            match way.last_mut() {
                Some(last) => *last = Vec3::new(to.x, ground, to.z),
                None => way.push(Vec3::new(to.x, ground, to.z)),
            }
        }
        Some(way)
    }
}

/// Walks its entity to where it is told, over the [`NavGrid`] there is (a resource).
///
/// Set `goal`; the way is found, and each frame the entity is moved along it at `speed`. An
/// entity with a [`CharacterController`] is steered, and so is stopped by walls and carried
/// by the ground as it is when a player moves it; any other is moved itself and kept on the
/// grid's ground. `arrived` says when it is there, and `stuck` when there is no way.
///
/// Navigators keep out of each other's way (`avoids`): each is a circle of `radius` on the
/// ground, steers aside from those it is about to meet (away from their side; to its right of
/// one dead ahead, as people passing do),
/// and is pushed apart from those it is already against. One standing (with nowhere to go, or
/// there) is gone round; one making for where another stands there already has arrived.
#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.Navigator", default)]
pub struct Navigator {
    /// Where to go. None is nowhere: it stands.
    pub goal: Option<Vec3>,
    /// Metres a second.
    pub speed: f32,
    /// How near a point of the way is near enough.
    pub near: f32,
    pub arrived: bool,
    /// There is no way to the goal, or it is off the grid.
    pub stuck: bool,
    /// Whether to turn to face the way it goes.
    pub turns: bool,
    /// How much room it takes on the ground, in metres from its middle.
    pub radius: f32,
    /// Whether it keeps out of other navigators' way.
    pub avoids: bool,
    #[reflect(skip)]
    way: Vec<Vec3>,
    #[reflect(skip)]
    next: usize,
    #[reflect(skip)]
    found_for: Option<Vec3>,
    /// How long it has been held up (making little headway along its way), in seconds.
    #[reflect(skip)]
    held: f32,
}

impl Default for Navigator {
    fn default() -> Self {
        Self::new(1.5)
    }
}

impl Component for Navigator {}

impl Navigator {
    pub fn new(speed: f32) -> Self {
        Self { goal: None, speed, near: 0.25, arrived: false, stuck: false, turns: true, radius: 0.3, avoids: true, way: Vec::new(), next: 0, found_for: None, held: 0.0 }
    }

    /// Sends it somewhere.
    pub fn go_to(&mut self, goal: Vec3) {
        self.goal = Some(goal);
    }

    /// Stops it where it is.
    pub fn stop(&mut self) {
        self.goal = None;
    }

    /// The points still ahead of it.
    pub fn way(&self) -> &[Vec3] {
        &self.way[self.next.min(self.way.len())..]
    }
}

/// Walks every [`Navigator`] along its way, once there is a [`NavGrid`]. Part of
/// `DefaultPlugins`.
pub struct NavPlugin;

impl crate::app::Plugin for NavPlugin {
    fn build(&self, app: &mut crate::app::App) {
        // On the simulation's ticks, before the physics step, so that a controller's walker
        // goes the way it was sent in the same tick, and so that a walk comes out the same at
        // any frame rate and in a run with no frames at all.
        app.add_systems(crate::app::Stage::FixedUpdate, navigate.before(crate::physics::STEP)).register_type::<Navigator>();
    }
}

/// The most room a navigator is taken to take, in metres from its middle.
const LARGEST_RADIUS: f32 = 10.0;
/// How far ahead, in seconds, a navigator looks for others it would meet.
const LOOK_AHEAD: f32 = 1.0;
/// How long, in seconds, a navigator held up keeps fully out of the way before it begins to
/// squeeze through; after as long again, it no longer keeps out of the way until it is free.
const PATIENCE: f32 = 1.5;
/// The widest square of the ground others are found by, in metres.
const LARGEST_SQUARE: f32 = 4.0;
/// The most squares either way a navigator looks over for others (one very fast looks no
/// further than this).
const MOST_SQUARES_AROUND: i64 = 8;

/// A navigator as the others see it this frame.
struct Seen {
    entity: crate::ecs::Entity,
    at: Vec2,
    radius: f32,
    /// Where it means to go, metres a second.
    wants: Vec2,
    speed: f32,
    avoids: bool,
    /// Standing: with nowhere to go, or there.
    standing: bool,
    /// The end of its way, while it is on the last leg there.
    end: Option<Vec2>,
    /// How much it still keeps out of the way: 1, until it has been held up a while, and
    /// then less and less, so that a crowd jammed together squeezes through.
    patience: f32,
}

/// Finds the way for each navigator whose goal has changed, and moves every one along its
/// way, keeping out of the others' way: one tick's worth, in `Stage::FixedUpdate`. One moved
/// here (with no controller) is given an [`Interpolate`], so that it is shown smoothly between
/// ticks.
#[allow(clippy::type_complexity)]
pub(crate) fn navigate(
    fixed: Option<Res<FixedTime>>,
    grid: Option<Res<NavGrid>>,
    placed: Placed,
    mut commands: Commands,
    mut walkers: Query<(crate::ecs::Entity, &mut Navigator, &mut Transform, Option<&mut CharacterController>, Option<&Parent>, Option<&Interpolate>)>,
) {
    let Some(grid) = grid else { return };
    let dt = fixed.map_or(0.0, |fixed| fixed.timestep_secs());
    let flat = |v: Vec3| Vec2::new(v.x, v.z);
    // First the ways, and where each means to go.
    let mut seen: Vec<Seen> = Vec::new();
    for (entity, mut nav, at, controller, parent, interpolate) in &mut walkers {
        if controller.is_none() && interpolate.is_none() {
            commands.entity(entity).insert(Interpolate::default());
        }
        // Where it is in the world, whatever it is under there.
        let Some(at) = Within::of(parent, &placed).map(|within| within.out(at.translation)) else { continue };
        // A goal that moved within the cell it was in (one chasing something, say) keeps its
        // way, with the new goal at its end: the way is found again only when it moves to
        // another cell.
        let same_cell = match (nav.found_for, nav.goal) {
            (Some(was), Some(now)) => grid.cell_at(was).is_some() && grid.cell_at(was) == grid.cell_at(now),
            _ => false,
        };
        if nav.found_for != nav.goal && same_cell && !nav.stuck && !nav.way.is_empty() {
            nav.found_for = nav.goal;
            if let (Some(goal), Some(last)) = (nav.goal, nav.way.last_mut()) {
                *last = goal;
            }
            nav.arrived = false;
        } else if nav.found_for != nav.goal {
            nav.found_for = nav.goal;
            let way = nav.goal.and_then(|goal| grid.path(at, goal));
            (nav.stuck, nav.arrived, nav.next) = (nav.goal.is_some() && way.is_none(), false, 0);
            nav.way = way.unwrap_or_default();
        }
        let mut toward = Vec2::ZERO;
        if nav.goal.is_some() && !nav.stuck {
            // Past each point it has come near enough to.
            while nav.next < nav.way.len() && flat(nav.way[nav.next] - at).length() <= nav.near {
                nav.next += 1;
            }
            match nav.way.get(nav.next) {
                Some(point) => toward = flat(*point - at).normalize_or_zero(),
                None => nav.arrived = true,
            }
        }
        // As fast as it says, if that is a number and not less than none: set from outside (an
        // agent, a script), it may be anything. And as wide.
        let speed = if nav.speed.is_finite() { nav.speed.max(0.0) } else { 0.0 };
        let radius = if nav.radius.is_finite() { nav.radius.clamp(0.0, LARGEST_RADIUS) } else { 0.0 };
        let last_leg = !nav.way.is_empty() && nav.next + 1 >= nav.way.len();
        seen.push(Seen {
            entity,
            at: flat(at),
            radius,
            wants: toward * speed,
            speed,
            avoids: nav.avoids,
            standing: toward == Vec2::ZERO,
            end: nav.way.last().filter(|_| last_leg && toward != Vec2::ZERO).map(|end| flat(*end)),
            patience: (1.0 - (nav.held - PATIENCE).max(0.0) / PATIENCE).clamp(0.0, 1.0),
        });
    }
    // Then how each steers aside, from those near it, found by squares of the ground: as wide
    // as the furthest most look, and no wider (one fast walker doesn't make every square the
    // whole level); one that looks further looks over more of them.
    let looks = |walker: &Seen| 2.0 * walker.radius + walker.speed.min(100.0) * LOOK_AHEAD;
    let side = seen.iter().map(looks).fold(0.5_f32, f32::max).min(LARGEST_SQUARE);
    // A place far off (set from outside) is in a square far off, not one past counting.
    let square = |at: Vec2| {
        let key = |v: f32| (f64::from(v) / f64::from(side)).floor().clamp(-1e15, 1e15) as i64;
        (key(at.x), key(at.y))
    };
    let mut squares: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (index, walker) in seen.iter().enumerate() {
        if walker.at.is_finite() {
            squares.entry(square(walker.at)).or_default().push(index);
        }
    }
    let steers: Vec<(Vec2, bool)> = seen
        .iter()
        .enumerate()
        .map(|(index, me)| {
            if !me.avoids || me.standing || !me.at.is_finite() {
                return (Vec2::ZERO, false);
            }
            let (x, z) = square(me.at);
            let mut aside = Vec2::ZERO;
            let mut there = false;
            let around = ((looks(me) / side).ceil() as i64).clamp(1, MOST_SQUARES_AROUND);
            let near = (-around..=around)
                .flat_map(|dx| (-around..=around).map(move |dz| (x.saturating_add(dx), z.saturating_add(dz))))
                .filter_map(|key| squares.get(&key))
                .flatten()
                .copied();
            for other in near {
                if other == index {
                    continue;
                }
                let them = &seen[other];
                let room = me.radius + them.radius;
                let mut apart = me.at - them.at;
                let far = apart.length();
                // On top of each other: apart the same way each time, by which came first.
                if far < 1e-4 {
                    apart = if index < other { Vec2::X } else { -Vec2::X };
                }
                let away = apart.normalize_or_zero();
                // Making for where one stands already: there.
                if let Some(end) = me.end {
                    if them.standing && them.at.distance(end) < room && me.at.distance(end) < room + me.radius + 0.25 {
                        there = true;
                    }
                }
                let going = me.wants.normalize_or_zero();
                // Against it: pushed apart, the more the further in; from one standing, only
                // aside (not back), so that it is slid round rather than stopped behind.
                if far < room {
                    let push = if them.standing { away - going * away.dot(going).min(0.0) } else { away };
                    aside += push.normalize_or_zero() * (room - far) / room.max(1e-3) * me.speed.max(0.5) * 2.0;
                    continue;
                }
                // About to meet it: aside to the right, by as much as it would miss by.
                let closing = me.wants - them.wants;
                let closing_speed = closing.length_squared();
                if closing_speed < 1e-6 {
                    continue;
                }
                let when = -(apart.dot(closing)) / closing_speed;
                if !(0.0..=LOOK_AHEAD).contains(&when) {
                    continue;
                }
                let miss = (apart + closing * when).length();
                if miss >= room {
                    continue;
                }
                // Aside, away from the side it is on: to the right (seen from above, x across and
                // z down) of one dead ahead, as people passing do, and so both of two meeting.
                let right = Vec2::new(-going.y, going.x);
                let on_right = (them.at - me.at).dot(right) > 1e-3;
                let way = if on_right { -right } else { right };
                let urgency = (1.0 - when / LOOK_AHEAD) * (room - miss) / room.max(1e-3);
                aside += way * urgency * me.speed;
            }
            (aside * me.patience, there)
        })
        .collect();
    // Then each is moved: along its way, and aside as it steers, never off the grid.
    for (me, (aside, there)) in seen.iter().zip(steers) {
        let Some((_, mut nav, mut at, mut controller, parent, _)) = walkers.get_mut(me.entity) else { continue };
        let Some(within) = Within::of(parent, &placed) else { continue };
        if there {
            nav.arrived = true;
            nav.next = nav.way.len();
        }
        let wants = if there { Vec2::ZERO } else { me.wants };
        // No faster than it goes, whichever way it is steered.
        let mut going = wants + aside;
        if going.length() > me.speed {
            going = going.normalize_or_zero() * me.speed;
        }
        if !going.is_finite() {
            going = Vec2::ZERO;
        }
        // Held up while it means to go somewhere and makes little headway: for long enough,
        // it keeps out of the way less (see `patience`); free again, it is patient again.
        let headway = going.dot(wants.normalize_or_zero());
        nav.held = match wants != Vec2::ZERO && headway < me.speed * 0.25 {
            true => (nav.held + dt).min(4.0 * PATIENCE),
            false => (nav.held - dt).max(0.0),
        };
        let toward = Vec3::new(going.x, 0.0, going.y);
        match controller.as_deref_mut() {
            Some(controller) => controller.desired_velocity = toward,
            None if toward != Vec3::ZERO => {
                // Along the way, no further than the point it is making for, so that it does not
                // overshoot: as a walker alone goes, whatever the ground (a way's corner cut, a
                // grid made again under it). Aside as far as it steers, but only onto ground.
                let here = within.out(at.translation);
                let (forward, sideways) = match (nav.way.get(nav.next), wants.normalize_or_zero()) {
                    (Some(point), way) if way != Vec2::ZERO => {
                        let left = flat(*point - here).length();
                        let forward = going.dot(way).max(0.0);
                        (way * (forward * dt).min(left), (going - way * forward) * dt)
                    }
                    _ => (Vec2::ZERO, going * dt),
                };
                let ground = |place: Vec3| grid.cell_at(place).and_then(|cell| grid.height(cell));
                let mut next = here + Vec3::new(forward.x, 0.0, forward.y);
                let aside = next + Vec3::new(sideways.x, 0.0, sideways.y);
                if ground(aside).is_some() {
                    next = aside;
                }
                if let Some(height) = ground(next) {
                    next.y = height;
                }
                at.translation = within.back(next);
            }
            None => {}
        }
        let facing = if wants != Vec2::ZERO { wants } else { going };
        if nav.turns && facing != Vec2::ZERO {
            at.rotation = within.turn_back(glam::Quat::from_rotation_y(f32::atan2(-facing.x, -facing.y)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Time;

    /// A plain twelve cells square, a metre a cell, with a wall across it at z = 6 from the
    /// left edge to x = 8: the way round is by the right.
    fn walled() -> NavGrid {
        let mut grid = NavGrid::flat(Vec2::ZERO, 1.0, 12, 12, 0.0);
        for x in 0..9 {
            grid.set((x, 6), None);
        }
        grid
    }

    fn length(way: &[Vec3], from: Vec3) -> f32 {
        std::iter::once(&from).chain(way).zip(way).map(|(a, b)| a.distance(*b)).sum()
    }

    #[test]
    fn the_way_goes_round_what_is_in_it_and_is_no_longer_than_it_need_be() {
        let grid = walled();
        let (from, to) = (Vec3::new(2.5, 0.0, 2.5), Vec3::new(2.5, 0.0, 10.5));
        let way = grid.path(from, to).unwrap();
        assert_eq!(*way.last().unwrap(), to, "it ends at the goal itself");
        // Round the end of the wall, in a few straight legs and not a cell at a time.
        assert!(way.len() <= 4, "{way:?}");
        assert!(way.iter().any(|point| point.x > 9.0), "{way:?}");
        // Every leg can be walked: no point of it is over the wall.
        let mut at = from;
        for point in &way {
            for step in 0..=20 {
                let on = at.lerp(*point, step as f32 / 20.0);
                assert!(grid.cell_at(on).and_then(|cell| grid.height(cell)).is_some(), "over the wall at {on}");
            }
            at = *point;
        }
        // And it is near the shortest there is: to the wall's end and back.
        let shortest = from.distance(Vec3::new(9.5, 0.0, 6.0)) + Vec3::new(9.5, 0.0, 6.0).distance(to);
        assert!(length(&way, from) < shortest * 1.15, "{} against {shortest}", length(&way, from));
        // Across open ground the way is the one straight leg.
        assert_eq!(grid.path(from, Vec3::new(10.5, 0.0, 3.5)).unwrap().len(), 1);
    }

    #[test]
    fn where_there_is_no_way_there_is_none_and_a_goal_in_a_wall_means_beside_it() {
        let mut grid = walled();
        for x in 9..12 {
            grid.set((x, 6), None);
        }
        let (from, beyond) = (Vec3::new(2.5, 0.0, 2.5), Vec3::new(2.5, 0.0, 10.5));
        assert!(grid.path(from, beyond).is_none(), "the wall goes right across");
        assert!(grid.path(from, Vec3::new(50.0, 0.0, 2.0)).is_none(), "off the grid");
        // Into the wall itself: as near as there is standing, on this side.
        let way = grid.path(from, Vec3::new(4.5, 0.0, 6.5)).unwrap();
        let end = *way.last().unwrap();
        assert!(end.z < 6.0 && (end.x - 4.5).abs() <= 1.0, "{end}");
        // Standing where one is: there, with nothing to walk.
        assert!(grid.path(from, from).unwrap().iter().all(|point| point.distance(from) < 1e-4));
    }

    #[test]
    fn a_step_too_high_is_not_taken_and_stairs_are() {
        // A ledge two metres up along the far side, with stairs up to it at the right.
        let mut grid = NavGrid::flat(Vec2::ZERO, 1.0, 8, 8, 0.0).with_step(0.5);
        for x in 0..8 {
            for z in 5..8 {
                grid.set((x, z), Some(2.0));
            }
        }
        for (z, height) in [(1, 0.4), (2, 0.8), (3, 1.2), (4, 1.6)] {
            grid.set((7, z), Some(height));
        }
        let way = grid.path(Vec3::new(1.5, 0.0, 3.5), Vec3::new(1.5, 2.0, 6.5)).unwrap();
        assert!(way.iter().any(|point| point.x > 7.0), "up the stairs, not up the face: {way:?}");
        assert!((way.last().unwrap().y - 2.0).abs() < 1e-5);
        // Without the stairs there is no way up.
        grid.set((7, 3), None);
        assert!(grid.path(Vec3::new(1.5, 0.0, 3.5), Vec3::new(1.5, 2.0, 6.5)).is_none());
        // A corner is not cut: between two cells that touch only at a corner there is no way.
        let mut corner = NavGrid::new(Vec2::ZERO, 1.0, 2, 2);
        corner.set((0, 0), Some(0.0));
        corner.set((1, 1), Some(0.0));
        assert!(corner.cells((0, 0), (1, 1)).is_none());
    }

    #[test]
    fn a_grid_is_made_from_a_world_of_blocks() {
        use crate::voxel::{Block, BlockId, ChunkData};
        let mut registry = BlockRegistry::default();
        let stone = registry.register(Block::uniform("stone", 0));
        let mut world = VoxelWorld::default();
        world.insert_chunk(IVec3::ZERO, ChunkData::default());
        // A floor at y = 0, a pillar on it, a low roof over one corner, and a hole.
        for x in 0..8 {
            for z in 0..8 {
                world.set_block(IVec3::new(x, 0, z), stone);
            }
        }
        world.set_block(IVec3::new(3, 1, 3), stone);
        world.set_block(IVec3::new(3, 2, 3), stone);
        world.set_block(IVec3::new(3, 3, 3), stone);
        world.set_block(IVec3::new(6, 2, 6), stone);
        world.set_block(IVec3::new(1, 0, 6), BlockId::AIR);
        let grid = NavGrid::from_voxels(&world, &registry, IVec3::new(0, 0, 0), IVec3::new(7, 6, 7), 2);
        assert_eq!(grid.size(), (8, 8));
        assert_eq!(grid.height((0, 0)), Some(1.0), "on top of the floor");
        assert_eq!(grid.height((3, 3)), Some(4.0), "on top of the pillar, which is too high to step onto");
        assert_eq!(grid.height((6, 6)), Some(3.0), "on the roof: under it there is not room to stand");
        assert_eq!(grid.height((1, 6)), None, "nothing to stand on over the hole");
        let way = grid.path(Vec3::new(1.5, 1.0, 3.5), Vec3::new(5.5, 1.0, 3.5)).unwrap();
        assert!(way.iter().all(|point| (point.y - 1.0).abs() < 1e-5) && way.len() >= 2, "round the pillar: {way:?}");
    }

    /// A navigator set from outside with a speed that is no number, or without end, or below
    /// nothing, moves nothing to where no number is, with or without a controller.
    #[test]
    fn speeds_set_from_outside_leave_everything_a_number() {
        use crate::{app::{App, Stage}, physics::CharacterController};
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(crate::transform::TransformPlugin);
        app.world.insert_resource(walled());
        app.add_systems(Stage::FixedUpdate, navigate);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(50)));
        for speed in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, f32::MAX, -3.0] {
            let mut nav = Navigator::new(speed);
            nav.go_to(Vec3::new(10.5, 0.0, 3.5));
            let walker = app.world.spawn((Transform::from_xyz(2.5, 0.0, 2.5), nav.clone()));
            let driven = app.world.spawn((Transform::from_xyz(2.5, 0.0, 2.5), nav, CharacterController::new(1.8, 0.3)));
            for _ in 0..3 {
                app.update();
            }
            let at = app.world.get::<Transform>(walker).unwrap().translation;
            assert!(at.is_finite(), "speed {speed}: {at}");
            let velocity = app.world.get::<CharacterController>(driven).unwrap().desired_velocity;
            assert!(velocity.is_finite(), "speed {speed}: {velocity}");
        }
    }

    #[test]
    fn a_navigator_walks_its_entity_there_and_says_when_it_cannot() {
        use crate::app::{App, Stage};
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(crate::transform::TransformPlugin);
        app.world.insert_resource(walled());
        app.add_systems(Stage::FixedUpdate, navigate);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(50)));
        let walker = app.world.spawn((Transform::from_xyz(2.5, 0.0, 2.5), Navigator::new(4.0)));
        let goal = Vec3::new(2.5, 0.0, 10.5);
        app.world.get_mut::<Navigator>(walker).unwrap().go_to(goal);
        let mut frames = 0;
        while !app.world.get::<Navigator>(walker).unwrap().arrived && frames < 400 {
            app.update();
            frames += 1;
            let at = app.world.get::<Transform>(walker).unwrap().translation;
            assert!(app.world.resource::<NavGrid>().cell_at(at).and_then(|cell| app.world.resource::<NavGrid>().height(cell)).is_some(), "walked into the wall at {at}");
        }
        let at = app.world.get::<Transform>(walker).unwrap().translation;
        assert!(at.distance(goal) < 0.3, "ended at {at} after {frames} frames");
        // About as long as the way is at its speed, and not a frame at a cell.
        assert!(frames < 120, "{frames} frames");
        // A goal moved within its cell keeps the way it had, ending at the new goal.
        let nav = app.world.get_mut::<Navigator>(walker).unwrap();
        nav.go_to(Vec3::new(2.5, 0.0, 2.5));
        app.update();
        let first = app.world.get::<Navigator>(walker).unwrap().way().to_vec();
        let nearby = Vec3::new(2.6, 0.0, 2.45);
        app.world.get_mut::<Navigator>(walker).unwrap().go_to(nearby);
        app.update();
        let way = app.world.get::<Navigator>(walker).unwrap().way().to_vec();
        assert_eq!(way.len(), first.len());
        assert_eq!(way[..way.len() - 1], first[..first.len() - 1]);
        assert_eq!(way.last(), Some(&nearby));
        // Sent where there is no way, it stands and says so.
        let at = app.world.get::<Transform>(walker).unwrap().translation;
        let nav = app.world.get_mut::<Navigator>(walker).unwrap();
        nav.go_to(Vec3::new(500.0, 0.0, 0.0));
        app.update();
        let nav = app.world.get::<Navigator>(walker).unwrap();
        assert!(nav.stuck && !nav.arrived && nav.way().is_empty());
        assert!(app.world.get::<Transform>(walker).unwrap().translation.distance(at) < 1e-4);
    }

    /// A plain twenty metres square, and an app that walks navigators over it.
    fn open_app() -> crate::app::App {
        use crate::app::{App, Stage};
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(crate::transform::TransformPlugin);
        app.world.insert_resource(NavGrid::flat(Vec2::ZERO, 1.0, 20, 20, 0.0));
        app.add_systems(Stage::FixedUpdate, navigate);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(50)));
        app
    }

    fn walker(app: &mut crate::app::App, from: Vec3, to: Option<Vec3>, avoids: bool) -> crate::ecs::Entity {
        let mut nav = Navigator::new(2.0);
        nav.avoids = avoids;
        if let Some(to) = to {
            nav.go_to(to);
        }
        app.world.spawn((Transform::from_translation(from), nav))
    }

    /// Runs until every one has arrived (or `frames` run out), and says the nearest any two
    /// came, and whether all arrived.
    fn walk(app: &mut crate::app::App, walkers: &[crate::ecs::Entity], goals: usize, frames: usize) -> (f32, bool) {
        let mut nearest = f32::MAX;
        for _ in 0..frames {
            app.update();
            let at: Vec<Vec3> = walkers.iter().map(|walker| app.world.get::<Transform>(*walker).unwrap().translation).collect();
            for (i, a) in at.iter().enumerate() {
                assert!(a.is_finite(), "{a}");
                for b in &at[i + 1..] {
                    nearest = nearest.min(Vec2::new(a.x - b.x, a.z - b.z).length());
                }
            }
            if walkers[..goals].iter().all(|walker| app.world.get::<Navigator>(*walker).unwrap().arrived) {
                return (nearest, true);
            }
        }
        (nearest, false)
    }

    /// Two walking at each other along one line pass, each on its right, without walking
    /// through each other, and both get there.
    #[test]
    fn two_walking_at_each_other_pass_and_both_get_there() {
        let mut app = open_app();
        let (left, right) = (Vec3::new(2.5, 0.0, 10.5), Vec3::new(17.5, 0.0, 10.5));
        let a = walker(&mut app, left, Some(right), true);
        let b = walker(&mut app, right, Some(left), true);
        let (nearest, arrived) = walk(&mut app, &[a, b], 2, 400);
        assert!(arrived, "both get there");
        assert!(nearest > 0.45, "they came {nearest} apart, each 0.3 wide");
        for (who, goal) in [(a, right), (b, left)] {
            assert!(app.world.get::<Transform>(who).unwrap().translation.distance(goal) < 0.6);
        }
    }

    /// One standing in the way is gone round, and isn't moved; with avoiding turned off, the
    /// walker goes straight through it, as before.
    #[test]
    fn one_standing_in_the_way_is_gone_round() {
        let mut app = open_app();
        let (from, to, there) = (Vec3::new(2.5, 0.0, 10.5), Vec3::new(17.5, 0.0, 10.5), Vec3::new(10.0, 0.0, 10.5));
        let a = walker(&mut app, from, Some(to), true);
        let b = walker(&mut app, there, None, true);
        let (nearest, arrived) = walk(&mut app, &[a, b], 1, 400);
        assert!(arrived);
        assert!(nearest > 0.45, "came {nearest} near");
        assert!(app.world.get::<Transform>(b).unwrap().translation.distance(there) < 1e-4, "one standing is not moved");
        let mut app = open_app();
        let a = walker(&mut app, from, Some(to), false);
        let b = walker(&mut app, there, None, true);
        let (nearest, arrived) = walk(&mut app, &[a, b], 1, 400);
        assert!(arrived && nearest < 0.1, "not avoiding, it walks through: {nearest}");
    }

    /// Two making for one place: the first there stands there, and the second, come to it,
    /// has arrived beside it, rather than pushing about it for ever.
    #[test]
    fn two_making_for_one_place_both_arrive() {
        let mut app = open_app();
        let goal = Vec3::new(10.5, 0.0, 10.5);
        let a = walker(&mut app, Vec3::new(4.5, 0.0, 10.5), Some(goal), true);
        let b = walker(&mut app, Vec3::new(17.5, 0.0, 10.5), Some(goal), true);
        let (nearest, arrived) = walk(&mut app, &[a, b], 2, 600);
        assert!(arrived, "both have arrived");
        assert!(nearest > 0.3, "{nearest}");
        for who in [a, b] {
            assert!(app.world.get::<Transform>(who).unwrap().translation.distance(goal) < 1.5);
        }
    }

    /// A radius set from outside that is no number, or without end, or below nothing,
    /// leaves every place a number; and a crowd crossing a square all get there.
    #[test]
    fn radii_past_reason_and_a_crowd_leave_everything_a_number() {
        let mut app = open_app();
        let mut walkers = Vec::new();
        for (at, radius) in [f32::NAN, f32::INFINITY, -2.0, 1e30, 0.0].into_iter().enumerate() {
            let who = walker(&mut app, Vec3::new(2.5 + at as f32 * 0.1, 0.0, 5.5), Some(Vec3::new(15.5, 0.0, 5.5)), true);
            app.world.get_mut::<Navigator>(who).unwrap().radius = radius;
            walkers.push(who);
        }
        walk(&mut app, &walkers, 0, 50);
        // A hundred crossing from four sides.
        let mut app = open_app();
        let mut crowd = Vec::new();
        for i in 0..25 {
            let along = 0.5 + (i % 5) as f32 * 0.6 + (i / 5) as f32 * 3.0;
            let side = [
                (Vec3::new(1.5, 0.0, 3.5 + along), Vec3::new(18.5, 0.0, 3.5 + along)),
                (Vec3::new(18.5, 0.0, 3.5 + along), Vec3::new(1.5, 0.0, 3.5 + along)),
                (Vec3::new(3.5 + along, 0.0, 1.5), Vec3::new(3.5 + along, 0.0, 18.5)),
                (Vec3::new(3.5 + along, 0.0, 18.5), Vec3::new(3.5 + along, 0.0, 1.5)),
            ];
            for (from, to) in side {
                crowd.push(walker(&mut app, from, Some(to), true));
            }
        }
        // All get there, each place a number throughout (`walk` sees to that). How near two
        // come is not asked: jammed together, they squeeze through (see `patience`); two
        // alone keep apart (the tests above).
        let (_, arrived) = walk(&mut app, &crowd, crowd.len(), 1500);
        let there = crowd.iter().filter(|who| app.world.get::<Navigator>(**who).unwrap().arrived).count();
        assert!(arrived, "the crowd all got there: {there} of {}", crowd.len());
    }

    /// A walker moved far off (by a script, say) while it has a way is looked for others
    /// about it there, not past counting.
    #[test]
    fn a_walker_moved_far_off_is_still_looked_after() {
        let mut app = open_app();
        let a = walker(&mut app, Vec3::new(2.5, 0.0, 2.5), Some(Vec3::new(17.5, 0.0, 2.5)), true);
        let b = walker(&mut app, Vec3::new(5.5, 0.0, 2.5), Some(Vec3::new(17.5, 0.0, 9.5)), true);
        app.update();
        app.world.get_mut::<Transform>(a).unwrap().translation = Vec3::new(1e30, 0.0, -1e30);
        app.world.get_mut::<Transform>(b).unwrap().translation = Vec3::new(f32::MAX, 0.0, f32::MIN);
        for _ in 0..3 {
            app.update();
        }
    }

    /// A walker alone gets there as it did before walkers kept out of each other's way: a way
    /// whose last leg cuts a wall's corner, and a walker standing where the grid has no ground.
    #[test]
    fn walkers_off_the_middle_lines_still_get_there() {
        for (from, to) in [(Vec3::new(5.5, 0.0, 5.5), Vec3::new(8.01, 0.0, 9.99)), (Vec3::new(4.5, 0.0, 6.5), Vec3::new(2.5, 0.0, 2.5))] {
            let mut app = open_app();
            app.world.insert_resource(walled());
            let who = walker(&mut app, from, Some(to), true);
            assert!(walk(&mut app, &[who], 1, 600).1, "froze at {}", app.world.get::<Transform>(who).unwrap().translation);
        }
    }

    /// One standing by a wall, a little to the wall's side of a walker's way: the walker goes
    /// round it on the open side, not pinned against the wall for good.
    #[test]
    fn one_standing_by_a_wall_does_not_pin_a_walker() {
        let mut app = open_app();
        for x in 0..20 {
            app.world.resource_mut::<NavGrid>().set((x, 10), None);
        }
        let a = walker(&mut app, Vec3::new(2.5, 0.0, 9.5), Some(Vec3::new(17.5, 0.0, 9.5)), true);
        let b = walker(&mut app, Vec3::new(10.5, 0.0, 9.6), None, true);
        assert!(walk(&mut app, &[a, b], 1, 600).1, "pinned at {}", app.world.get::<Transform>(a).unwrap().translation);
    }
}

