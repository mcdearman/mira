//! Explosions: a push out from a point on everything near it that it can reach, the breaking of
//! what it pushes too hard, a gust that blows cloth and ropes away, and a flash, smoke and dust.
//!
//! Put a [`Blast`] on an entity and it goes off where the entity is: when its `fuse` has burnt
//! (seconds from when the game starts, or from when it was put down), when it is knocked hard
//! enough, or when another blast reaches it. Or set one off from code with [`explode`]. Once it has
//! gone off its entity is gone, and whatever look it had.
//!
//! Each body within its `radius` is pushed straight away from it, and up by its `lift`: as hard as
//! the blast is `strength`, over as much of it as faces the blast, less the further it is, and
//! less again for each of the few lines from the blast to it that something stands in the way of.
//! Breakables are hit as hard (see [`super::breakable`]), and blasts it reaches are set off a moment
//! later, so that barrels go off one after another.

#[cfg(test)]
mod tests;

use glam::Vec3;

use super::{
    breakable::{wake_round, would_break, Breaking, Hit},
    convex::ConvexHull,
    Aabb, BodyKind, Collider, PhysicsWorld, RigidBody, Shape, WindKind, WindShape, WindZone,
};
use crate::{
    app::{App, Plugin, Stage},
    assets::Assets,
    asset_server::Model,
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    prefab::PrefabInstance,
    reflect::{NotSaved, Reflect},
    render::{Color, Material, Mesh, Mesh3d, Particles, PointLight},
    time::FixedTime,
    transform::{despawn_recursive, Children, Interpolate, Name, Parent, Placing, Transform},
};

/// An explosion where its entity is. See the module.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Blast", default)]
pub struct Blast {
    /// How hard it pushes: newton-seconds on each square metre of what is a metre from it. A box
    /// of 50 kg three metres off is thrown at about seven metres a second by the 2500 it comes
    /// with.
    pub strength: f32,
    /// How far it reaches, in metres: nothing beyond is touched.
    pub radius: f32,
    /// How much of its push goes up as well as out, 0 to 2.
    pub lift: f32,
    /// Seconds from when the game starts, or from when it is put down, till it goes off; less
    /// than nought for never by itself.
    pub fuse: f32,
    /// A knock this hard sets it off, in newton-seconds; 0 for none.
    pub knock: f32,
    /// Whether another blast that reaches it sets it off.
    pub chains: bool,
    /// Whether it lets out a flash, smoke and dust.
    pub show: bool,
}

impl Component for Blast {}

impl Default for Blast {
    fn default() -> Self {
        Self { strength: 2500.0, radius: 8.0, lift: 0.4, fuse: 1.0, knock: 0.0, chains: true, show: true }
    }
}

impl Blast {
    /// What is in an explosive barrel: it goes off when knocked hard or when a blast reaches it.
    pub fn barrel() -> Self {
        Self { strength: 3000.0, radius: 7.0, fuse: -1.0, knock: 600.0, ..Self::default() }
    }

    /// Its settings within reason.
    fn sound(&self) -> Self {
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let usual = Self::default();
        Self {
            strength: within(self.strength, 0.0, 1e6, usual.strength),
            radius: within(self.radius, 0.1, 200.0, usual.radius),
            lift: within(self.lift, 0.0, 2.0, usual.lift),
            fuse: if self.fuse.is_nan() { usual.fuse } else { self.fuse.min(1e7) },
            knock: within(self.knock, 0.0, 1e9, 0.0),
            chains: self.chains,
            show: self.show,
        }
    }
}

/// How a blast's fuse has burnt. Not saved: one loaded starts again.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Fuse", default)]
pub struct Fuse {
    /// Seconds since it came.
    pub burnt: f32,
    /// Seconds till another blast that reached it sets it off.
    pub lit: Option<f32>,
}

impl Component for Fuse {}

/// An explosive barrel: a drum of 200 litres that is a body and has a red look of its own, with a
/// [`Blast`] beside it to be what it is.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Barrel", default)]
pub struct Barrel {
    pub radius: f32,
    pub height: f32,
    /// Kilograms.
    pub mass: f32,
    pub paint: Color,
}

impl Component for Barrel {}

