//! Ragdolls: people, and anything with a person's bones, that go limp and fall as a body does.
//!
//! A [`Ragdoll`] is a limp body put down to fall on things: fourteen parts (the hips, the belly,
//! the chest, the head, and each upper arm, forearm with its hand, thigh, shin and foot), as
//! heavy as people's are against each other, held together at the joints and turning there only
//! as far as people's do: knees and elbows one way, hips and shoulders in a cone with a little
//! twist, the back and the neck a little each way. Its entity follows the middle of its hips.
//!
//! A person on foot (a [`Walker`]) goes limp when they are knocked down: hit hard enough by
//! something that moves (a car, a crate thrown at them, another who falls on them), or when a
//! game or an agent puts a [`KnockedDown`] on them or calls [`knock_down`]. They fall on from
//! the very pose they were in, moving as they were, and whatever they look like follows the
//! ragdoll. Once they have lain still a while ([`Falls`]) they get up where their hips lie.

mod body;
#[cfg(test)]
mod tests;

use glam::{Quat, Vec3};

pub(crate) use body::Model;
pub use body::PARTS;
use body::{ON, BONE, PELVIS};

use super::{
    walker::{self, body::{Build, Pose, BONES}, Walker},
    CharacterController, Collider, Iso, Joint, JointMotor, PhysicsWorld, RigidBody,
};
use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    noise::smoothstep,
    reflect::{NotSaved, Reflect},
    render::{Color, Material, Mesh, Mesh3d},
    time::FixedTime,
    transform::{Interpolate, Parent, Transform, Within},
};

/// How tall the plain figure is, which a ragdoll is made as.
const TALL: f32 = 1.78;
/// Turns what faces +Z to face -Z, and back.
const ROUND: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
/// How long getting up takes to look as if it were done, in seconds.
const RISING: f32 = 0.45;
/// How fast a part that lies still is going at most, in metres a second.
const STILL: f32 = 0.25;
/// What each part loses of how fast it goes, and turns, each second: to the air, and to the give
/// in a body, which a limb has and its capsule doesn't.
const LINEAR_DAMPING: f32 = 0.05;
const ANGULAR_DAMPING: f32 = 2.0;

/// Makes its entity a limp body, as a person is who has fainted, that falls on whatever is
/// there. The entity is where the middle of its hips is, facing -Z as a person does: the parts
/// are put about it as one who stands, and fall from there, and it follows them. The parts are
/// bodies of their own, at the top of the scene, and are not saved: a scene brings it back
/// standing where its hips were.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Ragdoll", default)]
pub struct Ragdoll {
    /// How tall it is when it stands, in metres.
    pub height: f32,
    /// How heavy, in kilograms: shared out as people's weight is, a tenth of it in each thigh.
    pub mass: f32,
    /// How stiff its joints are, from nought as loose as can be to 1, as one who is tense.
    pub stiffness: f32,
    /// How hard it tries to hold itself as one who stands: nought for not at all (out cold) to 1
    /// with all a person's strength, which is still not enough to stand.
    pub muscle: f32,
    /// Whether it is drawn as a plain figure, while it has no mesh of its own.
    pub plain: bool,
    pub color: Color,
}

impl Component for Ragdoll {}

impl Default for Ragdoll {
    fn default() -> Self {
        Self { height: TALL, mass: 75.0, stiffness: 0.35, muscle: 0.0, plain: true, color: Walker::default().color }
    }
}

/// How a person goes down, and gets up. One with none goes as this is by default.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Falls", default)]
pub struct Falls {
    /// How hard a hit must be to knock them down: the speed it would give them, in metres a
    /// second. A car at a jog does; a ball thrown at them doesn't. Nought for no hit at all.
    pub hit: f32,
    /// How long they lie still before they get up, in seconds; nought to stay down until the
    /// game has them up.
    pub gets_up: f32,
    /// How heavy they are, in kilograms; nought for as heavy as people of their height are.
    pub mass: f32,
    pub stiffness: f32,
    pub muscle: f32,
}

impl Component for Falls {}

