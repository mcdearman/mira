//! Where it is all seen from: behind the bus, or from the helicopter.

use mira::{
    glam::{Quat, Vec3},
    physics::RigidBody,
    prelude::*,
};

use crate::{chase::{Bus, Chase}, land, show, vehicle};

/// The camera, and what it remembers. A resource.
#[derive(Clone, Copy, Debug)]
pub struct Rig {
    pub helicopter: bool,
    pub back: bool,
    /// Going slowly round, when the run is over.
    pub round: bool,
    /// The way it looks along, in radians clockwise from north.
    yaw: f32,
    far: f32,
    /// The helicopter's place, how it goes, and where its camera points.
    air: Vec3,
    air_v: Vec3,
    turn: f32,
    aim: Vec3,
    began: bool,
    /// Which way it looks and how far below level, for the readout.
    pub heading: f32,
    pub down: f32,
    /// How hard the nitro is felt, up to one.
    rush: f32,
}

impl Default for Rig {
    fn default() -> Self {
        Self { helicopter: false, back: false, round: false, yaw: 0.0, far: 13.0, air: Vec3::ZERO, air_v: Vec3::ZERO, turn: 2.4, aim: Vec3::ZERO, began: false, heading: 0.0, down: 0.0, rush: 0.0 }
    }
}

impl Rig {
    /// Forgets where it was: the bus is somewhere else.
    pub fn reset(&mut self) {
        self.began = false;
        self.round = false;
    }
}

/// How far out and how high the helicopter keeps.
const OUT: f32 = 118.0;
const HIGH: f32 = 66.0;

fn ahead(yaw: f32) -> Vec3 {
    Vec3::new(yaw.sin(), 0.0, -yaw.cos())
}

