//! Puts models to what the chase is made of, and shows what happens to them: wheels that turn
//! and steer, lights, dents, sparks, the red line of a gun, things knocked flying.

use std::{collections::HashMap, f32::consts::PI};

use mira::{
    ecs::Component,
    glam::{EulerRot, Quat, Vec2, Vec3},
    physics::{Collider, RigidBody},
    prelude::*,
    transform::despawn_recursive,
};

use crate::{
    chase::{Bus, Chase, Event, Happened, Loose},
    land::{self, Ground, Kind},
    models::{self, gear, Beacon, Car, Pieces},
    police::{Aim, Cop, Job, Post, Strip},
    powers::{Power, Prize},
    specs::{Spec, BUS},
    sound::{Shot, Shots},
    vehicle::Vehicle,
    world::{
        crops::Crops,
        dust::Dust,
        props::PropModels,
        tracks::Tracks,
    },
};

type Made = Vec<(Handle<Mesh>, Material)>;

struct CarKit {
    body: Made,
    wheel: Made,
    twin: Option<Made>,
    beacons: Vec<Beacon>,
    front: [Vec3; 2],
}

/// Every model, on the card. A resource.
pub struct Kit {
    bus: CarKit,
    cruiser: CarKit,
    pickup: CarKit,
    armour: CarKit,
    turret: Made,
    strip: Made,
    officer: Made,
    flare: Made,
    lens: [Made; 2],
    debris: Vec<Made>,
    pole: Made,
    flag_pole: (Made, Vec3, Vec3),
    trees: [Made; 3],
    fence: Made,
    sign: Made,
    /// A metre each way and a hair thick, for lines of light.
    beam: Handle<Mesh>,
    glow: Handle<Mesh>,
    prizes: [Made; 3],
    bottles: Made,
    blade: Made,
    bands: [Made; 2],
    flame: Made,
}

/// Works all the models out, on as many threads as there are.
pub struct Models {
    cars: [Car; 4],
    things: Vec<Pieces>,
    debris: Vec<Pieces>,
    trees: Vec<Pieces>,
    leaf: Image,
    flag_pole: (Pieces, Vec3, Vec3),
    pub flag: Image,
}

pub fn make_models() -> Models {
    std::thread::scope(|scope| {
        let cars = [models::bus, models::cruiser, models::pickup, models::armour].map(|make| scope.spawn(make));
        let trees: Vec<_> = (0..6).map(|n| scope.spawn(move || models::tree(n / 2, n % 2 == 1))).collect();
        let things = [models::turret, models::spike_strip, models::officer, models::flare, models::pole, models::bale, models::barn, models::silo, models::house, models::fence, models::sign].map(|make| scope.spawn(make));
        let (leaf, flag) = (scope.spawn(models::leaf_picture), scope.spawn(models::flag_picture));
        Models {
            cars: cars.map(|car| car.join().expect("a car")),
            things: things.into_iter().map(|thing| thing.join().expect("a thing")).collect(),
            debris: models::debris(),
            trees: trees.into_iter().map(|tree| tree.join().expect("a tree")).collect(),
            leaf: leaf.join().expect("a leaf"),
            flag_pole: models::flag_pole(),
            flag: flag.join().expect("a flag"),
        }
    })
}

/// Gives the models to the card, and those that stand on the land to the land.
pub fn unpack(world: &mut World, models: Models) {
    let leaf = world.resource_mut::<Assets<Image>>().add(models.leaf);
    let flag = world.resource_mut::<Assets<Image>>().add(models.flag);
    let meshes = world.resource_mut::<Assets<Mesh>>();
    let mut give = |pieces: Pieces| -> Made { pieces.into_iter().map(|(mesh, look)| (meshes.add(mesh), look)).collect() };
    let [bus, cruiser, pickup, armour] = models.cars.map(|car| CarKit { body: give(car.body), wheel: give(car.wheel), twin: car.wheel_twin.map(&mut give), beacons: car.beacons, front: car.lamps_front });
    let mut things = models.things.into_iter().map(&mut give);
    let mut next = || things.next().expect("as many as were made");
    let [turret, strip, officer, flare, pole, bale, barn, silo, house, fence, sign] = std::array::from_fn(|_| next());
    let mut trees = models.trees.into_iter().map(|tree| give(models::leafed(tree, leaf)));
    let trees: [[Made; 2]; 3] = std::array::from_fn(|_| std::array::from_fn(|_| trees.next().expect("three trees, near and far")));
    let lens = [true, false].map(|red| give(vec![models::beacon_lens(red)]));
    let debris = models.debris.into_iter().map(&mut give).collect();
    let (stick, foot, hoist) = models.flag_pole;
    let flag_pole = (give(stick), foot, hoist);
    let beam = meshes.add(Mesh::rounded_box(Vec3::ONE, 0.0));
    let glow = meshes.add(Mesh::uv_sphere(1.0, 10, 6));
    let mut give = |pieces: Pieces| -> Made { pieces.into_iter().map(|(mesh, look)| (meshes.add(mesh), look)).collect() };
    let prizes = Power::ALL.map(|kind| give(gear::prize(kind)));
    let (bottles, blade, flame) = (give(gear::bottles()), give(gear::blade()), give(gear::flame()));
    let bands = [false, true].map(|twin| give(gear::bands(twin)));
    world.insert_resource(PropModels { pole: pole.clone(), trees: trees.clone(), bale, barn, silo, house, fence: fence.clone(), sign: sign.clone(), wire_at: models::WIRE_AT });
    let kit = Kit { bus, cruiser, pickup, armour, turret, strip, officer, flare, lens, debris, pole, flag_pole, trees: trees.map(|[near, _]| near), fence, sign, beam, glow, prizes, bottles, blade, bands, flame };
    crate::flag::raise(world, flag);
    world.insert_resource(kit);
}