impl Default for Falls {
    fn default() -> Self {
        Self { hit: 2.0, gets_up: 3.0, mass: 0.0, stiffness: 0.35, muscle: 0.0 }
    }
}

/// On a person, they are down: put it on them to knock them down, and take it off to have them
/// get up, which they do by themselves after a while (see [`Falls`]). On a [`Ragdoll`], it is a
/// push, and goes once it is given.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.KnockedDown", default)]
pub struct KnockedDown {
    /// Which way they are pushed, and how hard: the speed it gives them, in metres a second.
    /// Nought once it has been given, so that one set again is given again.
    pub push: Vec3,
    /// Where on them, from nought at the soles to 1 at the top of the head: the parts there take
    /// all of it, and those far from there a third.
    pub at: f32,
}

impl Component for KnockedDown {}

impl Default for KnockedDown {
    fn default() -> Self {
        Self { push: Vec3::ZERO, at: 0.6 }
    }
}

impl KnockedDown {
    /// The push as it is given: a number, and not more than a hundred metres a second.
    fn within_reason(&self) -> (Vec3, f32) {
        let push = if self.push.is_finite() { self.push.clamp_length_max(100.0) } else { Vec3::ZERO };
        (push, if self.at.is_nan() { 0.6 } else { self.at.clamp(0.0, 1.0) })
    }
}

/// A part of a ragdoll, on its body: whose it is (the ragdoll's entity, or the person's), and
/// which, from 0 for the hips to 13 for the right foot (as `mira::physics::ragdoll` lists them).
/// For a game to know whose arm a shot hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RagdollPart {
    pub of: Entity,
    pub which: usize,
}

impl Component for RagdollPart {}

/// How the parts of a ragdoll are made: as a step takes the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Make {
    size: f32,
    mass: f32,
    stiffness: f32,
    muscle: f32,
}

impl Make {
    fn of(ragdoll: &Ragdoll) -> Self {
        let usual = Ragdoll::default();
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_nan() { otherwise } else { value.clamp(least, most) };
        Self {
            size: within(ragdoll.height, 0.2, 50.0, usual.height) / TALL,
            mass: within(ragdoll.mass, 1.0, 100_000.0, usual.mass),
            stiffness: within(ragdoll.stiffness, 0.0, 1.0, usual.stiffness),
            muscle: within(ragdoll.muscle, 0.0, 1.0, usual.muscle),
        }
    }

    /// For a person of a size: as heavy as their settings say, or as people that tall are.
    fn person(falls: &Falls, size: f32) -> Self {
        let size = if size.is_finite() { size.clamp(0.01, 50.0) } else { 1.0 };
        let mass = if falls.mass.is_finite() && falls.mass > 0.0 { falls.mass.clamp(1.0, 100_000.0) } else { 75.0 * size.powi(3) };
        let within = |value: f32| if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
        Self { size, mass, stiffness: within(falls.stiffness), muscle: within(falls.muscle) }
    }

    /// Every joint has one, even of no strength, so that what lies on it lies still.
    fn motor(&self, strength: f32) -> JointMotor {
        // Stiff, a joint holds against a little of what it could turn with; with muscle it turns
        // back toward how one stands.
        let muscle = self.muscle * strength;
        JointMotor { target: Quat::IDENTITY, strength: self.stiffness * 0.08 * strength + muscle, quickness: if self.muscle > 0.0 { 4.0 + 4.0 * self.muscle } else { 0.0 } }
    }
}

fn falls_of(world: &World, entity: Entity) -> Falls {
    world.get::<Falls>(entity).copied().unwrap_or_default()
}

/// A ragdoll's parts and joints as they were made.
#[derive(Clone)]
pub(crate) struct Built {
    model: Model,
    make: Make,
    parts: [Entity; PARTS],
    joints: Vec<Entity>,
    /// How each bone is turned against its part: a hand against its forearm, as it was when the
    /// ragdoll was made.
    carried: [Quat; BONES],
    /// The plain figure's parts, where it has one, and the colour it was asked to be.
    looks: Vec<Entity>,
    painted: Option<Color>,
}

