//! Asking the world things: what a ray hits, what overlaps a shape; and moving characters
//! through it without passing into walls.

use glam::{I64Vec3, IVec3, Quat, Vec3};

use super::{
    collide::{self, Manifold},
    shape::{Aabb, Iso, Shape},
    ColliderRecord, PhysicsWorld,
};
use crate::{
    ecs::{Component, Entity, Query, Res, With},
    time::FixedTime,
    transform::{GlobalTransform, Parent, Placed, Transform, Within},
    water::{wades, InWater, FLOATS},
};

/// The most cells of a grid of blocks a moving shape looks at, at once.
const MOST_CELLS: i64 = 4096;
/// The most chunks around a character looked at for whether it waits for them to load.
const MOST_CHUNKS: i64 = 64;

#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub entity: Entity,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

/// The first solid one of these that a ray meets.
pub(super) fn first_met<'a>(colliders: impl IntoIterator<Item = &'a ColliderRecord>, origin: Vec3, dir: Vec3, max_distance: f32) -> Option<RayHit> {
    let dir = dir.normalize_or(Vec3::NEG_Y);
    let inv = dir.recip();
    let mut best: Option<RayHit> = None;
    for c in colliders {
        if c.sensor {
            continue;
        }
        let limit = best.map_or(max_distance, |b| b.distance);
        if !c.shape.is_endless() && c.aabb.ray(origin, inv, limit).is_none() {
            continue;
        }
        if let Some((t, n)) = c.shape.ray(&c.iso, origin, dir, limit) {
            best = Some(RayHit { entity: c.entity, point: origin + dir * t, normal: n, distance: t });
        }
    }
    best
}