/// What a vehicle was given to be seen by.
#[derive(Component, Clone)]
pub struct Dressed {
    body: Vec<(Entity, Handle<Mesh>)>,
    /// Its meshes are its own, since it has been dented.
    own: bool,
    beacons: Vec<(Entity, bool)>,
    lamps: Vec<Entity>,
    turret: Option<Entity>,
    line: Option<Entity>,
    glass: bool,
}

#[derive(Component, Clone, Copy)]
pub struct WheelPart {
    of: Entity,
    n: usize,
    tyre: Entity,
    flat: bool,
}

/// Goes when its time is up.
#[derive(Component, Clone, Copy)]
pub struct Litter(pub f32);

/// Something the bus wears while it has a power; flames only while they burn.
#[derive(Component, Clone, Copy, PartialEq)]
enum Worn {
    Of(Power),
    Flame,
}

/// What turns over a prize.
#[derive(Component, Clone, Copy)]
struct Turning;

/// The light that stands up from one, and its colour.
#[derive(Component, Clone, Copy)]
struct Shaft;

/// A round on its way.
#[derive(Component, Clone, Copy)]
struct Tracer {
    from: Vec3,
    to: Vec3,
    gone: f32,
}

/// Meshes that belong to one vehicle, to be let go of with it.
#[derive(Default)]
struct Owned(HashMap<Entity, Vec<Handle<Mesh>>>);

/// How hard the picture is shaken, for the camera; it dies away by itself.
#[derive(Default)]
pub struct Shake(pub f32);

fn hang(world: &mut World, parent: Entity, at: Transform, pieces: &Made) -> Vec<Entity> {
    pieces.iter().map(|(mesh, look)| world.spawn((at, Mesh3d(*mesh), *look, Parent(parent)))).collect()
}

