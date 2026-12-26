//! The player's own walker: steered by named actions, and followed by the scene's camera when
//! that has nothing else to do.

use glam::{Quat, Vec2, Vec3};

use super::{figure, turn_between, Set, Walker, WalkerControls};
use crate::{
    actions::Actions,
    ecs::{Component, Entity, Tick, World},
    gamepad::{PadAxis, PadButton},
    input::{ButtonInput, KeyCode, Mouse, MouseButton},
    physics::PhysicsWorld,
    reflect::Reflect,
    render::{Camera, ViewTarget},
    time::{FixedTime, Time},
    transform::{Parent, Transform},
    window::Window,
};

/// Gives the player the walker it is on, by named actions ([`Actions`]). They walk as the camera
/// sees it: ahead is away from it. A name nothing is bound to as the walker arrives is given the
/// usual keys and the usual parts of a controller; one a game has bound is left as it is.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.PlayerWalker", default)]
pub struct PlayerWalker {
    /// W and S, and the left stick.
    pub along: String,
    /// A and D, and the left stick.
    pub across: String,
    /// Held to run: Shift, or the controller's left bumper.
    pub run: String,
    /// Space, or the controller's lower button.
    pub jump: String,
    /// What turns the camera, where it follows: the arrow keys and the right stick, besides the
    /// mouse, which does while the game holds the cursor or a button of it is down.
    pub look_across: String,
    pub look_along: String,
    /// Whether the scene's camera follows them, where it is nobody else's: one that hangs from
    /// something, or that anything else moves, is left alone.
    pub camera: bool,
    /// How far behind them it keeps, in metres, and how far a count of the mouse turns it, in
    /// radians.
    pub distance: f32,
    pub look_speed: f32,
}

impl Component for PlayerWalker {}

impl Default for PlayerWalker {
    fn default() -> Self {
        Self {
            along: "walk_along".into(),
            across: "walk_across".into(),
            run: "run".into(),
            jump: "jump".into(),
            look_across: "look_across".into(),
            look_along: "look_along".into(),
            camera: true,
            distance: 3.8,
            look_speed: 0.0022,
        }
    }
}

/// The camera that follows, and where it has got to. Beside the player's walker, and not saved.
#[derive(Default)]
struct Eye {
    /// The camera, where it was last put or seen, when that was written, and for how many frames
    /// nothing has written it since.
    camera: Option<(Entity, Transform)>,
    written: Option<Tick>,
    still: u32,
    /// Whether it follows, and one that was found to be somebody else's.
    follows: bool,
    others: Option<Entity>,
    /// Which way it looks, turning from -Z toward -X, and up.
    yaw: f32,
    pitch: f32,
    /// How far off it is now, and the height it looks at.
    far: f32,
    height: f32,
    /// Seconds since it was last turned by hand.
    quiet: f32,
    /// A jump the player asked for that no step has heard yet.
    leap: bool,
}

impl Component for Eye {}

/// Binds what a new player goes by, where nothing is.
pub(super) fn given(world: &mut World, entity: Entity) {
    let Some(player) = world.get::<PlayerWalker>(entity).cloned() else { return };
    world.insert(entity, Eye::default());
    let Some(actions) = world.get_resource_mut::<Actions>() else { return };
    let free = |actions: &Actions, axis: &str| actions.axis_bindings(axis).is_empty() && actions.stick_bindings(axis).is_empty();
    for (axis, (less, more), stick) in [
        (&player.along, (KeyCode::KeyS, KeyCode::KeyW), PadAxis::LeftY),
        (&player.across, (KeyCode::KeyA, KeyCode::KeyD), PadAxis::LeftX),
        (&player.look_along, (KeyCode::ArrowDown, KeyCode::ArrowUp), PadAxis::RightY),
        (&player.look_across, (KeyCode::ArrowLeft, KeyCode::ArrowRight), PadAxis::RightX),
    ] {
        if free(actions, axis) {
            actions.bind_axis(axis, less, more).bind_stick(axis, stick);
        }
    }
    if actions.bindings(&player.run).is_empty() {
        actions.bind(&player.run, KeyCode::ShiftLeft).bind(&player.run, KeyCode::ShiftRight).bind(&player.run, PadButton::LeftBumper);
    }
    if actions.bindings(&player.jump).is_empty() {
        actions.bind(&player.jump, KeyCode::Space).bind(&player.jump, PadButton::South);
    }
}

