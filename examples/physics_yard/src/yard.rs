//! The yard itself: where everything stands, and the people who walk about it.
//!
//! North is -Z and east +X. The wind blows from the west-south-west, toward 70° (east and a
//! little north), so flags fly east and smoke leans that way. Seen from the south, where one comes
//! in: flags, a doorway with a curtain and a table with a sheet on the left; the campfire and the
//! people in the middle; the car's lane, a pane of glass and a brick wall on the right; and
//! further off the soft things, the gallows with its swing and chain, the barrels by a stack of
//! crates, and a chimney.

use mira::{
    feature,
    physics::{
        blast::{Barrel, Blast},
        breakable::Breakable,
        ragdoll::{KnockedDown, Ragdoll},
        smoke::Smoke,
        soft::{
            cloth::Cloth,
            rope::{Rope, RopeEnd},
        },
        walker::Walker,
        Collider, Wind,
    },
    prelude::*,
};

use crate::look::{self, BRICK, EARTH, OLD_WOOD, STONE, WOOD};

/// How fast the day's wind blows, in metres a second, and which way, in degrees clockwise from -Z.
pub const WIND: f32 = 3.5;
pub const WIND_TOWARD: f32 = 70.0;

/// The car's lane: it runs north along this X, from where the car waits.
pub const LANE: f32 = 12.0;
pub const CAR_AT: Vec3 = Vec3::new(LANE, 0.0, 34.0);
/// Who stands about in the lane, the pane and the wall, from the car northward.
pub const IN_LANE: Vec3 = Vec3::new(LANE + 0.3, 0.0, 20.0);
pub const PANE_AT: Vec3 = Vec3::new(LANE, 0.0, 13.0);
pub const WALL_AT: Vec3 = Vec3::new(LANE, 0.0, 2.0);

pub const FIRE_AT: Vec3 = Vec3::new(2.0, 0.0, 6.0);
pub const CHIMNEY_AT: Vec3 = Vec3::new(17.0, 0.0, -14.0);
pub const CHIMNEY_HIGH: f32 = 5.0;
pub const FLAGS_AT: [Vec3; 3] = [Vec3::new(-16.0, 0.0, -6.0), Vec3::new(-16.0, 0.0, -1.0), Vec3::new(-16.0, 0.0, 4.0)];
pub const DOOR_AT: Vec3 = Vec3::new(-10.0, 0.0, 9.0);
pub const TABLE_AT: Vec3 = Vec3::new(-4.0, 0.0, 12.0);
pub const TABLE_TOP: f32 = 0.78;
pub const PLINTH_AT: Vec3 = Vec3::new(-2.0, 0.0, -7.0);
pub const PLINTH_HIGH: f32 = 0.9;
pub const CUSHION_AT: Vec3 = Vec3::new(3.4, 0.0, -5.5);
pub const GALLOWS_AT: Vec3 = Vec3::new(6.0, 0.0, -9.0);
pub const BEAM_HIGH: f32 = 4.2;
pub const BARRELS_AT: Vec3 = Vec3::new(-6.0, 0.0, -17.0);
pub const STACK_AT: Vec3 = Vec3::new(-9.6, 0.0, -17.0);
pub const TIED_AT: Vec3 = Vec3::new(-2.5, 0.0, -16.0);
pub const PILE_AT: Vec3 = Vec3::new(8.0, 0.0, 14.0);
/// Where the one on foot comes in.
pub const START: Vec3 = Vec3::new(4.0, 0.0, 24.0);

/// What is in the yard, by what it is. A resource. The game reads only some of it, and the
/// tests the rest.
#[derive(Clone, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct Yard {
    pub car: Entity,
    pub wall: Entity,
    pub pane: Entity,
    pub barrels: Vec<Entity>,
    /// The stack of crates that break, by the barrels.
    pub stack: Vec<Entity>,
    /// The two crates tied together, and the one on the swing.
    pub tied: [Entity; 2],
    pub swing: Entity,
    pub chain: Entity,
    pub flags: Vec<Entity>,
    pub curtain: Entity,
    pub jelly: Entity,
    pub cushion: Entity,
    pub balls: Vec<Entity>,
    pub fire: Entity,
    pub chimney: Entity,
    /// Those who walk about, the one in the lane first.
    pub people: Vec<Entity>,
    /// What is dropped at the start (or when the tour says): the sheet, the crate on the cushion
    /// and the ragdoll, once each is.
    pub sheet: Option<Entity>,
    pub dropped: Option<Entity>,
    pub ragdoll: Option<Entity>,
}