/// Dresses whatever is new.
fn dress(world: &mut World) {
    let cars: Vec<(Entity, &'static Spec)> = world.query_filtered::<(Entity, &Vehicle), Without<Dressed>>().iter().map(|(e, v)| (e, v.spec)).collect();
    let strips: Vec<Entity> = world.query_filtered::<Entity, (With<Strip>, Without<Litter>)>().iter().collect();
    let posts: Vec<(Entity, Post)> = world.query_filtered::<(Entity, &Post), Without<Litter>>().iter().map(|(e, p)| (e, *p)).collect();
    let prizes: Vec<(Entity, Power)> = world.query_filtered::<(Entity, &Prize), Without<Litter>>().iter().map(|(e, p)| (e, p.kind)).collect();
    if cars.is_empty() && strips.is_empty() && posts.is_empty() && prizes.is_empty() {
        return;
    }
    world.resource_scope(|world, kit: &mut Kit| {
        for (entity, spec) in cars {
            let car = match spec.name {
                "bus" => &kit.bus,
                "pickup" => &kit.pickup,
                "armour" => &kit.armour,
                _ => &kit.cruiser,
            };
            let down = -Vec3::Y * spec.weight_at;
            let body = hang(world, entity, Transform::from_translation(down), &car.body);
            let body = body.into_iter().zip(&car.body).map(|(e, (mesh, _))| (e, *mesh)).collect();
            for n in 0..4 {
                let twin = spec.axles[n / 2].twin;
                let hub = world.spawn((Transform::IDENTITY, Parent(entity)));
                let parts = hang(world, hub, Transform::IDENTITY, car.twin.as_ref().filter(|_| twin).unwrap_or(&car.wheel));
                world.insert(hub, WheelPart { of: entity, n, tyre: parts[0], flat: false });
                if spec.name == "bus" {
                    wear(world, hub, Transform::IDENTITY, &kit.bands[twin as usize], Worn::Of(Power::Tyres));
                }
            }
            let mut beacons = Vec::new();
            for beacon in &car.beacons {
                let lens = hang(world, entity, Transform::from_translation(beacon.at + down).with_scale(beacon.half * 1.04), &kit.lens[!beacon.red as usize]);
                beacons.push((lens[0], beacon.red));
            }
            let mut lamps = Vec::new();
            let (mut turret, mut line) = (None, None);
            if spec.name != "bus" {
                for at in car.front {
                    let look = Material { color: Color::rgb(0.5, 0.5, 0.48), roughness: 0.3, ..Default::default() };
                    lamps.push(world.spawn((Transform::from_translation(at + down).with_scale(Vec3::new(0.15, 0.09, 0.05)), Mesh3d(kit.glow), look, Parent(entity))));
                }
            }
            if spec.name == "armour" {
                let ring = world.spawn((Transform::from_translation(models::TURRET_AT + down), Parent(entity)));
                hang(world, ring, Transform::IDENTITY, &kit.turret);
                turret = Some(ring);
                let red = Material { color: Color::BLACK, emissive: Color::rgb(26.0, 0.7, 0.4), ..Default::default() };
                line = Some(world.spawn((nowhere(), Mesh3d(kit.beam), red, GunLine, Litter(f32::MAX))));
            }
            if spec.name == "bus" {
                let (stick, foot, _) = &kit.flag_pole;
                hang(world, entity, Transform::from_translation(*foot + down), stick);
                wear(world, entity, Transform::from_translation(down), &kit.bottles, Worn::Of(Power::Nitro));
                wear(world, entity, Transform::from_translation(down), &kit.blade, Worn::Of(Power::Blade));
                for jet in gear::JETS {
                    wear(world, entity, Transform::from_translation(jet + down), &kit.flame, Worn::Flame);
                }
            }
            world.insert(entity, Dressed { body, own: false, beacons, lamps, turret, line, glass: false });
        }
        for entity in strips {
            hang(world, entity, Transform::IDENTITY, &kit.strip);
            world.insert(entity, Litter(f32::MAX));
        }
        for (entity, post) in posts {
            hang(world, entity, Transform::IDENTITY, if matches!(post, Post::Officer) { &kit.officer } else { &kit.flare });
            world.insert(entity, Litter(f32::MAX));
        }
        for (entity, kind) in prizes {
            let which = Power::ALL.iter().position(|one| *one == kind).unwrap_or(0);
            let middle = world.spawn((Transform::from_translation(Vec3::Y * 2.7), Parent(entity), Turning));
            hang(world, middle, Transform::IDENTITY, &kit.prizes[which]);
            let [r, g, b] = kind.colour();
            let light = Material { color: Color::BLACK, emissive: Color::rgb(r * 9.0, g * 9.0, b * 9.0), ..Default::default() };
            world.spawn((nowhere(), Mesh3d(kit.beam), light, Parent(entity), Shaft));
            world.insert(entity, Litter(f32::MAX));
        }
    });
}

/// Hangs something on the bus that is only seen now and then.
fn wear(world: &mut World, parent: Entity, at: Transform, pieces: &Made, what: Worn) {
    let root = world.spawn((Transform { scale: Vec3::splat(0.001), ..at }, Parent(parent), what));
    hang(world, root, Transform::IDENTITY, pieces);
}

/// The prizes turning in their light, and what the bus wears.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn powered(
    time: Res<Time>,
    chase: Res<Chase>,
    bus: Query<(&Transform, &RigidBody), (With<Bus>, Without<Worn>, Without<Turning>, Without<Shaft>)>,
    prizes: Query<(&Transform, &Prize), (Without<Worn>, Without<Turning>, Without<Shaft>)>,
    mut turning: Query<&mut Transform, (With<Turning>, Without<Worn>, Without<Shaft>)>,
    mut shafts: Query<&mut Transform, (With<Shaft>, Without<Worn>, Without<Turning>)>,
    mut worn: Query<(&mut Transform, &Worn), (Without<Turning>, Without<Shaft>)>,
    focus: Res<crate::world::Focus>,
    rig: Res<crate::camera::Rig>,
    mut dust: ResMut<Dust>,
    mut particles: ResMut<Particles>,
) {
    let (now, dt) = (time.elapsed_secs(), time.delta_secs());
    for mut at in &mut turning {
        at.translation.y = 2.7 + (now * 2.1).sin() * 0.16;
        at.rotation = Quat::from_rotation_y(now * 1.7);
    }
    let away = bus.iter().next().and_then(|(bus, _)| prizes.iter().next().map(|(at, _)| at.translation.distance(bus.translation)));
    let eye = prizes.iter().next().map_or(0.0, |(at, _)| at.translation.distance(focus.eye));
    for mut at in &mut shafts {
        // Thicker the further off, or it would be too thin to see from there.
        let wide = 0.1 + (eye * 0.0032).min(1.1) * if rig.helicopter { 0.3 } else { 1.0 };
        let (foot, top) = (5.2, 75.0);
        *at = Transform::from_translation(Vec3::Y * (foot + top) * 0.5).with_scale(Vec3::new(wide, top - foot, wide) * Vec3::new(1.0 + 0.2 * (now * 7.0).sin(), 1.0, 1.0));
    }
    for (at, prize) in &prizes {
        if dt > 0.0 && away.is_some_and(|away| away < 320.0) {
            dust.marker(&mut particles, at.translation, prize.kind.colour().into(), dt);
        }
    }
    let powers = &chase.powers;
    for (mut at, what) in &mut worn {
        let shown = match what {
            // What is nearly gone comes and goes.
            Worn::Of(Power::Nitro) => powers.nitro > 0.0,
            Worn::Of(Power::Tyres) => powers.tyres > 0,
            Worn::Of(Power::Blade) => powers.blade > 2.5 || powers.blade > 0.0 && (powers.blade * 4.0).fract() > 0.35,
            Worn::Flame => powers.burning,
        };
        let full = if *what == Worn::Flame { Vec3::new(1.0, 1.0, 2.1 + 0.7 * (now * 61.0 + at.translation.x * 9.0).sin()) } else { Vec3::ONE };
        at.scale = if shown { full } else { Vec3::splat(0.001) };
    }
    if powers.burning && dt > 0.0 {
        for (at, body) in &bus {
            for jet in gear::JETS {
                let place = at.translation + at.rotation * (jet - Vec3::Y * BUS.weight_at);
                dust.jet(&mut particles, place, at.rotation * Vec3::Z, body.linear_velocity, dt);
            }
        }
    }
}

