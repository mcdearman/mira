//! The scene: the street and the houses either side (the set, which never moves), the façade's
//! pieces (the only bodies), the scripted release, and the cameras and light a playback sees it
//! by.

use mira::{
    assets::Assets,
    ecs::{Component, Entity, World},
    glam::{Mat4, Quat, Vec3},
    physics::{
        blast::{explode_as, Blast},
        breakable::{Breakable, Stuff},
        BodyKind, Collider, RigidBody, Shape,
    },
    render::{Camera, Color, MadeOf, Material, Mesh, Mesh3d},
    sim::{SimClock, SimRng},
    transform::{GlobalTransform, Name, Transform},
};

use crate::facade::{self, Plan};

/// Ticks a second.
pub const HZ: u32 = 240;
/// The run's seed: every cut in the façade is drawn from it.
pub const SEED: u64 = 1810;

/// The scripted release: at `tick`, every piece is let go and a charge behind the shop floor
/// goes off. Read from the simulation clock, so it happens at the same tick whatever the frames.
#[derive(Clone, Debug)]
pub struct Release {
    pub tick: u64,
    pub at: Vec3,
    pub strength: f32,
    pub radius: f32,
    pub lift: f32,
}

impl Release {
    pub fn film() -> Self {
        Self { tick: 240, at: Vec3::new(0.0, 1.3, -1.1), strength: 9000.0, radius: 6.0, lift: 0.35 }
    }

    /// What the run reads besides the scene, for the take's fingerprint.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = self.tick.to_le_bytes().to_vec();
        for n in [self.at.x, self.at.y, self.at.z, self.strength, self.radius, self.lift] {
            out.extend(n.to_bits().to_le_bytes());
        }
        out
    }
}

/// A piece of the façade.
#[derive(Clone, Copy, Debug)]
pub struct FacadePiece;
impl Component for FacadePiece {}

/// The cameras, by the shot each is for.
#[derive(Clone, Copy, Debug)]
pub struct Cameras {
    /// Across the street, at eye height: the whole front.
    pub wide: Entity,
    /// Down on the pavement, looking up past the rubble as it lands.
    pub low: Entity,
}

/// The houses either side run this far along the street from the façade's ends.
const NEIGHBOURS: f32 = 9.0;
/// How far back from the front the set goes.
const DEPTH: f32 = 6.0;
/// The pavement: how wide and how high.
const PAVEMENT: (f32, f32) = (2.6, 0.14);

/// What the set is made of, when it is drawn.
#[derive(Clone, Copy)]
enum Look {
    Stone,
    Trim,
    Pavement,
    Road,
    Dark,
    Glass,
    Iron,
    Slate,
    Chimney,
}

/// One box of the set: its middle, half its size, how it is turned, what it looks like, and
/// whether the pieces land on it.
struct Part {
    middle: Vec3,
    half: Vec3,
    turn: Quat,
    look: Look,
    solid: bool,
}

fn part(middle: Vec3, half: Vec3, look: Look, solid: bool) -> Part {
    Part { middle, half, turn: Quat::IDENTITY, look, solid }
}