/// Someone who walks round a loop of places by themselves. Not saved: the game makes them.
#[derive(Clone, Debug)]
pub struct Wander {
    pub round: Vec<Vec2>,
    pub next: usize,
    /// Metres a second.
    pub pace: f32,
    /// Standing where they are, as told.
    pub hold: bool,
}

impl Component for Wander {}

fn flat(at: Vec3) -> Vec2 {
    Vec2::new(at.x, at.z)
}

/// Everything, put down at once. With `drops` the sheet, the crate over the cushion and the
/// ragdoll fall at once too; the tour drops them itself, when it is there to see.
pub fn build(world: &mut World, drops: bool) -> Yard {
    // ---- The ground, the sky and the wind.
    let ground = world.spawn((Transform::IDENTITY, Collider::ground().with_friction(0.8), Name::new("Yard")));
    look::dress(world, ground, Mesh::plane(160.0), EARTH);
    world.spawn((Name::new("Sky"), Sky { hour: 16.2, day_minutes: 0.0, clouds: 0.35, wind: WIND, wind_toward: WIND_TOWARD, ..Sky::default() }));
    world.spawn((Name::new("Wind"), Wind { speed: WIND, toward: WIND_TOWARD, gusts: 0.6, turbulence: 0.35, gust_size: 20.0 }));
    world.spawn((Transform::from_xyz(-11.0, 0.0, 0.0), Name::new("Lawn"), Grass { across: 22.0, tall: 0.35, ..Grass::lawn() }));

    // ---- Cloth: three flags, a curtain in a doorway, a sheet over a table.
    let colours = [Color::rgb(0.55, 0.035, 0.03), Color::rgb(0.05, 0.12, 0.42), Color::rgb(0.78, 0.55, 0.05)];
    let flags = FLAGS_AT.iter().zip(colours).map(|(at, color)| world.spawn((Transform::from_translation(*at), Name::new("Flag"), Cloth { color, spacing: 0.1, ..Cloth::flag() }))).collect();
    // The doorway faces the wind, so the curtain bellies through it.
    let door = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    for side in [-0.82, 0.82] {
        look::solid(world, "Door post", Transform::from_translation(DOOR_AT + door * Vec3::new(side, 1.3, 0.0)).with_rotation(door), Vec3::new(0.07, 1.3, 0.07), OLD_WOOD);
    }
    look::solid(world, "Lintel", Transform::from_translation(DOOR_AT + Vec3::Y * 2.65).with_rotation(door), Vec3::new(0.95, 0.07, 0.08), OLD_WOOD);
    let curtain = world.spawn((Transform::from_translation(DOOR_AT + Vec3::Y * 2.5).with_rotation(door), Name::new("Curtain"), Cloth { height: 2.3, spacing: 0.09, ..Cloth::curtain() }));
    table(world);
    let sheet = drops.then(|| drop_sheet(world));

    // ---- Ropes: a crate on a swing from a beam, a chain beside it, two crates tied together.
    for side in [-2.3, 2.3] {
        look::solid(world, "Gallows post", Transform::from_translation(GALLOWS_AT + Vec3::new(side, BEAM_HIGH * 0.5, 0.0)), Vec3::new(0.1, BEAM_HIGH * 0.5, 0.1), OLD_WOOD);
    }
    look::solid(world, "Beam", Transform::from_translation(GALLOWS_AT + Vec3::Y * (BEAM_HIGH + 0.1)), Vec3::new(2.5, 0.1, 0.1), OLD_WOOD);
    // Let go from forty degrees out, so it swings.
    let hook = GALLOWS_AT + Vec3::new(-0.9, BEAM_HIGH, 0.0);
    let out = 40f32.to_radians();
    let swing = look::crate_box(world, "Swinging crate", hook + Vec3::new(0.0, -out.cos(), out.sin()) * 3.25, 0.5, 25.0);
    world.spawn((Name::new("Swing rope"), Rope { length: 3.0, thickness: 0.016, start: RopeEnd::World(hook), end: RopeEnd::On { entity: swing, local: Vec3::Y * 0.25 }, ..Rope::default() }));
    let chain = world.spawn((Transform::from_translation(GALLOWS_AT + Vec3::new(1.1, BEAM_HIGH, 0.0)), Name::new("Chain"), Rope { length: 2.8, weight: 2.0, ..Rope::chain() }));
    let a = look::crate_box(world, "Tied crate", TIED_AT + Vec3::new(0.0, 0.25, 0.0), 0.5, 20.0);
    let b = look::crate_box(world, "Tied crate", TIED_AT + Vec3::new(2.4, 0.25, 0.8), 0.5, 20.0);
    world.spawn((Name::new("Tying rope"), Rope::between_spots(a, Vec3::Y * 0.25, b, Vec3::Y * 0.25, 3.2)));

    // ---- Soft things: a jelly on a plinth, balls, a cushion.
    look::solid(world, "Plinth", Transform::from_translation(PLINTH_AT + Vec3::Y * PLINTH_HIGH * 0.5), Vec3::splat(PLINTH_HIGH * 0.5), STONE);
    let jelly = put(world, "Jelly", PLINTH_AT + Vec3::Y * PLINTH_HIGH);
    let balls = vec![put(world, "Ball", Vec3::new(0.2, 0.0, -6.2)), put(world, "Ball", Vec3::new(1.1, 0.0, -7.6)), put(world, "Beach ball", Vec3::new(-0.6, 0.0, -4.6))];
    let cushion = put(world, "Cushion", CUSHION_AT);
    let dropped = drops.then(|| drop_on_cushion(world));

    // ---- Ragdolls: people who walk about, and a stack of crates for one to be dropped on.
    let people = vec![
        person(world, IN_LANE, &[flat(IN_LANE) + Vec2::new(-3.5, 0.0), flat(IN_LANE) + Vec2::new(3.0, 0.0)], 1.1),
        person(world, Vec3::new(-1.0, 0.0, 9.0), &[Vec2::new(-1.0, 9.0), Vec2::new(5.0, 10.0), Vec2::new(6.0, 3.0), Vec2::new(-2.0, 2.0)], 1.3),
        person(world, Vec3::new(7.0, 0.0, 6.0), &[Vec2::new(7.0, 6.0), Vec2::new(8.5, -2.0), Vec2::new(1.0, -2.5), Vec2::new(-1.5, 4.0)], 1.5),
        person(world, Vec3::new(-7.0, 0.0, 4.0), &[Vec2::new(-7.0, 4.0), Vec2::new(-7.5, 14.5), Vec2::new(-1.5, 15.0)], 1.2),
    ];
    // Six crates on the ground and two on them, for a ragdoll to fall on.
    for n in 0..6 {
        let (x, z) = ((n % 3) as f32 - 1.0, (n / 3) as f32 - 0.5);
        look::crate_box(world, "Crate", PILE_AT + Vec3::new(x * 0.81, 0.4, z * 0.81), 0.8, 50.0);
    }
    for x in [-0.41, 0.41] {
        look::crate_box(world, "Crate", PILE_AT + Vec3::new(x, 1.2, 0.0), 0.8, 50.0);
    }
    let ragdoll = drops.then(|| drop_ragdoll(world));

    // ---- What breaks: a pane of glass and a brick wall across the lane; a stack of crates.
    let pane = put(world, "Glass pane", PANE_AT);
    let wall = put(world, "Wall", WALL_AT);
    let mut stack = Vec::new();
    for (row, count) in [3, 2, 1].into_iter().enumerate() {
        for n in 0..count {
            let x = (n as f32 - (count - 1) as f32 * 0.5) * 0.82;
            stack.push(world.spawn((Transform::from_translation(STACK_AT + Vec3::new(x, 0.4 + row as f32 * 0.8, 0.0)), Name::new("Crate"), Breakable::crate_box())));
        }
    }

    // ---- Barrels that go off, three standing and one on them.
    let mut barrels = Vec::new();
    for n in 0..3 {
        let turn = n as f32 * std::f32::consts::TAU / 3.0;
        barrels.push(put(world, "Barrel", BARRELS_AT + Vec3::new(turn.sin(), 0.0, turn.cos()) * 0.36));
    }
    barrels.push(world.spawn((Transform::from_translation(BARRELS_AT + Vec3::Y * 1.33), Name::new("Barrel"), Barrel::default(), Blast::barrel())));

    // ---- Smoke: a campfire in the middle, and a chimney.
    let fire = put(world, "Campfire", FIRE_AT);
    // The chimney's draught is strong enough that its smoke is not pulled down behind it in the
    // breeze: it comes out half as fast again as the wind.
    look::solid(world, "Chimney", Transform::from_translation(CHIMNEY_AT + Vec3::Y * CHIMNEY_HIGH * 0.5), Vec3::new(0.4, CHIMNEY_HIGH * 0.5, 0.4), BRICK);
    let chimney = world.spawn((Transform::from_translation(CHIMNEY_AT + Vec3::Y * CHIMNEY_HIGH), Name::new("Chimney smoke"), Smoke { smoke: 12.0, jet: WIND * 1.5, radius: 0.35, rate: 20.0, ..Smoke::chimney() }));

    // ---- The car, waiting at the foot of its lane, facing up it.
    let car = put(world, "Car", CAR_AT);
    world.remove::<PlayerDriver>(car);

    Yard { car, wall, pane, barrels, stack, tied: [a, b], swing, chain, flags, curtain, jelly, cushion, balls, fire, chimney, people, sheet, dropped, ragdoll }
}

