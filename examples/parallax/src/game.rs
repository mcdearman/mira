//! The game itself: what the keys do, the door, walking from one space to the other, the
//! chart desk, and going from one world to the next.

use std::sync::mpsc::{channel, Receiver};

use mira::{
    audio::{Audio, Playback, VoiceId},
    glam::{Quat, Vec2, Vec3},
    prelude::*,
    render::{Palette, Particles, Passage, Space, Surface, Within},
};

use crate::{
    camera::Orbit,
    case,
    grass,
    hall::{self, Hall},
    hud::Words,
    noise::{lerp, smoothstep},
    sound::{Sounds, LANDS, VOYAGE},
    stuff::{RawStuffs, Stuffs},
    tour::Tour,
    traveller::{self, Figure, Footfall, Traveller},
    worlds::{Air, Choice, Made, Standing, Underfoot, WORLDS},
};

/// What was asked of the traveller this frame, by keys or by the tour.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    /// Which way to go, as the camera sees it: right and ahead.
    pub go: Vec2,
    pub run: bool,
    pub turn: Vec2,
    pub act: bool,
    pub back: bool,
    /// Along the cards, and between early and late.
    pub aside: i32,
    pub time: i32,
    pub eyes: bool,
}

/// Under way, or not.
enum Voyage {
    No,
    Yes {
        t: f32,
        coming: Option<Receiver<Made>>,
        made: Option<Box<Made>>,
        swapped: bool,
        landed: bool,
    },
}

/// A sound that goes on, and how loud it is and should be.
struct Loop {
    voice: VoiceId,
    loud: f32,
}

pub struct Game {
    pub who: Traveller,
    palette: Palette,
    pub space: Space,
    pub orbit: Orbit,
    /// How far the door is turned, and whether it is wanted open.
    leaf: f32,
    wanted: bool,
    held: bool,
    voyage: Voyage,
    /// What the desk shows.
    pub choice: Choice,
    pub charting: bool,
    pub here: Standing,
    sounds: Sounds,
    loops: [Loop; 5],
    /// Where the orrery has turned to, and how fast it goes.
    spin: f32,
    rate: f32,
    clock: f32,
    title: f32,
    hinted: f32,
    steps: u32,
    /// How much the eye is used to the hall's light, from 0 out of doors.
    used: f32,
    globe: f32,
    pub tour: Option<Tour>,
    /// Nothing is written on the screen.
    pub quiet: bool,
    pub detail: u32,
    pub figures: bool,
    pace: Pace,
}

/// How long frames take, and the size the scene is drawn at to keep it steady.
#[derive(Default)]
struct Pace {
    frames: u32,
    time: f32,
    shown: f32,
    since: f32,
    /// How long a frame was before the scene was last drawn smaller, and at what scale.
    tried: Option<(f32, f32)>,
    /// Seconds yet to leave the scale alone.
    wait: f32,
}

/// The mist of light outside the door, and the light it sheds.
struct Between;
impl Component for Between {}
struct BetweenLight;
impl Component for BetweenLight {}

/// What is made on other threads before the game can begin.
pub struct Making {
    raw: Receiver<(RawStuffs, Made, Sounds)>,
    then: Option<(Receiver<(mira::render::RoomLight, Figure)>, Box<Waiting>)>,
    pub tour: Option<Tour>,
    detail: u32,
}

struct Waiting {
    stuffs: Stuffs,
    hall: std::sync::Arc<Hall>,
    made: Made,
    sounds: Sounds,
}

impl Making {
    pub fn begin(choice: Choice, detail: u32, tour: Option<Tour>) -> Self {
        let (send, raw) = channel();
        std::thread::spawn(move || {
            let stuffs = RawStuffs::make(detail);
            let sounds = Sounds::make();
            let made = Made::new(choice, detail);
            let _ = send.send((stuffs, made, sounds));
        });
        Self { raw, then: None, tour, detail }
    }
}