/// Where the flag is made fast: the foot of the pole and the top of the hoist, on the bus as it
/// is drawn.
pub fn hoist(world: &mut World) -> Option<Vec3> {
    let (foot, top) = world.get_resource::<Kit>().map(|kit| (kit.flag_pole.1, kit.flag_pole.2))?;
    let at = bus_drawn(world)?;
    Some(at.translation + at.rotation * (foot + top - Vec3::Y * BUS.weight_at))
}

/// Where the bus is drawn, between its steps.
pub fn bus_drawn(world: &mut World) -> Option<Transform> {
    world.query_filtered::<&Transform, With<Bus>>().iter().next().copied()
}

/// Wheels, lights, guns and the rest, as they are now.
#[allow(clippy::type_complexity)]
fn follow(
    time: Res<Time>,
    vehicles: Query<(&Transform, &Vehicle, Option<&Cop>, &Dressed), (Without<WheelPart>, Without<Mesh3d>)>,
    mut wheels: Query<(&mut Transform, &mut WheelPart), Without<Mesh3d>>,
    mut parts: Query<(&mut Transform, &mut Material), With<Mesh3d>>,
    mut rings: Query<&mut Transform, (Without<WheelPart>, Without<Vehicle>, Without<Mesh3d>)>,
) {
    let now = time.elapsed_secs();
    for (mut at, mut part) in &mut wheels {
        let Some((_, vehicle, ..)) = vehicles.get(part.of) else { continue };
        let wheel = vehicle.wheels[part.n];
        let (axle, hub) = vehicle.hub(part.n);
        let axle = vehicle.spec.axles[axle];
        let left = part.n.is_multiple_of(2);
        let steer = if axle.steers { -vehicle.state.steer } else { 0.0 };
        at.translation = hub + Vec3::Y * (wheel.up - if part.flat { 0.09 } else { 0.0 });
        at.rotation = Quat::from_rotation_y(steer) * Quat::from_rotation_x(-wheel.turned) * Quat::from_rotation_y(if left { PI } else { 0.0 });
        let flat = wheel.whole(axle.twin) <= 0.0;
        if flat != part.flat {
            part.flat = flat;
            if let Some((mut tyre, _)) = parts.get_mut(part.tyre) {
                // What is left of it hangs on the rim.
                tyre.scale = if flat { Vec3::new(1.25, 0.83, 0.83) } else { Vec3::ONE };
            }
        }
    }
    for (at, _, cop, dressed) in &vehicles {
        let Some(cop) = cop else { continue };
        let on = cop.wrecked.is_none_or(|since| since < 6.0);
        // Two flashes one side, two the other.
        let beat = (now * 2.3 + cop.id as f32 * 0.37).fract();
        for (n, (lens, red)) in dressed.beacons.iter().enumerate() {
            let lit = on && (beat < 0.5) == (n % 2 == 0) && (beat * 8.0).fract() < 0.62;
            let light = if !lit { Color::BLACK } else if *red { Color::rgb(30.0, 1.4, 1.0) } else { Color::rgb(2.0, 5.0, 36.0) };
            if let Some((_, mut look)) = parts.get_mut(*lens) {
                if look.emissive.r != light.r {
                    look.emissive = light;
                }
            }
        }
        // High beams, before it comes at you.
        let beam = if !on { 0.0 } else if matches!(cop.job, Job::Warn | Job::Strike) && (now * 9.0).fract() < 0.55 { 34.0 } else { 5.0 };
        for lamp in &dressed.lamps {
            if let Some((_, mut look)) = parts.get_mut(*lamp) {
                if look.emissive.r != beam {
                    look.emissive = Color::rgb(beam, beam * 0.97, beam * 0.86);
                }
            }
        }
        if let (Some(gun), Some(ring)) = (cop.gun, dressed.turret) {
            let way = at.rotation.inverse() * gun.way;
            let turn = Quat::from_rotation_y((-way.x).atan2(-way.z));
            let mut muzzle = at.translation;
            if let Some(mut ring) = rings.get_mut(ring) {
                ring.rotation = turn;
                muzzle = at.translation + at.rotation * (ring.translation + turn * models::MUZZLE);
            }
            if let Some((mut line, _)) = dressed.line.and_then(|line| parts.get_mut(line)) {
                let shown = cop.wrecked.is_none() && (gun.does == Aim::Fire || gun.does == Aim::Line && (gun.clock < 0.8 || (gun.clock * 16.0).fract() < 0.6));
                *line = if shown { beam_from(muzzle, muzzle + gun.way * 95.0, 0.035) } else { nowhere() };
            }
        }
    }
}

