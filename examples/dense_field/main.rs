//! A field of dense things, to see what drawing them as clusters costs and saves.
//!
//! ```sh
//! cargo run --release --example dense_field                          # 10 by 10 balls of 1.3 M triangles
//! cargo run --release --example dense_field -- side=6 level=7 shot=field.png
//! MIRA_CLUSTERS=0 cargo run --release --example dense_field          # every triangle, as before
//! ```
//!
//! Each ball is `20 · 4^level` triangles (level 8: 1.3 million), so the field is 131 million
//! at the start. The balls are cut into clusters as they load (kept in `.mira/cache`, so it
//! is done once); once they are, it draws `frames` frames, says what a frame took and how many
//! triangles the card drew, saves the picture if `shot=` names a file, and stops.

use std::{collections::HashMap, time::Instant};

use mira::prelude::*;
use mira::render::{Gpu, MeshRenderer, Screenshot, Vertex};

struct Asked {
    /// Frames drawn before measuring, once the clusters are ready.
    warm: u64,
    /// Whether a wall stands in front of the left half of the field, hiding what is behind it.
    wall: bool,
    side: u32,
    level: u32,
    frames: u64,
    shot: Option<String>,
    size: (u32, u32),
}

/// Where the measuring is: frames waited, the frame measuring began and when.
#[derive(Default)]
struct Measuring {
    waited: u64,
    began: Option<(u64, Instant)>,
    done: bool,
}

fn asked() -> Asked {
    let mut asked = Asked {
        warm: 40,
        wall: false,
        side: 10,
        level: 8,
        frames: 30,
        shot: None,
        size: (1920, 1080),
    };
    for arg in std::env::args().skip(1) {
        match arg.split_once('=') {
            Some(("side", v)) => asked.side = v.parse().expect("side=<balls across>"),
            Some(("level", v)) => asked.level = v.parse().expect("level=<0 to 9>"),
            Some(("frames", v)) => asked.frames = v.parse().expect("frames=<how many>"),
            Some(("warm", v)) => asked.warm = v.parse().expect("warm=<how many>"),
            Some(("wall", v)) => asked.wall = v != "off",
            Some(("shot", v)) => asked.shot = Some(v.into()),
            Some(("size", v)) => {
                let (w, h) = v.split_once('x').expect("size=<wide>x<high>");
                asked.size = (w.parse().expect("size"), h.parse().expect("size"));
            }
            _ => panic!("not understood: {arg} (side=, level=, frames=, warm=, wall=on, shot=, size=)"),
        }
    }
    asked
}

/// A closed, bumpy ball of `20 · 4^level` triangles sharing their vertices, with its normals
/// made smooth.
fn ball(level: u32) -> Mesh {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut positions: Vec<Vec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .iter()
    .map(|&p| Vec3::from(p))
    .collect();
    let mut indices: Vec<u32> = vec![
        0, 11, 5, 0, 5, 1, 0, 1, 7, 0, 7, 10, 0, 10, 11, 1, 5, 9, 5, 11, 4, 11, 10, 2, 10, 7, 6, 7,
        1, 8, 3, 9, 4, 3, 4, 2, 3, 2, 6, 3, 6, 8, 3, 8, 9, 4, 9, 5, 2, 4, 11, 6, 2, 10, 8, 6, 7, 9,
        8, 1,
    ];
    for _ in 0..level {
        let mut middles = HashMap::new();
        let mut middle = |a: u32, b: u32, positions: &mut Vec<Vec3>| {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                positions.push((positions[a as usize] + positions[b as usize]) / 2.0);
                positions.len() as u32 - 1
            })
        };
        let mut finer = Vec::with_capacity(indices.len() * 4);
        for tri in indices.chunks(3) {
            let (a, b, c) = (tri[0], tri[1], tri[2]);
            let (ab, bc, ca) = (
                middle(a, b, &mut positions),
                middle(b, c, &mut positions),
                middle(c, a, &mut positions),
            );
            finer.extend_from_slice(&[a, ab, ca, b, bc, ab, c, ca, bc, ab, bc, ca]);
        }
        indices = finer;
    }
    for p in &mut positions {
        let n = p.normalize();
        let bump = 1.0
            + 0.05 * (n.x * 7.0).sin() * (n.y * 5.0).cos()
            + 0.01 * (n.x * 41.0).sin() * (n.z * 37.0).cos();
        *p = n * bump;
    }
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in indices.chunks(3) {
        let (a, b, c) = (
            positions[tri[0] as usize],
            positions[tri[1] as usize],
            positions[tri[2] as usize],
        );
        let face = (b - a).cross(c - a);
        for &i in tri {
            normals[i as usize] += face;
        }
    }
    let vertices = positions
        .iter()
        .zip(&normals)
        .map(|(&p, &n)| Vertex::new(p, n.normalize_or_zero(), Vec2::ZERO))
        .collect();
    Mesh { vertices, indices }
}

