//! Water in as few lines as it takes: a basin, balls that float in it, and one more dropped in
//! every few seconds. See `docs/WATER.md`.
//!
//! ```sh
//! cargo run --release --example pool
//! cargo run --release --example pool -- picture=pool.png    # one picture, and stop
//! ```

use mira::prelude::*;
use mira::render::{Ripples, Screenshot, Water, Waves};

/// How deep the pool is, how wide, and how wide a ball.
const DEEP: f32 = 1.1;
const WIDE: f32 = 7.0;
const BALL: f32 = 0.22;

/// A ball that floats, or falls until it does.
#[derive(Component)]
struct Floats {
    velocity: Vec3,
}

fn build(mut commands: Commands, mut server: ResMut<AssetServer>, mut meshes: ResMut<Assets<Mesh>>) {
    // The basin: a floor that rises toward one side, so that there is a shore, and walls.
    let tiles = Material { color: Color::rgb(0.62, 0.58, 0.5), roughness: 0.7, ..Default::default() };
    let slab = server.cube(&mut meshes, 1.0);
    let floor = Transform::from_xyz(0.0, -DEEP * 0.5 - 0.1, 0.0).with_rotation(Quat::from_rotation_x((DEEP * 1.1 / WIDE).atan())).with_scale(Vec3::new(WIDE, 0.2, WIDE * 1.1));
    commands.spawn((floor, Mesh3d(slab), tiles));
    let wall = |at: Vec3, size: Vec3| (Transform::from_translation(at).with_scale(size), Mesh3d(slab), tiles);
    let half = WIDE * 0.5 + 0.2;
    commands.spawn(wall(Vec3::new(-half, -0.5, 0.0), Vec3::new(0.4, 1.5, WIDE + 0.8)));
    commands.spawn(wall(Vec3::new(half, -0.5, 0.0), Vec3::new(0.4, 1.5, WIDE + 0.8)));
    commands.spawn(wall(Vec3::new(0.0, -0.5, half), Vec3::new(WIDE, 1.5, 0.4)));
    commands.spawn(wall(Vec3::new(0.0, -0.55, -half), Vec3::new(WIDE, 1.5, 0.4)));

    // The water: a level sheet, whose red says how deep it is, for the ripples to go by.
    let mut sheet = Mesh::plane(WIDE);
    for corner in &mut sheet.vertices {
        corner.color[0] = DEEP * (0.5 + 0.5 * corner.position[2] / (WIDE * 0.5)).max(0.02);
    }
    commands.spawn((Transform::IDENTITY, Water::clear(meshes.add(sheet))));

    let ball = server.sphere(&mut meshes, BALL);
    for (i, color) in [Color::rgb(0.8, 0.2, 0.12), Color::rgb(0.9, 0.65, 0.12), Color::rgb(0.85, 0.85, 0.82)].into_iter().enumerate() {
        let at = Vec3::new(i as f32 * 1.7 - 1.8, 1.0 + i as f32 * 1.6, 0.9 - i as f32 * 0.5);
        commands.spawn((Transform::from_translation(at), Mesh3d(ball), Material { color, roughness: 0.35, ..Default::default() }, Floats { velocity: Vec3::ZERO }));
    }
    commands.spawn((Transform::from_xyz(-3.4, 2.7, 5.6).looking_at(Vec3::new(0.2, -0.3, 0.0), Vec3::Y), Camera::default()));
    commands.spawn((Transform::IDENTITY.looking_at(Vec3::new(0.5, -1.0, 0.45), Vec3::Y), DirectionalLight::default()));
}

/// Balls fall, float, and say to the water what they do to it.
fn float(time: Res<Time>, mut ripples: ResMut<Ripples>, mut balls: Query<(&mut Transform, &mut Floats)>) {
    let dt = time.delta_secs().min(0.05);
    let again = (time.elapsed_secs() % 6.0) < dt;
    ripples.about = Some(Vec3::ZERO);
    for (i, (mut at, mut ball)) in (&mut balls).into_iter().enumerate() {
        if again && i == 0 {
            at.translation.y = 3.0;
        }
        let was = at.translation.y;
        // How much of it is under: that much lifts it, and holds it back.
        let under = ((BALL - was) / (2.0 * BALL)).clamp(0.0, 1.0);
        ball.velocity.y += (9.81 * (under * 2.2 - 1.0) - ball.velocity.y * under * 5.0) * dt;
        at.translation += ball.velocity * dt;
        let surface = Vec3::new(at.translation.x, 0.0, at.translation.z);
        if was > BALL && at.translation.y <= BALL {
            ripples.splash(surface, BALL, -ball.velocity.y);
        }
        if under > 0.0 {
            ripples.push(surface, BALL, under * 2.0 * BALL, ball.velocity);
        }
    }
}

/// One picture, a moment after the first splash, for whoever asked for one.
fn picture(world: &mut World) {
    let Some(path) = std::env::args().find_map(|arg| arg.strip_prefix("picture=").map(str::to_owned)) else { return };
    let (frame, taken) = (world.resource::<Time>().frame_count(), world.resource::<Screenshot>().path.is_none());
    if frame == 75 {
        world.resource_mut::<Screenshot>().request(path);
    } else if frame > 76 && taken {
        world.resource_mut::<Events<AppExit>>().send(AppExit);
    }
}

fn main() -> anyhow::Result<()> {
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "pool".into(), width: 1280, height: 720, ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        // The blend over time smooths the picture, and water is quicker to draw with one sample a pixel.
        .insert_resource(Multisampling(false))
        .insert_resource(PostProcess { taa: true, ..Default::default() })
        .insert_resource(Waves { wind: 1.2, ..Default::default() })
        .add_plugins(DefaultPlugins)
        .add_systems(Stage::Startup, build)
        .add_systems(Stage::Update, (float, picture));
    app.run()
}