impl Default for Barrel {
    fn default() -> Self {
        Self { radius: 0.29, height: 0.88, mass: 60.0, paint: Color::rgb(0.42, 0.025, 0.015) }
    }
}

impl Barrel {
    fn sound(&self) -> (f32, f32, f32) {
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        (within(self.radius, 0.02, 5.0, 0.29), within(self.height, 0.04, 10.0, 0.88), within(self.mass, 0.1, 1e5, 60.0))
    }

    fn collider(&self) -> Collider {
        let (radius, height, _) = self.sound();
        Collider::new(Shape::convex(ConvexHull::prism(radius, height * 0.5, 12))).with_friction(0.5).with_restitution(0.15)
    }
}

/// The plain look a barrel was given: its part, and the size and paint it was made for.
#[derive(Default)]
struct Dressed {
    seen: bool,
    made: Option<Made>,
}

type Made = (Entity, (f32, f32, f32), [u32; 3]);

impl Component for Dressed {}

/// What a blast left that dies away: a gust and a flash of light. Not saved.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Fading", default)]
pub struct Fading {
    pub age: f32,
    pub life: f32,
    /// The gust's speed and the light's brightness when it began.
    pub wind: f32,
    pub light: f32,
}

impl Component for Fading {}

/// The set blasts go off in, after the step and before breakables break.
pub const BLASTS: &str = "mira.physics.blasts";

/// The most a blast speeds a body up by, in metres a second.
const FASTEST: f32 = 40.0;

/// How many lines are looked along from a blast to each thing near it.
const LINES: usize = 5;

/// Sets off an explosion at a place now: `strength` and `radius` as a [`Blast`]'s, the rest as one
/// comes. For code, scripts and agents.
pub fn explode(world: &mut World, at: Vec3, strength: f32, radius: f32) {
    let blast = Blast { strength, radius, ..Blast::default() }.sound();
    explode_as(world, at, &blast, None);
}

