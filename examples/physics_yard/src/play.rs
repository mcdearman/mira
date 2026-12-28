//! Playing in the yard: walking about as a person, getting into the car and out of it, setting
//! off the barrels, knocking people down, and a camera behind the car while it is driven.

use mira::{
    feature,
    physics::{ragdoll, RigidBody},
    prelude::*,
    render::Screenshot,
    transform::despawn_recursive,
};

use crate::{
    hud::{Words, KEYS},
    tour,
    yard::{self, Yard},
};

/// Who the player is now: someone on foot, or the car's driver. A resource.
#[derive(Clone, Debug, Default)]
pub struct Player {
    pub person: Option<Entity>,
    pub driving: bool,
    /// Seconds since the game began, for the keys to fade.
    pub since: f32,
    /// Which way the camera behind the car looks, in radians from -Z toward -X.
    yaw: Option<f32>,
}

/// How near the car one has to be to get into it, in metres.
const REACH: f32 = 4.0;

/// The player comes in on foot at the south of the yard.
pub fn begin(world: &mut World) {
    let person = feature::place(world, "Person", yard::START).ok();
    if let Some(person) = person {
        if !world.has::<PlayerWalker>(person) {
            world.insert(person, PlayerWalker::default());
        }
    }
    world.insert_resource(Player { person, ..Player::default() });
    world.insert_resource(Words { keys: KEYS.iter().map(|k| k.to_string()).collect(), keyed: 1.0, ..Words::default() });
}

fn pressed(world: &World, key: KeyCode) -> bool {
    world.get_resource::<ButtonInput<KeyCode>>().is_some_and(|keys| keys.just_pressed(key))
}

/// What the keys do, each frame.
pub fn keys(world: &mut World) {
    let (Some(mut player), Some(yard)) = (world.get_resource::<Player>().cloned(), world.get_resource::<Yard>().cloned()) else { return };
    let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    player.since += dt;
    mouse(world);
    let car = world.get::<Transform>(yard.car).copied();
    let on_foot = player.person.and_then(|p| world.get::<Transform>(p)).map(|t| t.translation);
    let near = matches!((car, on_foot), (Some(car), Some(at)) if car.translation.distance(at) < REACH) && !player.person.is_some_and(|p| yard::is_down(world, p));
    if pressed(world, KeyCode::KeyE) {
        if player.driving {
            get_out(world, &yard, &mut player);
        } else if near {
            get_in(world, &yard, &mut player);
        }
    }
    if pressed(world, KeyCode::KeyB) {
        tour::set_off(world, &yard);
    }
    if pressed(world, KeyCode::KeyK) {
        knock_nearest(world, &yard, &player);
    }
    if pressed(world, KeyCode::F2) {
        picture(world);
    }
    let hint = if player.driving { "E  get out of the car" } else if near { "E  get into the car" } else { "" };
    if let Some(words) = world.get_resource_mut::<Words>() {
        words.keyed = (1.0 - (player.since - 16.0) / 2.0).clamp(0.0, 1.0);
        if !hint.is_empty() {
            words.hint = hint.to_string();
        }
        words.hinted = (words.hinted + if hint.is_empty() { -dt } else { dt } * 4.0).clamp(0.0, 1.0);
    }
    world.insert_resource(player);
}

/// The mouse is the game's once it is clicked, and Escape lets it go; pressed again, it leaves.
fn mouse(world: &mut World) {
    let escape = pressed(world, KeyCode::Escape);
    let clicked = world.get_resource::<ButtonInput<MouseButton>>().is_some_and(|b| b.just_pressed(MouseButton::Left));
    let Some(window) = world.get_resource::<Window>() else { return };
    if escape {
        if window.cursor_grabbed() {
            window.set_cursor_grabbed(false);
        } else {
            world.resource_mut::<mira::ecs::Events<AppExit>>().send(AppExit);
        }
    } else if clicked && !window.cursor_grabbed() {
        window.set_cursor_grabbed(true);
    }
}