impl Built {
    /// Where a part is, and how it is turned: as the bone it is named for.
    fn frame(&self, world: &World, which: usize) -> Option<(Vec3, Quat)> {
        let t = world.get::<Transform>(self.parts[which])?;
        Some((t.translation, t.rotation))
    }

    /// Every bone, where it is and how it is turned, as the parts are now.
    fn bones(&self, world: &World) -> Option<[(Vec3, Quat); BONES]> {
        let frames: Vec<(Vec3, Quat)> = (0..PARTS).map(|which| self.frame(world, which)).collect::<Option<_>>()?;
        let bones: [(Vec3, Quat); BONES] = std::array::from_fn(|bone| self.model.bone_of(bone, frames[ON[bone]], self.carried[bone]));
        bones.iter().all(|(at, turn)| at.is_finite() && turn.is_finite()).then_some(bones)
    }

    /// Gives every part a push, the more the nearer it is to where it is given.
    fn push(&self, world: &mut World, push: Vec3, at: f32) {
        if push == Vec3::ZERO {
            return;
        }
        for (which, part) in self.parts.iter().enumerate() {
            let far = ((self.model.height_of(which) - at).abs() / 0.6).min(1.0);
            if let Some(body) = world.get_mut::<RigidBody>(*part) {
                let mass = self.model.parts[which].mass;
                body.apply_impulse(push * (1.0 - 0.67 * far) * mass);
            }
        }
    }

    fn take_apart(self, world: &mut World) {
        for entity in self.looks.iter().chain(&self.joints) {
            world.despawn(*entity);
        }
        for part in self.parts {
            world.despawn(part);
        }
    }

    /// The fastest any part goes.
    fn quickest(&self, world: &World) -> f32 {
        self.parts.iter().filter_map(|part| world.get::<RigidBody>(*part)).map(|body| if body.is_sleeping() { 0.0 } else { body.linear_velocity.length() }).fold(0.0, f32::max)
    }
}

/// Where a part is to be, and how fast it goes, from where a bone was the step before and is now.
fn moving(model: &Model, bone: usize, was: (Vec3, Quat), now: (Vec3, Quat), dt: f32) -> (Vec3, Quat, Vec3, Vec3) {
    let (at, turn) = model.place_of(bone, now);
    let (from, turned) = model.place_of(bone, was);
    let sane = |v: Vec3| if v.is_finite() { v.clamp_length_max(30.0) } else { Vec3::ZERO };
    let mut between = turn * turned.inverse();
    if between.w < 0.0 {
        between = -between;
    }
    (at, turn, sane((at - from) / dt), sane(between.to_scaled_axis() / dt))
}

/// The plain figure's meshes, which every ragdoll shares.
struct Plain([Handle<Mesh>; BONES]);

/// Makes the parts of a ragdoll, posed as the bones are now and moving as they were going from
/// where they were.
#[allow(clippy::too_many_arguments)]
fn assemble(world: &mut World, owner: Entity, model: Model, make: Make, was: &[(Vec3, Quat); BONES], now: &[(Vec3, Quat); BONES], dt: f32, look: Option<Color>) -> Built {
    let mut parts = [owner; PARTS];
    let mut turns = [Quat::IDENTITY; PARTS];
    for (which, part) in model.parts.iter().enumerate() {
        let bone = BONE[which];
        let (at, turn, v, w) = moving(&model, bone, was[bone], now[bone], dt);
        turns[which] = turn;
        let collider = Collider::compound(vec![(Iso::new(Vec3::ZERO, part.turn), part.shape.clone())]).with_friction(0.7).with_restitution(0.0);
        let mut body = RigidBody::dynamic().with_mass(part.mass).with_velocity(v);
        (body.angular_velocity, body.linear_damping, body.angular_damping) = (w, LINEAR_DAMPING, ANGULAR_DAMPING);
        parts[which] = world.spawn((Transform::from_translation(at).with_rotation(turn), body, collider, Interpolate::default(), NotSaved, RagdollPart { of: owner, which }));
    }
    let carried: [Quat; BONES] = std::array::from_fn(|bone| (turns[ON[bone]].inverse() * now[bone].1).normalize());
    let joints = model
        .links
        .iter()
        .map(|link| {
            let (anchor_a, anchor_b) = model.anchors(link);
            let joint = Joint { a: parts[link.from], b: Some(parts[link.part]), anchor_a, anchor_b, kind: link.kind };
            world.spawn((joint, make.motor(link.strength), NotSaved))
        })
        .collect();
    let mut built = Built { model, make, parts, joints, carried, looks: Vec::new(), painted: look };
    if let Some(color) = look {
        built.looks = dress(world, &built, color);
    }
    built
}