/// Everything a blast does, as it goes off. `own` is the entity it was on, which is neither pushed
/// nor in the way.
pub fn explode_as(world: &mut World, at: Vec3, blast: &Blast, own: Option<Entity>) {
    if !at.is_finite() {
        return;
    }
    let blast = blast.sound();
    let reach = Aabb { min: at - Vec3::splat(blast.radius), max: at + Vec3::splat(blast.radius) };
    // Everything solid near it, each entity once, with all of its bounds.
    let mut near: Vec<(Entity, Aabb)> = Vec::new();
    if let Some(physics) = world.get_resource::<PhysicsWorld>() {
        for c in physics.colliders() {
            if c.sensor || c.shape.is_endless() || Some(c.entity) == own || !c.aabb.overlaps(&reach) {
                continue;
            }
            match near.iter_mut().find(|(e, _)| *e == c.entity) {
                Some((_, bounds)) => *bounds = bounds.union(&c.aabb),
                None => near.push((c.entity, c.aabb)),
            }
        }
    }
    let mut lit = Vec::new();
    for (entity, bounds) in near {
        let pushed = world.get::<RigidBody>(entity).is_some_and(|b| b.kind == BodyKind::Dynamic);
        let breaks = world.has::<Breaking>(entity);
        let chains = world.get::<Blast>(entity).is_some_and(|b| b.chains);
        if !pushed && !breaks && !chains {
            continue;
        }
        let closest = at.clamp(bounds.min, bounds.max);
        let distance = closest.distance(at);
        if distance > blast.radius {
            continue;
        }
        let middle = bounds.center();
        let open = exposure(world, at, entity, own, &bounds);
        if open <= 0.0 {
            continue;
        }
        let out = (middle - at).normalize_or(Vec3::Y);
        let dir = (out + Vec3::Y * blast.lift).normalize_or(Vec3::Y);
        let size = bounds.max - bounds.min;
        let facing = out.x.abs() * size.y * size.z + out.y.abs() * size.x * size.z + out.z.abs() * size.x * size.y;
        let taper = (1.0 - distance / blast.radius).max(0.0).powi(2);
        let push = blast.strength * facing * taper * open / distance.max(0.5);
        if push <= 0.0 {
            continue;
        }
        // What it breaks, its pieces are pushed for, and not the whole as well.
        if pushed && !would_break(world, entity, push) {
            let mass = world.get::<Collider>(entity).zip(world.get::<RigidBody>(entity)).map_or(1.0, |(c, b)| b.mass_with(c));
            if let Some(body) = world.get_mut::<RigidBody>(entity) {
                let impulse = dir * push.min(mass * FASTEST);
                // Off its middle a little, toward the blast, so that it turns as it goes.
                body.apply_impulse_at(impulse, (closest - middle) * 0.4);
            }
        }
        if let Some(breaking) = world.get_mut::<Breaking>(entity) {
            breaking.take(Hit { impulse: push, at, push: dir, by: None, blast: true });
        }
        if chains {
            lit.push((entity, 0.06 + distance * 0.015));
        }
    }
    for (entity, after) in lit {
        if let Some(fuse) = world.get_mut::<Fuse>(entity) {
            fuse.lit = Some(fuse.lit.map_or(after, |had: f32| had.min(after)));
        }
    }
    wake_round(world, own, reach);
    // The air thrown out, for cloth and ropes and smoke, and its light: both die away at once.
    let gust = (blast.strength / 60.0).clamp(6.0, 70.0);
    world.spawn((
        Transform::from_translation(at),
        WindZone { shape: WindShape::Ball { radius: blast.radius }, kind: WindKind::Out, speed: gust, falloff: 0.2, outside: 1.0, flutter: 0.0 },
        Fading { age: 0.0, life: 0.45, wind: gust, light: 0.0 },
        NotSaved,
        Name::new("Blast wind"),
    ));
    if blast.show {
        // Some ten times a lamp, for a moment.
        let light = (blast.strength * 0.02).min(500.0);
        world.spawn((
            Transform::from_translation(at + Vec3::Y * 0.5),
            PointLight { color: Color::rgb(1.0, 0.62, 0.3), intensity: light, range: blast.radius * 3.0, shadows: false },
            Fading { age: 0.0, life: 0.3, wind: 0.0, light },
            NotSaved,
            Name::new("Blast flash"),
        ));
        show(world, at, &blast);
        // And smoke that rises, curls and goes with the wind: a ball of it as wide as a fifth of
        // the blast's reach, hot at its middle.
        let scale = (blast.radius / 8.0).clamp(0.3, 4.0);
        crate::physics::smoke::puff(world, at + Vec3::Y * 0.4 * scale, 4.0 * scale * scale * scale, 400.0);
    }
}

/// How much of a thing a blast can see, 0 to 1: the part of a few lines to it that nothing else is
/// in the way of.
fn exposure(world: &World, at: Vec3, entity: Entity, own: Option<Entity>, bounds: &Aabb) -> f32 {
    let Some(physics) = world.get_resource::<PhysicsWorld>() else { return 1.0 };
    let middle = bounds.center();
    let half = (bounds.max - bounds.min) * 0.5 * 0.6;
    let towards = [Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0)];
    let mut open = 0;
    for corner in towards.iter().take(LINES) {
        let to = middle + *corner * half;
        let line = to - at;
        let length = line.length();
        if length < 1e-3 {
            open += 1;
            continue;
        }
        let blocked = physics.raycast_where(at, line / length, length - 0.02, |e, _| e != entity && Some(e) != own);
        // Something of the same that it is under or beside is no shelter: only what stands
        // between, well short of it.
        if blocked.is_none_or(|hit| hit.distance > length * 0.98) {
            open += 1;
        }
    }
    open as f32 / LINES as f32
}

