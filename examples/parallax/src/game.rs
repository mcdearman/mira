//! The game itself: what the keys do, the door, walking from one space to the other, the
//! chart desk, and going from one world to the next.

use std::sync::mpsc::{channel, Receiver};

use mira::{
    audio::{Audio, Playback, VoiceId},
    glam::{DVec3, Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{EyeIn, Palette, Particles, Passage, PlanetRadius, Shifted, ShownOn, Space, Surface, ViewTarget, Within},
};

use crate::{
    camera::Orbit,
    case, country,
    door::{Comer, Door},
    fingers::{Button, Does, Fingers},
    globe::{Frame, Spot},
    flight::{Flight, Steer, AIRLESS},
    grass,
    hall::{self, Hall},
    hud::{self, Words},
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
    /// At the desk: the ground, or the space over it.
    pub over: bool,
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
    /// How high the eye is over the scene's nought.
    eye_over: f32,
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
    /// The ship is off the ground.
    flight: Option<Flight>,
    /// Whether it is being flown: the monitor's picture is all one sees, and the keys steer.
    pub helm: bool,
    /// Whether the desk is set for the space over a place, and not its ground.
    pub aloft: bool,
    heaven: Heaven,
}

/// The sky over the ship as it goes round the planet and up and down over it.
struct Heaven {
    /// Toward the sun, from the planet.
    sun: DVec3,
    /// How high the sun stands in the sky that was painted last.
    painted: f32,
    painting: Option<(f32, Receiver<Environment>)>,
    /// The painted sky while the ship is in space, and another one is what lights it.
    ground: Option<Environment>,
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
/// How far one may float from the ship in space.
const LINE: f32 = 70.0;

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

/// The camera of the monitor's picture.
struct Shows;
impl Component for Shows {}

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
        // The monitor's glass, and the camera whose picture it shows.
        let mut glass = Mesh::default();
        glass.push_quad(Vec3::ZERO, Vec3::Z, Vec3::X * hall::SCREEN.x * 0.5, Vec3::Y * hall::SCREEN.y * 0.5);
        let picture = images.add(Image::from_rgba(1, 1, vec![0, 0, 0, 255], true));
        commands.spawn((hall::screen(), Mesh3d(meshes.add(glass)), Material { base_color_texture: Some(picture), emissive: Color::rgb(0.0, 0.0, 0.0), ..Default::default() }, Surface::new("parallax::screen"), Within::Room, NotShadowCaster, hall::Screen));
        commands.spawn((Transform::IDENTITY, Camera { fov_y: 58f32.to_radians(), near: 0.05, active: false, ..Default::default() }, ShownOn(picture), EyeIn(Space::Outside), Shows));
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
    let (sun, sun_level) = (ship.turn * here.sky.sun.as_dvec3(), here.sky.sun.y.asin());
    let game = Game {
        who: Traveller::new(start, facing),
        palette,
        space: Space::Outside,
        orbit: Orbit::new(facing),
        door: Door::default(),
        lowland: 0.0,
        hazes: 0.0,
        sampled: 0.0,
        eye_over: 0.0,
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
        figures: crate::PHONE,
        pace: Pace::default(),
        ship,
        moor: Mat4::IDENTITY,
        by_ship: true,
        coming: None,
        wading: Wading::default(),
        flight: None,
        helm: false,
        aloft: false,
        heaven: Heaven { sun, painted: sun_level, painting: None, ground: None },
    };
    world.resource_mut::<Words>().waiting = None;
    log::info!("all made in {:.0} s, and the game begins", world.resource::<Time>().elapsed_secs());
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
    asked.over = now(KeyCode::KeyF);
    asked
}

/// The same, asked with fingers: the buttons are those for what can be done just now.
fn feel(world: &mut World, game: &mut Game) -> Asked {
    let Some((scale, all)) = hud::measure(world) else { return Asked::default() };
    let button = |does: Does, says: &'static str, across: f32, up: f32, wide: f32| Button { does, says, at: Vec2::new(all.x - across, all.y - up), wide, down: false };
    let mut buttons = vec![];
    if game.away() {
    } else if game.charting {
        // Over the cards.
        buttons.extend([button(Does::Act, "GO", 64.0, 212.0, 40.0), button(Does::Back, "LEAVE", 152.0, 206.0, 32.0)]);
        buttons.extend([button(Does::Over, if game.aloft { "GROUND" } else { "SPACE" }, 236.0, 206.0, 32.0), button(Does::Late, if game.choice.late { "EARLY" } else { "LATE" }, 320.0, 206.0, 32.0)]);
    } else {
        let flies = game.who.flying() || game.flight.is_some();
        buttons.push(button(Does::Up, if flies || game.helm { "UP" } else { "JUMP" }, 72.0, 72.0, 42.0));
        if flies {
            buttons.push(button(Does::Down, "DOWN", 170.0, 60.0, 34.0));
        }
        if game.helm {
            buttons.push(button(Does::Back, "LEAVE", 60.0, 170.0, 32.0));
        } else {
            if game.at_the_desk() {
                buttons.push(button(Does::Act, if game.at_the_monitor() { "FLY" } else { "DESK" }, 160.0, 150.0, 36.0));
            } else if game.far_off() {
                buttons.push(button(Does::Call, "CALL", 160.0, 150.0, 36.0));
            }
            buttons.push(button(Does::Eyes, "VIEW", 60.0, 170.0, 30.0));
        }
    }
    let mut fingers = world.remove_resource::<Fingers>().expect("asked only where there is one");
    fingers.hear(world.resource::<Touches>(), scale, buttons, !game.charting);
    let mut asked = Asked { turn: fingers.turn, act: fingers.pressed(Does::Act), back: fingers.pressed(Does::Back), ..Default::default() };
    if game.charting {
        let within = |p: Vec2, i| {
            let (at, size) = hud::card(i, WORLDS, all);
            p.cmpge(at).all() && p.cmple(at + size).all()
        };
        if let Some(world) = fingers.tapped.and_then(|p| (0..WORLDS).find(|i| within(p, *i))) {
            asked.aside = world as i32 - game.choice.world as i32;
        }
        asked.time = if !fingers.pressed(Does::Late) { 0 } else if game.choice.late { -1 } else { 1 };
        asked.over = fingers.pressed(Does::Over);
    } else {
        (asked.go, asked.run) = (fingers.go, fingers.run);
        asked.leap = fingers.pressed(Does::Up);
        asked.rise = fingers.held(Does::Up) as i32 as f32 - fingers.held(Does::Down) as i32 as f32;
        asked.eyes = fingers.pressed(Does::Eyes);
        asked.call = fingers.pressed(Does::Call);
        // The frame rate, asked for by a tap in the corner where it is written.
        if fingers.tapped.is_some_and(|p| p.cmplt(Vec2::new(240.0, 60.0)).all()) {
            game.figures = !game.figures;
        }
    }
    world.insert_resource(fingers);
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
        let asked = if world.contains_resource::<Fingers>() { feel(world, &mut game) } else { listen(world, &game) };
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
        let flown = self.flight.as_ref().map_or(0.0, |flight| flight.velocity.length() as f32);
        let speed = if self.space == Space::Outside { self.who.velocity.length().max(self.who.climb.abs()) } else { flown };
        let flies = self.flight.as_ref().is_some_and(|flight| !flight.still());
        if let Some(meadow) = self.here.country.follow(world, eye, speed, flies, dt) {
            grass::grow(world, Some(meadow));
        }
        // How high the ground is here, and whether its waters are painted on it.
        world.insert_resource(self.here.country.values());
    }

    /// Measures the scene from somewhere else. Nothing is seen of it.
    fn measure_from(&mut self, world: &mut World, frame: Frame) {
        let by = self.here.country.reframe(world, frame);
        grass::carry(world, by, self.here.country.gone());
        // The hall is where it was, and who is in it.
        if self.space == Space::Outside {
            self.who.shift(by);
            self.wading.shift(by);
            self.orbit.shift(by);
        }
        self.by_ship = frame == self.ship;
        self.moor = if self.by_ship { Mat4::IDENTITY } else { country::shift(&self.ship, &frame) };
        self.orbit.alone = !self.by_ship;
        let moor = moved_by(self.moor);
        let mut q = world.query::<(&mut Transform, &case::Moored)>();
        q.iter_mut().for_each(|(mut at, home)| *at = moor(home.0));
        world.resource_mut::<Particles>().shift(by);
        world.insert_resource(Shifted(Some(by)));
        world.insert_resource(self.here.country.values());
        self.shine(world);
    }

    /// Has the sun stand where it is over the planet, and the painted sky with it.
    fn shine(&mut self, world: &mut World) {
        let sun = (self.here.country.frame.turned() * self.heaven.sun).as_vec3().normalize();
        let sky = world.resource_mut::<Environment>();
        let level = |v: Vec3| v.x.atan2(v.z);
        let by = level(sun) - level(sky.sun_direction);
        if by.abs() > 1e-5 {
            sky.turn(by);
        }
        // From high up the light has not come through the air.
        let high = self.here.country.frame.high(&self.here.country.land.globe) as f32;
        let out = smoothstep(1500.0, 40_000.0, high);
        let (_, painted) = match &self.heaven.ground {
            Some(ground) => ground.sun_light(),
            None => world.resource::<Environment>().sun_light(),
        };
        let light = (painted.color.to_vec3() * painted.intensity).lerp(self.here.sky.sunlight, out);
        let strong = light.max_element().max(1e-6);
        let mut q = world.query::<(&mut Transform, &mut DirectionalLight)>();
        q.iter_mut().for_each(|(mut at, mut lamp)| {
            at.rotation = Transform::IDENTITY.looking_at(-sun, if sun.y.abs() > 0.99 { Vec3::X } else { Vec3::Y }).rotation;
            (lamp.color, lamp.intensity) = (Color::rgb(light.x / strong, light.y / strong, light.z / strong), strong);
        });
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
        // From high up the air is worked out along each line of sight instead: see `air.wgsl`.
        let eye = high + self.eye_over - self.here.country.low();
        let near = (1.0 - smoothstep(1200.0, 5000.0, eye)).powi(2);
        world.resource_mut::<PlanetRadius>().0 = self.here.country.land.globe.radius as f32;
        *world.resource_mut::<Fog>() = Fog { base_height: self.here.fog_base + self.hazes, density: self.here.fog.density * near, ..self.here.fog };
        *world.resource_mut::<VolumetricLight>() = VolumetricLight { density: self.here.shafts.density * near, base_height: self.hazes.min(0.0), enabled: self.here.shafts.enabled && near > 0.01, ..self.here.shafts };
        let far = if eye > 1100.0 { 6.0 * self.here.country.land.globe.radius as f32 } else { 1e-6 };
        let mut q = world.query::<(&mut Transform, &crate::worlds::Heavens)>();
        q.iter_mut().for_each(|(mut at, _)| at.scale = Vec3::splat(far));
    }

    /// Flies the ship, if it is off the ground: the scene is measured from it, and the planet goes by.
    fn fly(&mut self, world: &mut World, dt: f32, asked: &Asked) {
        self.sky_for(world);
        let land = self.here.country.land;
        // Asked to rise, it leaves the ground.
        if self.helm && self.flight.is_none() && asked.rise > 0.0 {
            self.flight = Some(Flight::new(self.ship));
            self.says = ("", 0.0);
            grass::grow(world, None);
            world.resource::<Audio>().play_with(&self.sounds.lights, Playback { volume: 0.4, pitch: 0.6, ..Default::default() });
        }
        let Some(flight) = &mut self.flight else { return };
        let steer = if self.helm { Steer { go: Vec3::new(asked.go.x, asked.rise, asked.go.y), fast: asked.run } } else { Steer::default() };
        let lowest = if self.heaven.painting.is_some() && flight.level.high(&land.globe) >= AIRLESS - 1.0 { AIRLESS } else { -1e9 };
        let down = flight.step(dt, &land, steer, self.orbit.yaw, lowest);
        let mut pressed = None;
        // One look for a place takes a while, and is not taken again while it says that there was none.
        if steer.go.y < 0.0 && flight.may_set_down() && self.says.1 <= 0.0 {
            let ahead = flight.level.turn * DVec3::new(self.orbit.yaw.sin() as f64, 0.0, self.orbit.yaw.cos() as f64);
            let spot = land.globe.spot(flight.level.at.normalize());
            let next = land.globe.spot((flight.level.at.normalize() + ahead * 1e-6).normalize());
            let toward = if next.side == spot.side { (next.at - spot.at).normalize_or(mira::glam::DVec2::Y).as_vec2() } else { Vec2::Y };
            match strew::level_ground(&land, spot, 0.0, toward) {
                Some((spot, high)) => {
                    // As it is turned now, on the chart's own ways.
                    let level = Frame::standing(&land.globe, spot, high as f64, 0.0);
                    let z = level.turn.transpose() * (flight.level.turn * DVec3::Z);
                    let heading = z.x.atan2(z.z);
                    let land = land.with_pad(Some(Pad { spot, high, heading: heading as f32 }));
                    flight.set_down(Frame::standing(&land.globe, spot, high as f64, heading));
                    pressed = Some(land);
                }
                None => self.says = ("There is nowhere level and dry to set down here", 2.0),
            }
        }
        let frame = flight.frame(&land.globe);
        let flight_still = flight.still();
        if let Some(land) = pressed {
            self.here.country.press(world, land);
            world.resource::<Audio>().play_with(&self.sounds.comes, Playback { volume: 0.5, ..Default::default() });
        }
        self.ship = frame;
        if down {
            self.flight = None;
            self.measure_from(world, frame);
            self.orbit.shake = 0.5;
            self.title = 7.0;
            world.resource::<Audio>().play_with(&self.sounds.lands, Playback { volume: 0.8, ..Default::default() });
            return;
        }
        // Left hanging in the air, it stays there, and whoever went far off is not drawn back to it.
        if !self.by_ship {
            return;
        }
        if !flight_still {
            self.here.country.leaves_grass(world);
        }
        self.moor = Mat4::IDENTITY;
        self.here.country.carry(world, frame);
        world.insert_resource(self.here.country.values());
        self.shine(world);
    }

    /// Whether the ship stands on the ground, or hangs still enough to be left.
    fn may_be_left(&self) -> bool {
        self.flight.as_ref().is_none_or(|flight| flight.still())
    }

    /// Whether what is out of doors is space.
    fn in_space(&self) -> bool {
        self.flight.as_ref().is_some_and(|flight| flight.over > 25_000.0)
    }

    /// Paints the sky anew where the sun stands higher or lower than in the last one, and changes
    /// it for the light of space high up, where no sky is seen.
    fn sky_for(&mut self, world: &mut World) {
        let country = &self.here.country;
        let high = country.frame.high(&country.land.globe);
        let up = country.frame.at.normalize();
        let level = up.dot(self.heaven.sun).clamp(-1.0, 1.0).asin() as f32;
        if let Some((for_level, done)) = &self.heaven.painting {
            match done.try_recv() {
                Ok(sky) => {
                    self.heaven.painted = *for_level;
                    self.heaven.painting = None;
                    if self.heaven.ground.is_some() {
                        self.heaven.ground = Some(sky);
                    } else {
                        world.insert_resource(sky);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.heaven.painting = None,
                Err(_) => {}
            }
        } else if self.flight.is_some() && high < 160_000.0 && (level - self.heaven.painted).abs() > 0.03 && (high > 9000.0 || (level - self.heaven.painted).abs() > 0.1) {
            let sky = self.here.sky.with_sun(Vec3::new(0.0, level.sin(), level.cos()));
            let (send, done) = channel();
            let width = self.detail * 4;
            std::thread::spawn(move || {
                let _ = send.send(sky.paint(width));
            });
            self.heaven.painting = Some((level, done));
        }
        let space = if self.heaven.ground.is_some() { high > AIRLESS * 0.985 } else { high > AIRLESS * 1.015 };
        if space != self.heaven.ground.is_some() {
            if space {
                let lit = self.here.sky.with_sun(Vec3::new(0.0, level.sin(), level.cos())).space_light();
                let sky = world.remove_resource::<Environment>();
                world.insert_resource(lit);
                self.heaven.ground = sky;
            } else if let Some(sky) = self.heaven.ground.take() {
                world.insert_resource(sky);
            }
            self.shine(world);
        }
    }

    /// Hangs the ship at a height over a spot, for the tour.
    pub fn hang(&mut self, world: &mut World, spot: Spot, high: f64, heading: f64) {
        self.flight = Some(Flight::new(Frame::standing(&self.here.country.land.globe, spot, high, heading)));
        grass::grow(world, None);
        self.fly(world, 0.0, &Asked::default());
    }

    /// Whether a sky is still being painted, for the tour.
    pub fn paints(&self) -> bool {
        self.heaven.painting.is_some()
    }

    /// Measures the scene from any spot of the planet, for the tour.
    pub fn look_from(&mut self, world: &mut World, spot: Spot) {
        let globe = self.here.country.land.globe;
        let high = self.here.country.land.height(spot, 0.0) as f64;
        self.measure_from(world, Frame::standing(&globe, spot, high, 0.0));
    }

    /// The ship comes to one who calls it, to level ground near by.
    fn come(&mut self, world: &mut World, dt: f32, call: bool) {
        let country = &self.here.country;
        let high = country.frame.to_planet(self.who.at).length() - country.land.globe.radius - country.low() as f64;
        if call && self.coming.is_none() && self.space == Space::Outside && high > 900.0 {
            // It comes to the ground, and from so far up that would be to be left alone.
            self.says = (if self.in_space() { "The line leads back to the ship" } else { "The ship comes when you are nearer the ground" }, 4.0);
        } else if call && self.coming.is_none() && self.space == Space::Outside && self.off_ship().length() > 14.0 {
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
            let (frame, land) = (coming.frame, coming.land);
            self.set_down(world, frame, land);
        }
        // The grass there, now or as soon as it has grown.
        if let Some(meadow) = self.coming.as_ref().filter(|coming| coming.came).and_then(|coming| coming.meadow.as_ref()?.try_recv().ok()) {
            self.coming.as_mut().unwrap().meadow = None;
            if self.by_ship && self.flight.is_none() {
                self.here.country.has_grown(Vec2::ZERO);
                grass::grow(world, Some(meadow));
            }
        }
        if t > sound::COMES + 1.6 && self.coming.as_ref().is_some_and(|coming| coming.meadow.is_none() || t > sound::COMES + 12.0) {
            self.coming = None;
        }
    }

    /// Stands the ship somewhere, on land pressed level for it.
    fn set_down(&mut self, world: &mut World, frame: Frame, land: Land) {
        self.here.country.press(world, land);
        self.ship = frame;
        self.flight = None;
        self.door = Door::default();
        self.measure_from(world, frame);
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

    /// Too far from the ship to care to walk back.
    fn far_off(&self) -> bool {
        self.space == Space::Outside && self.off_ship().with_y(0.0).length() > 150.0 && self.coming.is_none()
    }

    /// At the monitor, and turned to it.
    fn at_the_monitor(&self) -> bool {
        let to = hall::monitor() - self.who.at;
        let way = self.orbit.way();
        self.at_the_desk() && Vec2::new(to.x, to.z).normalize_or_zero().dot(Vec2::new(way.x, way.z).normalize_or_zero()) > 0.72
    }

    fn by_the_door(&self) -> bool {
        if !self.may_be_left() {
            return false;
        }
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
        let comer = self.comer().filter(|_| !self.away() && self.may_be_left());
        self.door.step(dt, comer.unwrap_or(Comer { at: Vec3::Y * 1e4, going: Vec3::ZERO, within: false }), near, !self.away() && self.may_be_left());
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
        let busy = self.charting || self.helm;
        let go = if busy { Vec2::ZERO } else { ahead * asked.go.y + right * asked.go.x };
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
        let wish = Wish { in_at, go, run: asked.run, leap: asked.leap && !busy, rise: if busy { 0.0 } else { asked.rise } };
        let before = self.who.at;
        let mut who = std::mem::replace(&mut self.who, Traveller::new(Vec3::ZERO, 0.0));
        let room = self.space == Space::Room;
        let place = Ground { floor: &|p, y| self.floor(p, y), free: &|p, y| self.free(p, y), clear: &|p| self.clear(p), tread: &|p, y| if room && p.y < -4.0 { hall::tread(p, y) } else { None }, water: &|p| if room { None } else { self.water(p) } };
        // Nobody falls in space: past the plinth one floats, on a line to the door.
        let floats = self.in_space() && !room;
        if floats && !case::on_plinth(Vec2::new(who.at.x, who.at.z)) && !who.flying() {
            who.way = motion::Way::Flying(1.0);
            who.climb *= 0.3;
        }
        let falls = who.step(dt, wish, &place);
        if floats {
            // The line runs out slower and slower toward its end, and draws one in from beyond it.
            let from = who.at - Vec3::Y * 0.2;
            let far = from.length();
            let out = from / far.max(0.1);
            let going = Vec3::new(who.velocity.x, who.climb, who.velocity.y).dot(out);
            let may = ((LINE - far) * 0.7).max(-14.0);
            if going > may {
                let back = out * (may - going) * (1.0 - (-9.0 * dt).exp());
                who.velocity += Vec2::new(back.x, back.z);
                who.climb += back.y;
            }
        }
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
        self.who.gaze = if busy { Vec2::new(0.0, 0.08) } else if aside.abs() < 1.9 { Vec2::new(aside, self.orbit.pitch * 0.7) } else { Vec2::ZERO };

        self.fly(world, dt, &asked);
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
        if self.helm {
            self.who.reach = [Some(Hall::grip(-1.0)), Some(Hall::grip(1.0))];
        } else if self.charting {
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
        if self.helm {
            if asked.back || asked.act {
                self.helm = false;
                // Back in the hall, one looks at the monitor.
                let to = hall::monitor() - self.who.at;
                (self.orbit.yaw, self.orbit.pitch) = (to.x.atan2(to.z), -0.1);
                click(self, world, 0.8);
            }
            return;
        }
        if self.charting {
            if asked.over {
                self.aloft = !self.aloft;
                click(self, world, if self.aloft { 1.3 } else { 0.9 });
            }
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
                if self.choice.same(self.here.choice) && self.aloft == self.in_space() {
                    return;
                }
                click(self, world, 0.6);
                self.go(world);
            }
        } else if asked.act {
            if self.at_the_monitor() && !self.away() {
                self.helm = true;
                let to = hall::monitor() - self.who.at;
                self.who.facing = to.x.atan2(to.z);
                self.who.velocity = Vec2::ZERO;
                (self.orbit.yaw, self.orbit.pitch) = (0.0, if self.in_space() { -0.5 } else { -0.12 });
                self.orbit.first = false;
                click(self, world, 1.1);
            } else if self.at_the_desk() && !self.away() {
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
        self.helm = false;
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
        self.flight = None;
        let sun = self.here.sky.sun;
        self.heaven = Heaven { sun: self.ship.turn * sun.as_dvec3(), painted: sun.y.asin(), painting: None, ground: None };
        self.measure_from(world, self.ship);
        if self.aloft {
            self.flight = Some(Flight::over_all(&self.here.country.land, self.ship));
            self.here.country.leaves_grass(world);
            self.fly(world, 0.0, &Asked::default());
        }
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
        if mist > 0.3 || self.here.air == Air::Clear || self.flight.is_some() {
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
        // What lives and runs down there is soon out of hearing, and in space there is nothing to hear.
        let over = self.flight.as_ref().map_or(0.0, |flight| flight.over as f32);
        let (near, air) = (smoothstep(400.0, 20.0, over), smoothstep(40_000.0, 8000.0, over));
        let rush = self.flight.as_ref().map_or(0.0, |flight| smoothstep(5.0, 90.0, flight.velocity.length() as f32)) * air * through;
        let wants = [(v.wind * 0.5 * gust * air + rush * 0.6) * out, v.howl * 0.4 * out * air, v.water * 0.42 * out * near, v.birds * 0.75 * out * near, within * 0.55 * (1.0 - 0.5 * self.way_on()), 0.0, 0.0];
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
        if self.helm {
            // What the monitor shows, all round one: the case from behind, and where it goes.
            (camera, eye) = (self.helm_view(self.orbit.way(), 1.0), Space::Outside);
        }
        let hurry = smoothstep(6.0, 16.0, self.who.velocity.length());
        let mut fov = lerp(52.0, 62.0, if self.orbit.first { 1.0 } else { 0.0 }) + 9.0 * hurry;
        if let Some((at, space, wide)) = photo {
            (camera, eye, fov) = (at, space, wide);
        }
        self.eye_over = camera.translation.y;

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
        let mut q = world.query::<(&mut Transform, &mut Camera, Option<&Shows>)>();
        q.iter_mut().filter(|(.., shows)| shows.is_none()).for_each(|(mut at, mut lens, _)| (*at, lens.fov_y) = (camera, fov.to_radians()));
        self.on_the_monitor(world, &camera, eye);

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

    /// Has the monitor show what is outside, while there is anyone there to look at it: it costs
    /// as much as the rest of the frame.
    fn on_the_monitor(&self, world: &mut World, camera: &Transform, eye: Space) {
        let screen = hall::monitor();
        let to = screen - camera.translation;
        let on = eye == Space::Room && !self.helm && !self.away() && to.length() < 5.0 && (camera.rotation * Vec3::NEG_Z).dot(to.normalize_or_zero()) > 0.35;
        let which = {
            let q = world.query::<(Entity, &Shows, Option<&ViewTarget>)>();
            q.iter().next().map(|(e, _, target)| (e, target.is_some()))
        };
        let Some((which, was)) = which else { return };
        // Ahead and a little down on it, as far as the planet's edge is.
        let high = self.here.country.frame.high(&self.here.country.land.globe).max(0.0) as f32;
        let down = lerp(0.1, 0.42, smoothstep(2000.0, 200_000.0, high));
        let way = Vec3::new(0.0, -down.sin(), down.cos());
        *world.get_mut::<Transform>(which).unwrap() = self.helm_view(way, 1.0);
        if on != was {
            world.with_commands(|commands| {
                if on {
                    commands.entity(which).insert(ViewTarget::new(448, 280));
                } else {
                    commands.entity(which).remove::<ViewTarget>();
                }
            });
        }
        let mut q = world.query::<(&mut Material, &hall::Screen)>();
        q.iter_mut().for_each(|(mut look, _)| look.emissive.r += (on as i32 as f32 - look.emissive.r) * if on { 0.2 } else { 0.5 });
    }

    /// The view of the ship and what is before it, from so far behind, as one looks.
    fn helm_view(&self, way: Vec3, near: f32) -> Transform {
        let middle = self.moor.transform_point3(Vec3::new(0.0, 1.35, -0.75));
        let mut at = middle - way * (9.5 - 3.0 * near) + Vec3::Y * 0.7;
        let here = self.here.country.here();
        let p = Vec2::new(at.x, at.z);
        at.y = at.y.max(here.height(p).max(here.water(p).unwrap_or(f32::MIN)) + 0.6);
        Transform::from_translation(at).looking_at(at + way, Vec3::Y)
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
        // With keys, and with fingers.
        let (keys, fingers) = if self.away() || self.quiet {
            ("", "")
        } else if self.says.1 > 0.0 {
            (self.says.0, self.says.0)
        } else if self.helm {
            if self.flight.is_none() {
                ("Space: up off the ground    Q: leave the monitor", "UP: off the ground")
            } else {
                ("W A S D: over the planet    Space: up    C: down, and land    Shift: faster    Q: leave the monitor", "Left thumb: over the planet, and past the ring for faster    DOWN: down, and land")
            }
        } else if self.charting {
            ("A and D: where    W and S: when    F: its ground, or space over it    E: go    Q: leave the desk", "Touch where to go")
        } else if self.at_the_monitor() {
            ("E: the monitor, to fly the ship", "FLY: the ship, from the monitor")
        } else if self.at_the_desk() {
            ("E: the chart desk", "DESK: where and when to go")
        } else if self.who.flying() {
            if self.flown < 12.0 { ("Space: up    C: down, and land    Shift: faster, and faster", "Hold UP or DOWN    Left thumb past the ring: faster, and faster") } else { ("", "") }
        } else if self.space == Space::Outside && (150.0..230.0).contains(&away) && self.coming.is_none() {
            ("R: the ship comes to you", "CALL: the ship comes to you")
        } else if self.clock < 14.0 {
            ("W A S D: walk    Shift: run    Space: jump, and hold it to fly    Mouse: look    V: through their eyes", "Left thumb: walk, and past the ring to run    Right thumb: look    JUMP: hold it to fly")
        } else {
            ("", "")
        };
        let hint = if world.contains_resource::<Fingers>() { fingers } else { keys };
        let words = world.resource_mut::<Words>();
        if !hint.is_empty() {
            words.hint = hint.into();
        }
        self.hinted += (if hint.is_empty() { 0.0 } else { 1.0 } - self.hinted) * (1.0 - (-6.0 * dt).exp());
        words.hinted = self.hinted;
        words.title = [self.here.choice.place(), self.here.choice.time().into()];
        words.gauge = self.gauge();
        words.shown = smoothstep(0.0, 1.6, self.title) * smoothstep(8.0, 6.6, self.title);
        if self.quiet {
            words.shown = 0.0;
        }
        words.cards = if self.charting && !self.away() && !self.quiet {
            (0..WORLDS).map(|world| Choice { world, ..self.choice }).map(|c| (c.place(), if self.aloft { format!("{}, from space", c.time()) } else { c.time().into() })).collect()
        } else {
            vec![]
        };
        words.chosen = self.choice.world;
    }

    /// What the monitor says under its picture: how high, how fast, and what is below.
    fn gauge(&self) -> Vec<(&'static str, String)> {
        if !self.helm {
            return vec![];
        }
        let long = |m: f64| if m < 1000.0 { format!("{m:.0} m") } else if m < 100_000.0 { format!("{:.1} km", m / 1000.0) } else { format!("{:.0} km", m / 1000.0) };
        match &self.flight {
            None => vec![("HEIGHT", "on the ground".into())],
            Some(flight) if flight.setting.is_some() => vec![("HEIGHT", "setting down".into())],
            Some(flight) => {
                let speed = flight.velocity.length() * 3.6;
                let speed = if speed < 1000.0 { format!("{speed:.0} km/h") } else { format!("{:.1} km/s", speed / 3600.0) };
                vec![("HEIGHT", long(flight.over)), ("SPEED", speed)]
            }
        }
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