fn get_in(world: &mut World, yard: &Yard, player: &mut Player) {
    if let Some(person) = player.person.take() {
        despawn_recursive(world, person);
    }
    world.insert(yard.car, PlayerDriver::default());
    player.driving = true;
    player.yaw = None;
}

fn get_out(world: &mut World, yard: &Yard, player: &mut Player) {
    world.remove::<PlayerDriver>(yard.car);
    if let Some(controls) = world.get_mut::<VehicleControls>(yard.car) {
        *controls = VehicleControls { brake: 1.0, handbrake: 1.0, ..Default::default() };
    }
    let Some(car) = world.get::<Transform>(yard.car).copied() else { return };
    // Out of the driver's door, on the ground beside it.
    let beside = car.translation + car.rotation * Vec3::new(-1.7, 0.0, 0.0);
    let person = feature::place(world, "Person", Vec3::new(beside.x, 0.0, beside.z)).ok();
    if let Some(person) = person {
        if !world.has::<PlayerWalker>(person) {
            world.insert(person, PlayerWalker::default());
        }
    }
    player.person = person;
    player.driving = false;
}

/// Knocks down whoever on foot is nearest, away from the player.
fn knock_nearest(world: &mut World, yard: &Yard, player: &Player) {
    let from = player.person.or(Some(yard.car)).and_then(|p| world.get::<Transform>(p)).map_or(Vec3::ZERO, |t| t.translation);
    let nearest = yard
        .people
        .iter()
        .filter(|p| world.has::<Transform>(**p) && !yard::is_down(world, **p))
        .map(|p| (*p, world.get::<Transform>(*p).map_or(Vec3::ZERO, |t| t.translation)))
        .min_by(|a, b| a.1.distance(from).total_cmp(&b.1.distance(from)));
    if let Some((person, at)) = nearest {
        let away = ((at - from) * Vec3::new(1.0, 0.0, 1.0)).normalize_or(Vec3::NEG_Z);
        ragdoll::knock_down(world, person, away * 4.5 + Vec3::Y * 0.5, 0.75);
    }
}

fn picture(world: &mut World) {
    // An app opened by its icon runs in the root of the disk, where it may not write.
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from);
    let folder = home.map(|home| home.join("Pictures")).filter(|folder| folder.is_dir()).unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let frame = world.get_resource::<Time>().map_or(0, Time::frame_count);
    if let Some(shot) = world.get_resource_mut::<Screenshot>() {
        shot.request(folder.join(format!("Physics Yard {now}-{frame}.png")));
    }
}

/// While the car is driven, the camera is behind it, a little above, and swings round after it.
pub fn behind_the_car(world: &mut World) {
    let Some(mut player) = world.get_resource::<Player>().cloned().filter(|p| p.driving) else { return };
    let Some(car) = world.get_resource::<Yard>().map(|y| y.car) else { return };
    let (Some(at), Some(v)) = (world.get::<Transform>(car).copied(), world.get::<RigidBody>(car).map(|b| b.linear_velocity)) else { return };
    let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    let ahead = at.rotation * Vec3::NEG_Z;
    let facing = (-ahead.x).atan2(-ahead.z);
    let yaw = player.yaw.get_or_insert(facing);
    let turn = (facing - *yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    *yaw += turn * (1.0 - (-dt * 3.0).exp());
    let back = Quat::from_rotation_y(*yaw) * Vec3::Z;
    let far = 6.5 + (v.length() * 0.08).min(2.5);
    let eye = at.translation + back * far + Vec3::Y * 2.3;
    tour::put_camera(world, eye, at.translation + Vec3::Y * 0.8 - back * 3.0, 62f32.to_radians());
    world.insert_resource(player);
}

pub fn plugin(app: &mut App) {
    app.add_systems(Stage::Update, keys).add_systems(Stage::PostUpdate, behind_the_car);
}