/// A blast's flash, its smoke, and the dust it raises.
fn show(world: &mut World, at: Vec3, blast: &Blast) {
    let Some(particles) = world.get_resource_mut::<Particles>() else { return };
    let scale = (blast.radius / 8.0).clamp(0.3, 4.0);
    let many = |n: f32| ((n * scale).round() as usize).clamp(2, 60);
    let random_dir = |p: &mut Particles, up: f32| Vec3::new(p.random() - 0.5, p.random() * up, p.random() - 0.5).normalize_or(Vec3::Y);
    // The flash: light of its own, gone in a moment.
    for _ in 0..many(5.0) {
        let dir = random_dir(particles, 0.8);
        let mut flash = particles.puff(at + dir * 0.3 * scale, dir * 2.0);
        (flash.flash, flash.color, flash.size, flash.spread, flash.life, flash.opacity, flash.rise, flash.drag) = (true, Vec3::new(14.0, 7.0, 2.2), 1.1 * scale, 2.5, 0.16, 1.0, 0.0, 6.0);
        particles.emit(flash);
    }
    // The fire, thrown out and burning away.
    for _ in 0..many(12.0) {
        let dir = random_dir(particles, 0.9);
        let speed = 3.0 + particles.random() * 5.0;
        let mut fire = particles.puff(at + dir * 0.2, dir * speed * scale.sqrt());
        (fire.flash, fire.color, fire.size, fire.spread, fire.life, fire.opacity, fire.rise, fire.drag) = (true, Vec3::new(3.5, 1.3, 0.35), 0.5 * scale, 3.0, 0.45 + particles.random() * 0.25, 0.9, 1.0, 3.0);
        particles.emit(fire);
    }
    // Smoke, dark and climbing.
    for _ in 0..many(18.0) {
        let dir = random_dir(particles, 1.2);
        let speed = 2.0 + particles.random() * 6.0;
        let mut smoke = particles.puff(at + dir * 0.4 * scale, dir * speed * scale.sqrt());
        let grey = 0.06 + particles.random() * 0.05;
        (smoke.color, smoke.size, smoke.spread, smoke.life, smoke.opacity, smoke.rise, smoke.drag) = (Vec3::splat(grey), 0.6 * scale, 6.0, 7.0 + particles.random() * 4.0, 0.85, 0.9, 1.6);
        particles.emit(smoke);
    }
    // Dust thrown out along the ground.
    for _ in 0..many(14.0) {
        let angle = particles.random() * std::f32::consts::TAU;
        let dir = Vec3::new(angle.cos(), 0.08, angle.sin());
        let speed = 5.0 + particles.random() * 6.0;
        let mut dust = particles.puff(at + dir * 0.5, dir * speed * scale.sqrt());
        (dust.color, dust.size, dust.spread, dust.life, dust.opacity, dust.rise, dust.drag) = (Vec3::new(0.36, 0.31, 0.25), 0.4 * scale, 6.0, 4.0 + particles.random() * 3.0, 0.5, 0.1, 2.5);
        particles.emit(dust);
    }
}

/// Gives a new blast its fuse.
fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Fuse>(entity) {
        world.insert(entity, Fuse::default());
    }
}

/// Gives a new barrel what it lacks.
fn barrel_arrives(world: &mut World, entity: Entity) {
    let Some(barrel) = world.get::<Barrel>(entity).cloned() else { return };
    let (_, height, mass) = barrel.sound();
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::from_xyz(0.0, height * 0.5, 0.0));
    }
    if !world.has::<Collider>(entity) {
        world.insert(entity, barrel.collider());
    }
    if !world.has::<RigidBody>(entity) {
        world.insert(entity, RigidBody::dynamic().with_mass(mass));
    }
    if !world.has::<Interpolate>(entity) {
        world.insert(entity, Interpolate::default());
    }
    world.insert(entity, Dressed::default());
}

fn barrel_leaves(world: &mut World, entity: Entity) {
    if let Some((part, ..)) = world.remove::<Dressed>(entity).and_then(|dressed| dressed.made) {
        world.despawn(part);
    }
}