/// One of the engine's features, where it stands.
fn put(world: &mut World, name: &str, at: Vec3) -> Entity {
    match feature::place(world, name, at) {
        Ok(entity) => entity,
        Err(why) => {
            log::error!("no {name}: {why}");
            world.spawn(Name::new(name))
        }
    }
}

/// A trestle table, its top solid and its legs.
fn table(world: &mut World) {
    let half = Vec3::new(0.9, 0.03, 0.5);
    look::solid(world, "Table", Transform::from_translation(TABLE_AT + Vec3::Y * (TABLE_TOP - half.y)), half, WOOD);
    for (x, z) in [(-0.8, -0.4), (0.8, -0.4), (-0.8, 0.4), (0.8, 0.4)] {
        look::solid(world, "Table leg", Transform::from_translation(TABLE_AT + Vec3::new(x, (TABLE_TOP - 0.06) * 0.5, z)), Vec3::new(0.035, (TABLE_TOP - 0.06) * 0.5, 0.035), WOOD);
    }
}

/// Someone on foot, who goes round `round` by themselves.
fn person(world: &mut World, at: Vec3, round: &[Vec2], pace: f32) -> Entity {
    let entity = put(world, "Person", at);
    world.remove::<PlayerWalker>(entity);
    world.insert(entity, Wander { round: round.to_vec(), next: 0, pace, hold: false });
    entity
}

