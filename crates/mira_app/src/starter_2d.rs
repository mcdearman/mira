//! The scene a new 2D game starts from: a side-on level of sprites to run and jump about in,
//! with crates that fall over and a ball to knock about.
//!
//! It is an ordinary 2D game made of the engine's parts: [`GameMode::TwoD`], a 2D camera that
//! follows the player, [`Sprite`]s with colliders, and a [`Hopper`] that runs and jumps on a
//! dynamic body that never turns. Everything in it is registered, so it saves to a scene and
//! comes back.

use mira::{mode, prelude::*};

/// Runs a body left and right with A and D (or the arrows), and jumps with Space, W or Up,
/// as the player of a side-on game does. Its entity needs a `RigidBody`.
#[derive(Component, Reflect, Clone, Debug)]
#[reflect(name = "starter.Hopper", default)]
pub struct Hopper {
    /// Metres a second, along the ground.
    pub speed: f32,
    /// How fast it leaves the ground, in metres a second.
    pub jump: f32,
}

impl Default for Hopper {
    fn default() -> Self {
        Self { speed: 6.0, jump: 7.5 }
    }
}

/// Keeps the camera on the player across, at the height it was put.
#[derive(Component, Reflect, Clone, Debug, Default)]
#[reflect(name = "starter.Follow", default)]
pub struct Follow;

/// The hopper and the camera that follows it: add it to play the 2D starter scene, or one
/// saved from it.
pub struct Starter2dPlugin;

impl Plugin for Starter2dPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Hopper>()
            .register_type::<Follow>()
            .add_systems(Stage::Update, (hop, follow));
    }
}

fn hop(keys: Res<ButtonInput<KeyCode>>, mut hoppers: Query<(&Hopper, &mut RigidBody)>) {
    let held = |key| keys.pressed(key) as i32 as f32;
    let across = held(KeyCode::KeyD) + held(KeyCode::ArrowRight) - held(KeyCode::KeyA) - held(KeyCode::ArrowLeft);
    let up = [KeyCode::Space, KeyCode::KeyW, KeyCode::ArrowUp].into_iter().any(|key| keys.just_pressed(key));
    for (hopper, mut body) in &mut hoppers {
        let mut velocity = body.linear_velocity;
        velocity.x = across.clamp(-1.0, 1.0) * hopper.speed;
        // On something: not rising or falling.
        if up && velocity.y.abs() < 0.05 {
            velocity.y = hopper.jump;
        }
        body.linear_velocity = velocity;
        body.wake();
    }
}

fn follow(hoppers: Query<&Transform, With<Hopper>>, mut cameras: Query<&mut Transform, (With<Follow>, Without<Hopper>)>) {
    let Some(player) = hoppers.iter().next() else { return };
    for mut camera in &mut cameras {
        camera.translation.x = player.translation.x;
    }
}

/// Builds the 2D level: the mode, a camera, the sky behind, ground and ledges, crates, a ball
/// and the player.
pub fn scene(world: &mut World) {
    mode::set(world, GameMode::TwoD);
    let (place, camera) = mode::camera_2d(12.0);
    world.spawn((place, camera, Follow, Name::new("Camera")));

    let colour = |r: f32, g: f32, b: f32| Color::srgb(r, g, b);
    world.spawn((
        Transform::from_xyz(0.0, 4.0, -5.0),
        Sprite::rectangle(colour(0.55, 0.78, 0.95), Vec2::new(160.0, 40.0)),
        Name::new("Sky"),
    ));
    // Solid things that stand still: a rectangle and its collider, of one size.
    let solid = |world: &mut World, name: &str, at: Vec2, size: Vec2, paint: Color| {
        world.spawn((
            Transform::from_xyz(at.x, at.y, 0.0),
            Sprite::rectangle(paint, size),
            Collider::rect(size.x, size.y),
            Name::new(name),
        ));
    };
    solid(world, "Ground", Vec2::new(0.0, -4.5), Vec2::new(60.0, 2.0), colour(0.36, 0.62, 0.28));
    solid(world, "Ledge", Vec2::new(5.0, -1.0), Vec2::new(4.0, 0.5), colour(0.55, 0.42, 0.3));
    solid(world, "High ledge", Vec2::new(10.5, 1.0), Vec2::new(3.0, 0.5), colour(0.55, 0.42, 0.3));
    solid(world, "Left wall", Vec2::new(-15.0, 0.0), Vec2::new(1.0, 8.0), colour(0.45, 0.45, 0.5));

    for (i, at) in [Vec2::new(-4.0, -3.0), Vec2::new(-4.0, -2.0), Vec2::new(-3.4, -1.0)].into_iter().enumerate() {
        world.spawn((
            Transform::from_xyz(at.x, at.y, 0.0),
            Sprite::rectangle(colour(0.85, 0.6, 0.25), Vec2::ONE),
            Collider::rect(1.0, 1.0),
            RigidBody::dynamic().with_mass(4.0),
            Name::new(format!("Crate {}", i + 1)),
        ));
    }
    let disc = world.get_resource::<mira::sprite::DiscImage>().map(|disc| disc.0);
    world.spawn((
        Transform::from_xyz(2.5, -2.0, 0.0),
        Sprite { image: disc, color: colour(0.9, 0.25, 0.2), size: Vec2::splat(0.8), ..Sprite::default() },
        Collider::circle(0.4).with_restitution(0.6),
        RigidBody::dynamic().with_mass(1.0),
        Name::new("Ball"),
    ));
    let mut body = RigidBody::dynamic().with_mass(70.0);
    body.lock_rotation = true;
    world.spawn((
        Transform::from_xyz(0.0, -2.8, 0.1),
        Sprite::rectangle(colour(0.2, 0.35, 0.9), Vec2::new(0.8, 1.4)),
        Collider::rect(0.8, 1.4).with_friction(0.0),
        body,
        Hopper::default(),
        Name::new("Player"),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use mira::{time::TimePlugin, transform::TransformPlugin};

    fn game() -> App {
        let mut game = App::new();
        game.add_plugins(TimePlugin)
            .add_plugins(TransformPlugin)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>();
        game.add_plugins(mira::mode::ModePlugin)
            .add_plugins(mira::sprite::SpritePlugin)
            .add_plugins(PhysicsPlugin)
            .add_plugins(Starter2dPlugin);
        game.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
        scene(&mut game.world);
        game
    }

    fn player(game: &mut App) -> Vec3 {
        let players = game.world.query_filtered::<&Transform, With<Hopper>>();
        players.iter().next().unwrap().translation
    }

    #[test]
    fn the_player_lands_runs_and_jumps() {
        let mut game = game();
        assert!(mira::mode::is_2d(&game.world));
        for _ in 0..90 {
            game.update();
        }
        let landed = player(&mut game);
        assert!((landed.y - -2.8).abs() < 0.1, "should stand on the ground, at {landed}");
        game.world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::KeyD);
        for _ in 0..30 {
            game.update();
        }
        let ran = player(&mut game);
        assert!(ran.x > landed.x + 1.5, "should have run right: {landed} to {ran}");
        assert!((ran.z - 0.1).abs() < 1e-4, "stays in its plane");
        game.world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Space);
        for _ in 0..12 {
            game.update();
        }
        assert!(player(&mut game).y > ran.y + 0.5, "should have jumped");
        // The camera went with it.
        let cameras = game.world.query_filtered::<&Transform, With<Follow>>();
        let camera = cameras.iter().next().unwrap().translation;
        assert!((camera.x - player(&mut game).x).abs() < 0.3);
    }
}