impl PhysicsWorld {
    /// The first collider a ray meets within `max_distance`, ignoring sensors and `exclude`.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_distance: f32, exclude: Option<Entity>) -> Option<RayHit> {
        self.raycast_where(origin, dir, max_distance, |entity, _| Some(entity) != exclude)
    }

    /// The first solid collider a ray meets that `keep` accepts, given its entity and
    /// whether it belongs to a moving body (not fixed scenery).
    pub fn raycast_where(&self, origin: Vec3, dir: Vec3, max_distance: f32, keep: impl Fn(Entity, bool) -> bool) -> Option<RayHit> {
        first_met(self.colliders.iter().filter(|c| !c.sensor && keep(c.entity, c.body.is_some())), origin, dir, max_distance)
    }

    /// The solid colliders that reach into a box and that a collider of these layers and this
    /// mask touches, but for those `mine`: what many short rays from about one place may meet.
    pub(super) fn near(&self, bounds: &Aabb, (layers, mask): (u32, u32), mine: impl Fn(Entity) -> bool) -> Vec<&ColliderRecord> {
        let touches = |c: &&ColliderRecord| !c.sensor && c.layers & mask != 0 && layers & c.mask != 0;
        let within = |c: &&ColliderRecord| c.shape.is_endless() || c.aabb.overlaps(bounds);
        self.colliders.iter().filter(touches).filter(within).filter(|c| !mine(c.entity)).collect()
    }

    /// The height of the ground below `p` (the first surface a ray straight down meets).
    pub fn ground_height(&self, p: Vec3, exclude: Option<Entity>) -> Option<f32> {
        self.raycast(p + Vec3::Y * 2.0, Vec3::NEG_Y, 50.0, exclude).map(|h| h.point.y)
    }

    /// Every entity whose collider overlaps `shape` placed at `iso`.
    pub fn overlaps(&self, shape: &Shape, iso: &Iso, exclude: Option<Entity>) -> Vec<Entity> {
        let bounds = shape.aabb(iso);
        let mut out = Vec::new();
        let mut scratch = Vec::new();
        for c in &self.colliders {
            if Some(c.entity) == exclude || out.contains(&c.entity) || !c.aabb.overlaps(&bounds) {
                continue;
            }
            scratch.clear();
            collide::contact(shape, iso, &c.shape, &c.iso, &mut scratch);
            if scratch.iter().any(|m| m.points.iter().any(|p| p.1 > 0.0)) {
                out.push(c.entity);
            }
        }
        out
    }

    /// Moves `shape` from `iso` by `motion`, sliding along whatever it runs into, and returns
    /// where it ends up and the steepest ground normal it stood on (if any). Solid colliders
    /// that `ignore` returns true for are passed through.
    pub fn slide(&self, shape: &Shape, iso: Iso, motion: Vec3, exclude: Option<Entity>, ignore: impl Fn(Entity) -> bool) -> (Vec3, Option<Vec3>) {
        self.slide_among(shape, iso, motion, exclude, ignore, &|_| false)
    }

    /// As [`slide`](Self::slide), meeting as well the solid cells of a grid of one-metre blocks
    /// (a voxel world's): `solid(cell)` says whether the block from `cell` to `cell + 1` is.
    /// A shape too big to look at each cell it covers (more than 4096) meets none.
    pub fn slide_among(&self, shape: &Shape, iso: Iso, motion: Vec3, exclude: Option<Entity>, ignore: impl Fn(Entity) -> bool, solid: &dyn Fn(IVec3) -> bool) -> (Vec3, Option<Vec3>) {
        let block = Shape::cuboid(Vec3::splat(0.5));
        let mut position = iso.position;
        let mut ground: Option<Vec3> = None;
        // Move in small enough pieces not to pass through thin things.
        let size = match shape {
            Shape::Sphere { radius } | Shape::Capsule { radius, .. } => *radius,
            _ => 0.2,
        };
        let steps = ((motion.length() / (size * 0.5)).ceil() as usize).clamp(1, 128);
        let step = motion / steps as f32;
        let mut scratch: Vec<Manifold> = Vec::new();
        for _ in 0..steps {
            position += step;
            // Push out of everything overlapping, a few passes.
            for _ in 0..4 {
                let here = Iso::new(position, iso.rotation);
                let bounds: Aabb = shape.aabb(&here).expand(0.01);
                let mut pushed = false;
                // Out of what it overlaps: the manifold normal points from us to them, so we
                // move the other way.
                let push_out = |scratch: &[Manifold], position: &mut Vec3, pushed: &mut bool, ground: &mut Option<Vec3>| {
                    for m in scratch {
                        let depth = m.points.iter().map(|p| p.1).fold(0.0f32, f32::max);
                        if depth > 1e-4 {
                            *position -= m.normal * depth;
                            *pushed = true;
                            let up = -m.normal;
                            if up.y > 0.5 && ground.is_none_or(|g| up.y > g.y) {
                                *ground = Some(up);
                            }
                        }
                    }
                };
                for c in &self.colliders {
                    if c.sensor || Some(c.entity) == exclude || ignore(c.entity) || !c.aabb.overlaps(&bounds) {
                        continue;
                    }
                    scratch.clear();
                    collide::contact(shape, &here, &c.shape, &c.iso, &mut scratch);
                    push_out(&scratch, &mut position, &mut pushed, &mut ground);
                }
                let (low, high) = (bounds.min.floor().as_ivec3(), bounds.max.floor().as_ivec3());
                let cells = (high.as_i64vec3() - low.as_i64vec3() + I64Vec3::ONE).max(I64Vec3::ZERO);
                if cells.x.saturating_mul(cells.y).saturating_mul(cells.z) <= MOST_CELLS {
                    for z in low.z..=high.z {
                        for y in low.y..=high.y {
                            for x in low.x..=high.x {
                                let cell = IVec3::new(x, y, z);
                                if !solid(cell) {
                                    continue;
                                }
                                // From where the blocks before have pushed it: two blocks of
                                // one wall don't each push it the whole way.
                                scratch.clear();
                                collide::contact(shape, &Iso::new(position, iso.rotation), &block, &Iso::new(cell.as_vec3() + Vec3::splat(0.5), Quat::IDENTITY), &mut scratch);
                                // Only out through a face with no block beyond it: a push
                                // into the next block (off an edge or face between two) is
                                // a seam, not a surface.
                                scratch.retain(|m| {
                                    let out = -m.normal;
                                    (0..3).all(|axis| out[axis].abs() <= 1e-3 || !solid(cell + IVec3::AXES[axis] * out[axis].signum() as i32))
                                });
                                push_out(&scratch, &mut position, &mut pushed, &mut ground);
                            }
                        }
                    }
                }
                if !pushed {
                    break;
                }
            }
        }
        (position, ground)
    }
}