/// The set, box by box: the pavement, the road, the houses either side with their ledges,
/// cornices, windows, balcony rails and mansard roofs, and behind the façade the dark rooms it
/// fronted and the first floor, which stays up when the front comes away.
fn parts(plan: &Plan) -> Vec<Part> {
    let front = plan.thick * 0.5;
    let half_width = plan.width() * 0.5;
    let height = plan.height();
    let street = half_width + NEIGHBOURS;
    let mut out = Vec::new();
    let kerb = front + PAVEMENT.0;
    out.push(part(Vec3::new(0.0, PAVEMENT.1 * 0.5, front + PAVEMENT.0 * 0.5), Vec3::new(street, PAVEMENT.1 * 0.5, PAVEMENT.0 * 0.5), Look::Pavement, true));
    out.push(part(Vec3::new(0.0, PAVEMENT.1 * 0.5, kerb - 0.1), Vec3::new(street, PAVEMENT.1 * 0.5 + 0.003, 0.1), Look::Trim, false));
    // The road is the ground itself; this is only its look.
    out.push(part(Vec3::new(0.0, -0.05, kerb + 6.0), Vec3::new(street, 0.05, 6.0), Look::Road, false));
    // The houses either side: solid blocks of the same stone and height, with the same ledge,
    // cornice and bays, so the section reads as one house of a street.
    let above_ledge = plan.ground + plan.ledge.0;
    for side in [-1.0f32, 1.0] {
        let x = side * (half_width + 0.004 + NEIGHBOURS * 0.5);
        let along = Vec3::new(NEIGHBOURS * 0.5, 0.0, 0.0);
        out.push(part(Vec3::new(x, height * 0.5, front - DEPTH * 0.5), along + Vec3::new(0.0, height * 0.5, DEPTH * 0.5), Look::Stone, true));
        out.push(part(Vec3::new(x, plan.ground + plan.ledge.0 * 0.5, front + plan.ledge.1 * 0.5), along + Vec3::new(0.0, plan.ledge.0 * 0.5, plan.ledge.1 * 0.5), Look::Trim, true));
        out.push(part(Vec3::new(x, height - plan.cornice.0 * 0.5, front + plan.cornice.1 * 0.5), along + Vec3::new(0.0, plan.cornice.0 * 0.5, plan.cornice.1 * 0.5), Look::Trim, true));
        // Their bays: shop fronts below, French windows above, each in a moulded surround.
        for bay in 0..(NEIGHBOURS / plan.bay) as usize {
            let bx = side * (half_width + (bay as f32 + 0.5) * plan.bay);
            for (w, h, y) in [(plan.shop.0, plan.shop.1, plan.shop.1 * 0.5), (plan.window.0, plan.window.1, above_ledge + plan.window.1 * 0.5)] {
                out.push(part(Vec3::new(bx, y, front + 0.02), Vec3::new(w * 0.5 + 0.09, h * 0.5 + 0.09, 0.02), Look::Trim, false));
                out.push(part(Vec3::new(bx, y, front + 0.045), Vec3::new(w * 0.5, h * 0.5, 0.01), Look::Glass, false));
            }
        }
        // The balcony's wrought-iron rail: a top and a bottom bar, and uprights between.
        let rail_z = front + plan.ledge.1 - 0.05;
        for y in [above_ledge + 0.08, above_ledge + 0.95] {
            out.push(part(Vec3::new(x, y, rail_z), along + Vec3::new(0.0, 0.018, 0.018), Look::Iron, false));
        }
        let uprights = (NEIGHBOURS / 0.16) as usize;
        for i in 0..uprights {
            let ux = side * (half_width + 0.08 + i as f32 * 0.16);
            out.push(part(Vec3::new(ux, above_ledge + 0.51, rail_z), Vec3::new(0.008, 0.44, 0.008), Look::Iron, false));
        }
    }
    // The mansard over the whole street: a steep slope of slate from the cornice, and a flat top
    // of zinc-grey, with a chimney stack on each party wall.
    let slope = 72f32.to_radians();
    let rise = 2.4;
    let lean = rise / slope.tan();
    let sheet = Vec3::new(street, rise / slope.sin() * 0.5, 0.06);
    out.push(Part { middle: Vec3::new(0.0, height + rise * 0.5, front - 0.15 - lean * 0.5), half: sheet, turn: Quat::from_rotation_x(-(std::f32::consts::FRAC_PI_2 - slope)), look: Look::Slate, solid: false });
    out.push(part(Vec3::new(0.0, height + rise, front - DEPTH * 0.5 - 0.2), Vec3::new(street, 0.05, DEPTH * 0.5 - lean * 0.5), Look::Slate, false));
    out.push(part(Vec3::new(0.0, height * 0.5, front - DEPTH - 0.1), Vec3::new(street, height * 0.5, 0.1), Look::Dark, false));
    for cx in [-half_width, half_width, -half_width - plan.bay * 2.0, half_width + plan.bay * 2.5] {
        out.push(part(Vec3::new(cx, height + rise + 0.6, front - 1.6), Vec3::new(0.45, 0.6, 0.3), Look::Chimney, false));
    }
    // Behind the façade: its rooms, dark, and the first floor, which stays up.
    let back = front - DEPTH;
    let inside = (DEPTH - plan.thick) * 0.5 - 0.005;
    let middle_z = (back + front - plan.thick) * 0.5;
    out.push(part(Vec3::new(0.0, height * 0.5, back - 0.1), Vec3::new(half_width, height * 0.5, 0.1), Look::Dark, true));
    out.push(part(Vec3::new(0.0, plan.ground + plan.ledge.0 * 0.5, middle_z), Vec3::new(half_width, plan.ledge.0 * 0.5, inside), Look::Dark, true));
    for side in [-1.0f32, 1.0] {
        out.push(part(Vec3::new(side * (half_width - 0.01), height * 0.5, middle_z), Vec3::new(0.01, height * 0.5, inside), Look::Dark, false));
    }
    out.push(part(Vec3::new(0.0, height - 0.01, middle_z), Vec3::new(half_width, 0.01, inside), Look::Dark, false));
    out.push(part(Vec3::new(0.0, 0.005, middle_z), Vec3::new(half_width, 0.005, inside), Look::Dark, false));
    out.retain(|p| p.half.min_element() > 0.0);
    out
}