/// Every frame: each barrel's plain look, while it has none of its own.
fn dress(world: &mut World) {
    let Some(all) = world.storage::<Barrel>().map(|all| all.entities().to_vec()) else { return };
    for entity in all {
        let (Some(barrel), Some(dressed)) = (world.get::<Barrel>(entity).cloned(), world.get_mut::<Dressed>(entity)) else { continue };
        let mut dressed = std::mem::take(dressed);
        if std::mem::replace(&mut dressed.seen, true) {
            let made = dressed.made.map(|(part, ..)| part);
            let shows = |e: Entity| world.has::<Mesh3d>(e) || world.has::<Model>(e) || world.has::<PrefabInstance>(e);
            let own = shows(entity) || world.get::<Children>(entity).is_some_and(|below| below.iter().any(|child| Some(child) != made && shows(child)));
            let paint = [barrel.paint.r, barrel.paint.g, barrel.paint.b].map(f32::to_bits);
            if let Some((part, ..)) = dressed.made.take_if(|(_, size, colour)| own || *size != barrel.sound() || *colour != paint) {
                world.despawn(part);
            }
            if !own && dressed.made.is_none() {
                let (radius, height, _) = barrel.sound();
                if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
                    let mesh = meshes.add(Mesh::cylinder(radius, height, 20));
                    let look = Material { color: barrel.paint, roughness: 0.42, metallic: 0.55, ..Default::default() };
                    let part = world.spawn((Transform::IDENTITY, Parent(entity), Name::new("Look"), NotSaved, Mesh3d(mesh), look));
                    dressed.made = Some((part, barrel.sound(), paint));
                }
            }
        }
        if let Some(kept) = world.get_mut::<Dressed>(entity) {
            *kept = dressed;
        }
    }
}

/// Every step after the bodies have moved: fuses burn, and blasts that are due go off.
pub(crate) fn go_off(world: &mut World) {
    let Some(all) = world.storage::<Blast>().map(|all| all.entities().to_vec()) else { return };
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, |fixed| fixed.timestep_secs());
    let contacts = world.get_resource::<PhysicsWorld>().map_or(Vec::new(), |physics| physics.contacts.clone());
    let mut due = Vec::new();
    for entity in all {
        let Some(blast) = world.get::<Blast>(entity).map(Blast::sound) else { continue };
        let knocked = blast.knock > 0.0 && contacts.iter().any(|c| (c.a == entity || c.b == entity) && c.impulse > blast.knock);
        if !world.has::<Fuse>(entity) {
            world.insert(entity, Fuse::default());
        }
        let Some(fuse) = world.get_mut::<Fuse>(entity) else { continue };
        fuse.burnt += dt;
        if let Some(lit) = &mut fuse.lit {
            *lit -= dt;
        }
        if knocked || (blast.fuse >= 0.0 && fuse.burnt >= blast.fuse) || fuse.lit.is_some_and(|lit| lit <= 0.0) {
            due.push((entity, blast));
        }
    }
    for (entity, blast) in due {
        let Some((at, _)) = super::breakable::where_is(world, entity) else { continue };
        explode_as(world, at, &blast, Some(entity));
        despawn_recursive(world, entity);
    }
}

/// Gusts and flashes die away, and are gone.
fn die_away(world: &mut World) {
    let Some(all) = world.storage::<Fading>().map(|all| all.entities().to_vec()) else { return };
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, |fixed| fixed.timestep_secs());
    for entity in all {
        let Some(fading) = world.get_mut::<Fading>(entity) else { continue };
        fading.age += dt;
        let left = (1.0 - fading.age / fading.life.max(1e-3)).max(0.0);
        let (wind, light) = (fading.wind * left * left, fading.light * left * left);
        if left <= 0.0 {
            world.despawn(entity);
            continue;
        }
        if let Some(zone) = world.get_mut::<WindZone>(entity) {
            zone.speed = wind;
        }
        if let Some(lamp) = world.get_mut::<PointLight>(entity) {
            lamp.intensity = light;
        }
    }
}

pub struct BlastPlugin;

impl Plugin for BlastPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Blast>()
            .register_type::<Barrel>()
            .register_unsaved_type::<Fuse>()
            .register_unsaved_type::<Fading>()
            .on_add::<Blast>(arrive)
            .on_add::<Barrel>(barrel_arrives)
            .on_remove::<Barrel>(barrel_leaves)
            .init_resource::<Placing>()
            .add_systems(Stage::FixedUpdate, (go_off.after(super::STEP).in_set(BLASTS), die_away));
        app.world.resource_mut::<Placing>().0.push(dress);
        app.add_feature(Feature::new("Explosion", "An explosion a second after the game starts, which throws what is near it about, blows cloth and ropes away and breaks what breaks; its mira.Blast says how hard, how far and when.").with(Blast::default()).lifted(0.3))
            .add_feature(Feature::new("Barrel", "A red barrel of 60 kg that explodes when it is knocked hard or another explosion reaches it, so that barrels go off one after another.").with(Barrel::default()).with(Blast::barrel()).lifted(0.45));
    }
}