/// Brings in what the other threads have made, and begins the game when it is all there.
pub fn make(world: &mut World) {
    let Some(mut making) = world.remove_resource::<Making>() else { return };
    if making.then.is_none() {
        if let Ok((raw, made, sounds)) = making.raw.try_recv() {
            let stuffs = Stuffs::new(raw, world.resource_mut::<Assets<Image>>());
            let hall = std::sync::Arc::new(Hall::make(&stuffs));
            let (send, receive) = channel();
            let lit = hall.clone();
            std::thread::spawn(move || {
                let figure = Figure::make(&stuffs, 0.0105);
                let light = lit.light();
                drop(lit);
                let _ = send.send((light, figure));
            });
            making.then = Some((receive, Box::new(Waiting { stuffs, hall, made, sounds })));
        }
        world.insert_resource(making);
        return;
    }
    let ready = making.then.as_ref().unwrap().0.try_recv();
    let Ok((light, figure)) = ready else {
        world.insert_resource(making);
        return;
    };
    let Waiting { stuffs, hall, made, sounds } = *making.then.take().unwrap().1;
    let mut hall = hall;
    // The other thread lets go of it a moment after it has sent.
    let hall = loop {
        match std::sync::Arc::try_unwrap(hall) {
            Ok(hall) => break hall,
            Err(shared) => hall = shared,
        }
        std::thread::yield_now();
    };
    if !without("room") {
        world.insert_resource(light);
    }
    let (palette, here, meadow) = world.resource_scope_all(|commands, meshes, images| {
        case::build(commands, meshes, &stuffs);
        hall.stand(commands, meshes, &stuffs);
        let palette = figure.stand(commands, meshes);
        let (here, meadow) = made.stand(commands, meshes, images);
        let mut mist = Mesh::default();
        mist.push_quad(Vec3::ZERO, Vec3::NEG_Z, Vec3::NEG_X * 5.0, Vec3::Y * 5.0);
        commands.spawn((
            Transform::from_xyz(0.0, 1.4, 0.42),
            Mesh3d(meshes.add(mist)),
            Material { emissive: Color::rgb(0.42, 0.72, 1.0), double_sided: true, ..Default::default() },
            Surface::new("parallax::between"),
            NotShadowCaster,
            Between,
        ));
        commands.spawn((Transform::from_xyz(0.0, 1.5, 1.1), PointLight { color: Color::rgb(0.6, 0.8, 1.0), intensity: 0.0, range: 9.0, shadows: false }, BetweenLight));
        commands.spawn((Transform::from_xyz(0.0, 1.7, 7.0), Camera { fov_y: 52f32.to_radians(), near: 0.05, ..Default::default() }));
        (palette, here, meadow)
    });
    grass::grow(world, meadow.filter(|_| !without("grass")));
    if without("glass") {
        let gone: Vec<Entity> = world.query::<(Entity, &mira::render::Glass)>().iter().map(|(e, _)| e).collect();
        gone.into_iter().for_each(|e| { world.despawn(e); });
    }
    if without("figure") {
        let gone: Vec<Entity> = world.query::<(Entity, &traveller::Bodily)>().iter().map(|(e, _)| e).collect();
        gone.into_iter().for_each(|e| { world.despawn(e); });
    }
    if without("hall") {
        let gone: Vec<Entity> = world.query::<(Entity, &Within, &Mesh3d)>().iter().filter(|(_, w, _)| **w == Within::Room).map(|(e, ..)| e).collect();
        gone.into_iter().for_each(|e| { world.despawn(e); });
    }
    world.insert_resource(here.post);
    let audio = world.resource::<Audio>();
    let quiet = |s: &mira::audio::Sound, audio: &Audio| Loop { voice: audio.play_with(s, Playback { looping: true, volume: 0.0, ..Default::default() }), loud: 0.0 };
    let loops = [quiet(&sounds.wind, audio), quiet(&sounds.howl, audio), quiet(&sounds.water, audio), quiet(&sounds.birds, audio), quiet(&sounds.hum, audio)];
    let start = Vec3::new(2.9, here.land.height(Vec2::new(2.9, 7.4)), 7.4);
    let facing = (0.0f32 - 2.9).atan2(-1.2 - 7.4);
    let game = Game {
        who: Traveller::new(start, facing),
        palette,
        space: Space::Outside,
        orbit: Orbit::new(facing),
        leaf: 0.0,
        wanted: false,
        held: false,
        voyage: Voyage::No,
        choice: Choice { world: (here.choice.world + 1) % WORLDS, ..here.choice },
        charting: false,
        here,
        sounds,
        loops,
        spin: 0.0,
        rate: 1.0,
        clock: 0.0,
        title: 8.0,
        hinted: 0.0,
        steps: 0,
        used: 0.0,
        globe: 1.0,
        quiet: making.tour.is_some(),
        tour: making.tour.take(),
        detail: making.detail,
        figures: false,
        pace: Pace::default(),
    };
    world.resource_mut::<Words>().waiting = None;
    world.insert_resource(game);
}

/// Lets a closure use the commands and both stores at once.
trait All {
    fn resource_scope_all<R>(&mut self, f: impl FnOnce(&mut Commands, &mut Assets<Mesh>, &mut Assets<Image>) -> R) -> R;
}

impl All for World {
    fn resource_scope_all<R>(&mut self, f: impl FnOnce(&mut Commands, &mut Assets<Mesh>, &mut Assets<Image>) -> R) -> R {
        let mut meshes = self.remove_resource::<Assets<Mesh>>().expect("the meshes");
        let mut images = self.remove_resource::<Assets<Image>>().expect("the pictures");
        let out = self.with_commands(|commands| f(commands, &mut meshes, &mut images));
        self.insert_resource(meshes);
        self.insert_resource(images);
        out
    }
}