/// The plain figure, each of its parts on the part of the ragdoll it goes with.
fn dress(world: &mut World, built: &Built, color: Color) -> Vec<Entity> {
    if !world.contains_resource::<Plain>() {
        let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() else { return Vec::new() };
        let plain = Plain(walker::shape::figure().map(|mesh| meshes.add(mesh)));
        world.insert_resource(plain);
    }
    let meshes = world.resource::<Plain>().0;
    let paint = Material { color, roughness: 0.42, ..Default::default() };
    let (model, size) = (&built.model, built.model.size);
    (0..BONES)
        .map(|bone| {
            let part = ON[bone];
            let at = (model.build.joints[bone] - model.parts[part].middle) * size;
            let place = Transform { translation: at, rotation: built.carried[bone] * ROUND, scale: Vec3::splat(size) };
            world.spawn((place, Parent(built.parts[part]), NotSaved, Mesh3d(meshes[bone]), paint))
        })
        .collect()
}

/// Whether the entity has a look of its own, for a ragdoll to leave the plain one off.
fn has_own(world: &World, entity: Entity) -> bool {
    world.has::<Mesh3d>(entity) || world.has::<crate::asset_server::Model>(entity)
}

// ---- A ragdoll put down.

fn arrive(world: &mut World, entity: Entity) {
    let Some(ragdoll) = world.get::<Ragdoll>(entity).cloned() else { return };
    let make = Make::of(&ragdoll);
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::from_xyz(0.0, lift(make.size), 0.0));
    }
    if !world.has::<Interpolate>(entity) {
        world.insert(entity, Interpolate::default());
    }
    build_ragdoll(world, entity, &ragdoll, make);
}

/// How high the middle of the hips is over the soles, for one who stands, `size` metres to one of
/// the build's measure.
fn lift(size: f32) -> f32 {
    let model = Model::new(&Build::default(), size, 75.0);
    (model.parts[PELVIS].middle.y - (model.build.joints[walker::body::LEG[0] + 2].y + model.build.heel.y)) * size + 0.01
}

/// A ragdoll's parts about its entity, which is the middle of its hips, as one who stands.
fn build_ragdoll(world: &mut World, entity: Entity, ragdoll: &Ragdoll, make: Make) {
    let model = Model::new(&Build::default(), make.size, make.mass);
    let Some(within) = Within::at(world, entity) else { return };
    let Some(place) = world.get::<Transform>(entity).copied() else { return };
    let (at, turn) = (within.out(place.translation), within.turn_out(place.rotation) * ROUND);
    if !(at.is_finite() && turn.is_finite()) {
        return;
    }
    let hips = at + turn * (model.build.joints[walker::body::HIPS] - model.parts[PELVIS].middle) * make.size;
    let now = body::slumped(&model.build, make.size, hips, turn);
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, FixedTime::timestep_secs).max(1e-4);
    let look = (ragdoll.plain && !has_own(world, entity)).then_some(ragdoll.color);
    let built = assemble(world, entity, model, make, &now, &now, dt, look);
    world.insert(entity, built);
}

fn leave(world: &mut World, entity: Entity) {
    if let Some(built) = world.remove::<Built>(entity) {
        built.take_apart(world);
    }
}