/// A player who leaves lets go of everything.
pub(super) fn taken(world: &mut World, entity: Entity) {
    world.remove::<Eye>(entity);
    if let Some(controls) = world.get_mut::<WalkerControls>(entity) {
        *controls = WalkerControls::default();
    }
}

fn players(world: &World) -> Vec<Entity> {
    world.storage::<PlayerWalker>().map_or(Vec::new(), |all| all.entities().to_vec())
}

/// The camera the picture is seen through.
fn seen_through(world: &World) -> Option<Entity> {
    let cameras = world.storage::<Camera>()?;
    cameras.entities().iter().copied().find(|entity| world.get::<Camera>(*entity).is_some_and(|camera| camera.active) && !world.has::<ViewTarget>(*entity))
}

fn written(world: &World, camera: Entity) -> Option<Tick> {
    Some(world.storage::<Transform>()?.ticks(camera)?.changed)
}

/// How the camera turns this frame, by hand: across and up, in radians.
fn turned(world: &World, player: &PlayerWalker, actions: &Actions, dt: f32) -> Vec2 {
    // At a window the mouse is for pointing until the game takes it, or a button is held. With
    // none (the engine app's picture of a game), it moves only what holds it.
    let held = world.get_resource::<ButtonInput<MouseButton>>().is_some_and(|buttons| [MouseButton::Left, MouseButton::Right].into_iter().any(|button| buttons.pressed(button)));
    let taken = world.get_resource::<Window>().is_none_or(Window::cursor_grabbed);
    let mouse = world.get_resource::<Mouse>().filter(|_| held || taken).map_or(Vec2::ZERO, |mouse| mouse.delta);
    let speed = if player.look_speed.is_finite() { player.look_speed } else { 0.0 };
    -mouse * speed + Vec2::new(-actions.value(&player.look_across), actions.value(&player.look_along)) * 2.2 * dt
}

/// What the player asks for, before anything else is thought of.
pub(super) fn steer(world: &mut World) {
    for entity in players(world) {
        let Some(player) = world.get::<PlayerWalker>(entity).cloned() else { continue };
        let Some(set) = world.get::<Walker>(entity).map(Set::of) else { continue };
        let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
        let Some(actions) = world.get_resource::<Actions>() else { return };
        let (way, runs, leaps) = (actions.direction(&player.across, &player.along), actions.pressed(&player.run), (actions.pressed(&player.jump), actions.just_pressed(&player.jump)));
        let turn = turned(world, &player, actions, dt);
        // Ahead is as the camera sees it.
        let camera = seen_through(world).and_then(|camera| world.get::<crate::transform::GlobalTransform>(camera)).map(|place| place.0.transform_vector3(Vec3::NEG_Z));
        let heard = figure(world, entity).is_some_and(|figure| figure.asked);
        let Some(eye) = world.get_mut::<Eye>(entity) else { continue };
        if turn != Vec2::ZERO {
            (eye.yaw, eye.pitch, eye.quiet) = (eye.yaw + turn.x, (eye.pitch + turn.y).clamp(-1.3, 0.9), 0.0);
        }
        // One pressed and let go between two steps is a jump all the same.
        eye.leap = leaps.1 || (eye.leap && !heard);
        let (leap, follows) = (leaps.0 || eye.leap, eye.follows);
        let yaw = match camera {
            _ if follows => eye.yaw,
            Some(ahead) if ahead.x.abs() + ahead.z.abs() > 1e-3 => (-ahead.x).atan2(-ahead.z),
            _ => 0.0,
        };
        let sees = Quat::from_rotation_y(yaw);
        let look = if follows { sees * Quat::from_rotation_x((eye.pitch + 0.12).clamp(-0.5, 0.5)) * Vec3::NEG_Z } else { Vec3::ZERO };
        // Nobody looks over their shoulder all the way.
        let facing = figure(world, entity).map_or(0.0, |figure| figure.mover.facing);
        let look = if turn_between(facing, look.x.atan2(look.z)).abs() < 1.75 { look } else { Vec3::ZERO };
        if let Some(controls) = world.get_mut::<WalkerControls>(entity) {
            let pace = if runs { set.run_speed } else { set.walk_speed };
            *controls = WalkerControls { direction: sees * Vec3::new(way.x, 0.0, -way.y), speed: pace * way.length(), look, jump: if leap { 1.0 } else { 0.0 } };
        }
    }
}