/// Out of sight, for what is not to be seen just now.
fn nowhere() -> Transform {
    Transform::from_translation(Vec3::NEG_Y * 900.0).with_scale(Vec3::splat(0.001))
}

/// The red line of a gun.
#[derive(Component, Clone, Copy)]
struct GunLine;

/// A thin box from one place to another.
fn beam_from(from: Vec3, to: Vec3, thick: f32) -> Transform {
    let way = to - from;
    Transform::from_translation((from + to) * 0.5).with_rotation(Quat::from_rotation_arc(Vec3::NEG_Z, way.normalize_or(Vec3::NEG_Z))).with_scale(Vec3::new(thick, thick, way.length()))
}

/// Dust, tracks, trodden corn and smoke, for every wheel that is down.
#[allow(clippy::too_many_arguments)]
fn wheels_on_the_ground(time: Res<Time>, vehicles: Query<(Entity, &Transform, &RigidBody, &Vehicle, Option<&Cop>)>, posts: Query<(&Transform, &Post)>, mut dust: ResMut<Dust>, mut particles: ResMut<Particles>, mut tracks: ResMut<Tracks>, mut crops: ResMut<Crops>) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (entity, at, body, vehicle, cop) in &vehicles {
        let speed = body.linear_velocity.length();
        for (n, wheel) in vehicle.wheels.iter().enumerate() {
            let id = entity.to_bits() * 4 + n as u64;
            if !wheel.touching {
                tracks.lift(id);
                continue;
            }
            let (axle, _) = vehicle.hub(n);
            let wide = vehicle.spec.wheel_width * if vehicle.spec.axles[axle].twin { 2.2 } else { 1.0 };
            let across = at.rotation * Vec3::X;
            let burst = wheel.whole(vehicle.spec.axles[axle].twin) <= 0.0;
            let work = wheel.slide.max(if burst { 0.45 * (speed / 3.0).min(1.0) } else { 0.0 });
            tracks.press(id, wheel.at, across, wide, work, wheel.ground);
            if speed > 0.5 || work > 0.2 {
                // Heavier wheels raise more, and the back ones most.
                let heavy = if vehicle.spec.mass > 6000.0 { 1.0 } else { 0.8 };
                if n >= 2 || wheel.slide > 0.35 || speed < 4.0 {
                    dust.wheel(&mut particles, wheel.at, body.linear_velocity, wheel.ground, (work * heavy).min(1.0), dt);
                }
                if matches!(wheel.ground, Ground::Wheat | Ground::Corn | Ground::Grass) {
                    crops.trample(Vec2::new(wheel.at.x, wheel.at.z), wide * 0.6);
                }
            }
            if burst && wheel.ground == Ground::Tarmac && speed > 5.0 && particles.random() < dt * 24.0 {
                dust.spark(&mut particles, wheel.at + Vec3::Y * 0.05, body.linear_velocity * 0.4, 5);
            }
        }
        if vehicle.scrape > 2.5 {
            let (place, ground) = vehicle.scraped;
            if ground == Ground::Tarmac {
                if particles.random() < dt * 40.0 {
                    dust.spark(&mut particles, place + Vec3::Y * 0.05, body.linear_velocity * 0.6, 9);
                }
            } else {
                dust.wheel(&mut particles, place, body.linear_velocity, ground, 1.0, dt);
                dust.wheel(&mut particles, place - body.linear_velocity * 0.03, body.linear_velocity, ground, 1.0, dt);
            }
        }
        if at.rotation.mul_vec3(Vec3::Y).y < 0.45 {
            // On its side it mows.
            for z in [-3.0, 0.0, 3.0] {
                let place = at.translation + at.rotation * Vec3::new(0.0, 0.0, z);
                crops.trample(Vec2::new(place.x, place.z), 1.6);
            }
        }
        let bonnet = at.translation + at.rotation * Vec3::new(0.0, vehicle.spec.weight_at * 0.25, vehicle.spec.front + 0.8);
        let hurt = match cop {
            Some(cop) => match cop.wrecked {
                Some(since) if since < 30.0 => 0.9 - since * 0.02,
                Some(_) => 0.0,
                None if cop.health < 0.45 => 0.25,
                None => 0.0,
            },
            None if vehicle.engine < 0.62 => 1.0 - vehicle.engine,
            None => 0.0,
        };
        if hurt > 0.02 {
            dust.smoke_plume(&mut particles, bonnet, body.linear_velocity, hurt, dt);
        }
    }
    for (at, post) in &posts {
        if matches!(post, Post::Flare) {
            dust.flare_smoke(&mut particles, at.translation + Vec3::Y * 0.05, dt);
        }
    }
}