/// What of the set the simulation reads (everything the pieces can land on), as bytes for the
/// take's fingerprint: the baker's own fingerprint covers bodies, and a set that changed under
/// them would make another run.
pub fn set_bytes(plan: &Plan) -> Vec<u8> {
    let mut out = Vec::new();
    for p in parts(plan).iter().filter(|p| p.solid) {
        for n in p.middle.to_array().into_iter().chain(p.half.to_array()).chain(p.turn.to_array()) {
            out.extend(n.to_bits().to_le_bytes());
        }
    }
    out
}

/// Builds the set. With `colliders`, what the pieces land on; with `looks_too`, what a camera
/// sees (it needs a renderer's assets).
pub fn build_set(world: &mut World, plan: &Plan, colliders: bool, looks_too: bool) {
    let parts = parts(plan);
    if colliders {
        world.spawn((Transform::IDENTITY, GlobalTransform::default(), Collider::ground().with_friction(0.8), Name::new("Road")));
        for p in parts.iter().filter(|p| p.solid) {
            // Placed now, as the offline runner works out no places of its own.
            let placed = GlobalTransform(Mat4::from_rotation_translation(p.turn, p.middle));
            world.spawn((Transform::from_translation(p.middle).with_rotation(p.turn), placed, Collider::cuboid(p.half).with_friction(0.8), Name::new("Set")));
        }
    }
    if looks_too && world.contains_resource::<Assets<Mesh>>() {
        let cube = world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(1.0));
        let stone = MadeOf { tint: Color::rgb(1.02, 0.96, 0.86), ..MadeOf::new("limestone") };
        let trim = MadeOf { tint: Color::rgb(1.08, 1.03, 0.94), ..MadeOf::new("limestone") };
        let made = |what: &str, tint: Color| MadeOf { tint, ..MadeOf::new(what) };
        let plain = |r: f32, g: f32, b: f32, roughness: f32, metallic: f32| Material { color: Color::rgb(r, g, b), roughness, metallic, ..Default::default() };
        for p in parts {
            let at = Transform::from_translation(p.middle).with_rotation(p.turn).with_scale(p.half * 2.0);
            let entity = world.spawn((at, Mesh3d(cube), Material::default(), Name::new("Set look")));
            match p.look {
                Look::Stone => world.insert(entity, stone.clone()),
                Look::Trim => world.insert(entity, trim.clone()),
                Look::Pavement => world.insert(entity, made("cut_stone", Color::rgb(0.8, 0.78, 0.74))),
                Look::Road => world.insert(entity, made("basalt", Color::rgb(0.55, 0.52, 0.5))),
                Look::Slate => world.insert(entity, made("slate", Color::rgb(0.62, 0.66, 0.74))),
                Look::Chimney => world.insert(entity, made("sandstone", Color::rgb(0.9, 0.7, 0.6))),
                Look::Dark => world.insert(entity, plain(0.03, 0.026, 0.022, 0.95, 0.0)),
                Look::Glass => world.insert(entity, plain(0.012, 0.014, 0.016, 0.05, 0.0)),
                Look::Iron => world.insert(entity, plain(0.04, 0.04, 0.045, 0.55, 1.0)),
            };
        }
    }
}