/// Keeps the camera behind the first of them that has one, every frame the game goes on.
pub(super) fn follow(world: &mut World) {
    let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    let Some(entity) = players(world).into_iter().find(|entity| world.get::<PlayerWalker>(*entity).is_some_and(|player| player.camera) && figure(world, *entity).is_some()) else { return };
    let Some(mut eye) = world.get_mut::<Eye>(entity).map(std::mem::take) else { return };
    if dt <= 0.0 {
        // Moved while the game stands still, by whoever edits it or puts the scene back: that
        // is no reason not to follow when it goes on.
        if eye.follows && eye.camera.is_some_and(|(camera, put)| world.get::<Transform>(camera) != Some(&put)) {
            (eye.follows, eye.camera) = (false, None);
        }
        if let Some(kept) = world.get_mut::<Eye>(entity) {
            *kept = eye;
        }
        return;
    }
    watch(world, entity, &mut eye, dt);
    if let Some(kept) = world.get_mut::<Eye>(entity) {
        *kept = eye;
    }
}

fn watch(world: &mut World, entity: Entity, eye: &mut Eye, dt: f32) {
    let Some(camera) = seen_through(world).filter(|camera| Some(*camera) != eye.others) else {
        eye.follows = false;
        return;
    };
    let Some(now) = world.get::<Transform>(camera).copied() else { return };
    // Whether it is anyone else's: it hangs from something, or it has been moved.
    let moved = eye.camera.is_none_or(|(was, put)| was != camera || put != now);
    if world.has::<Parent>(camera) || eye.follows && moved {
        (eye.follows, eye.camera, eye.others) = (false, None, Some(camera));
        return;
    }
    let (Some(player), Some(figure), Some(set)) = (world.get::<PlayerWalker>(entity), figure(world, entity), world.get::<Walker>(entity).map(Set::of)) else { return };
    let part = world.get_resource::<FixedTime>().map_or(1.0, FixedTime::overstep_fraction);
    let feet = figure.was.feet.lerp(figure.now.feet, part);
    let high = set.body.height;
    if !eye.follows {
        // One that something keeps where it is has its own place too, and is not idle.
        let kept = eye.written != written(world, camera);
        (eye.camera, eye.written) = (Some((camera, now)), written(world, camera));
        eye.still = if moved || kept { 0 } else { eye.still + 1 };
        if eye.still < 3 {
            return;
        }
        // Behind them, as they stand, and a little above.
        eye.yaw = figure.mover.facing + std::f32::consts::PI;
        (eye.pitch, eye.height, eye.follows, eye.quiet) = (-0.16, feet.y, true, 9.0);
        eye.far = player.distance;
    }
    // Left to itself it swings round behind them, as if they had it on a lead.
    eye.quiet += dt;
    let most = if player.distance.is_finite() { player.distance.clamp(0.3, 200.0) } else { PlayerWalker::default().distance };
    let speed = figure.mover.velocity / figure.second();
    let aside = turn_between(eye.yaw + std::f32::consts::PI, speed.x.atan2(speed.y));
    if eye.quiet > 1.2 && speed.length() > 0.2 {
        eye.yaw += aside.sin() * (0.7 * speed.length() / most).min(1.6) * dt;
    }
    // Up a stair it rises gently, and with a jump only some of the way.
    eye.height += (feet.y - eye.height) * (1.0 - (-dt * if figure.body.afoot() { 9.0 } else { 3.5 }).exp());
    eye.height = eye.height.clamp(feet.y - high, feet.y + high);
    let at = Vec3::new(feet.x, eye.height + high * 0.84, feet.z);
    let turn = Quat::from_rotation_y(eye.yaw) * Quat::from_rotation_x(eye.pitch);
    let back = turn * Vec3::Z;
    // Before whatever is in the way, at once; and back out again slowly.
    let room = world.get_resource::<PhysicsWorld>().and_then(|physics| physics.raycast_where(at, back, most + 0.25, |other, moving| other != entity && !moving)).map_or(most, |hit| (hit.distance - 0.25).max(0.2).min(most));
    eye.far = if room < eye.far { room } else { eye.far + (room - eye.far) * (1.0 - (-3.0 * dt).exp()) };
    let place = Transform { translation: at + back * eye.far, rotation: turn, ..now };
    eye.camera = Some((camera, place));
    if let Some(put) = world.get_mut::<Transform>(camera) {
        *put = place;
    }
}