/// A ragdoll whose settings were changed is made again where its hips are; one whose parts are
/// all there is followed by its entity, as the middle of its hips.
fn refit(world: &mut World, entity: Entity) {
    let Some(ragdoll) = world.get::<Ragdoll>(entity).cloned() else { return };
    let make = Make::of(&ragdoll);
    let Some(built) = world.get::<Built>(entity) else { return };
    let painted = built.painted == (ragdoll.plain && !has_own(world, entity)).then_some(ragdoll.color);
    let whole = built.parts.iter().all(|part| world.contains_entity(*part));
    if built.make == make && painted && whole {
        if let Some((at, turn)) = built.frame(world, PELVIS) {
            follow_hips(world, entity, at, turn * ROUND);
        }
        return;
    }
    if let Some(built) = world.remove::<Built>(entity) {
        built.take_apart(world);
    }
    build_ragdoll(world, entity, &ragdoll, make);
}

/// Puts an entity at a place in the world, turned so, whatever it is under.
fn follow_hips(world: &mut World, entity: Entity, at: Vec3, turn: Quat) {
    let Some(within) = Within::at(world, entity) else { return };
    if let Some(place) = world.get_mut::<Transform>(entity) {
        (place.translation, place.rotation) = (within.back(at), within.turn_back(turn).normalize());
    }
}

// ---- A person who goes down, and gets up.

/// A person who is down: the ragdoll that has them, and what they were before.
pub(crate) struct Down {
    built: Built,
    /// Their own collider, while the ragdoll's parts are what is solid of them.
    collider: Option<Collider>,
    /// How long they have lain still.
    still: f32,
    /// Their pose the last two steps, about their entity's place then.
    held: (Pose, Pose),
    /// Every bone in the world, as of the last step.
    bones: [(Vec3, Quat); BONES],
}

impl Component for Down {}

/// A person getting up: the pose they were last in as they lay, about where they now stand,
/// and how far through standing up from it they are.
pub(crate) struct Rising {
    from: Pose,
    risen: f32,
}

impl Component for Rising {}

impl Component for Built {}

/// What a ragdoll has a person show: the pose the last two steps, and how far to go from that to
/// their own.
pub(crate) struct Held {
    pub was: Pose,
    pub now: Pose,
    pub risen: f32,
}

pub(crate) fn is_down(world: &World, entity: Entity) -> bool {
    world.has::<Down>(entity)
}

pub(crate) fn held(world: &World, entity: Entity) -> Option<Held> {
    if let Some(down) = world.get::<Down>(entity) {
        return Some(Held { was: down.held.0, now: down.held.1, risen: 0.0 });
    }
    world.get::<Rising>(entity).map(|rising| Held { was: rising.from, now: rising.from, risen: smoothstep(0.0, 1.0, rising.risen) })
}

/// Where a person's entity is to be, and how turned, for their hips to be where they are: its
/// middle at the middle of the hips, facing the way they do, or the way their head is from them
/// for one who lies on their face or back.
fn place_for(hips: (Vec3, Quat), head: Vec3) -> (Vec3, f32) {
    let ahead = hips.1 * Vec3::Z;
    let ahead = if ahead.y.abs() < 0.8 { ahead } else { head - hips.0 };
    let facing = if ahead.x.abs() + ahead.z.abs() > 1e-4 { ahead.x.atan2(ahead.z) } else { 0.0 };
    (hips.0, facing)
}

/// Every bone about where a person's feet are said to be and which way they face, in the
/// measure of their walk: a pose for them to show.
fn pose_about(bones: &[(Vec3, Quat); BONES], feet: Vec3, facing: f32, size: f32) -> Pose {
    let back = Quat::from_rotation_y(-facing);
    Pose { place: bones.map(|(at, _)| back * (at - feet) / size), turn: bones.map(|(_, turn)| (back * turn).normalize()) }
}