/// The façade's pieces, each a body of its own held still (kinematic) until the release. Cut
/// with the run's random numbers, which the world must hold.
pub fn spawn_pieces(world: &mut World, plan: &Plan) -> Vec<Entity> {
    let pieces = {
        let random = world.resource_mut::<SimRng>();
        facade::cut(plan, random)
    };
    let mut out = Vec::with_capacity(pieces.len());
    for (i, piece) in pieces.into_iter().enumerate() {
        let collider = Collider::new(Shape::convex(piece.hull)).with_friction(0.7).with_restitution(0.05);
        let body = RigidBody::kinematic().with_density(2400.0);
        // Of stone, for how a playback dresses it, and too strong to break again: these pieces
        // were cut beforehand, and the take needs no model of how stone fails.
        let stone = Breakable { stuff: Stuff::Stone, strength: 1e9, again: 0, linger: 0.0, ..Default::default() };
        let entity = world.spawn((
            Transform { translation: piece.at, rotation: piece.turn, scale: Vec3::ONE },
            collider,
            body,
            stone,
            FacadePiece,
            Name::new(format!("Block {} piece {i}", piece.block)),
        ));
        out.push(entity);
    }
    out
}

/// At the release tick: every piece let go, and the charge set off. In `FixedUpdate`, before the
/// physics step.
pub fn release(world: &mut World) {
    let (Some(tick), Some(release)) = (world.get_resource::<SimClock>().map(SimClock::tick), world.get_resource::<Release>().cloned()) else {
        return;
    };
    if tick != release.tick {
        return;
    }
    let pieces: Vec<Entity> = world.query::<(Entity, &FacadePiece)>().iter().map(|(e, _)| e).collect();
    for piece in &pieces {
        if let Some(body) = world.get_mut::<RigidBody>(*piece) {
            body.kind = BodyKind::Dynamic;
            body.wake();
        }
    }
    let blast = Blast { strength: release.strength, radius: release.radius, lift: release.lift, fuse: -1.0, chains: false, show: false, ..Default::default() };
    explode_as(world, release.at, &blast, None);
    log::info!("tick {tick}: {} pieces let go, and the charge set off", pieces.len());
}

/// The two cameras, the wide one active.
pub fn spawn_cameras(world: &mut World) -> Cameras {
    let look = |from: Vec3, at: Vec3| Transform::from_translation(from).looking_at(at, Vec3::Y);
    let wide = world.spawn((look(Vec3::new(5.0, 1.65, 12.5), Vec3::new(0.0, 3.3, 0.0)), Camera { fov_y: 40f32.to_radians(), near: 0.1, active: true, ..Default::default() }, Name::new("Wide")));
    let low = world.spawn((look(Vec3::new(-6.2, 0.4, 7.2), Vec3::new(0.2, 2.0, 0.0)), Camera { fov_y: 52f32.to_radians(), near: 0.05, active: false, ..Default::default() }, Name::new("Low")));
    let cameras = Cameras { wide, low };
    world.insert_resource(cameras);
    cameras
}

/// Makes `to` the camera that draws.
pub fn switch_to(world: &mut World, to: Entity) {
    let cameras = *world.resource::<Cameras>();
    for camera in [cameras.wide, cameras.low] {
        if let Some(c) = world.get_mut::<Camera>(camera) {
            c.active = camera == to;
        }
    }
}

/// How a proxy piece is drawn in playback: the same Paris limestone as the set, a shade paler
/// for being fresh-broken. A look only, so it is chosen here and not baked.
pub fn restyle(world: &mut World) {
    let fresh = Color::rgb(0.98, 0.93, 0.83);
    let rocks: Vec<Entity> = world.query::<(Entity, &MadeOf)>().iter().filter(|(_, m)| m.what == "rock").map(|(e, _)| e).collect();
    for entity in rocks {
        world.insert(entity, MadeOf { tint: fresh, detail: 512, ..MadeOf::new("limestone") });
    }
}