impl PhysicsWorld {
    /// Where a character lifted clear of a step comes down onto its edge: straight below `lifted`,
    /// as low as it goes without touching. None if there is nothing to step onto `ahead`: no
    /// ground that can be stood on, no higher than `step` over its feet, which are `feet` below.
    fn step_up(&self, shape: &Shape, lifted: Vec3, ahead: Vec3, feet: f32, step: f32, entity: Entity) -> Option<Vec3> {
        let over = self.raycast(lifted + ahead - Vec3::Y * (feet - step - 0.01), Vec3::NEG_Y, step, Some(entity))?;
        if over.distance <= 1e-4 || over.normal.y < 0.7 {
            return None;
        }
        let mut scratch = Vec::new();
        let mut free = |high: f32| {
            let here = Iso::new(Vec3::new(lifted.x, high, lifted.z), Quat::IDENTITY);
            let bounds = shape.aabb(&here);
            !self.colliders.iter().filter(|c| !c.sensor && c.entity != entity && c.aabb.overlaps(&bounds)).any(|c| {
                scratch.clear();
                collide::contact(shape, &here, &c.shape, &c.iso, &mut scratch);
                scratch.iter().any(|m| m.points.iter().any(|p| p.1 > 1e-3))
            })
        };
        let (mut low, mut high) = (lifted.y - step, lifted.y);
        if !free(high) {
            return None;
        }
        for _ in 0..8 {
            let middle = (low + high) * 0.5;
            if free(middle) { high = middle } else { low = middle }
        }
        Some(Vec3::new(lifted.x, high, lifted.z))
    }
}

/// How fast one who is in deep water climbs out of it, in metres a second.
const CLIMBS: f32 = 1.7;

/// One who floats or stands deep in water, and goes against a side that is no more than a step over
/// it, comes up it: there is no other way out of a pool with walls.
#[allow(clippy::too_many_arguments)]
fn climb_out(world: &PhysicsWorld, entity: Entity, was: Vec3, at: Vec3, c: &mut CharacterController, level: f32, dt: f32, solid: &dyn Fn(IVec3) -> bool) {
    let wish = Vec3::new(c.desired_velocity.x, 0.0, c.desired_velocity.z);
    let went = Vec3::new(at.x - was.x, 0.0, at.z - was.z);
    let speed = wish.length().min(wades(0.5, c.height));
    if speed < 0.1 || !speed.is_finite() || went.dot(wish / wish.length()) > speed * dt * 0.35 {
        return;
    }
    let over = Iso::new(at.with_y((level + c.step_height + c.height * 0.5).max(at.y)), Quat::IDENTITY);
    let way = wish / wish.length() * (c.radius * 0.5 + 0.05);
    let (there, _) = world.slide_among(&c.shape(), over, way, Some(entity), |_| false, solid);
    if (there - over.position).dot(way) > way.length_squared() * 0.8 && (there.y - over.position.y).abs() < 0.05 {
        c.vertical_velocity = c.vertical_velocity.max(CLIMBS);
    }
}

