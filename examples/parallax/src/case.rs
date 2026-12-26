//! The ship as the world sees it: a museum's glass display case, standing in a field. Whole
//! sheets of clear glass in thin brass, taller than they are wide, on a low plinth of stone,
//! with a small label. What is shown in it is in `mask.rs`. One whole wall of it is a door.
//!
//! Only this file knows what the outside looks like. To the rest of the demo it is a doorway
//! ([`passage`]), a leaf that turns ([`Leaf`]) and something to walk round ([`bump`]).

use mira::{
    glam::{Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{Glass, Mesh, Passage, Within},
};

use crate::{
    shapes::{self, bar, boxed, slab, swept},
    stuff::Stuffs,
};

/// How wide and deep the case is, and how high its glass stands on the plinth.
pub const WIDTH: f32 = 1.7;
pub const DEPTH: f32 = 1.5;
pub const TALL: f32 = 2.43;
/// How high the plinth's top is, which is the floor of the hall as well.
pub const SILL: f32 = 0.17;
/// How thick the brass is.
const EDGE: f32 = 0.024;
/// The doorway between the brass.
const OPENING: f32 = WIDTH - EDGE * 2.0;
const LINTEL: f32 = TALL - EDGE * 2.0;
/// How far the plinth stands out past the glass.
const LEDGE: f32 = 0.19;
/// How far the door opens, in radians.
pub const WIDE: f32 = 1.75;

/// What turns with the door.
pub struct Leaf;
impl Component for Leaf {}

/// The doorway, shut.
pub fn passage() -> Passage {
    Passage {
        sill: Vec3::new(0.0, SILL, 0.0),
        outward: Vec3::Z,
        // A little more than shows between the brass, which hides the opening's own edge.
        width: OPENING + 0.012,
        height: LINTEL + 0.006,
        crown: 0.0,
        leaf: 0.0,
        // As seen from outside, on the left.
        hinge: 1.0,
        ..Default::default()
    }
}

/// Where the door hangs, turned so far.
pub fn hung(turned: f32) -> Transform {
    Transform::from_translation(Vec3::new(-OPENING * 0.5, SILL, 0.03)).with_rotation(Quat::from_rotation_y(-turned))
}

/// How far outside the case and its door a place on the ground is; less than nought in it.
pub fn bump(at: Vec2, leaf: f32) -> f32 {
    let half = Vec2::new(WIDTH, DEPTH) * 0.5 + 0.02;
    let q = (at - Vec2::new(0.0, -DEPTH * 0.5)).abs() - half;
    let walls = q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0);
    let foot = Vec2::new(-OPENING * 0.5, 0.03);
    let (sin, cos) = leaf.sin_cos();
    let along = Vec2::new(cos, sin);
    let on = (at - foot).dot(along).clamp(0.0, OPENING);
    let door = (at - foot - along * on).length() - 0.03;
    walls.min(door)
}

/// How high the case's glass top is, and whether a place is under it.
pub const TOP: f32 = SILL + TALL;
pub fn under_top(at: Vec2) -> bool {
    at.x.abs() < WIDTH * 0.5 + 0.1 && (at.y + DEPTH * 0.5).abs() < DEPTH * 0.5 + 0.1
}

/// Whether a place is on the plinth.
pub fn on_plinth(at: Vec2) -> bool {
    at.x.abs() < WIDTH * 0.5 + LEDGE && (at.y + DEPTH * 0.5).abs() < DEPTH * 0.5 + LEDGE
}