/// Knocks a person down at once: they go limp as they are, pushed as `push` says (the speed it
/// gives them, in metres a second) about `at` (nought at their soles, 1 at the top of their head).
/// One who is down already is pushed. A [`Ragdoll`] is pushed. Returns whether there was someone
/// to push.
pub fn knock_down(world: &mut World, entity: Entity, push: Vec3, at: f32) -> bool {
    let (push, at) = KnockedDown { push, at }.within_reason();
    let built = world.get::<Built>(entity).or_else(|| world.get::<Down>(entity).map(|down| &down.built)).cloned();
    if let Some(built) = built {
        built.push(world, push, at);
        return true;
    }
    if !world.has::<Walker>(entity) {
        return false;
    }
    go_down(world, entity, push, at)
}

fn go_down(world: &mut World, person: Entity, push: Vec3, at: f32) -> bool {
    let Some(controller) = world.get::<CharacterController>(person).cloned() else { return false };
    let Some(within) = Within::at(world, person) else { return false };
    let Some(place) = world.get::<Transform>(person).copied() else { return false };
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, FixedTime::timestep_secs).max(1e-4);
    let (middle, turned) = (within.out(place.translation), within.turn_out(place.rotation));
    let feet = middle - Vec3::Y * controller.height * 0.5;
    if !feet.is_finite() {
        return false;
    }
    // As they were the last two steps; or standing, if they have made none.
    let bones = walker::bones(world, person).unwrap_or_else(|| {
        let (build, size) = (Build::default(), controller.height / TALL);
        let now = body::standing(&build, size, feet + Vec3::Y * build.joints[walker::body::HIPS].y * size, turned * ROUND);
        walker::Bones { was: now, now, build, size }
    });
    let make = Make::person(&falls_of(world, person), bones.size);
    let model = Model::new(&bones.build, make.size, make.mass);
    let built = assemble(world, person, model, make, &bones.was, &bones.now, dt, None);
    built.push(world, push, at);
    // The parts are what is solid of them now, and the controller stands still.
    let collider = world.remove::<Collider>(person);
    if let Some(controller) = world.get_mut::<CharacterController>(person) {
        (controller.desired_velocity, controller.vertical_velocity, controller.jump) = (Vec3::ZERO, 0.0, false);
    }
    world.remove::<Rising>(person);
    let facing = place_for(bones.now[walker::body::HIPS], bones.now[walker::body::HEAD].0).1;
    let pose = pose_about(&bones.now, feet, facing, bones.size);
    world.insert(person, Down { built, collider, still: 0.0, held: (pose, pose), bones: bones.now });
    match world.get_mut::<KnockedDown>(person) {
        Some(down) => down.push = Vec3::ZERO,
        None => {
            world.insert(person, KnockedDown { push: Vec3::ZERO, at });
        }
    }
    true
}

/// Has a person who is down get up where their hips lie. Returns whether they were down.
pub fn get_up(world: &mut World, person: Entity) -> bool {
    let Some(down) = world.remove::<Down>(person) else { return false };
    let size = down.built.model.size;
    let hips = down.built.bones(world).map_or(down.bones[walker::body::HIPS], |bones| bones[walker::body::HIPS]);
    let bones = down.built.bones(world).unwrap_or(down.bones);
    let (middle, facing) = place_for(hips, bones[walker::body::HEAD].0);
    let height = world.get::<CharacterController>(person).map_or(TALL * size, |own| own.height);
    // On the ground below their hips, or where their feet would be were they stood up there.
    let parts = down.built.parts;
    let ground = world
        .get_resource::<PhysicsWorld>()
        .and_then(|physics| physics.raycast_where(middle + Vec3::Y * 0.3 * size, Vec3::NEG_Y, 2.5 * size, |entity, _| !parts.contains(&entity) && entity != person))
        .map(|hit| hit.point);
    let feet = ground.unwrap_or(middle - Vec3::Y * down.built.model.build.joints[walker::body::HIPS].y * size);
    down.built.take_apart(world);
    follow_hips(world, person, feet + Vec3::Y * height * 0.5, Quat::from_rotation_y(facing) * ROUND);
    if let Some(collider) = down.collider.filter(|_| !world.has::<Collider>(person)) {
        world.insert(person, collider);
    }
    // Where it was before they went down is no measure of how fast they now go.
    if let Some(body) = world.get_mut::<RigidBody>(person) {
        (body.last_position, body.linear_velocity) = (None, Vec3::ZERO);
    }
    walker::stand_anew(world, person);
    world.insert(person, Rising { from: pose_about(&bones, feet, facing, size), risen: 0.0 });
    world.remove::<KnockedDown>(person);
    true
}