/// Shows and sounds what has happened since the last frame.
fn happen(world: &mut World) {
    let events = std::mem::take(&mut world.resource_mut::<Happened>().0);
    let bus = world.query_filtered::<Entity, With<Bus>>().iter().next();
    let eye = world.query_filtered::<&Transform, With<Camera>>().iter().next().map_or(Vec3::ZERO, |at| at.translation);
    for event in events {
        let sound = |world: &mut World, shot: Shot, at: Vec3, loud: f32| world.resource_mut::<Shots>().0.push((shot, at, loud.clamp(0.0, 1.0)));
        match event {
            Event::Crash { a, b, at, push, hard } => {
                let with_bus = bus.is_some_and(|bus| a == bus || b == Some(bus));
                let near = 1.0 - (at.distance(eye) / 220.0).min(1.0);
                sound(world, if hard > 3.0 { Shot::HeavyCrash } else { Shot::LightCrash }, at, 0.3 + hard * 0.11);
                let v = world.get::<RigidBody>(a).map_or(Vec3::ZERO, |body| body.linear_velocity);
                puffs(world, |dust, particles| {
                    dust.spark(particles, at, v * 0.6 + push.normalize_or_zero() * 2.0, (hard * 5.0) as u32);
                    if hard > 2.6 {
                        dust.glass(particles, at + Vec3::Y * 0.5, v * 0.7);
                    }
                });
                if hard > 2.6 {
                    sound(world, Shot::Glass, at, 0.25 + hard * 0.05);
                }
                if with_bus {
                    let shake = &mut world.resource_mut::<Shake>().0;
                    *shake = shake.max((hard * 0.11).min(1.0));
                }
                if near > 0.0 {
                    for (who, way) in [(Some(a), 1.0), (b, -1.0)] {
                        if let Some(who) = who {
                            batter(world, who, at, push * way, hard);
                        }
                    }
                }
                if hard > 3.4 && near > 0.3 {
                    let count = 1 + (hard > 6.0) as usize;
                    for n in 0..count {
                        fling(world, at + Vec3::Y * 0.4, v * 0.8 + Vec3::Y * (2.5 + n as f32) + push.normalize_or_zero() * 2.5);
                    }
                }
            }
            Event::Burst { who, at } => {
                // One's own is felt; anyone else's is only heard.
                let own = Some(who) == bus;
                sound(world, Shot::TyreBurst, at, if own { 0.95 } else { 0.6 });
                if own {
                    let shake = &mut world.resource_mut::<Shake>().0;
                    *shake = shake.max(0.3);
                }
                puffs(world, |dust, particles| dust.dirt_burst(particles, at, Ground::Tarmac, 0.6));
            }
            Event::Round { from, to, hit } => {
                sound(world, Shot::Gun, from, 0.8);
                sound(world, if hit { Shot::BulletMetal } else { Shot::BulletPass }, to, 0.6);
                puffs(world, |dust, particles| {
                    dust.muzzle(particles, from, (to - from).normalize_or(Vec3::NEG_Z));
                    if hit {
                        dust.spark(particles, to, (from - to).normalize_or_zero() * 4.0, 8);
                    } else {
                        dust.dirt_burst(particles, to, Ground::Soil, 0.18);
                    }
                });
                let beam = world.resource::<Kit>().beam;
                let light = Material { color: Color::BLACK, emissive: Color::rgb(60.0, 30.0, 9.0), ..Default::default() };
                world.spawn((nowhere(), Mesh3d(beam), light, Tracer { from, to, gone: 0.0 }, Litter(1.5)));
                if hit {
                    let shake = &mut world.resource_mut::<Shake>().0;
                    *shake = shake.max(0.12);
                }
            }
            Event::Snap { kind, at, turn, scale, with } => {
                sound(world, Shot::WoodSnap, at, if matches!(kind, Kind::Pole | Kind::Tree(_)) { 1.0 } else { 0.7 });
                topple(world, kind, at, turn, scale, with);
                let shake = &mut world.resource_mut::<Shake>().0;
                *shake = shake.max(if matches!(kind, Kind::Tree(_)) { 0.8 } else { 0.25 });
            }
            Event::Landed { at, hard } => {
                sound(world, Shot::Landing, at, 0.25 + hard * 0.14);
                let shake = &mut world.resource_mut::<Shake>().0;
                *shake = shake.max((hard * 0.13).min(0.9));
                let foot = Vec3::new(at.x, land::height(at.x, at.z), at.z);
                let ground = land::spot(at.x, at.z).ground;
                puffs(world, |dust, particles| dust.dirt_burst(particles, foot, ground, hard * 0.2));
            }
            Event::Warned { at } => sound(world, Shot::PoliceHorn, at, 1.0),
            Event::Wrecked { at } => puffs(world, |dust, particles| dust.dirt_burst(particles, at - Vec3::Y * 0.4, Ground::Soil, 0.7)),
            Event::Stage => sound(world, Shot::Radio, eye, 0.7),
            Event::Laid => sound(world, Shot::Radio, eye, 0.6),
            Event::Over => sound(world, Shot::BellEnd, eye, 0.8),
            Event::Stood => sound(world, Shot::Radio, eye, 0.7),
            Event::Took { kind, at } => {
                let shot = match kind {
                    Power::Nitro => Shot::TookNitro,
                    Power::Tyres => Shot::TookTyres,
                    Power::Blade => Shot::TookBlade,
                };
                sound(world, shot, eye, 1.0);
                puffs(world, |dust, particles| dust.gathered(particles, at + Vec3::Y * 2.2, kind.colour().into()));
            }
            Event::Held { at } => {
                sound(world, Shot::Held, at, 0.9);
                puffs(world, |dust, particles| dust.spark(particles, at + Vec3::Y * 0.1, Vec3::Y * 1.5, 26));
            }
            Event::Heaved { at, up } => {
                sound(world, Shot::Thrown, at, 0.9);
                sound(world, Shot::Landing, at, if up { 0.8 } else { 0.5 });
            }
            Event::Thrown { at, way } => {
                sound(world, Shot::Thrown, at, 1.0);
                sound(world, Shot::HeavyCrash, at, 0.6);
                puffs(world, |dust, particles| {
                    dust.spark(particles, at, way * 9.0 + Vec3::Y * 3.0, 45);
                    dust.glass(particles, at + Vec3::Y * 0.6, way * 7.0);
                });
                for n in 0..2 {
                    fling(world, at + Vec3::Y * 0.5, way * (6.0 + n as f32 * 3.0) + Vec3::Y * 5.0);
                }
                let shake = &mut world.resource_mut::<Shake>().0;
                *shake = shake.max(0.7);
            }
        }
    }
}