/// A bedsheet over the table, let go to fall on it.
pub fn drop_sheet(world: &mut World) -> Entity {
    world.spawn((Transform::from_translation(TABLE_AT + Vec3::Y * 1.5).with_rotation(Quat::from_rotation_y(0.3)), Name::new("Sheet"), Cloth { spacing: 0.09, ..Cloth::sheet() }))
}

/// A crate let go over the cushion.
pub fn drop_on_cushion(world: &mut World) -> Entity {
    look::crate_box(world, "Crate", CUSHION_AT + Vec3::new(0.05, 1.9, 0.0), 0.6, 30.0)
}

/// A limp body let go over the stack of crates by the lane.
pub fn drop_ragdoll(world: &mut World) -> Entity {
    // Lying along the stack, face down and a little turned, as one thrown.
    let turn = Quat::from_rotation_y(0.15) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2) * Quat::from_rotation_y(0.4);
    world.spawn((Transform::from_translation(PILE_AT + Vec3::new(0.0, 4.5, 0.05)).with_rotation(turn), Name::new("Ragdoll"), Ragdoll { color: Color::rgb(0.32, 0.42, 0.6), ..Ragdoll::default() }))
}

/// A football let go over the jelly.
pub fn drop_ball(world: &mut World) -> Entity {
    put(world, "Ball", PLINTH_AT + Vec3::new(0.05, PLINTH_HIGH + 1.4, 0.03))
}

/// Whether someone is down.
pub fn is_down(world: &World, person: Entity) -> bool {
    world.has::<KnockedDown>(person)
}

/// Each step, those who walk about go on to the next place on their round. One who is down lies
/// there, and goes on when they are up.
pub fn wander(world: &mut World) {
    let all = world.storage::<Wander>().map_or(Vec::new(), |all| all.entities().to_vec());
    for person in all {
        let (Some(at), Some(mut wander)) = (world.get::<Transform>(person).map(|t| t.translation), world.get::<Wander>(person).cloned()) else { continue };
        if is_down(world, person) || !world.has::<Walker>(person) {
            continue;
        }
        let controls = if wander.hold || wander.round.is_empty() {
            WalkerControls::default()
        } else {
            let mut to = wander.round[wander.next % wander.round.len()] - flat(at);
            if to.length() < 0.7 {
                wander.next = (wander.next + 1) % wander.round.len();
                to = wander.round[wander.next] - flat(at);
            }
            let way = Vec3::new(to.x, 0.0, to.y).normalize_or_zero();
            WalkerControls { direction: way, speed: wander.pace, ..Default::default() }
        };
        if let Some(own) = world.get_mut::<WalkerControls>(person) {
            *own = controls;
        }
        if let Some(own) = world.get_mut::<Wander>(person) {
            *own = wander;
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(Stage::Update, wander);
}