/// A walking body: a kinematic capsule the game steers by setting `desired_velocity` (the
/// horizontal part is used). It falls, stands on the ground, walks up steps and gentle slopes,
/// and slides along walls. Its entity's place is the capsule's centre, and which way is up is the
/// world's own, whatever the entity is under.
#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.CharacterController")]
pub struct CharacterController {
    pub height: f32,
    pub radius: f32,
    pub desired_velocity: Vec3,
    /// Tallest step it walks up without a jump.
    pub step_height: f32,
    pub jump_speed: f32,
    /// Set to jump on the next step, if on the ground.
    pub jump: bool,
    pub grounded: bool,
    pub vertical_velocity: f32,
}

impl Component for CharacterController {}

impl CharacterController {
    pub fn new(height: f32, radius: f32) -> Self {
        Self {
            height,
            radius,
            desired_velocity: Vec3::ZERO,
            step_height: 0.3,
            jump_speed: 4.5,
            jump: false,
            grounded: false,
            vertical_velocity: 0.0,
        }
    }

    pub fn shape(&self) -> Shape {
        Shape::capsule(self.height, self.radius)
    }
}

/// The fastest a character falls, in metres a second (about a person's speed in free fall).
pub const MAX_FALL_SPEED: f32 = 55.0;

/// Those to be moved, what each is under, and the water it is in.
type Characters<'w> = Query<'w, (Entity, &'static mut Transform, &'static mut CharacterController, Option<&'static Parent>, Option<&'static InWater>)>;

/// A voxel world, if there is one: its blocks, what kinds they are, and which chunks it has.
type Voxels<'w> = (Option<Res<'w, crate::voxel::VoxelWorld>>, Option<Res<'w, crate::voxel::BlockRegistry>>, Option<Res<'w, crate::voxel::VoxelSettings>>);

/// Whether something round stands just where a character of this height does, or straight over or
/// under its middle.
fn in_place_of(other: &ColliderRecord, at: Vec3, height: f32) -> bool {
    let round = matches!(other.shape, Shape::Capsule { .. } | Shape::Sphere { .. });
    let off = other.iso.position - at;
    round && off.x.abs().max(off.z.abs()) < 1e-5 && off.y.abs() < height * 0.5
}