fn field(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut server: ResMut<AssetServer>,
    asked: Res<Asked>,
) {
    let mesh = meshes.add(ball(asked.level));
    let spacing = 3.0;
    let side = asked.side;
    for i in 0..side * side {
        let (x, z) = ((i % side) as f32 * spacing, -((i / side) as f32) * spacing);
        let color = Color::rgb(
            0.8 - 0.1 * (i % 3) as f32,
            0.75,
            0.68 + 0.08 * (i % 2) as f32,
        );
        commands.spawn((
            Transform::from_xyz(x, 1.0, z),
            Mesh3d(mesh),
            Material {
                color,
                roughness: 0.6,
                ..Default::default()
            },
        ));
    }
    let middle = (side - 1) as f32 * spacing / 2.0;
    let ground = server.plane(&mut meshes, side as f32 * spacing + 40.0);
    commands.spawn((
        Transform::from_xyz(middle, 0.0, -middle),
        Mesh3d(ground),
        Material {
            color: Color::rgb(0.32, 0.34, 0.3),
            roughness: 0.95,
            ..Default::default()
        },
    ));
    if asked.wall {
        let wall = server.cube(&mut meshes, 1.0);
        commands.spawn((Transform::from_xyz(middle - 3.0, 2.0, 0.0).with_scale(Vec3::new(6.0, 4.0, 0.3)), Mesh3d(wall), Material { color: Color::rgb(0.55, 0.35, 0.3), roughness: 0.8, ..Default::default() }));
    }
    commands.spawn((
        Transform::from_xyz(middle - 0.6, 2.6, 2.4)
            .looking_at(Vec3::new(middle, 0.6, -middle * 2.0), Vec3::Y),
        Camera::default(),
    ));
    commands.spawn((
        Transform::IDENTITY.looking_at(Vec3::new(-0.4, -0.8, -0.45), Vec3::Y),
        DirectionalLight::default(),
    ));
    log::info!(
        "{} balls of {} triangles",
        side * side,
        20u64 << (2 * asked.level)
    );
}

/// Waits for the balls' clusters, then measures, says what it found and stops.
fn measure(world: &mut World) {
    let clustered = std::env::var("MIRA_CLUSTERS").as_deref() != Ok("0");
    let frame = world.resource::<Time>().frame_count();
    let ready = world.resource::<MeshRenderer>().clusters_ready() > 0;
    let mut m = world.remove_resource::<Measuring>().unwrap_or_default();
    let (frames, warm) = (
        world.resource::<Asked>().frames,
        world.resource::<Asked>().warm,
    );
    if m.done {
        world.resource_mut::<Events<AppExit>>().send(AppExit);
    } else if m.began.is_none() {
        m.waited += 1;
        if m.waited % 10 == 0 {
            log::info!("frame {frame}: waiting for the clusters ({ready})");
        }
        // Cut the first time it is run, read from the cache after; drawn whole until then.
        if (ready || !clustered) && m.waited > warm || m.waited > 3000 {
            m.began = Some((frame, Instant::now()));
        }
    } else if let Some((began, at)) = m.began {
        if frame - began >= frames {
            let took = at.elapsed().as_secs_f64() * 1e3 / (frame - began) as f64;
            let asked = world.resource::<Asked>();
            let source = (20u64 << (2 * asked.level)) * (asked.side * asked.side) as u64;
            let drawn = world
                .resource::<MeshRenderer>()
                .clusters_drawn(world.resource::<Gpu>());
            println!(
                "\n{} balls, {source} triangles in all, {}",
                asked.side * asked.side,
                if clustered {
                    "drawn as clusters"
                } else {
                    "drawn whole"
                }
            );
            println!(
                "  a frame:         {took:9.1} ms, over {} frames",
                frame - began
            );
            if clustered {
                println!("  drawn:           {} instances of {} cluster meshes, {} triangles in the picture ({} of them late)", drawn.instances, drawn.meshes, drawn.triangles, drawn.late);
            }
            if let Some(shot) = asked.shot.clone() {
                world.resource_mut::<Screenshot>().request(shot);
            }
            m.done = true;
        }
    }
    world.insert_resource(m);
}

fn main() -> anyhow::Result<()> {
    let asked = asked();
    let mut app = App::new();
    app.insert_resource(WindowSettings {
        title: "dense field".into(),
        width: asked.size.0,
        height: asked.size.1,
        ..Default::default()
    })
    .insert_resource(RayTracingSettings {
        enabled: false,
        ..Default::default()
    })
    .add_plugins(DefaultPlugins)
    .insert_resource(asked)
    .add_systems(Stage::Startup, field)
    .add_systems(Stage::Render, measure);
    app.run()
}