fn listen(world: &World, game: &Game) -> Asked {
    let (Some(keys), Some(mouse)) = (world.get_resource::<ButtonInput<KeyCode>>(), world.get_resource::<Mouse>()) else { return Asked::default() };
    let on = |k: KeyCode| keys.pressed(k) as i32 as f32;
    let now = |k: KeyCode| keys.just_pressed(k);
    let mut asked = Asked::default();
    if world.get_resource::<Window>().is_some_and(|w| w.cursor_grabbed()) {
        asked.turn = mouse.delta * 0.0021;
    }
    let (right, ahead) = (on(KeyCode::KeyD).max(on(KeyCode::ArrowRight)) - on(KeyCode::KeyA).max(on(KeyCode::ArrowLeft)), on(KeyCode::KeyW).max(on(KeyCode::ArrowUp)) - on(KeyCode::KeyS).max(on(KeyCode::ArrowDown)));
    if game.charting {
        let either = |a, b| (now(a) || now(b)) as i32;
        asked.aside = either(KeyCode::KeyD, KeyCode::ArrowRight) - either(KeyCode::KeyA, KeyCode::ArrowLeft);
        asked.time = either(KeyCode::KeyS, KeyCode::ArrowDown) - either(KeyCode::KeyW, KeyCode::ArrowUp);
    } else {
        asked.go = Vec2::new(right, ahead).clamp_length_max(1.0);
    }
    asked.run = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    asked.act = now(KeyCode::KeyE) || now(KeyCode::Enter);
    asked.back = now(KeyCode::KeyQ) || now(KeyCode::Backspace);
    asked.eyes = now(KeyCode::KeyV);
    asked
}

pub fn without(what: &str) -> bool {
    std::env::var("PARALLAX_WITHOUT").is_ok_and(|all| all.split(',').any(|one| one == what))
}

pub fn play(world: &mut World) {
    log::info!("a frame");
    let Some(mut game) = world.remove_resource::<Game>() else { return };
    let dt = world.resource::<Time>().delta_secs().min(0.1);
    if game.tour.is_some() {
        let mut tour = game.tour.take().unwrap();
        let goes_on = tour.lead(world, &mut game, dt);
        if goes_on {
            game.tour = Some(tour);
        }
    } else {
        let asked = listen(world, &game);
        if world.resource::<ButtonInput<KeyCode>>().just_pressed(KeyCode::F3) {
            game.figures = !game.figures;
        }
        game.tick(world, dt, asked);
        game.show(world, dt, None);
        game.steady(world);
    }
    world.insert_resource(game);
}