fn nearest_turn(from: f32, to: f32) -> f32 {
    (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// After things have been put where they are drawn, and before they are.
pub fn follow(world: &mut World) {
    let time = world.resource::<Time>();
    let (dt, now) = (time.delta_secs(), time.elapsed_secs());
    let shake = world.resource::<show::Shake>().0;
    // Where the bus is drawn, between its ticks: the camera moves with what is seen.
    let Some((bus, v)) = world.query_filtered::<(&Transform, &RigidBody, Option<&Interpolate>), With<Bus>>().iter().next().map(|(t, b, shown)| (Interpolate::drawn(t, shown), b.linear_velocity)) else { return };
    let burning = world.resource::<Chase>().powers.burning;
    let mut rig = *world.resource::<Rig>();
    let level = Vec3::new(v.x, 0.0, v.z);
    let facing = vehicle::heading(bus.rotation);
    let going = if level.length() > 4.0 && level.dot(ahead(facing)) > 0.0 { level.x.atan2(-level.z) } else { facing };
    // Between where it points and where it goes, so that a slide is seen as one.
    let wants = facing + nearest_turn(facing, going) * 0.55;
    if !rig.began {
        rig.began = true;
        rig.yaw = wants;
        rig.air = bus.translation + Vec3::new(rig.turn.sin(), 0.0, rig.turn.cos()) * OUT + Vec3::Y * HIGH;
        rig.air_v = level;
        rig.aim = bus.translation;
    }
    let ease = |rate: f32| 1.0 - (-dt * rate).exp();
    rig.turn += dt * 0.045;
    rig.rush += (if burning { 1.0 } else { 0.0 } - rig.rush) * ease(if burning { 6.0 } else { 2.2 });
    let shake = shake.max(rig.rush * 0.3);

    // ---- The helicopter flies whether it is looked from or not.
    let post = bus.translation + level * 1.0 + Vec3::new(rig.turn.sin(), 0.0, rig.turn.cos()) * OUT;
    let post = Vec3::new(post.x, land::height(bus.translation.x, bus.translation.z) + HIGH, post.z);
    rig.air_v += ((post - rig.air) * 0.5 + (level - rig.air_v) * 1.3) * dt.min(0.05);
    rig.air += rig.air_v * dt;
    rig.aim += (bus.translation + level * 0.35 - rig.aim) * ease(5.0) + v * dt * (1.0 - ease(5.0));

    let (eye, look, wide);
    if rig.helicopter {
        // It is held by hand, up there, and the air is not still.
        let sway = Vec3::new((now * 0.7).sin() + (now * 1.9).sin() * 0.4, (now * 0.9 + 1.0).sin() * 0.6, (now * 0.6 + 2.0).cos()) * 0.55;
        eye = rig.air;
        look = Quat::from_mat3(&mira::glam::Mat3::from_mat4(Transform::from_translation(eye).looking_at(rig.aim + sway, Vec3::Y).matrix()));
        wide = 23f32.to_radians();
    } else {
        if rig.round {
            rig.yaw += dt * 0.16;
        } else {
            rig.yaw += nearest_turn(rig.yaw, wants) * ease(3.4);
        }
        let speed = level.length();
        rig.far += (11.6 + speed * 0.09 - rig.far) * ease(2.0);
        let yaw = rig.yaw + if rig.back { std::f32::consts::PI } else { 0.0 };
        let way = ahead(yaw);
        let middle = bus.translation + Vec3::Y * 0.9;
        let mut at = middle - way * rig.far + Vec3::Y * 4.1;
        at.y = at.y.max(land::height(at.x, at.z) + 1.3);
        let to = middle + way * 7.0 + Vec3::Y * 0.7;
        eye = at;
        look = Transform::from_translation(at).looking_at(to, Vec3::Y).rotation;
        // The nitro leaves the eye a little behind, and opens the picture out.
        wide = (56.0 + (speed * 0.35).min(11.0) + 11.0 * rig.rush).to_radians();
    }
    let look = look * show::wobble(shake * if rig.helicopter { 0.25 } else { 1.0 }, now);
    let along = look * Vec3::NEG_Z;
    rig.heading = along.x.atan2(-along.z);
    rig.down = (-along.y).asin();
    *world.resource_mut::<Rig>() = rig;
    if let Some(photo) = world.get_resource::<Photo>().copied() {
        let at = Transform::from_translation(bus.translation + photo.from).looking_at(bus.translation + photo.to, Vec3::Y);
        place(world, at.translation, at.rotation, photo.wide);
    } else {
        place(world, eye, look, wide);
    }
    let eye = world.query_filtered::<&Transform, With<Camera>>().iter().next().map_or(eye, |at| at.translation);
    world.insert_resource(crate::world::Focus { at: bus.translation, eye });
}

/// The camera held at the bus's side, for a picture. A resource while it is.
#[derive(Clone, Copy, Debug)]
pub struct Photo {
    pub from: Vec3,
    pub to: Vec3,
    pub wide: f32,
}

fn place(world: &mut World, eye: Vec3, look: Quat, wide: f32) {
    for (mut at, mut global, mut camera) in world.query::<(&mut Transform, &mut GlobalTransform, &mut Camera)>().iter_mut() {
        (at.translation, at.rotation) = (eye, look);
        global.0 = at.matrix();
        if camera.fov_y != wide {
            camera.fov_y = wide;
        }
    }
}

/// Where the bus is in the picture, from the top left, if it is in it.
pub fn in_picture(world: &mut World, point: Vec3) -> Option<mira::glam::Vec2> {
    let size = world.get_resource::<Window>().map(|window| window.size())?;
    let (at, camera) = world.query::<(&Transform, &Camera)>().iter().next().map(|(t, c)| (*t, *c))?;
    let p = at.rotation.inverse() * (point - at.translation);
    if p.z > -1.0 {
        return None;
    }
    let half = (camera.fov_y * 0.5).tan();
    let aspect = size.x.max(1) as f32 / size.y.max(1) as f32;
    let on = mira::glam::Vec2::new(p.x / -p.z / half / aspect, -p.y / -p.z / half);
    (on.abs().max_element() < 1.1).then_some(on * 0.5 + 0.5)
}
