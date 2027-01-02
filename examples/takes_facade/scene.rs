//! The scene: the street and the houses either side (the set, which never moves), the façade's
//! pieces (the only bodies), the scripted release, and the cameras and light a playback sees it
//! by.

use mira::{
    assets::Assets,
    ecs::{Component, Entity, World},
    glam::{Mat4, Vec3},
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
struct Looks {
    stone: (MadeOf, Material),
    pavement: (MadeOf, Material),
    road: (MadeOf, Material),
    dark: Material,
    glass: Material,
    iron: Material,
}

fn looks() -> Looks {
    let pale = Color::rgb(1.02, 0.96, 0.86);
    Looks {
        stone: (MadeOf { tint: pale, ..MadeOf::new("limestone") }, Material::default()),
        pavement: (MadeOf { tint: Color::rgb(0.8, 0.78, 0.74), ..MadeOf::new("cut_stone") }, Material::default()),
        road: (MadeOf { tint: Color::rgb(0.55, 0.52, 0.5), ..MadeOf::new("basalt") }, Material::default()),
        dark: Material { color: Color::rgb(0.035, 0.03, 0.026), roughness: 0.95, ..Default::default() },
        glass: Material { color: Color::rgb(0.012, 0.014, 0.016), roughness: 0.05, ..Default::default() },
        iron: Material { color: Color::rgb(0.05, 0.05, 0.055), roughness: 0.6, metallic: 1.0, ..Default::default() },
    }
}

/// Builds the set: the street, the pavement, the houses either side and the floor behind the
/// façade. With `colliders`, what the pieces land on; with `looks`, what a camera sees (it needs
/// a renderer's assets).
pub fn build_set(world: &mut World, plan: &Plan, colliders: bool, looks_too: bool) {
    let front = plan.thick * 0.5;
    let half_width = plan.width() * 0.5;
    let height = plan.height();
    // (middle, half size, what it looks like, whether things land on it)
    enum Look {
        Stone,
        Pavement,
        Road,
        Dark,
        Glass,
        Iron,
    }
    let mut boxes: Vec<(Vec3, Vec3, Look, bool)> = Vec::new();
    let kerb = front + PAVEMENT.0;
    boxes.push((Vec3::new(0.0, PAVEMENT.1 * 0.5, front + PAVEMENT.0 * 0.5), Vec3::new(half_width + NEIGHBOURS, PAVEMENT.1 * 0.5, PAVEMENT.0 * 0.5), Look::Pavement, true));
    // The road is the ground itself; this is only its look.
    boxes.push((Vec3::new(0.0, -0.05, kerb + 6.0), Vec3::new(half_width + NEIGHBOURS, 0.05, 6.0), Look::Road, false));
    // The houses either side: solid blocks of the same stone, the same height, with the same
    // ledge and cornice and dark windows, so the section reads as one house of a street.
    for side in [-1.0f32, 1.0] {
        let x = side * (half_width + 0.004 + NEIGHBOURS * 0.5);
        boxes.push((Vec3::new(x, height * 0.5 + 0.6, front - DEPTH * 0.5), Vec3::new(NEIGHBOURS * 0.5, height * 0.5 + 0.6, DEPTH * 0.5), Look::Stone, true));
        // Ledge and cornice bands.
        let ledge_y = plan.ground + plan.ledge.0 * 0.5;
        boxes.push((Vec3::new(x, ledge_y, front + plan.ledge.1 * 0.5), Vec3::new(NEIGHBOURS * 0.5, plan.ledge.0 * 0.5, plan.ledge.1 * 0.5), Look::Stone, true));
        let cornice_y = height - plan.cornice.0 * 0.5;
        boxes.push((Vec3::new(x, cornice_y, front + plan.cornice.1 * 0.5), Vec3::new(NEIGHBOURS * 0.5, plan.cornice.0 * 0.5, plan.cornice.1 * 0.5), Look::Stone, true));
        // Their bays: shop fronts below, French windows above, and the balcony's rail.
        for bay in 0..(NEIGHBOURS / plan.bay) as usize {
            let bx = side * (half_width + (bay as f32 + 0.5) * plan.bay);
            boxes.push((Vec3::new(bx, plan.shop.1 * 0.5, front + 0.004), Vec3::new(plan.shop.0 * 0.5, plan.shop.1 * 0.5, 0.004), Look::Glass, false));
            let wy = plan.ground + plan.ledge.0 + plan.window.1 * 0.5;
            boxes.push((Vec3::new(bx, wy, front + 0.004), Vec3::new(plan.window.0 * 0.5, plan.window.1 * 0.5, 0.004), Look::Glass, false));
        }
        let rail_y = plan.ground + plan.ledge.0 + 0.95;
        boxes.push((Vec3::new(x, rail_y, front + plan.ledge.1 - 0.04), Vec3::new(NEIGHBOURS * 0.5, 0.02, 0.02), Look::Iron, false));
    }
    // Behind the façade: the rooms it fronted, dark, and the first floor, which stays up when the
    // front comes away.
    let back = front - DEPTH;
    boxes.push((Vec3::new(0.0, height * 0.5, back - 0.1), Vec3::new(half_width, height * 0.5, 0.1), Look::Dark, true));
    let floor_y = plan.ground + plan.ledge.0 * 0.5;
    boxes.push((Vec3::new(0.0, floor_y, (back - front + plan.thick) * 0.5), Vec3::new(half_width, plan.ledge.0 * 0.5, (DEPTH - plan.thick) * 0.5 - 0.005), Look::Dark, true));
    // A roof over the section, level with the houses' tops.
    boxes.push((Vec3::new(0.0, height + 0.6, front - DEPTH * 0.5 - plan.thick * 0.5), Vec3::new(half_width, 0.6, DEPTH * 0.5 - plan.thick * 0.5), Look::Stone, false));

    if colliders {
        world.spawn((Transform::IDENTITY, GlobalTransform::default(), Collider::ground().with_friction(0.8), Name::new("Road")));
        for (middle, half, _, solid) in &boxes {
            if *solid {
                // Placed now, as the offline runner works out no places of its own.
                world.spawn((Transform::from_translation(*middle), GlobalTransform(Mat4::from_translation(*middle)), Collider::cuboid(*half).with_friction(0.8), Name::new("Set")));
            }
        }
    }
    if looks_too && world.contains_resource::<Assets<Mesh>>() {
        let cube = world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(1.0));
        let all = looks();
        for (middle, half, look, _) in boxes {
            let at = Transform::from_translation(middle).with_scale(half * 2.0);
            let entity = world.spawn((at, Mesh3d(cube), Name::new("Set look")));
            match look {
                Look::Stone => world.insert(entity, all.stone.clone()),
                Look::Pavement => world.insert(entity, all.pavement.clone()),
                Look::Road => world.insert(entity, all.road.clone()),
                Look::Dark => world.insert(entity, all.dark),
                Look::Glass => world.insert(entity, all.glass),
                Look::Iron => world.insert(entity, all.iron),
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
    let low = world.spawn((look(Vec3::new(-2.8, 0.32, 4.4), Vec3::new(0.7, 1.9, 0.0)), Camera { fov_y: 58f32.to_radians(), near: 0.05, active: false, ..Default::default() }, Name::new("Low")));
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
    let fresh = Color::rgb(1.06, 1.0, 0.9);
    let rocks: Vec<Entity> = world.query::<(Entity, &MadeOf)>().iter().filter(|(_, m)| m.what == "rock").map(|(e, _)| e).collect();
    for entity in rocks {
        world.insert(entity, MadeOf { tint: fresh, detail: 512, ..MadeOf::new("limestone") });
    }
}
