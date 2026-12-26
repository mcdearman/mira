//! The game itself: what the keys do, the door, walking from one space to the other, the
//! chart desk, and going from one world to the next.

use std::sync::mpsc::{channel, Receiver};

use mira::{
    audio::{Audio, Playback, VoiceId},
    glam::{Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{Palette, Particles, Passage, Shifted, Space, Surface, Within},
};

use crate::{
    camera::Orbit,
    case, country,
    door::{Comer, Door},
    globe::{Frame, Spot},
    grass,
    hall::{self, Hall},
    hud::Words,
    land::{Land, Pad},
    mask::Mask,
    motion::{self, Ground, Traveller, Wish},
    noise::{lerp, smoothstep},
    sound::{self, Sounds, LANDS, VOYAGE},
    strew,
    stuff::{RawStuffs, Stuffs},
    tour::Tour,
    traveller::{self, Figure},
    wading::{self, Wading},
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
    /// To jump, this moment; and up or down on the pack while a key is held.
    pub leap: bool,
    pub rise: f32,
    /// To have the ship come.
    pub call: bool,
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
    door: Door,
    /// How high the low ground about one lies over the round of the planet, how far over the scene's nought the
    /// haze lies for it, and when that is looked at again.
    lowland: f32,
    hazes: f32,
    sampled: f32,
    voyage: Voyage,
    /// What the desk shows.
    pub choice: Choice,
    pub charting: bool,
    pub here: Standing,
    sounds: Sounds,
    loops: [Loop; 8],
    /// Where the orrery has turned to, and how fast it goes.
    spin: f32,
    rate: f32,
    clock: f32,
    title: f32,
    hinted: f32,
    steps: u32,
    /// Whether the pack was lit a moment ago.
    burning: bool,
    /// Seconds flown so far.
    flown: f32,
    /// How much the eye is used to the hall's light, from 0 out of doors.
    used: f32,
    globe: f32,
    /// Something to say for some seconds.
    says: (&'static str, f32),
    pub tour: Option<Tour>,
    /// Nothing is written on the screen.
    pub quiet: bool,
    pub detail: u32,
    pub figures: bool,
    pace: Pace,
    /// What the ship itself is measured from, and what moves things from there into the scene:
    /// nothing, while the scene is measured from the ship.
    ship: Frame,
    moor: Mat4,
    by_ship: bool,
    /// The ship has been called, and comes.
    coming: Option<Coming>,
    wading: Wading,
}

/// The ship on its way to one who has called it.
struct Coming {
    t: f32,
    /// How it will stand, the ground pressed level for it, and the grass about it once that has been grown.
    frame: Frame,
    land: Land,
    meadow: Option<std::sync::mpsc::Receiver<grass::Meadow>>,
    came: bool,
}

/// How far from what the scene is measured from one may go before it is measured from somewhere
/// nearer, and how near the ship before it is measured from there again.
const LONG: f32 = 4000.0;
const HOMEWARD: f32 = 2500.0;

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
    /// The scale one has asked for, whatever it costs.
    held: Option<f32>,
}

/// The mist of light outside the door, and the light it sheds.
struct Between;
impl Component for Between {}
struct BetweenLight;
impl Component for BetweenLight {}

/// What is made on other threads before the game can begin.
pub struct Making {
    raw: Receiver<(RawStuffs, Made, Sounds, Mask)>,
    then: Option<(Receiver<(mira::render::RoomLight, Figure)>, Box<Waiting>)>,
    pub tour: Option<Tour>,
    detail: u32,
}

struct Waiting {
    stuffs: Stuffs,
    hall: std::sync::Arc<Hall>,
    made: Made,
    sounds: Sounds,
    mask: Mask,
}

impl Making {
    pub fn begin(choice: Choice, detail: u32, tour: Option<Tour>) -> Self {
        let (send, raw) = channel();
        std::thread::spawn(move || {
            let mask = std::thread::spawn(move || Mask::make(detail / 2));
            let stuffs = RawStuffs::make(detail);
            let sounds = Sounds::make();
            let made = Made::new(choice, detail);
            let _ = send.send((stuffs, made, sounds, mask.join().expect("the mask's thread stopped")));
        });
        Self { raw, then: None, tour, detail }
    }
}

/// Brings in what the other threads have made, and begins the game when it is all there.
pub fn make(world: &mut World) {
    let Some(mut making) = world.remove_resource::<Making>() else { return };
    if making.then.is_none() {
        if let Ok((raw, made, sounds, mask)) = making.raw.try_recv() {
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
            making.then = Some((receive, Box::new(Waiting { stuffs, hall, made, sounds, mask })));
        }
        world.insert_resource(making);
        return;
    }
    let ready = making.then.as_ref().unwrap().0.try_recv();
    let Ok((light, figure)) = ready else {
        world.insert_resource(making);
        return;
    };
    let Waiting { stuffs, hall, made, sounds, mask } = *making.then.take().unwrap().1;
    let mut hall = hall;
    // The other thread lets go of it a moment after it has sent.
    let hall = loop {
        match std::sync::Arc::try_unwrap(hall) {
            Ok(hall) => break hall,
            Err(shared) => hall = shared,
        }
        std::thread::yield_now();
    };
    world.insert_resource(light);
    // What stands on the ground, and goes with the ship wherever it comes down.
    let before: std::collections::HashSet<Entity> = world.query::<Entity>().iter().collect();
    world.resource_scope_all(|commands, meshes, images| {
        case::build(commands, meshes, &stuffs);
        mask.stand(commands, meshes, images, &stuffs);
    });
    let moored: Vec<(Entity, Transform)> = {
        let q = world.query::<(Entity, &Transform, Option<&Parent>, Option<&case::Leaf>)>();
        q.iter().filter(|(e, _, parent, leaf)| !before.contains(e) && parent.is_none() && leaf.is_none()).map(|(e, at, ..)| (e, *at)).collect()
    };
    world.with_commands(|commands| {
        for (e, at) in moored {
            commands.entity(e).insert(case::Moored(at));
        }
    });
    let (palette, here, meadow) = world.resource_scope_all(|commands, meshes, images| {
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
    grass::grow(world, meadow);
    world.insert_resource(here.post);
    let audio = world.resource::<Audio>();
    let quiet = |s: &mira::audio::Sound, audio: &Audio| Loop { voice: audio.play_with(s, Playback { looping: true, volume: 0.0, ..Default::default() }), loud: 0.0 };
    let loops = [quiet(&sounds.wind, audio), quiet(&sounds.howl, audio), quiet(&sounds.water, audio), quiet(&sounds.birds, audio), quiet(&sounds.hum, audio), quiet(&sounds.jets, audio), quiet(&sounds.rush, audio), quiet(&sounds.gush, audio)];
    let start = Vec3::new(2.9, here.country.here().height(Vec2::new(2.9, 7.4)), 7.4);
    let facing = (0.0f32 - 2.9).atan2(-1.2 - 7.4);
    let ship = here.country.frame;
    let game = Game {
        who: Traveller::new(start, facing),
        palette,
        space: Space::Outside,
        orbit: Orbit::new(facing),
        door: Door::default(),
        lowland: 0.0,
        hazes: 0.0,
        sampled: 0.0,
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
        burning: false,
        flown: 0.0,
        used: 0.0,
        globe: 1.0,
        says: ("", 0.0),
        quiet: making.tour.is_some(),
        tour: making.tour.take(),
        detail: making.detail,
        figures: false,
        pace: Pace::default(),
        ship,
        moor: Mat4::IDENTITY,
        by_ship: true,
        coming: None,
        wading: Wading::default(),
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
        asked.leap = now(KeyCode::Space);
        asked.rise = on(KeyCode::Space) - on(KeyCode::KeyC).max(on(KeyCode::ControlLeft));
    }
    asked.run = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    asked.act = now(KeyCode::KeyE) || now(KeyCode::Enter);
    asked.back = now(KeyCode::KeyQ) || now(KeyCode::Backspace);
    asked.eyes = now(KeyCode::KeyV);
    asked.call = now(KeyCode::KeyR);
    asked
}

pub fn play(world: &mut World) {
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
        if world.resource::<ButtonInput<KeyCode>>().just_pressed(KeyCode::F4) {
            // As it sees fit, then always sharp, then always quick.
            game.pace.held = match game.pace.held {
                None => Some(1.0),
                Some(s) if s > 0.75 => Some(0.5),
                Some(_) => None,
            };
            game.figures = true;
        }
        game.tick(world, dt, asked);
        game.show(world, dt, None);
        game.steady(world);
    }
    world.insert_resource(game);
}

impl Game {
    /// The highest floor at a place that is no more than a step above a height.
    fn floor(&self, p: Vec2, y: f32) -> f32 {
        let outside = |p: Vec2| {
            let land = self.here.country.here().height(p);
            let mut best = if self.by_ship && case::on_plinth(p) { case::SILL } else { land };
            let most = y + motion::STEP;
            if self.by_ship && case::under_top(p) && case::TOP <= most {
                best = best.max(case::TOP);
            }
            for block in &self.here.country.blocks {
                if let Some(top) = block.over(p).filter(|top| *top <= most) {
                    best = best.max(top);
                }
            }
            best
        };
        match self.space {
            // Past the sill is the world again.
            Space::Room => if p.y > 0.0 && !case::on_plinth(p) { outside(p) } else if p.y > -3.5 { case::SILL } else { hall::floor(p, y) },
            Space::Outside => outside(p),
        }
    }

    /// How high the water stands at a place out of doors, where there is some over the ground.
    fn water(&self, p: Vec2) -> Option<f32> {
        let here = self.here.country.here();
        here.water(p).filter(|water| *water > here.height(p) + 0.01)
    }

    /// One who makes for the desk and would run into the end of a rail beside the causeway is
    /// led a little aside, as anyone who looked would go.
    fn guided(&self, wish: Vec2) -> Vec2 {
        let p = self.who.at;
        let toward = -wish.y;
        if self.space != Space::Room || p.y > 1.0 || toward < wish.x.abs() * 1.5 || p.x.abs() > 3.2 || !(-9.2..-3.6).contains(&p.z) {
            return wish;
        }
        Vec2::new(wish.x * 0.5 - (p.x * 1.2).clamp(-0.8, 0.8) * toward, wish.y)
    }

    /// How far from what stands in the way a place is for one whose feet are at a height, less
    /// than nought within it.
    fn free(&self, p: Vec2, y: f32) -> f32 {
        const BODY: f32 = 0.27;
        let land = self.here.country.here();
        // In the opening of the door, whichever space it is in, there are only its jambs.
        let gate = self.by_ship && p.x.abs() < case::WIDTH * 0.5 && p.y > -0.5 && p.y < 0.4 && y < 1.0;
        let open = self.door.passable();
        if self.space == Space::Room {
            let shut = if open { 9.0 } else { -0.42 - p.y };
            return (-hall::bump(p, y)).min(shut);
        }
        let mut free = if gate && open {
            (case::WIDTH * 0.5 - 0.31 - p.x.abs()).max(p.y - 0.36)
        } else if !self.by_ship || y + motion::STEP >= case::TOP {
            9.0
        } else {
            self.round_the_case(p) - BODY
        };
        for block in &self.here.country.blocks {
            // Low enough to step on, it is a floor.
            if block.over(p).unwrap_or(block.top) > y + motion::STEP {
                free = free.min(block.free(Vec3::new(p.x, y, p.y), BODY, 1.75));
            }
        }
        // Not up what is too steep.
        let e = 0.35;
        let slope = Vec2::new(land.height(p + Vec2::X * e) - land.height(p - Vec2::X * e), land.height(p + Vec2::Y * e) - land.height(p - Vec2::Y * e)).length() / (2.0 * e);
        let slope = if y > land.height(p) + 0.6 { 0.0 } else { slope };
        free.min((2.2 - slope) * 0.3)
    }

    /// The same for the middle of a body in the air.
    fn clear(&self, middle: Vec3) -> f32 {
        const BODY: f32 = 0.27;
        let (p, foot) = (Vec2::new(middle.x, middle.z), middle.y - 0.95);
        let open = self.door.passable();
        if self.space == Space::Room {
            if p.y > -0.6 && open {
                return (case::WIDTH * 0.5 - 0.31 - p.x.abs()).min(case::SILL + case::TALL - 0.1 - foot - 1.75).max(p.y - 0.4);
            }
            return hall::solid(middle).min(if open { 9.0 } else { -0.42 - p.y });
        }
        let gate = self.by_ship && p.x.abs() < case::WIDTH * 0.5 && p.y > -0.5 && p.y < 0.4 && foot < 0.9;
        // Land that is higher than a step is a wall, or a slope to be borne up by.
        let land = self.here.country.here();
        let into = foot + motion::STEP - land.height(p);
        let land = if into < 0.0 {
            let e = 0.5;
            let slope = Vec2::new(land.height(p + Vec2::X * e) - land.height(p - Vec2::X * e), land.height(p + Vec2::Y * e) - land.height(p - Vec2::Y * e)) / (2.0 * e);
            into / (1.0 + slope.length_squared()).sqrt()
        } else {
            into
        };
        let mut free = if !self.by_ship {
            9.0
        } else if gate && open {
            (case::WIDTH * 0.5 - 0.31 - p.x.abs()).max(p.y - 0.36)
        } else { (self.round_the_case(p) - BODY).max(foot - case::TOP + 0.02) };
        for block in &self.here.country.blocks {
            if block.at.distance_squared(p) < (block.wide + 1.0).powi(2) {
                let top = block.over(p).unwrap_or(block.top);
                free = free.min(crate::worlds::Block { top, ..*block }.free(Vec3::new(p.x, foot + 0.02, p.y), BODY, 1.75));
            }
        }
        free.min(land)
    }

    /// How far a place is from the case and its door. The door gives way to one who is in a
    /// hurry: only someone who stands or strolls is held off by it.
    fn round_the_case(&self, p: Vec2) -> f32 {
        if self.who.velocity.length() > 2.0 && self.door.turned > 0.02 { case::bump(p, 0.0) } else { case::bump(p, self.door.turned) }
    }

    /// The traveller as the door sees them.
    fn comer(&self) -> Option<Comer> {
        self.by_ship.then(|| Comer { at: self.who.at, going: Vec3::new(self.who.velocity.x, self.who.climb, self.who.velocity.y), within: self.space == Space::Room })
    }

    pub fn away(&self) -> bool {
        matches!(self.voyage, Voyage::Yes { .. })
    }

    /// How open the door is, 0 to 1.
    pub fn open(&self) -> f32 {
        (self.door.turned / case::WIDE).min(1.0)
    }

    /// Where one is, from the ship.
    fn off_ship(&self) -> Vec3 {
        if self.by_ship { self.who.at } else { self.moor.inverse().transform_point3(self.who.at) }
    }

    /// Goes on with the country about one, wherever one goes.
    fn roam(&mut self, world: &mut World, dt: f32, call: bool) {
        if self.away() {
            return;
        }
        if self.space == Space::Outside {
            let far = self.who.at.with_y(0.0).length();
            if !self.by_ship && self.off_ship().length() < HOMEWARD {
                self.measure_from(world, self.ship);
            } else if far > LONG {
                // Whole steps of the grass, so that it grows on where it grew.
                let to = Vec2::new((self.who.at.x / 32.0).round(), (self.who.at.z / 32.0).round()) * 32.0;
                let frame = self.here.country.frame.gone(&self.here.country.land.globe, to);
                self.measure_from(world, frame);
            }
        }
        self.come(world, dt, call);
        self.haze(world, dt);
        let eye = if self.space == Space::Outside { self.who.at + Vec3::Y * 1.6 } else { hall::lookout() };
        let speed = if self.space == Space::Outside { self.who.velocity.length().max(self.who.climb.abs()) } else { 0.0 };
        if let Some(meadow) = self.here.country.follow(world, eye, speed, dt) {
            grass::grow(world, Some(meadow));
        }
    }

    /// Measures the scene from somewhere else. Nothing is seen of it.
    fn measure_from(&mut self, world: &mut World, frame: Frame) {
        let by = self.here.country.reframe(world, frame);
        grass::carry(world, by, self.here.country.gone());
        self.who.shift(by);
        self.wading.shift(by);
        self.orbit.shift(by);
        self.by_ship = frame == self.ship;
        self.moor = if self.by_ship { Mat4::IDENTITY } else { country::shift(&self.ship, &frame) };
        self.orbit.alone = !self.by_ship;
        let moor = moved_by(self.moor);
        let mut q = world.query::<(&mut Transform, &case::Moored)>();
        q.iter_mut().for_each(|(mut at, home)| *at = moor(home.0));
        world.resource_mut::<Particles>().shift(by);
        world.insert_resource(Shifted(Some(by)));
        world.insert_resource(self.here.country.values());
        // The sun is where it was over the planet.
        let turn = Quat::from_mat4(&by);
        let ahead = turn * Vec3::Z;
        world.resource_mut::<Environment>().turn(ahead.x.atan2(ahead.z));
        let mut q = world.query::<(&mut Transform, &DirectionalLight)>();
        q.iter_mut().for_each(|(mut at, _)| at.rotation = turn * at.rotation);
    }

    /// The haze lies on the low ground of wherever one is, and not as high as where one stands.
    fn haze(&mut self, world: &mut World, dt: f32) {
        self.sampled -= dt;
        if self.sampled <= 0.0 {
            self.sampled = 0.6;
            let here = self.here.country.here();
            let (land, globe) = (&here.land, &here.land.globe);
            let (spot, _) = here.frame.under(globe, self.who.at);
            let lowest = (0..18).map(|k| {
                let by = mira::glam::DVec2::from_angle(k as f64 * 2.4) * 700.0 * (k as f64 + 1.0).sqrt();
                let stand = land.stand(globe.beside(spot, by), 60.0);
                stand.water.unwrap_or(f32::MIN).max(stand.high)
            });
            let lowest = lowest.fold(f32::MAX, f32::min);
            // By the first landing place it lies where it was put by hand.
            let known = smoothstep(9000.0, 3000.0, globe.apart(spot, crate::land::HOME) as f32);
            self.lowland = lerp(lowest, 0.0, known);
        }
        let high = (self.here.country.frame.at.length() - self.here.country.land.globe.radius) as f32;
        let want = self.lowland - high;
        // At once where one has been put somewhere else.
        self.hazes = if (want - self.hazes).abs() > 400.0 { want } else { self.hazes + (want - self.hazes) * (1.0 - (-0.5 * dt).exp()) };
        world.resource_mut::<Fog>().base_height = self.here.fog_base + self.hazes;
    }

    /// Measures the scene from any spot of the planet, for the tour.
    pub fn look_from(&mut self, world: &mut World, spot: Spot) {
        let globe = self.here.country.land.globe;
        let high = self.here.country.land.height(spot, 0.0) as f64;
        self.measure_from(world, Frame::standing(&globe, spot, high, 0.0));
    }

    /// The ship comes to one who calls it, to level ground near by.
    fn come(&mut self, world: &mut World, dt: f32, call: bool) {
        if call && self.coming.is_none() && self.space == Space::Outside && self.off_ship().length() > 14.0 {
            let country = &self.here.country;
            let (spot, _) = country.frame.under(&country.land.globe, self.who.at);
            // By the chart's own ways: ahead of where they look.
            let near = country.frame.chart(&country.land.globe, Vec2::new(self.who.at.x, self.who.at.z));
            let ahead = self.orbit.way();
            let ahead = (near.x * ahead.x as f64 + near.y * ahead.z as f64).as_vec2();
            match strew::level_ground(&country.land, spot, 8.0, ahead) {
                Some((spot, high)) => {
                    world.resource::<Audio>().play_with(&self.sounds.comes, Playback { volume: 0.8, ..Default::default() });
                    let (land, globe) = (country.land, country.land.globe);
                    let level = Frame::standing(&globe, spot, high as f64, 0.0);
                    let to = level.to_scene(country.frame.to_planet(self.who.at));
                    // The door is before the middle of the case, and faces whoever called.
                    let heading = to.x.atan2(to.z);
                    let frame = Frame::standing(&globe, spot, high as f64, heading);
                    let land = land.with_pad(Some(Pad { spot, high, heading: heading as f32 }));
                    let meadow = country.grassy().then(|| {
                        let (send, coming) = std::sync::mpsc::channel();
                        std::thread::spawn(move || send.send(grass::Meadow::about(&land, &frame, Vec2::ZERO, Vec2::ZERO)));
                        coming
                    });
                    self.coming = Some(Coming { t: 0.0, frame, land, meadow, came: false });
                }
                None => self.says = ("There is nowhere level for the ship to stand here", 4.0),
            }
        }
        let Some(coming) = &mut self.coming else { return };
        coming.t += dt;
        let t = coming.t;
        if t > sound::COMES - 0.15 && !coming.came {
            coming.came = true;
            let (frame, land, meadow) = (coming.frame, coming.land, coming.meadow.take());
            self.set_down(world, frame, land, meadow.and_then(|meadow| meadow.try_recv().ok()));
        }
        if t > sound::COMES + 1.6 {
            self.coming = None;
        }
    }

    /// Stands the ship somewhere, on land pressed level for it, with the grass that was grown for that.
    fn set_down(&mut self, world: &mut World, frame: Frame, land: Land, meadow: Option<grass::Meadow>) {
        self.here.country.press(world, land);
        self.ship = frame;
        self.door = Door::default();
        self.measure_from(world, frame);
        if let Some(meadow) = meadow {
            self.here.country.has_grown(Vec2::ZERO);
            grass::grow(world, Some(meadow));
        }
        self.orbit.shake = 0.35;
        // What it blows off the ground.
        let particles = world.resource_mut::<Particles>();
        for k in 0..70 {
            let way = Vec2::from_angle(k as f32 * 2.4);
            let (a, b) = (particles.random(), particles.random());
            let puff = particles.puff(Vec3::new(way.x * 1.3, 0.1, way.y * 1.3 - case::DEPTH * 0.5), Vec3::new(way.x, 0.12 + 0.2 * a, way.y) * (1.6 + 2.6 * b));
            particles.emit(mira::render::Particle { life: 1.0 + b * 1.4, size: 0.16 + 0.14 * a, spread: 5.0, color: Vec3::splat(0.6), opacity: 0.1, rise: 0.08, drag: 2.0, ..puff });
        }
    }

    fn at_the_desk(&self) -> bool {
        self.space == Space::Room && self.who.afoot() && Vec2::new(self.who.at.x - hall::PLATFORM.x, self.who.at.z - hall::PLATFORM.z).length() < 1.5
    }

    fn by_the_door(&self) -> bool {
        let p = Vec2::new(self.who.at.x, self.who.at.z);
        self.by_ship && p.distance(Vec2::new(0.0, 0.0)) < if self.space == Space::Room { 3.4 } else { 3.1 } && (self.space == Space::Room || p.y > 0.0)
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
        let was = self.door.turned;
        let comer = self.comer().filter(|_| !self.away());
        self.door.step(dt, comer.unwrap_or(Comer { at: Vec3::Y * 1e4, going: Vec3::ZERO, within: false }), near, !self.away());
        let audio = world.resource::<Audio>();
        let ear = self.ear(Vec3::new(0.0, 1.4, 0.0));
        if was < 0.02 && self.door.turned >= 0.02 {
            audio.play_with(&self.sounds.opens, Playback { volume: ear.0 * 0.8, pan: ear.1, ..Default::default() });
        } else if was >= 0.75 && self.door.turned < 0.75 {
            audio.play_with(&self.sounds.shuts, Playback { volume: ear.0 * 0.8, pan: ear.1, ..Default::default() });
        }

        // Walking.
        let ahead = Vec2::new(self.orbit.yaw.sin(), self.orbit.yaw.cos());
        let right = Vec2::new(-ahead.y, ahead.x);
        let go = if self.charting { Vec2::ZERO } else { ahead * asked.go.y + right * asked.go.x };
        let mut go = if self.who.afoot() { self.guided(go) } else { go };
        // One who makes for the open door is led in through the middle of it.
        let mut in_at = false;
        if let Some(comer) = comer.filter(|comer| go.y * comer.going.z > 0.0 && self.door.turned > 0.02) {
            let led = comer.led(self.who.flying());
            in_at = comer.arrives().is_some_and(|(t, _)| t < 1.6);
            if self.who.afoot() {
                go = (go + Vec2::X * (led.x * 0.08).clamp(-0.5, 0.5)).clamp_length_max(1.0);
            } else if self.who.flying() {
                self.who.velocity.x += led.x * dt;
                self.who.climb += led.y * dt;
            }
        }
        let wish = Wish { in_at, go, run: asked.run, leap: asked.leap && !self.charting, rise: if self.charting { 0.0 } else { asked.rise } };
        let before = self.who.at;
        let mut who = std::mem::replace(&mut self.who, Traveller::new(Vec3::ZERO, 0.0));
        let room = self.space == Space::Room;
        let place = Ground { floor: &|p, y| self.floor(p, y), free: &|p, y| self.free(p, y), clear: &|p| self.clear(p), tread: &|p, y| if room && p.y < -4.0 { hall::tread(p, y) } else { None }, water: &|p| if room { None } else { self.water(p) } };
        let falls = who.step(dt, wish, &place);
        let lit = who.flying() && !self.burning;
        self.burning = who.flying();
        self.flown += if self.burning { dt } else { 0.0 };
        self.who = who;
        if lit {
            world.resource::<Audio>().play_with(&self.sounds.lights, Playback { volume: 0.75, ..Default::default() });
        }
        let passage = self.passage(world);
        self.space = passage.follow(self.space, before + Vec3::Y, self.who.at + Vec3::Y);
        for fall in falls {
            self.footfall(world, fall);
        }
        // They look where the camera does, as far as a neck turns.
        let turn = |from: f32, to: f32| (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let aside = turn(self.who.facing, self.orbit.yaw);
        self.who.gaze = if self.charting { Vec2::new(0.0, 0.08) } else if aside.abs() < 1.9 { Vec2::new(aside, self.orbit.pitch * 0.7) } else { Vec2::ZERO };

        self.roam(world, dt, asked.call);
        self.weather(world, dt);
        self.blast(world, dt);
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
                self.door.held = true;
                self.door.wanted = !self.door.wanted;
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
        self.door.wanted = false;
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
        world.resource_scope_all(|_, meshes, images| last.give_back(meshes, images));
        grass::grow(world, meadow);
        *world.resource_mut::<Particles>() = Particles::default();
        // The ship is where this world is measured from.
        self.ship = self.here.country.frame;
        self.coming = None;
        self.measure_from(world, self.ship);
    }

    fn passage(&self, world: &World) -> Passage {
        let home = case::passage();
        Passage { leaf: self.door.turned, sill: self.moor.transform_point3(home.sill), outward: self.moor.transform_vector3(home.outward).with_y(0.0).normalize(), ..*world.resource::<Passage>() }
    }

    /// How loud something is where the camera is, and in which ear.
    fn ear(&self, at: Vec3) -> (f32, f32) {
        let to = self.moor.transform_point3(at) - self.who.at - Vec3::Y * 1.5;
        let right = self.orbit.way().cross(Vec3::Y).normalize_or(Vec3::X);
        let away = to.length();
        ((1.0 / (1.0 + (away / 5.0).powi(2))).max(0.02), to.normalize_or_zero().dot(right) * smoothstep(0.5, 3.0, away) * 0.7)
    }

    fn underfoot(&self) -> Underfoot {
        let p = Vec2::new(self.who.at.x, self.who.at.z);
        match self.space {
            Space::Room => Underfoot::Deck,
            Space::Outside if self.by_ship && case::on_plinth(p) => Underfoot::Stone,
            Space::Outside => self.here.underfoot,
        }
    }

    fn footfall(&mut self, world: &mut World, fall: motion::Footfall) {
        self.steps += 1;
        let under = self.underfoot();
        let which = crate::noise::mix(self.steps);
        if self.space == Space::Outside && self.wading.footfall(world, &fall, self.water(Vec2::new(fall.at.x, fall.at.z)), &self.sounds, which) {
            if fall.landing {
                self.orbit.knock(fall.hard * 0.5);
            }
            return;
        }
        if fall.landing {
            world.resource::<Audio>().play_with(&self.sounds.lands, Playback { volume: (fall.hard * 0.55).min(0.9), pitch: 1.1 - 0.12 * fall.hard, ..Default::default() });
            self.orbit.knock(fall.hard);
        }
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

    /// What the jets blow off the ground beneath them, and leave behind in the air.
    fn blast(&mut self, world: &mut World, dt: f32) {
        let burns = self.who.thrust;
        if burns < 0.05 {
            return;
        }
        let at = self.who.at;
        let p = Vec2::new(at.x, at.z);
        let floor = self.floor(p, at.y);
        let room = self.space == Space::Room;
        let wet = !room && self.water(p).is_some_and(|water| water > floor);
        let floor = if wet { self.water(p).unwrap_or(floor) } else { floor };
        if wet {
            wading::jets(world, at, floor, burns * smoothstep(6.0, 0.8, at.y + 0.5 - floor), dt);
        }
        let high = at.y + 0.5 - floor;
        let (color, much) = match self.underfoot() {
            _ if room => (Vec3::splat(0.5), 0.25),
            // Off water it is spray: see `wading.rs`.
            _ if wet => (Vec3::splat(0.8), 0.0),
            Underfoot::Sand => (Vec3::new(0.5, 0.34, 0.2), 1.0),
            Underfoot::Snow => (Vec3::new(0.85, 0.9, 0.95), 1.0),
            Underfoot::Grass => (Vec3::new(0.42, 0.44, 0.3), 0.35),
            _ => (Vec3::splat(0.45), 0.5),
        };
        let blown = burns * much * smoothstep(5.0, 0.8, high);
        let particles = world.resource_mut::<Particles>();
        if particles.random() < blown * dt * 46.0 {
            // Out along the ground, all round.
            let turn = particles.random() * std::f32::consts::TAU;
            let (sin, cos) = turn.sin_cos();
            let (a, b) = (particles.random(), particles.random());
            let puff = particles.puff(Vec3::new(at.x + sin * 0.35, floor + 0.08, at.z + cos * 0.35), Vec3::new(sin, 0.1 + 0.2 * a, cos) * (2.2 + 2.6 * b));
            particles.emit(mira::render::Particle { life: 0.9 + b * 0.9, size: 0.12 + 0.1 * a, spread: 5.0, color, opacity: 0.12 * blown.min(1.0), rise: 0.12, drag: 2.4, in_room: room, ..puff });
        }
        // A thread of vapour.
        if particles.random() < burns * dt * 14.0 {
            let side = if particles.random() < 0.5 { 0.205 } else { -0.205 };
            let turn = Quat::from_rotation_y(self.who.facing);
            let from = at + turn * Vec3::new(side, 0.25, -0.45);
            let s = particles.random();
            let puff = particles.puff(from, Vec3::new(self.who.velocity.x, self.who.climb - 3.0, self.who.velocity.y) * 0.45);
            particles.emit(mira::render::Particle { life: 0.8 + s * 0.7, size: 0.05, spread: 5.0, color: Vec3::splat(0.75), opacity: 0.05, rise: 0.3, drag: 1.6, in_room: room, ..puff });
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
        let land = self.here.country.here();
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
            if self.by_ship && case::bump(p, 0.0) < 0.3 {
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
        let away = self.off_ship().with_y(0.0).length();
        let through = 0.06 + 0.94 * self.open();
        let quiet = 1.0 - smoothstep(0.0, 0.5, self.mist());
        let (out, within) = match self.space {
            Space::Outside => (1.0, through * 0.5 / (1.0 + (away / 3.0).powi(2))),
            Space::Room => (through / (1.0 + (away / 4.0).powi(2)) * quiet, 1.0),
        };
        let v = self.here.voice;
        let gust = 0.8 + 0.2 * (self.clock * 0.23).sin();
        let wants = [v.wind * 0.5 * out * gust, v.howl * 0.4 * out, v.water * 0.42 * out, v.birds * 0.75 * out, within * 0.55 * (1.0 - 0.5 * self.way_on()), 0.0, 0.0];
        let audio = world.resource::<Audio>();
        for (l, want) in self.loops.iter_mut().zip(wants).take(5) {
            l.loud += (want - l.loud) * (1.0 - (-3.0 * dt).exp());
            audio.set_volume(l.voice, l.loud, 0.0);
        }
        // The jets answer at once, and are pitched by how hard they burn; the air goes by speed.
        let (burns, speed) = (self.who.thrust, Vec3::new(self.who.velocity.x, self.who.climb, self.who.velocity.y).length());
        let blows = if self.who.afoot() { 0.0 } else { (speed / 15.0).powi(2).min(1.2) };
        // And where the jets strike water it roars.
        let p = Vec2::new(self.who.at.x, self.who.at.z);
        let gushes = if self.space == Space::Outside { self.water(p).map_or(0.0, |water| burns * smoothstep(4.5, 0.4, self.who.at.y - water)) } else { 0.0 };
        for (l, loud, pitch, quick) in [(7, gushes * 0.8, 0.85 + 0.3 * gushes, 6.0), (5, burns.powf(1.2) * 0.85, 0.72 + 0.5 * burns, 14.0), (6, blows * 0.5, 0.7 + 0.35 * blows, 5.0f32)] {
            let l = &mut self.loops[l];
            l.loud += (loud - l.loud) * (1.0 - (-quick * dt).exp());
            audio.set_volume(l.voice, l.loud, 0.0);
            audio.set_pitch(l.voice, pitch);
        }
    }

    /// Puts all of it on the screen. `photo` is a camera to see it by other than the game's.
    pub fn show(&mut self, world: &mut World, dt: f32, photo: Option<(Transform, Space, f32)>) {
        let pose = self.who.pose(dt);
        let stands = self.who.stands();
        let (eyes, lamp) = (self.who.eyes(&pose), self.who.on(&pose, motion::CHEST, traveller::LANTERN + Vec3::new(0.0, 0.0, -0.05)));
        self.wading.touch(world, &mut self.who, &pose, &self.here.country.here(), &self.sounds, self.space == Space::Outside, dt);
        *self.palette.lock().unwrap_or_else(|p| p.into_inner()) = pose;
        let passage = self.passage(world);
        let head = self.who.at + Vec3::Y * 1.5;
        let mut orbit = std::mem::replace(&mut self.orbit, Orbit::new(0.0));
        let away = if self.who.flying() { 0.5 + 1.8 * smoothstep(4.0, 16.0, self.who.velocity.length()) } else { 0.0 };
        orbit.back += (away - orbit.back) * (1.0 - (-1.8 * dt).exp());
        let mut camera = orbit.place(dt, head, eyes, self.space, &passage, &{
            let (land, by_ship) = (self.here.country.here(), self.by_ship);
            move |p| if by_ship && case::on_plinth(p) { case::SILL } else { land.height(p).max(land.water(p).unwrap_or(f32::MIN)) }
        });
        orbit.shake *= (-3.2 * dt).exp();
        let (way, shake) = (self.way_on(), orbit.shake);
        let wobble = |k: f32| (self.clock * k).sin() * 0.6 + (self.clock * k * 1.73 + 1.0).sin() * 0.4;
        let much = 0.0022 * way + 0.012 * shake;
        camera.rotation *= Quat::from_euler(EulerRot::YXZ, wobble(7.3) * much, wobble(9.1) * much, wobble(5.7) * much * 0.7);
        self.orbit = orbit;
        let mut eye = self.orbit.space;
        let hurry = smoothstep(6.0, 16.0, self.who.velocity.length());
        let mut fov = lerp(52.0, 62.0, if self.orbit.first { 1.0 } else { 0.0 }) + 9.0 * hurry;
        if let Some((at, space, wide)) = photo {
            (camera, eye, fov) = (at, space, wide);
        }

        // The eye grows used to the hall's lamps, and to daylight again.
        // In the lookout there is some of both.
        let want = if eye == Space::Room { lerp(0.1, 1.0, smoothstep(2.0, 4.6, camera.translation.distance(hall::lookout()))) } else { 0.0 };
        self.used = if photo.is_some() { want } else { self.used + (want - self.used) * (1.0 - (-2.6 * dt).exp()) };
        *world.resource_mut::<PostProcess>() = blend(&self.here.post, &hall_look(), self.used, world.resource::<PostProcess>().render_scale);
        {
            let p = world.resource_mut::<Passage>();
            (p.sill, p.outward) = (passage.sill, passage.outward);
            p.leaf = self.door.turned;
            p.eye = eye;
            p.lamplight = lerp(1.0, 0.82, way);
            p.daylight = lerp(1.0, 0.35, self.mist());
            p.glow = Vec3::new(1.0, 0.62, 0.34) * 0.5 * self.open();
        }

        let (leaf, first) = (self.door.turned, self.orbit.first && photo.is_none());
        let mut q = world.query::<(&mut Transform, &case::Leaf)>();
        let moor = moved_by(self.moor);
        q.iter_mut().for_each(|(mut at, _)| *at = moor(case::hung(leaf)));
        let mut q = world.query::<(&mut Transform, &traveller::Root)>();
        // Through their own eyes they don't see themselves.
        q.iter_mut().for_each(|(mut at, _)| *at = if first { stands.with_scale(Vec3::splat(1e-4)) } else { stands });
        let space = self.space;
        let body = if self.by_ship { case::body_in(space, self.who.at) } else { space.into() };
        let mut q = world.query::<(&mut Within, &traveller::Bodily)>();
        q.iter_mut().filter(|(within, _)| **within != body).for_each(|(mut within, _)| *within = body);
        let mut q = world.query::<(&mut Transform, &mut Within, &traveller::PackLamp)>();
        q.iter_mut().for_each(|(mut at, mut within, _)| (*at, *within) = (Transform::from_translation(lamp), space.into()));
        let mut q = world.query::<(&mut Transform, &mut Camera)>();
        q.iter_mut().for_each(|(mut at, mut lens)| (*at, lens.fov_y) = (camera, fov.to_radians()));

        let (fire, burns) = (self.who.on(self.palette.lock().unwrap_or_else(|p| p.into_inner()).as_slice(), motion::CHEST, Vec3::new(0.0, 0.42, -0.85)), self.who.burns());
        let mut q = world.query::<(&mut Transform, &mut PointLight, &mut Within, &traveller::Fire)>();
        q.iter_mut().for_each(|(mut at, mut light, mut within, _)| {
            (*at, *within) = (Transform::from_translation(fire), space.into());
            light.intensity = 2.2 * burns;
        });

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
        let below = self.here.choice.globe() as f32;
        let mut q = world.query::<(&mut Transform, &mut Material, &hall::Yonder)>();
        q.iter_mut().for_each(|(mut at, mut look, _)| {
            look.flow = Vec2::new(below, way);
            look.emissive.g = mist;
            at.translation = if mist > 0.0 { hall::lookout() } else { Vec3::Y * -500.0 };
        });
        let mut q = world.query::<(&mut PointLight, &hall::Lit)>();
        q.iter_mut().for_each(|(mut light, lit)| light.intensity = lit.0 * if lit.0 > 20.0 { lerp(1.0, 1.9, way) } else { lerp(1.0, 0.62, way) });
        let mut q = world.query::<(&mut PointLight, &BetweenLight)>();
        // And it shines about the ship as it comes to one.
        let shines = self.coming.as_ref().map_or(0.0, |c| if c.came { smoothstep(1.6, 0.0, c.t - sound::COMES) * 14.0 } else { 0.0 });
        q.iter_mut().for_each(|(mut light, _)| light.intensity = 9.0 * mist + shines);
        let mut q = world.query::<(&mut Transform, &mut Material, &Between)>();
        q.iter_mut().for_each(|(mut at, mut look, _)| {
            look.flow.x = mist;
            // Out of the way when there is none of it.
            at.translation.y = if mist > 0.0 { 1.4 } else { -500.0 };
        });
        self.point_out(world, &camera, fov);
        self.speak(world, dt);
    }

    /// Marks where the ship is on the screen once one has gone some way from it.
    fn point_out(&self, world: &mut World, camera: &Transform, fov: f32) {
        let size = world.get_resource::<mira::window::Window>().map_or(Vec2::new(16.0, 9.0), |window| window.size().as_vec2());
        let ship = self.moor.transform_point3(Vec3::new(0.0, 1.4, -0.7));
        let away = ship.distance(self.who.at);
        let shown = if self.space == Space::Outside && !self.away() && !self.quiet { smoothstep(50.0, 80.0, away) } else { 0.0 };
        let mark = (shown > 0.0).then(|| {
            let d = camera.rotation.inverse() * (ship - camera.translation);
            let tall = (fov.to_radians() * 0.5).tan();
            let wide = tall * size.x / size.y.max(1.0);
            let ahead = (-d.z).max(0.05 * d.length());
            let (x, y) = (d.x / ahead / wide, d.y / ahead / tall);
            // What is behind one is at the side one would turn to.
            let x = if d.z > 0.0 { d.x.signum() * 9.0 } else { x };
            let far = if away < 1000.0 { format!("{:.0} m", (away / 10.0).round() * 10.0) } else { format!("{:.1} km", away / 1000.0) };
            (0.5 + 0.5 * x, 0.5 - 0.5 * y.clamp(-9.0, 9.0), far, shown)
        });
        world.resource_mut::<Words>().ship = mark;
    }

    fn speak(&mut self, world: &mut World, dt: f32) {
        self.says.1 -= dt;
        let away = self.off_ship().with_y(0.0).length();
        let hint = if self.away() || self.quiet {
            ""
        } else if self.says.1 > 0.0 {
            self.says.0
        } else if self.charting {
            "A and D: where    W and S: when    E: go    Q: leave the desk"
        } else if self.at_the_desk() {
            "E: the chart desk"
        } else if self.who.flying() {
            if self.flown < 12.0 { "Space: up    C: down, and land    Shift: faster, and faster" } else { "" }
        } else if self.space == Space::Outside && (150.0..230.0).contains(&away) && self.coming.is_none() {
            "R: the ship comes to you"
        } else if self.clock < 14.0 {
            "W A S D: walk    Shift: run    Space: jump, and hold it to fly    Mouse: look    V: through their eyes"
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
        if let Some(held) = self.pace.held {
            post.render_scale = held;
        } else if self.pace.since > 1.4 {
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
        words.figures = self.figures.then(|| format!("{:.0} frames a second, {:.1} ms, drawn at {:.0}%{}", 1.0 / each, each * 1000.0, scale * 100.0, match self.pace.held { None => ", as it sees fit", Some(s) if s > 0.75 => ", always sharp", Some(_) => ", always quick" }));
    }
}

/// Puts a thing where a move that turns and does not stretch takes it.
fn moved_by(by: Mat4) -> impl Fn(Transform) -> Transform {
    let turn = Quat::from_mat4(&by);
    move |at| Transform { translation: by.transform_point3(at.translation), rotation: turn * at.rotation, ..at }
}

/// How the camera is set for the hall.
fn hall_look() -> PostProcess {
    PostProcess { exposure: 1.9, contrast: 1.33, saturation: 0.95, bloom: 0.036, vignette: 0.32, grain: 0.06, sharpen: 0.3, shadow_tint: Color::rgb(0.96, 0.99, 1.05), highlight_tint: Color::rgb(1.01, 1.0, 0.98), temperature: -0.04, ..Default::default() }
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