pub(super) fn move_characters(
    fixed: Res<FixedTime>,
    world: Res<PhysicsWorld>,
    settings: Option<Res<super::PhysicsSettings>>,
    (voxels, blocks, voxel_settings): Voxels,
    viewers: Query<&GlobalTransform, With<crate::voxel::ChunkViewer>>,
    placed: Placed,
    mut characters: Characters,
) {
    let dt = fixed.timestep_secs();
    // A voxel world's blocks are met as boxes: those loaded. A character near space that the
    // world is bringing (around its viewer, as streaming does) but hasn't yet waits for it,
    // rather than falling through the ground still to come. Space nothing brings, such as above
    // and below the world's chunks or beyond the viewer's reach, holds no blocks.
    let voxels = voxels.as_deref().zip(blocks.as_deref());
    let solid = |cell: IVec3| voxels.is_some_and(|(world, registry)| world.get_block(cell).is_some_and(|id| registry.is_solid(id)));
    let viewer = viewers.iter().next().map(GlobalTransform::translation);
    let waiting = |bounds: Aabb| {
        let (Some((world, _)), Some(range), Some(viewer)) = (voxels, voxel_settings.as_deref(), viewer) else { return false };
        let (low, high) = (crate::voxel::chunk_of(bounds.min.floor().as_ivec3()), crate::voxel::chunk_of(bounds.max.floor().as_ivec3()));
        let chunks = (high.as_i64vec3() - low.as_i64vec3() + I64Vec3::ONE).max(I64Vec3::ZERO);
        // Spanning more than a few chunks a step is a thing flung, not walking: not held.
        if chunks.x.saturating_mul(chunks.y).saturating_mul(chunks.z) > MOST_CHUNKS {
            return false;
        }
        (low.z..=high.z).any(|z| (low.y..=high.y).any(|y| (low.x..=high.x).any(|x| {
            let chunk = IVec3::new(x, y, z);
            range.brings(viewer, chunk) && !world.contains_chunk(chunk)
        })))
    };
    let gravity = super::PhysicsSettings::of(settings.as_deref()).gravity;
    let walk = |entity: Entity, at: &mut Vec3, c: &mut CharacterController, water: Option<&InWater>| {
        let shape = c.shape();
        // As far as it could go this step, and a block more.
        let reach = (c.desired_velocity.length() + c.vertical_velocity.abs() + c.jump_speed) * dt + c.step_height + 1.0;
        if waiting(shape.aabb(&Iso::new(*at, Quat::IDENTITY)).expand(reach)) {
            c.vertical_velocity = 0.0;
            c.grounded = false;
            return;
        }
        // Buried in a block (the ground came in around it): it climbs straight out, a block a
        // step, as no face of a block among others pushes it out.
        if at.is_finite() && solid(at.floor().as_ivec3()) {
            at.y = at.y.floor() + 1.0 + c.height * 0.5;
            c.vertical_velocity = 0.0;
            c.grounded = false;
            return;
        }
        if c.grounded && c.jump {
            c.vertical_velocity = c.jump_speed;
        }
        c.jump = false;
        // As fast as anything falls through air: falling longer is no faster.
        c.vertical_velocity = (c.vertical_velocity + gravity.y * dt).max(-MAX_FALL_SPEED);
        let mut horizontal = Vec3::new(c.desired_velocity.x, 0.0, c.desired_velocity.z) * dt;
        // How far in the water it is, as a part of its height: as much of its weight is borne, all
        // of it where it floats, and it is held back both up and down and the way it goes.
        let part = water.map_or(0.0, |water| ((water.level - at.y) / c.height + 0.5).clamp(0.0, 1.0));
        if part > 0.0 {
            c.vertical_velocity -= gravity.y * dt * part / FLOATS;
            c.vertical_velocity /= 1.0 + part * (1.6 + 1.2 * c.vertical_velocity.abs()) * dt;
            horizontal = horizontal.clamp_length_max(wades(part, c.height) * dt);
            // Where the water flows it bears them along: one who stands keeps some footing against
            // it, the less the deeper; one who floats goes with it.
            let moving = water.map_or(glam::Vec2::ZERO, |water| water.moving);
            if moving != glam::Vec2::ZERO {
                let footing = if c.grounded { 0.65 } else { 1.0 };
                horizontal += Vec3::new(moving.x, 0.0, moving.y) * dt * part.powf(1.5) * footing;
            }
        }
        // In the very place of another there is no way out from between them: a hair aside there
        // is, and each goes its own way there.
        if world.colliders.iter().any(|other| other.entity != entity && !other.sensor && in_place_of(other, *at, c.height)) {
            let way = glam::Vec2::from_angle(entity.index() as f32 * 2.4) * 1e-3;
            *at += Vec3::new(way.x, 0.0, way.y);
        }
        let iso = Iso::new(*at, Quat::IDENTITY);
        // On the way up it is not looking for ground to stand on: it goes where its speed
        // takes it, and stops rising if something is overhead.
        if c.vertical_velocity > 0.0 {
            let rise = c.vertical_velocity * dt;
            let (free, _) = world.slide_among(&shape, iso, horizontal + Vec3::Y * rise, Some(entity), |_| false, &solid);
            if free.y - iso.position.y < rise * 0.5 {
                c.vertical_velocity = 0.0;
            }
            *at = free;
            c.grounded = false;
            return;
        }
        // Lift by the step height, move across, then settle back down: steps are climbed.
        let lifted = Iso::new(iso.position + Vec3::Y * c.step_height, Quat::IDENTITY);
        let (across, _) = world.slide_among(&shape, lifted, horizontal, Some(entity), |_| false, &solid);
        let fall = (c.vertical_velocity * dt - c.step_height).min(-c.step_height);
        let (mut settled, mut ground) = world.slide_among(&shape, Iso::new(across, Quat::IDENTITY), Vec3::Y * fall, Some(entity), |_| false, &solid);
        // Pushed back as it came down: its round foot is on the edge of a step, or against what
        // is no step. Onto a step it goes, coming down no further than onto that edge; but only
        // one that was walking does, and none that falls past.
        let back = Vec3::new(settled.x - across.x, 0.0, settled.z - across.z);
        if c.grounded && c.vertical_velocity <= 0.0 && back.length() > horizontal.length() * 0.1 + 1e-4 && horizontal != Vec3::ZERO {
            if let Some(on) = world.step_up(&shape, across, -back.normalize() * (c.radius + 0.02), c.height * 0.5 + c.step_height, c.step_height, entity) {
                (settled, ground) = (on, Some(Vec3::Y));
            }
        }
        // Which way the ground faces straight under its middle, if there is any there: one that is
        // against an edge beside its middle has none, and goes off it.
        let under = |at: Vec3| world.raycast(at, Vec3::NEG_Y, c.height * 0.5 + c.step_height, Some(entity)).map(|hit| hit.normal).filter(|up| up.y > 0.5);
        if let Some(up) = ground.filter(|_| c.grounded && horizontal == Vec3::ZERO && back != Vec3::ZERO && back.length() < 5e-3) {
            // One who stands on a slope was pushed out of it the way it faces, a hair down the hill
            // in every step: they stay over where they stand.
            if under(settled).is_some_and(|below| below.dot(up) > 0.999) {
                settled = Vec3::new(across.x, settled.y + back.dot(up) / up.y, across.z);
            }
        } else if let Some(below) = (c.grounded && ground.is_none()).then(|| under(settled)).flatten() {
            // Down a hill the ground goes away from under it quicker than it falls. It keeps to the
            // ground as far down as that falls away by its slope, where it was or where it is now,
            // in the way it went, and a hair more, for one that the two sides of a hollow pushed
            // up: any further is a drop, and it falls.
            let falls = |up: Vec3| (1.0 - up.y * up.y).max(0.0).sqrt() / up.y;
            let most = horizontal.length() * under(iso.position).map_or(0.0, falls).max(falls(below)) + 0.01;
            let (lower, found) = world.slide_among(&shape, Iso::new(settled, Quat::IDENTITY), Vec3::NEG_Y * most, Some(entity), |_| false, &solid);
            if let Some(up) = found {
                // It was pushed out the way that ground faces, and so aside: straight down it is here.
                let aside = Vec3::new(lower.x - settled.x, 0.0, lower.z - settled.z);
                settled.y = settled.y.min(lower.y + aside.dot(up) / up.y);
                ground = found;
            }
        }
        let grounded = ground.is_some() && c.vertical_velocity <= 0.0;
        // Only snap down onto ground within a step; otherwise fall freely from where we were.
        let dropped = across.y - settled.y;
        *at = if grounded || dropped <= c.step_height + 1e-3 {
            settled
        } else {
            let (free, _) = world.slide_among(&shape, iso, horizontal + Vec3::Y * c.vertical_velocity * dt, Some(entity), |_| false, &solid);
            free
        };
        c.grounded = grounded;
        if grounded {
            c.vertical_velocity = 0.0;
        }
    };
    // Where they are in the world, whatever they are under there.
    for (entity, mut transform, mut c, parent, water) in &mut characters {
        let Some(within) = Within::of(parent, &placed) else { continue };
        let was = within.out(transform.translation);
        let mut at = was;
        walk(entity, &mut at, &mut c, water);
        // From where it floats or stands deep, or on its way up already.
        let deep = |water: &InWater| water.level - at.y > 0.0 || !c.grounded && c.vertical_velocity > 0.0;
        if let Some(water) = water.filter(|water| at.is_finite() && deep(water)) {
            climb_out(&world, entity, was, at, &mut c, water.level, dt, &solid);
        }
        if at != was {
            transform.translation = within.back(at);
        }
    }
}