impl Game {
    /// How high the floor is, wherever they are.
    fn ground(&self) -> impl Fn(Vec2) -> f32 + '_ {
        let (space, land) = (self.space, &self.here.land);
        move |p| match space {
            Space::Room => {
                // Past the sill is the world again.
                if p.y > 0.0 && !case::on_plinth(p) { land.height(p) } else { case::SILL }
            }
            Space::Outside => if case::on_plinth(p) { case::SILL } else { land.height(p) },
        }
    }

    /// One who makes for the desk and would run into the end of a rail beside the causeway is
    /// led a little aside, as anyone who looked would go.
    fn guided(&self, wish: Vec2) -> Vec2 {
        let p = self.who.at;
        let toward = -wish.y;
        if self.space != Space::Room || toward < wish.x.abs() * 1.5 || p.x.abs() > 3.2 || !(-9.2..-3.6).contains(&p.z) {
            return wish;
        }
        Vec2::new(wish.x * 0.5 - (p.x * 1.2).clamp(-0.8, 0.8) * toward, wish.y)
    }

    /// How far from what stands in the way a place is, less than nought within it.
    fn free(&self) -> impl Fn(Vec2) -> f32 + '_ {
        const BODY: f32 = 0.27;
        let (space, land, blocks, leaf) = (self.space, &self.here.land, &self.here.blocks, self.leaf);
        move |p| {
            // In the opening of the door, whichever space it is in, there are only its jambs.
            let gate = p.x.abs() < 1.17 && p.y > -0.5 && p.y < 0.4;
            let open = leaf > 1.1;
            if space == Space::Room {
                let shut = if open { 9.0 } else { -0.42 - p.y };
                return (-hall::bump(p)).min(shut);
            }
            let mut free = if gate && open {
                (0.87 - p.x.abs()).max(p.y - 0.36)
            } else {
                case::bump(p, leaf) - BODY
            };
            for (at, wide) in blocks {
                free = free.min(p.distance(*at) - wide - BODY);
            }
            // Not up what is too steep, nor out of the country that was made to be walked.
            let e = 0.35;
            let slope = Vec2::new(land.height(p + Vec2::X * e) - land.height(p - Vec2::X * e), land.height(p + Vec2::Y * e) - land.height(p - Vec2::Y * e)).length() / (2.0 * e);
            // Wading, and no deeper.
            let deep = land.water(p).map_or(0.0, |water| water - land.height(p));
            free.min((2.2 - slope) * 0.3).min(105.0 - p.length()).min(0.55 - deep)
        }
    }

    pub fn away(&self) -> bool {
        matches!(self.voyage, Voyage::Yes { .. })
    }

    /// How open the door is, 0 to 1.
    pub fn open(&self) -> f32 {
        self.leaf / case::WIDE
    }

    fn at_the_desk(&self) -> bool {
        self.space == Space::Room && Vec2::new(self.who.at.x - hall::PLATFORM.x, self.who.at.z - hall::PLATFORM.z).length() < 1.5
    }

    fn by_the_door(&self) -> bool {
        let p = Vec2::new(self.who.at.x, self.who.at.z);
        p.distance(Vec2::new(0.0, 0.0)) < if self.space == Space::Room { 3.4 } else { 3.1 } && (self.space == Space::Room || p.y > 0.0)
    }

    /// Moves everything on by a moment.
    pub fn tick(&mut self, world: &mut World, dt: f32, asked: Asked) {
        self.clock += dt;
        self.orbit.turn(asked.turn);
        if asked.eyes {
            self.orbit.first = !self.orbit.first;
        }
        self.use_things(world, &asked);
        self.travel(world, dt);

        // The door.
        let near = self.by_the_door();
        if !near {
            self.held = false;
        }
        if !self.held && !self.away() {
            self.wanted = near;
        }
        let want = if self.wanted && !self.away() { case::WIDE } else { 0.0 };
        let was = self.leaf;
        // It swings with weight: quick in the middle, slow at both ends.
        let left = (want - self.leaf).abs();
        let pace = 1.9 * smoothstep(-0.05, 0.5, left).max(0.08) * smoothstep(-0.25, 0.4, (self.leaf - (case::WIDE - want)).abs()).max(0.15);
        self.leaf = if want > self.leaf { (self.leaf + pace * dt).min(want) } else { (self.leaf - pace * dt).max(want) };
        let audio = world.resource::<Audio>();
        let ear = self.ear(Vec3::new(0.0, 1.4, 0.0));
        if was < 0.02 && self.leaf >= 0.02 && want > 0.0 {
            audio.play_with(&self.sounds.opens, Playback { volume: ear.0 * 0.8, pan: ear.1, ..Default::default() });
        } else if was >= 0.75 && self.leaf < 0.75 && want == 0.0 {
            audio.play_with(&self.sounds.shuts, Playback { volume: ear.0 * 0.8, pan: ear.1, ..Default::default() });
        }

        // Walking.
        let ahead = Vec2::new(self.orbit.yaw.sin(), self.orbit.yaw.cos());
        let right = Vec2::new(-ahead.y, ahead.x);
        let speed = if asked.run { traveller::RUN } else { traveller::WALK };
        let wish = if self.charting { Vec2::ZERO } else { (ahead * asked.go.y + right * asked.go.x) * speed };
        let wish = self.guided(wish);
        let before = self.who.at;
        let mut who = std::mem::replace(&mut self.who, Traveller::new(Vec3::ZERO, 0.0));
        let falls = who.step(dt, wish, &self.ground(), &self.free());
        self.who = who;
        let passage = self.passage(world);
        self.space = passage.follow(self.space, before + Vec3::Y, self.who.at + Vec3::Y);
        for fall in falls {
            self.footfall(world, fall);
        }
        // They look where the camera does, as far as a neck turns.
        let turn = |from: f32, to: f32| (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let aside = turn(self.who.facing, self.orbit.yaw);
        self.who.gaze = if self.charting { Vec2::new(0.0, 0.08) } else if aside.abs() < 1.9 { Vec2::new(aside, self.orbit.pitch * 0.7) } else { Vec2::ZERO };

        self.weather(world, dt);
        self.hear(world, dt);

        // The orrery, the globe, and the lamps.
        let way = self.way_on();
        self.rate += (lerp(1.0, 26.0, way) - self.rate) * (1.0 - (-0.9 * dt).exp());
        self.spin += self.rate * dt;
        self.globe += (1.0 - self.globe) * (1.0 - (-7.0 * dt).exp());
        self.title = (self.title - dt).max(0.0);
        if self.charting {
            // A hand on the levers, and both of them while it goes.
            let desk = |side: f32| hall::PLATFORM + Vec3::new(side * 0.42, 1.13, -1.62);
            self.who.reach = [Some(desk(-1.0) + Vec3::Y * 0.02 * (self.clock * 0.7).sin()), Some(desk(1.0) + Vec3::Y * 0.02 * (self.clock * 0.9).cos())];
        } else {
            self.who.reach = [None; 2];
        }
    }

    /// How fully under way the ship is, 0 to 1.
    fn way_on(&self) -> f32 {
        match &self.voyage {
            Voyage::Yes { t, .. } => smoothstep(1.4, 6.0, *t) * smoothstep(LANDS + 1.9, LANDS - 0.4, *t),
            Voyage::No => 0.0,
        }
    }

    /// How much of the mist of light there is outside the door.
    fn mist(&self) -> f32 {
        match &self.voyage {
            Voyage::Yes { t, .. } => smoothstep(1.6, 3.8, *t) * smoothstep(LANDS + 2.4, LANDS + 1.1, *t),
            Voyage::No => 0.0,
        }
    }

    fn use_things(&mut self, world: &mut World, asked: &Asked) {
        let click = |game: &Self, world: &World, pitch: f32| {
            world.resource::<Audio>().play_with(&game.sounds.click, Playback { volume: 0.5, pitch, ..Default::default() });
        };
        if self.charting {
            if asked.back {
                self.charting = false;
                return;
            }
            if self.away() {
                return;
            }
            if asked.aside != 0 || asked.time != 0 {
                let was = self.choice;
                self.choice.world = (self.choice.world as i32 + asked.aside).rem_euclid(WORLDS as i32) as usize;
                if asked.time != 0 {
                    self.choice.late = asked.time > 0;
                }
                if self.choice.world == 3 && was.world != 3 {
                    self.choice.seed = crate::noise::mix((self.clock * 977.0) as u32 ^ 0x51f1) % 10_000;
                }
                if self.choice != was {
                    self.globe = 0.35;
                    click(self, world, if asked.time != 0 { 0.8 } else { 1.0 });
                }
            }
            if asked.act {
                if self.choice.same(self.here.choice) {
                    return;
                }
                click(self, world, 0.6);
                self.go(world);
            }
        } else if asked.act {
            if self.at_the_desk() && !self.away() {
                self.charting = true;
                self.orbit.yaw = std::f32::consts::PI;
                click(self, world, 1.2);
            } else if self.by_the_door() && !self.away() {
                self.held = true;
                self.wanted = !self.wanted;
            }
        }
    }

    /// Sets off for the place on the desk.
    pub fn go(&mut self, world: &mut World) {
        if self.away() {
            return;
        }
        let (send, coming) = channel();
        let (choice, detail) = (self.choice, self.detail);
        std::thread::spawn(move || {
            let _ = send.send(Made::new(choice, detail));
        });
        world.resource::<Audio>().play_with(&self.sounds.voyage, Playback { volume: 0.9, ..Default::default() });
        self.wanted = false;
        self.voyage = Voyage::Yes { t: 0.0, coming: Some(coming), made: None, swapped: false, landed: false };
    }

    fn travel(&mut self, world: &mut World, dt: f32) {
        let Voyage::Yes { t, coming, made, swapped, landed } = &mut self.voyage else { return };
        // On a slow machine the ship waits in between until there is somewhere to set down.
        let ready = *swapped || made.is_some();
        let next = *t + dt;
        *t = if ready { next } else { next.min(LANDS - 1.2) };
        if made.is_none() && !*swapped {
            if let Some(coming) = coming {
                match coming.try_recv() {
                    Ok(world) => *made = Some(Box::new(world)),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) if *t > 4.0 => {
                        // It could not be made: stay where the ship was.
                        log::error!("a world could not be made; staying here");
                        *swapped = true;
                    }
                    Err(_) => {}
                }
            }
        }
        let landing = *t > LANDS && !*landed;
        *landed |= landing;
        let over = *t > VOYAGE;
        let next = if *t > 4.4 && !*swapped { made.take() } else { None };
        *swapped |= next.is_some();
        if landing {
            self.orbit.shake = 1.0;
        }
        if let Some(next) = next {
            self.arrive(world, *next);
        }
        if over {
            self.voyage = Voyage::No;
            self.charting = false;
            self.title = 7.0;
        }
    }

    /// Takes the last world away and stands in the next, while the door shows neither.
    fn arrive(&mut self, world: &mut World, made: Made) {
        let gone: Vec<Entity> = {
            let q = world.query::<(Entity, &crate::worlds::Scenery)>();
            q.iter().map(|(e, _)| e).collect()
        };
        for e in gone {
            world.despawn(e);
        }
        let (here, meadow) = world.resource_scope_all(|commands, meshes, images| made.stand(commands, meshes, images));
        let last = std::mem::replace(&mut self.here, here);
        world.resource_scope_all(|_, meshes, images| last.borrowed.give_back(meshes, images));
        grass::grow(world, meadow);
        *world.resource_mut::<Particles>() = Particles::default();
    }

    fn passage(&self, world: &World) -> Passage {
        Passage { leaf: self.leaf, ..*world.resource::<Passage>() }
    }

    /// How loud something is where the camera is, and in which ear.
    fn ear(&self, at: Vec3) -> (f32, f32) {
        let to = at - self.who.at - Vec3::Y * 1.5;
        let right = self.orbit.way().cross(Vec3::Y).normalize_or(Vec3::X);
        let away = to.length();
        ((1.0 / (1.0 + (away / 5.0).powi(2))).max(0.02), to.normalize_or_zero().dot(right) * smoothstep(0.5, 3.0, away) * 0.7)
    }

    fn underfoot(&self) -> Underfoot {
        let p = Vec2::new(self.who.at.x, self.who.at.z);
        match self.space {
            Space::Room => Underfoot::Deck,
            Space::Outside if case::on_plinth(p) => Underfoot::Stone,
            Space::Outside => self.here.underfoot,
        }
    }

    fn footfall(&mut self, world: &mut World, fall: Footfall) {
        self.steps += 1;
        let under = self.underfoot();
        let which = crate::noise::mix(self.steps);
        world.resource::<Audio>().play_with(self.sounds.step(under, which), Playback { volume: lerp(0.16, 0.42, fall.hard), pitch: 0.94 + 0.12 * crate::noise::unit(which), pan: if fall.left { -0.08 } else { 0.08 }, ..Default::default() });
        if self.space == Space::Room {
            return;
        }
        // What the foot throws up.
        let (color, count, up) = match under {
            Underfoot::Sand => (Vec3::new(0.5, 0.34, 0.2), 3, 0.35),
            Underfoot::Snow => (Vec3::new(0.85, 0.9, 0.95), 4, 0.5),
            _ => return,
        };
        let particles = world.resource_mut::<Particles>();
        for _ in 0..(count as f32 * lerp(0.6, 2.0, fall.hard)) as usize {
            let (a, b, c) = (particles.random() - 0.5, particles.random(), particles.random() - 0.5);
            let puff = particles.puff(fall.at + Vec3::new(a * 0.12, 0.03, c * 0.12), Vec3::new(a * 0.6, up * b * (0.6 + fall.hard), c * 0.6));
            particles.emit(mira::render::Particle { life: 0.7 + b * 0.8, size: 0.045, spread: 4.5, color, opacity: 0.16 + 0.12 * fall.hard, rise: -0.02, drag: 3.0, ..puff });
        }
    }

    /// What is in the air outside.
    fn weather(&mut self, world: &mut World, dt: f32) {
        let mist = self.mist();
        if mist > 0.3 || self.here.air == Air::Clear {
            return;
        }
        // About the eye, or before the door when that is all that is seen of the outside.
        let eye = if self.space == Space::Outside { self.who.at } else { Vec3::new(0.0, 0.0, 5.0) };
        let land = self.here.land;
        let particles = world.resource_mut::<Particles>();
        particles.wind = match self.here.air {
            Air::Snow => Vec3::new(1.6, 0.0, -0.5),
            Air::Dust => Vec3::new(2.6, 0.0, 1.4),
            _ => Vec3::new(0.25, 0.0, 0.1),
        };
        let (rate, near, far) = match self.here.air {
            Air::Motes => (16.0, 1.0, 9.0),
            Air::Snow => (340.0, 0.5, 17.0),
            Air::Dust => (10.0, 3.0, 26.0),
            Air::Steam => (4.5, 7.0, 45.0),
            Air::Clear => (0.0, 1.0, 1.0),
        };
        let count = rate * dt + particles.random();
        for _ in 0..count as usize {
            let (a, r, h) = (particles.random() * std::f32::consts::TAU, particles.random(), particles.random());
            let p = Vec2::new(eye.x, eye.z) + Vec2::from_angle(a) * lerp(near, far, r.sqrt());
            // Not through the glass.
            if case::bump(p, 0.0) < 0.3 {
                continue;
            }
            let floor = land.height(p).max(land.water(p).unwrap_or(-99.0));
            let at = |up: f32| Vec3::new(p.x, floor + up, p.y);
            let base = particles.puff(at(0.0), Vec3::ZERO);
            let s = particles.random();
            use mira::render::Particle;
            particles.emit(match self.here.air {
                Air::Motes => Particle { position: at(0.4 + h * 2.4), life: 5.0 + s * 4.0, size: 0.0035 + 0.003 * s, spread: 1.0, color: Vec3::new(1.0, 0.92, 0.7), opacity: 0.8, rise: 0.02, drag: 0.5, velocity: Vec3::new(s - 0.5, h - 0.5, r - 0.5) * 0.3, ..base },
                Air::Snow => Particle { position: at(0.3 + h * 8.0), life: 3.0 + s * 2.0, size: 0.006 + 0.007 * s, spread: 1.0, color: Vec3::new(0.92, 0.95, 1.0), opacity: 0.9, rise: -0.75 - s * 0.5, drag: 0.4, velocity: Vec3::new(1.2, 0.0, s - 0.5), ..base },
                Air::Dust => Particle { position: at(0.1 + h * 0.5), life: 3.5 + s * 3.0, size: 0.5 + s * 0.7, spread: 3.2, color: if self.here.choice.world == 1 { Vec3::new(0.52, 0.33, 0.18) } else { Vec3::new(0.6, 0.45, 0.34) }, opacity: 0.055, rise: 0.06, drag: 0.2, velocity: Vec3::new(2.4, 0.0, 1.2), ..base },
                _ => Particle { position: at(0.05), life: 5.0 + s * 4.0, size: 0.35 + s * 0.4, spread: 4.0, color: Vec3::splat(0.85), opacity: 0.085, rise: 0.4 + s * 0.35, drag: 0.6, velocity: Vec3::ZERO, ..base },
            });
        }
    }

    /// The sounds that go on, each as loud as where one stands makes it.
    fn hear(&mut self, world: &mut World, dt: f32) {
        let away = self.who.at.with_y(0.0).length();
        let through = 0.06 + 0.94 * self.open();
        let quiet = 1.0 - smoothstep(0.0, 0.5, self.mist());
        let (out, within) = match self.space {
            Space::Outside => (1.0, through * 0.5 / (1.0 + (away / 3.0).powi(2))),
            Space::Room => (through / (1.0 + (away / 4.0).powi(2)) * quiet, 1.0),
        };
        let v = self.here.voice;
        let gust = 0.8 + 0.2 * (self.clock * 0.23).sin();
        let wants = [v.wind * 0.5 * out * gust, v.howl * 0.4 * out, v.water * 0.42 * out, v.birds * 0.75 * out, within * 0.55 * (1.0 - 0.5 * self.way_on())];
        let audio = world.resource::<Audio>();
        for (l, want) in self.loops.iter_mut().zip(wants) {
            l.loud += (want - l.loud) * (1.0 - (-3.0 * dt).exp());
            audio.set_volume(l.voice, l.loud, 0.0);
        }
    }

    /// Puts all of it on the screen. `photo` is a camera to see it by other than the game's.
    pub fn show(&mut self, world: &mut World, dt: f32, photo: Option<(Transform, Space, f32)>) {
        let pose = self.who.pose(dt);
        let stands = self.who.stands();
        let (eyes, lamp) = (self.who.eyes(&pose), self.who.lamp(&pose));
        *self.palette.lock().unwrap_or_else(|p| p.into_inner()) = pose;
        let passage = self.passage(world);
        let head = self.who.at + Vec3::Y * 1.5;
        let mut orbit = std::mem::replace(&mut self.orbit, Orbit::new(0.0));
        let mut camera = orbit.place(dt, head, eyes, self.space, &passage, &{
            let land = self.here.land;
            move |p| if case::on_plinth(p) { case::SILL } else { land.height(p) }
        });
        orbit.shake *= (-3.2 * dt).exp();
        let (way, shake) = (self.way_on(), orbit.shake);
        let wobble = |k: f32| (self.clock * k).sin() * 0.6 + (self.clock * k * 1.73 + 1.0).sin() * 0.4;
        let much = 0.0022 * way + 0.012 * shake;
        camera.rotation *= Quat::from_euler(EulerRot::YXZ, wobble(7.3) * much, wobble(9.1) * much, wobble(5.7) * much * 0.7);
        self.orbit = orbit;
        let mut eye = self.orbit.space;
        let mut fov = lerp(52.0, 62.0, if self.orbit.first { 1.0 } else { 0.0 });
        if let Some((at, space, wide)) = photo {
            (camera, eye, fov) = (at, space, wide);
        }

        // The eye grows used to the hall's lamps, and to daylight again.
        let want = if eye == Space::Room { 1.0 } else { 0.0 };
        self.used = if photo.is_some() { want } else { self.used + (want - self.used) * (1.0 - (-2.6 * dt).exp()) };
        *world.resource_mut::<PostProcess>() = blend(&self.here.post, &hall_look(), self.used, world.resource::<PostProcess>().render_scale);
        {
            let p = world.resource_mut::<Passage>();
            p.leaf = self.leaf;
            p.eye = eye;
            p.lamplight = lerp(1.0, 0.82, way);
            p.daylight = lerp(1.0, 0.35, self.mist());
            p.glow = Vec3::new(1.0, 0.62, 0.34) * 0.5 * self.open();
        }

        let (leaf, first) = (self.leaf, self.orbit.first && photo.is_none());
        let mut q = world.query::<(&mut Transform, &case::Leaf)>();
        q.iter_mut().for_each(|(mut at, _)| *at = case::hung(leaf));
        let mut q = world.query::<(&mut Transform, &traveller::Root)>();
        // Through their own eyes they don't see themselves.
        q.iter_mut().for_each(|(mut at, _)| *at = if first { stands.with_scale(Vec3::splat(1e-4)) } else { stands });
        let space = self.space;
        let mut q = world.query::<(&mut Transform, &mut Within, &traveller::PackLamp)>();
        q.iter_mut().for_each(|(mut at, mut within, _)| (*at, *within) = (Transform::from_translation(lamp), space.into()));
        let mut q = world.query::<(&mut Transform, &mut Camera)>();
        q.iter_mut().for_each(|(mut at, mut lens)| (*at, lens.fov_y) = (camera, fov.to_radians()));

        let spin = self.spin;
        let mut q = world.query::<(&mut Transform, &hall::Turning)>();
        q.iter_mut().for_each(|(mut at, t)| at.rotation = t.start * Quat::from_axis_angle(t.axis, spin * t.rate));
        let (kind, grown) = (self.choice.globe(), 0.4 * smoothstep(0.0, 1.0, self.globe));
        let mut q = world.query::<(&mut Transform, &mut Material, &hall::Globe)>();
        q.iter_mut().for_each(|(mut at, mut look, _)| {
            at.scale = Vec3::splat(grown);
            look.flow.x = kind as f32;
        });
        let mist = self.mist();
        let mut q = world.query::<(&mut PointLight, &hall::Lit)>();
        q.iter_mut().for_each(|(mut light, lit)| light.intensity = lit.0 * if lit.0 > 20.0 { lerp(1.0, 1.9, way) } else { lerp(1.0, 0.62, way) });
        let mut q = world.query::<(&mut PointLight, &BetweenLight)>();
        q.iter_mut().for_each(|(mut light, _)| light.intensity = 9.0 * mist);
        let mut q = world.query::<(&mut Transform, &mut Material, &Between)>();
        q.iter_mut().for_each(|(mut at, mut look, _)| {
            look.flow.x = mist;
            // Out of the way when there is none of it.
            at.translation.y = if mist > 0.0 { 1.4 } else { -500.0 };
        });
        self.speak(world, dt);
    }

    fn speak(&mut self, world: &mut World, dt: f32) {
        let hint = if self.away() || self.quiet {
            ""
        } else if self.charting {
            "A and D: where    W and S: when    E: go    Q: leave the desk"
        } else if self.at_the_desk() {
            "E: the chart desk"
        } else if self.clock < 14.0 {
            "W A S D: walk    Shift: run    Mouse: look    V: through their eyes"
        } else {
            ""
        };
        let words = world.resource_mut::<Words>();
        if !hint.is_empty() {
            words.hint = hint.into();
        }
        self.hinted += (if hint.is_empty() { 0.0 } else { 1.0 } - self.hinted) * (1.0 - (-6.0 * dt).exp());
        words.hinted = self.hinted;
        words.title = [self.here.choice.place(), self.here.choice.time().into()];
        words.shown = smoothstep(0.0, 1.6, self.title) * smoothstep(8.0, 6.6, self.title);
        if self.quiet {
            words.shown = 0.0;
        }
        words.cards = if self.charting && !self.away() && !self.quiet {
            (0..WORLDS).map(|world| Choice { world, ..self.choice }).map(|c| (c.place(), c.time().into())).collect()
        } else {
            vec![]
        };
        words.chosen = self.choice.world;
    }

    /// Draws the scene smaller when frames take too long, and larger again when they don't.
    fn steady(&mut self, world: &mut World) {
        let dt = world.resource::<Time>().delta_secs();
        self.pace.frames += 1;
        self.pace.time += dt;
        self.pace.since += dt;
        self.pace.wait -= dt;
        if self.pace.time < 0.5 {
            return;
        }
        let each = self.pace.time / self.pace.frames as f32;
        self.pace.shown = each;
        (self.pace.frames, self.pace.time) = (0, 0.0);
        let post = world.resource_mut::<PostProcess>();
        if self.pace.since > 1.4 {
            let was = post.render_scale;
            // Drawing less that made no frame shorter is taken back: the screen itself is slow,
            // or something else is, and it is left alone for a while.
            if let Some((before, scale)) = self.pace.tried.take().filter(|(before, _)| each > before * 0.97) {
                log::debug!("drawing at {was:.2} was no quicker than at {scale:.2}: {each:.4} s, {before:.4} s before");
                post.render_scale = scale;
                self.pace.wait = 8.0;
            } else if each > 1.0 / 50.0 && self.pace.wait <= 0.0 && was > 0.5 {
                self.pace.tried = Some((each, was));
                post.render_scale = (was - 0.08).max(0.5);
            } else if each < 1.0 / 58.5 && was < 1.0 {
                post.render_scale = (was + 0.04).min(1.0);
            }
            if post.render_scale != was {
                self.pace.since = 0.0;
            }
        }
        let scale = post.render_scale;
        let words = world.resource_mut::<Words>();
        words.figures = self.figures.then(|| format!("{:.0} frames a second, {:.1} ms, drawn at {:.0}%", 1.0 / each, each * 1000.0, scale * 100.0));
    }
}