fn puffs(world: &mut World, what: impl FnOnce(&mut Dust, &mut Particles)) {
    world.resource_scope(|world, dust: &mut Dust| what(dust, world.resource_mut::<Particles>()));
}

/// Pushes a vehicle's panels in where it was struck.
fn batter(world: &mut World, who: Entity, at: Vec3, push: Vec3, hard: f32) {
    if hard < 1.2 {
        return;
    }
    let Some(transform) = world.get::<Transform>(who).copied() else { return };
    let Some(spec) = world.get::<Vehicle>(who).map(|v| v.spec) else { return };
    let Some(mut dressed) = world.get::<Dressed>(who).cloned() else { return };
    let turn = transform.rotation.inverse();
    let place = turn * (at - transform.translation) + Vec3::Y * spec.weight_at;
    // Light things give more than heavy ones.
    let give = if spec.mass > 6000.0 { 0.045 } else { 0.06 };
    let depth = (hard * give).min(if spec.mass > 6000.0 { 0.3 } else { 0.34 });
    let way = (turn * push).normalize_or_zero() * depth;
    let radius = 0.55 + depth * 2.2;
    let meshes = world.resource_mut::<Assets<Mesh>>();
    if !dressed.own {
        dressed.own = true;
        for (_, mesh) in &mut dressed.body {
            if let Some(copy) = meshes.get(*mesh).cloned() {
                *mesh = meshes.add(copy);
            }
        }
    }
    for (_, mesh) in &dressed.body {
        if let Some(mesh) = meshes.get_mut(*mesh) {
            models::dent(mesh, place, way, radius);
        }
    }
    let own: Vec<Handle<Mesh>> = dressed.body.iter().map(|(_, mesh)| *mesh).collect();
    for (entity, mesh) in &dressed.body {
        world.insert(*entity, Mesh3d(*mesh));
    }
    world.resource_mut::<Owned>().0.insert(who, own);
    if hard > 3.0 && !dressed.glass {
        dressed.glass = true;
        // Crazed, or gone.
        if let Some(look) = world.get_mut::<Material>(dressed.body[2].0) {
            (look.color, look.roughness) = (Color::rgb(0.2, 0.22, 0.23), 0.75);
        }
    }
    world.insert(who, dressed);
}

/// Throws a part off.
fn fling(world: &mut World, at: Vec3, v: Vec3) {
    let which = (world.resource_mut::<Particles>().random() * 97.0) as usize;
    let spin = Vec3::new((which % 5) as f32 - 2.0, (which % 7) as f32 - 3.0, (which % 3) as f32 - 1.0) * 2.4;
    world.resource_scope(|world, kit: &mut Kit| {
        let part = &kit.debris[which % kit.debris.len()];
        let mut body = RigidBody::dynamic().with_mass(14.0).with_velocity(v);
        body.angular_velocity = spin;
        // It bumps into nothing but the ground.
        let root = world.spawn((Transform::from_translation(at), body, Collider::sphere(0.3).with_layers(4, 0), Loose { along: Vec3::X * 0.35, radius: 0.07 }, Litter(14.0), Interpolate::default()));
        hang(world, root, Transform::IDENTITY, part);
    });
}

