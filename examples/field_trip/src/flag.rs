//! The flag: a sheet that streams from its pole by the wind of the bus's own going, and hangs
//! when there is none.

use mira::{
    glam::{Quat, Vec2, Vec3},
    physics::RigidBody,
    prelude::*,
    render::Vertex,
};

use crate::{chase::Bus, show};

const LONG: f32 = 6.4;
const TALL: f32 = 3.38;
const ACROSS: usize = 26;
const DOWN: usize = 10;

/// The sheet, how the wind has been, and how far its waves have run. A resource.
struct Flag {
    mesh: Handle<Mesh>,
    entity: Entity,
    wind: Vec3,
    run: f32,
}

/// Where a point of the sheet is, from the top of the hoist: `u` along it, `v` down it. It
/// streams along +X, and `blow` is how hard, 0 to 1.
fn sheet(u: f32, v: f32, run: f32, blow: f32) -> Vec3 {
    let wave = |k: f32, speed: f32, turn: f32| (u * k - run * speed + turn).sin();
    let loose = u.powf(0.75);
    let aside = (wave(8.2, 1.0, v * 1.1) * 0.34 + wave(15.0, 1.7, 2.0 - v * 1.6) * 0.1) * loose * (0.35 + 0.65 * blow);
    // Hanging, it falls to its pole; blown, it lies nearly level.
    let droop = (1.0 - blow).powi(2) * 1.25 + 0.05;
    let (s, c) = (droop * loose.min(1.0)).sin_cos();
    let along = u * LONG * (c * 0.98).max(0.12);
    let fall = u * LONG * s * 0.8 + wave(6.0, 0.8, v) * 0.1 * loose;
    Vec3::new(along, -v * TALL - fall, aside)
}

fn build(run: f32, blow: f32) -> Mesh {
    let mut mesh = Mesh::default();
    for j in 0..=DOWN {
        for i in 0..=ACROSS {
            let (u, v) = (i as f32 / ACROSS as f32, j as f32 / DOWN as f32);
            let at = sheet(u, v, run, blow);
            let (du, dv) = (sheet(u + 0.01, v, run, blow) - at, sheet(u, v + 0.01, run, blow) - at);
            mesh.vertices.push(Vertex::new(at, dv.cross(du).normalize_or(Vec3::Z), Vec2::new(u, v)));
        }
    }
    let row = ACROSS as u32 + 1;
    for j in 0..DOWN as u32 {
        for i in 0..ACROSS as u32 {
            let a = j * row + i;
            mesh.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    mesh
}

pub fn raise(world: &mut World, picture: Handle<Image>) {
    let mesh = world.resource_mut::<Assets<Mesh>>().add(build(0.0, 0.5));
    let look = Material { base_color_texture: Some(picture), roughness: 0.85, double_sided: true, translucency: 0.35, ..Default::default() };
    let entity = world.spawn((Transform::IDENTITY, Mesh3d(mesh), look));
    world.insert_resource(Flag { mesh, entity, wind: Vec3::X * 3.0, run: 0.0 });
}

pub fn stream(world: &mut World) {
    let dt = world.resource::<Time>().delta_secs();
    let Some(top) = show::hoist(world) else { return };
    let v = world.query_filtered::<&RigidBody, With<Bus>>().iter().next().map_or(Vec3::ZERO, |body| body.linear_velocity);
    let breeze = world.resource::<Particles>().wind;
    let Some(flag) = world.get_resource_mut::<Flag>() else { return };
    flag.wind += (breeze - v - flag.wind) * (dt * 3.2).min(1.0);
    let level = Vec3::new(flag.wind.x, 0.0, flag.wind.z);
    let blow = (level.length() / 13.0).min(1.0);
    flag.run += dt * (3.0 + level.length() * 0.75);
    let (mesh, entity, run) = (flag.mesh, flag.entity, flag.run);
    let turn = Quat::from_rotation_arc(Vec3::X, level.normalize_or(Vec3::X));
    let at = Transform::from_translation(top).with_rotation(turn);
    world.insert(entity, (at, GlobalTransform(at.matrix())));
    if dt > 0.0 {
        world.resource_mut::<Assets<Mesh>>().set(mesh, build(run, blow));
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_streams_in_a_wind_and_hangs_without_one() {
        let far = |blow| sheet(1.0, 0.0, 3.0, blow);
        assert!(far(1.0).x > LONG * 0.9 && far(1.0).y > -0.8, "{}", far(1.0));
        assert!(far(0.0).x < LONG * 0.5 && far(0.0).y < -LONG * 0.6, "{}", far(0.0));
        for blow in [0.0, 0.4, 1.0] {
            // The hoist stays on the pole.
            assert!(sheet(0.0, 0.7, 9.0, blow).distance(Vec3::new(0.0, -0.7 * TALL, 0.0)) < 0.02);
            assert!(build(5.0, blow).vertices.iter().all(|v| v.position.iter().chain(&v.normal).all(|x| x.is_finite())));
        }
    }
}