/// How the camera is set for the hall.
fn hall_look() -> PostProcess {
    PostProcess { exposure: 1.9, contrast: 1.26, saturation: 0.98, bloom: 0.04, vignette: 0.34, grain: 0.1, sharpen: 0.3, shadow_tint: Color::rgb(0.96, 0.99, 1.05), highlight_tint: Color::rgb(1.01, 1.0, 0.98), temperature: -0.04, ..Default::default() }
}

fn blend(a: &PostProcess, b: &PostProcess, t: f32, scale: f32) -> PostProcess {
    let c = |x: Color, y: Color| Color::rgb(lerp(x.r, y.r, t), lerp(x.g, y.g, t), lerp(x.b, y.b, t));
    PostProcess {
        exposure: a.exposure.powf(1.0 - t) * b.exposure.powf(t),
        bloom: lerp(a.bloom, b.bloom, t),
        vignette: lerp(a.vignette, b.vignette, t),
        saturation: lerp(a.saturation, b.saturation, t),
        contrast: lerp(a.contrast, b.contrast, t),
        taa: true,
        sharpen: lerp(a.sharpen, b.sharpen, t),
        shadow_tint: c(a.shadow_tint, b.shadow_tint),
        highlight_tint: c(a.highlight_tint, b.highlight_tint),
        temperature: lerp(a.temperature, b.temperature, t),
        grain: lerp(a.grain, b.grain, t),
        render_scale: scale,
    }
}