/// A pole, a tree, a fence or a board, driven through and going over.
fn topple(world: &mut World, kind: Kind, at: Vec3, turn: f32, scale: f32, with: Vec3) {
    world.resource_scope(|world, kit: &mut Kit| {
        let (pieces, half, radius, mass): (_, f32, f32, f32) = match kind {
            Kind::Pole => (&kit.pole, 4.4, 0.16, 180.0),
            Kind::Tree(which) => (&kit.trees[which as usize % 3], 4.0, 0.9, 320.0),
            Kind::Sign => (&kit.sign, 1.1, 0.06, 16.0),
            Kind::Fence => (&kit.fence, 0.6, 0.1, 40.0),
            _ => return,
        };
        let half = half * scale;
        let way = with.normalize_or(Vec3::X);
        let upright = Quat::from_rotation_y(turn);
        let mut body = RigidBody::dynamic().with_mass(mass).with_velocity(with * if half > 2.0 { 0.32 } else { 0.85 } + Vec3::Y * if half > 2.0 { 1.0 } else { 3.2 });
        // Its foot is carried off, and its top stays behind a moment.
        body.angular_velocity = Vec3::Y.cross(way) * -(if half > 2.0 { 1.15 } else { 5.0 });
        let root = world.spawn((
            Transform::from_translation(at + Vec3::Y * half).with_rotation(upright),
            body,
            Collider::capsule(half * 2.0, radius.max(0.1)).with_layers(4, 0),
            Loose { along: Vec3::Y * (half - radius), radius },
            Litter(if half > 2.0 { 40.0 } else { 14.0 }),
            Interpolate::default(),
        ));
        hang(world, root, Transform::from_translation(-Vec3::Y * half).with_scale(Vec3::splat(scale)), pieces);
    });
}

/// Rounds in the air, litter, lines whose gun has gone, and meshes whose car has.
fn tidy(world: &mut World) {
    let dt = world.resource::<Time>().delta_secs();
    for (mut at, mut tracer) in world.query::<(&mut Transform, &mut Tracer)>().iter_mut() {
        let far = tracer.from.distance(tracer.to);
        tracer.gone += dt * 260.0;
        let (head, tail) = (tracer.gone.min(far), (tracer.gone - 9.0).clamp(0.0, far));
        let way = (tracer.to - tracer.from) / far.max(0.01);
        *at = if tail >= far { nowhere() } else { beam_from(tracer.from + way * tail, tracer.from + way * head.max(tail + 0.1), 0.05) };
    }
    let mut old = Vec::new();
    for (entity, mut litter) in world.query::<(Entity, &mut Litter)>().iter_mut() {
        litter.0 -= dt;
        if litter.0 <= 0.0 {
            old.push(entity);
        }
    }
    let lines: Vec<Entity> = world.query::<&Dressed>().iter().filter_map(|dressed| dressed.line).collect();
    old.extend(world.query_filtered::<Entity, With<GunLine>>().iter().filter(|e| !lines.contains(e)));
    for entity in old {
        despawn_recursive(world, entity);
    }
    let gone: Vec<Entity> = world.resource::<Owned>().0.keys().copied().filter(|e| !world.contains_entity(*e)).collect();
    for entity in gone {
        for mesh in world.resource_mut::<Owned>().0.remove(&entity).unwrap_or_default() {
            world.resource_mut::<Assets<Mesh>>().remove(mesh);
        }
    }
    let shake = &mut world.resource_mut::<Shake>().0;
    *shake = (*shake - dt * 1.9).max(0.0);
}

/// Whether what is lying about may be cleared for a new run.
pub fn clear(world: &mut World) {
    let all: Vec<Entity> = world.query_filtered::<Entity, With<Litter>>().iter().collect();
    for entity in all {
        despawn_recursive(world, entity);
    }
    world.resource_mut::<Shake>().0 = 0.0;
}

/// A small turning about, for the camera, from how hard it is shaken.
pub fn wobble(shake: f32, now: f32) -> Quat {
    let much = shake * shake * 0.05;
    Quat::from_euler(EulerRot::YXZ, (now * 41.0).sin() * much, (now * 53.0 + 1.0).sin() * much, (now * 37.0 + 2.0).sin() * much * 0.7)
}

pub fn has(world: &World) -> bool {
    world.contains_resource::<Kit>()
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Owned>().init_resource::<Shake>();
    app.add_systems(Stage::Update, (dress.run_if(resource_exists::<Kit>), follow, powered, wheels_on_the_ground, happen.run_if(resource_exists::<Kit>), tidy).chain());
}