/// A person who is no longer one is no longer down either.
fn gone(world: &mut World, person: Entity) {
    if let Some(down) = world.remove::<Down>(person) {
        down.built.take_apart(world);
        if let Some(collider) = down.collider.filter(|_| !world.has::<Collider>(person)) {
            world.insert(person, collider);
        }
    }
    world.remove::<Rising>(person);
}

/// Someone hit hard enough to go down: the push and where on them, and what hit them, with the
/// impulse to give back to it of all it lost against one who stood as a wall, and where on it.
struct Hit {
    person: Entity,
    push: Vec3,
    at: f32,
    other: Entity,
    back: Vec3,
    offset: Vec3,
}

/// Who has been hit hard enough to go down, this step, by what moves.
fn hits(world: &World) -> Vec<Hit> {
    let Some(physics) = world.get_resource::<PhysicsWorld>() else { return Vec::new() };
    if physics.contacts.is_empty() || world.storage::<Walker>().is_none_or(|all| all.entities().is_empty()) {
        return Vec::new();
    }
    // What touched each person, and how hard, in all the ways it did.
    let mut touched: Vec<(Entity, Entity, Vec3, f32, Vec3)> = Vec::new();
    for contact in &physics.contacts {
        for (person, other, toward) in [(contact.a, contact.b, -contact.normal), (contact.b, contact.a, contact.normal)] {
            if !world.has::<Walker>(person) || is_down(world, person) || contact.impulse.is_nan() || contact.impulse <= 0.0 {
                continue;
            }
            match touched.iter_mut().find(|(p, o, ..)| *p == person && *o == other) {
                Some(had) => {
                    had.2 += toward * contact.impulse;
                    had.3 += contact.impulse;
                }
                None => touched.push((person, other, toward * contact.impulse, contact.impulse, contact.point)),
            }
        }
    }
    let mut knocked: Vec<Hit> = Vec::new();
    for (person, other, pushed, impulse, point) in touched {
        let falls = falls_of(world, person);
        if falls.hit.is_nan() || falls.hit <= 0.0 || knocked.iter().any(|hit| hit.person == person) {
            continue;
        }
        let (Some(body), Some(collider), Some(controller), Some(place)) = (world.get::<RigidBody>(other), world.get::<Collider>(other), world.get::<CharacterController>(person), Within::at(world, person).zip(world.get::<Transform>(person))) else { continue };
        let Some(toward) = pushed.try_normalize() else { continue };
        let mass = body.mass_with(collider);
        if !(mass > 0.0 && mass.is_finite()) || body.kind != super::BodyKind::Dynamic {
            continue;
        }
        // How fast it came at them before it met them as a wall: and no faster than they ran.
        let came = body.linear_velocity.dot(toward) + impulse / mass;
        let size = controller.height / TALL;
        let own = Make::person(&falls, size).mass;
        let speed = came.max(0.0) * mass / (mass + own) * 1.2;
        if !speed.is_finite() || speed < falls.hit {
            continue;
        }
        let feet = place.0.out(place.1.translation) - Vec3::Y * controller.height * 0.5;
        let at = ((point.y - feet.y) / controller.height).clamp(0.0, 1.0);
        // What hit them goes on, having lost only what it gave them.
        let back = (impulse - own * speed / 1.2).max(0.0);
        let at_point = world.get::<Transform>(other).map_or(Vec3::ZERO, |t| point - t.translation);
        knocked.push(Hit { person, push: toward * speed, at, other, back: toward * back, offset: at_point });
    }
    knocked
}