pub fn build(commands: &mut Commands, meshes: &mut Assets<Mesh>, stuffs: &Stuffs) {
    let middle = Vec3::new(0.0, SILL, -DEPTH * 0.5);
    let (low, high) = (SILL + EDGE * 0.5, SILL + TALL - EDGE * 0.5);
    let (half, deep) = (WIDTH * 0.5 - EDGE * 0.5, DEPTH * 0.5 - EDGE * 0.5);

    // The plinth: two courses, the lower one set back, so that it stands on a line of shade.
    let mut plinth = Mesh::default();
    slab(&mut plinth, Vec3::new(WIDTH + LEDGE * 2.0, SILL - 0.045, DEPTH + LEDGE * 2.0), 0.007, Mat4::from_translation(Vec3::new(0.0, (SILL + 0.045) * 0.5, middle.z)));
    slab(&mut plinth, Vec3::new(WIDTH + LEDGE * 2.0 - 0.09, 1.0, DEPTH + LEDGE * 2.0 - 0.09), 0.004, Mat4::from_translation(Vec3::new(0.0, 0.05 - 0.5, middle.z)));
    let stone = stuffs.sawn;
    commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(stone.on(&boxed(&plinth)))), stone.material));

    // Twelve edges of brass, and studs where they meet.
    let mut frame = Mesh::default();
    let mut edge = |from: Vec3, to: Vec3| {
        let way = (to - from).normalize();
        let x = if way.y.abs() > 0.5 { Vec3::X } else { Vec3::Y.cross(way) };
        let y = way.cross(x);
        frame.append(&swept(&[(from, x, y), (to, x, y)], &bar(EDGE, EDGE, 0.0035)), Mat4::IDENTITY);
    };
    // The brass round the doorway stands wholly before its plane, and is seen from both sides.
    let (front, back) = (EDGE * 0.5, -DEPTH + EDGE * 0.5);
    for x in [-half, half] {
        edge(Vec3::new(x, low, back), Vec3::new(x, low, front));
        edge(Vec3::new(x, high, back), Vec3::new(x, high, front));
        edge(Vec3::new(x, SILL, back), Vec3::new(x, SILL + TALL, back));
        edge(Vec3::new(x, SILL, front), Vec3::new(x, SILL + TALL, front));
    }
    for z in [back, front] {
        // The one across the threshold is let into the stone, to be stepped over.
        let foot = if z == front { SILL - EDGE * 0.36 } else { low };
        edge(Vec3::new(-half, foot, z), Vec3::new(half, foot, z));
        edge(Vec3::new(-half, high, z), Vec3::new(half, high, z));
    }
    for x in [-half, half] {
        for y in [low, high] {
            for z in [back, front] {
                slab(&mut frame, Vec3::splat(EDGE * 1.32), 0.004, Mat4::from_translation(Vec3::new(x, y, z)));
            }
        }
    }
    let brass = stuffs.brass;
    commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(brass.on(&boxed(&frame)))), brass.material));

    // The label, on the plinth's front, for whoever writes it.
    let mut label = Mesh::default();
    slab(&mut label, Vec3::new(0.24, 0.062, 0.006), 0.002, Mat4::from_translation(Vec3::new(0.52, SILL * 0.64, LEDGE + 0.002)));
    for x in [-0.108, 0.108] {
        label.append(&Mesh::uv_sphere(0.0045, 12, 8), Mat4::from_translation(Vec3::new(0.52 + x, SILL * 0.64, LEDGE + 0.005)));
    }
    commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(brass.on(&boxed(&label)))), brass.material));

    // The glass: four panes that stay, each made about its own middle.
    let mut pane = |width: f32, height: f32, commands: &mut Commands, at: Transform| {
        let mut mesh = Mesh::default();
        mesh.push_quad(Vec3::ZERO, Vec3::Z, Vec3::X * width * 0.5, Vec3::Y * height * 0.5);
        commands.spawn((at, Glass { dust: 0.12, ..Glass::new(meshes.add(mesh)) })).id()
    };
    let (inner, along) = (WIDTH - EDGE * 2.0, DEPTH - EDGE * 2.0);
    let up = Vec3::Y * TALL * 0.5;
    let quarter = std::f32::consts::FRAC_PI_2;
    pane(inner, LINTEL, commands, Transform::from_translation(middle + up - Vec3::Z * deep));
    for side in [-1.0, 1.0] {
        pane(along, LINTEL, commands, Transform::from_translation(middle + up + Vec3::X * half * side).with_rotation(Quat::from_rotation_y(quarter)));
    }
    pane(inner, along, commands, Transform::from_translation(middle + Vec3::Y * (TALL - EDGE * 0.5)).with_rotation(Quat::from_rotation_x(-quarter)));

    // The door: a sheet of glass and next to nothing else.
    let door = commands.spawn((hung(0.0), Leaf)).id();
    let (clear, tall) = (OPENING - 0.012, LINTEL - 0.012);
    let sheet = pane(clear, tall, commands, Transform::from_translation(Vec3::new(OPENING * 0.5, LINTEL * 0.5, 0.0)));
    commands.entity(sheet).insert(Parent(door));
    // Its edges, where one looks along the inside of the glass and sees how green it is.
    let mut rim = Mesh::default();
    let (near, far) = (0.006, 0.006 + clear);
    for (at, size) in [
        (Vec3::new(near, LINTEL * 0.5, 0.0), Vec3::new(0.0015, tall, 0.012)),
        (Vec3::new(far, LINTEL * 0.5, 0.0), Vec3::new(0.0015, tall, 0.012)),
        (Vec3::new(OPENING * 0.5, near, 0.0), Vec3::new(clear, 0.0015, 0.012)),
        (Vec3::new(OPENING * 0.5, 0.006 + tall, 0.0), Vec3::new(clear, 0.0015, 0.012)),
    ] {
        slab(&mut rim, size, 0.0005, Mat4::from_translation(at));
    }
    let green = crate::stuff::Stuff::plain(Vec3::new(0.05, 0.2, 0.15), 0.08, 0.0);
    commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(rim)), green.material, Parent(door)));
    // Hinges, a pull on each face, and the bolts through the glass.
    let mut metal = Mesh::default();
    for y in [0.34, LINTEL - 0.34] {
        slab(&mut metal, Vec3::new(0.085, 0.07, 0.026), 0.004, Mat4::from_translation(Vec3::new(0.045, y, 0.0)));
        metal.append(&Mesh::cylinder(0.011, 0.1, 20), Mat4::from_translation(Vec3::new(0.0, y - 0.05, 0.0)));
    }
    let x = OPENING - 0.09;
    for face in [-1.0, 1.0] {
        let bend: Vec<Vec3> = (0..=16)
            .map(|i| {
                let t = i as f32 / 16.0;
                let out = (1.0 - (t * 2.0 - 1.0).powi(8)) * 0.045;
                Vec3::new(x, 0.84 + t * 0.42, face * (0.006 + out))
            })
            .collect();
        metal.append(&shapes::tube(&bend, 0.0085, 16), Mat4::IDENTITY);
        for y in [0.84, 1.26] {
            let turn = Quat::from_rotation_x(quarter * face);
            metal.append(&Mesh::cylinder(0.017, 0.006, 20), Mat4::from_rotation_translation(turn, Vec3::new(x, y, face * 0.006)));
        }
    }
    commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(brass.on(&boxed(&metal)))), brass.material, Parent(door), Within::Outside));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_door_hangs_where_the_doorway_says() {
        for turned in [0.0, 0.7, WIDE] {
            let door = Passage { leaf: turned, ..passage() };
            let (foot, along) = door.leaf_line();
            let hung = hung(turned);
            let end = hung.translation + hung.rotation * Vec3::X * OPENING;
            assert!((foot + along * door.width).with_y(0.0).distance(end.with_y(0.0)) < 0.05, "{turned}: {foot} {along} {end}");
        }
    }

    #[test]
    fn one_walks_in_only_when_the_door_is_open() {
        let front = Vec2::new(0.0, 0.05);
        assert!(bump(front, 0.0) < 0.1 && bump(Vec2::new(0.4, 0.6), WIDE) > 0.3);
        assert!(bump(Vec2::new(-1.0, 0.5), WIDE) < 0.35, "the open door is in the way");
        const { assert!(TALL > WIDTH * 1.3, "taller than it is wide") };
        assert!(on_plinth(front) && !on_plinth(Vec2::new(0.0, 0.5)));
    }
}