/// Each step, after the bodies have moved and the people have walked.
fn step(world: &mut World) {
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs).filter(|dt| *dt > 0.0) else { return };
    // Hit hard enough, they go down.
    for hit in hits(world) {
        if go_down(world, hit.person, hit.push, hit.at) {
            if let Some(body) = world.get_mut::<RigidBody>(hit.other) {
                body.apply_impulse_at(hit.back, hit.offset);
            }
        }
    }
    // Knocked down by the game or an agent, or pushed again.
    let asked: Vec<Entity> = world.storage::<KnockedDown>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in asked {
        let Some(knocked) = world.get::<KnockedDown>(entity).copied() else { continue };
        let (push, at) = knocked.within_reason();
        if world.has::<Built>(entity) {
            knock_down(world, entity, push, at);
            world.remove::<KnockedDown>(entity);
        } else if is_down(world, entity) {
            if push != Vec3::ZERO {
                knock_down(world, entity, push, at);
                if let Some(knocked) = world.get_mut::<KnockedDown>(entity) {
                    knocked.push = Vec3::ZERO;
                }
            }
        } else if world.has::<Walker>(entity) {
            go_down(world, entity, push, at);
        }
    }
    let ragdolls: Vec<Entity> = world.storage::<Ragdoll>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in ragdolls {
        refit(world, entity);
    }
    let down: Vec<Entity> = world.storage::<Down>().map_or(Vec::new(), |all| all.entities().to_vec());
    for person in down {
        lie(world, person, dt);
    }
    let rising: Vec<Entity> = world.storage::<Rising>().map_or(Vec::new(), |all| all.entities().to_vec());
    for person in rising {
        if let Some(rising) = world.get_mut::<Rising>(person) {
            rising.risen += dt / RISING;
            if rising.risen >= 1.0 {
                world.remove::<Rising>(person);
            }
        }
    }
}

/// One who is down, as the ragdoll has them: their entity kept at their hips, so that whatever
/// follows them follows, and up again once they have lain still long enough.
fn lie(world: &mut World, person: Entity, dt: f32) {
    let Some(down) = world.get::<Down>(person) else { return };
    let Some(bones) = down.built.bones(world) else { return };
    let (size, quickest) = (down.built.model.size, down.built.quickest(world));
    let height = world.get::<CharacterController>(person).map_or(TALL * size, |own| own.height);
    let (middle, facing) = place_for(bones[walker::body::HIPS], bones[walker::body::HEAD].0);
    follow_hips(world, person, middle, Quat::from_rotation_y(facing) * ROUND);
    if let Some(controller) = world.get_mut::<CharacterController>(person) {
        (controller.desired_velocity, controller.vertical_velocity, controller.jump) = (Vec3::ZERO, 0.0, false);
    }
    let pose = pose_about(&bones, middle - Vec3::Y * height * 0.5, facing, size);
    let gets_up = falls_of(world, person).gets_up;
    let Some(down) = world.get_mut::<Down>(person) else { return };
    down.held = (down.held.1, pose);
    down.bones = bones;
    down.still = if quickest < STILL * size.sqrt() { down.still + dt } else { 0.0 };
    if gets_up.is_finite() && gets_up > 0.0 && down.still >= gets_up {
        get_up(world, person);
    }
}

/// Taken off a person who is down, they get up.
fn lifted(world: &mut World, person: Entity) {
    if is_down(world, person) {
        get_up(world, person);
    }
}

pub struct RagdollPlugin;

impl Plugin for RagdollPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Ragdoll>()
            .register_type::<Falls>()
            .register_unsaved_type::<KnockedDown>()
            .on_add::<Ragdoll>(arrive)
            .on_remove::<Ragdoll>(leave)
            .on_remove::<KnockedDown>(lifted)
            .on_remove::<Walker>(gone)
            .add_systems(Stage::FixedUpdate, step.after(super::STEP).after(walker::walk));
        app.add_feature(
            Feature::new("Ragdoll", "A limp body as a person's is, as tall and as heavy, that falls on whatever is there and lies as it falls: its knees and elbows bend one way, its hips and shoulders turn as far as people's do. Give it mira.KnockedDown to push it; set muscle for one who tries to hold themselves up.")
                .with(Ragdoll::default())
                .lifted(lift(1.0)),
        );
    }
}
