//! The game round the chase: the title, the keys, pausing, ending and beginning again; and
//! telling the readouts and the sound how things stand.

use std::{
    f32::consts::TAU,
    thread::JoinHandle,
    time::Instant,
};

use mira::{
    app::AppExit,
    glam::{Vec2, Vec3},
    physics::RigidBody,
    prelude::*,
    render::PostProcess,
    window::WindowFocused,
};

use crate::{
    camera::{self, Rig},
    chase::{self, Bus, Chase, STAGES},
    heave,
    hud::{Readout, Screen},
    land::{self, Ground},
    pilot::{Pilot, Way},
    police::{Aim, Cop, Job, Strip, KEPT},
    powers::Prize,
    show::{self, Models},
    sound::{Heard, Shot, Shots, Siren, SirenKind},
    vehicle::{self, lean, Input, Vehicle},
    world as county,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Models and land are being made.
    Making,
    Title,
    Playing,
    Paused,
    Over,
}

/// How far the game has got. A resource.
pub struct Game {
    pub mode: Mode,
    models: Option<JoinHandle<Models>>,
    began: Instant,
    /// Runs begun, for a different chase each time.
    runs: u32,
    /// The land is being put back, and what comes after.
    next: Option<Mode>,
    waited: u32,
    /// Seconds since the end, by the clock on the wall.
    since: f32,
    last: Instant,
    figures: bool,
    pace: Pace,
    hint: f32,
    best: u32,
    /// Nobody plays: pictures are being taken.
    pub alone: bool,
}

/// How long frames take, and what has been tried to shorten them.
#[derive(Default)]
struct Pace {
    frames: u32,
    time: f32,
    since: f32,
    wait: f32,
    tried: Option<(f32, f32)>,
    /// How many times it was no use.
    vain: i32,
    shown: f32,
}

fn best_file() -> std::path::PathBuf {
    SaveGames::for_game("Field Trip").folder().join("best.txt")
}

impl Game {
    pub fn new(alone: bool) -> Self {
        let best = std::fs::read_to_string(best_file()).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0);
        Self {
            mode: Mode::Making,
            models: Some(std::thread::spawn(show::make_models)),
            began: Instant::now(),
            runs: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.as_secs() as u32),
            next: Some(Mode::Title),
            waited: 0,
            since: 0.0,
            last: Instant::now(),
            figures: false,
            pace: Pace::default(),
            hint: 1.0,
            best: if alone { 0 } else { best },
            alone,
        }
    }

    pub fn ready(&self) -> bool {
        self.mode != Mode::Making && self.next.is_none()
    }
}

pub fn bind(mut actions: ResMut<Actions>) {
    actions.bind_axis("steer", KeyCode::KeyA, KeyCode::KeyD).bind_axis("steer", KeyCode::ArrowLeft, KeyCode::ArrowRight).bind_stick("steer", PadAxis::LeftX);
    actions.bind_axis("go", KeyCode::KeyS, KeyCode::KeyW).bind_axis("go", KeyCode::ArrowDown, KeyCode::ArrowUp);
    actions.bind_stick("gas", PadAxis::RightPull).bind_stick("brake", PadAxis::LeftPull);
    actions.bind("handbrake", KeyCode::Space).bind("handbrake", PadButton::South);
    actions.bind("boost", KeyCode::ShiftLeft).bind("boost", KeyCode::ShiftRight).bind("boost", PadButton::East);
    actions.bind("heave", KeyCode::KeyE).bind("heave", PadButton::LeftBumper);
    actions.bind("camera", KeyCode::KeyC).bind("camera", PadButton::North);
    actions.bind("horn", KeyCode::KeyH).bind("horn", PadButton::West);
    actions.bind("behind", KeyCode::KeyB).bind("behind", PadButton::RightBumper);
    actions.bind("pause", KeyCode::KeyP).bind("pause", KeyCode::Escape).bind("pause", PadButton::Start);
    actions.bind("again", KeyCode::KeyR).bind("again", PadButton::Select);
    actions.bind("begin", KeyCode::Enter).bind("begin", KeyCode::NumpadEnter).bind("begin", PadButton::Start).bind("begin", PadButton::South);
    actions.bind("figures", KeyCode::F3);
}

/// Keeps the score, if none was better.
fn keep_best(world: &mut World, game: &mut Game) {
    let best = world.resource::<Chase>().best;
    if best <= game.best {
        return;
    }
    game.best = best;
    let file = best_file();
    let kept = file.parent().map(std::fs::create_dir_all).and_then(Result::ok).and_then(|()| std::fs::write(&file, best.to_string()).ok());
    if kept.is_none() {
        log::warn!("the best run could not be kept in {}", file.display());
    }
}

/// Begins a run, or the one that plays behind the title.
fn begin(world: &mut World, game: &mut Game, mode: Mode) {
    // One given up counts for what it came to.
    if matches!(game.mode, Mode::Playing | Mode::Paused) {
        keep_best(world, game);
    }
    game.runs = game.runs.wrapping_add(1);
    show::clear(world);
    county::restart(world);
    chase::begin(world, game.runs.wrapping_mul(2_654_435_761), game.best, true);
    let rig = world.resource_mut::<Rig>();
    rig.reset();
    if mode == Mode::Title {
        rig.helicopter = true;
        world.insert_resource(Pilot { way: Way::Fields, pace: 17.0 });
    } else {
        rig.helicopter = rig.helicopter && game.mode != Mode::Title && game.mode != Mode::Making;
        world.remove_resource::<Pilot>();
    }
    world.resource_mut::<Time>().set_scale(1.0);
    game.next = Some(mode);
    game.waited = 0;
}

/// Before the steps of the physics: the keys, and what they do.
pub fn control(world: &mut World) {
    world.resource_scope(|world, game: &mut Game| step(world, game));
}

fn step(world: &mut World, game: &mut Game) {
    let real = game.last.elapsed().as_secs_f32().min(0.25);
    game.last = Instant::now();

    // ---- Making it all.
    if game.models.as_ref().is_some_and(JoinHandle::is_finished) {
        if let Some(Ok(models)) = game.models.take().map(JoinHandle::join) {
            show::unpack(world, models);
        }
    }
    if game.mode == Mode::Making {
        world.resource_mut::<Time>().set_scale(0.0);
        if show::has(world) && world.query::<&Bus>().iter().next().is_none() {
            begin(world, game, Mode::Title);
            world.resource_mut::<Time>().set_scale(0.0);
        }
    }
    if let Some(next) = game.next {
        // Held still until there is land to stand on.
        world.resource_mut::<Time>().set_scale(0.0);
        game.waited += 1;
        if game.waited > 3 && show::has(world) && county::ready(world) {
            game.next = None;
            (game.mode, game.since, game.hint) = (if game.alone { Mode::Playing } else { next }, 0.0, 1.0);
            world.resource_mut::<Time>().set_scale(1.0);
            if next == Mode::Playing {
                world.resource_mut::<Shots>().0.push((Shot::BellStart, Vec3::ZERO, 0.9));
            }
        }
        return;
    }
    if game.alone {
        return;
    }

    let actions = world.resource::<Actions>();
    let did = |name: &str| actions.just_pressed(name);
    let (mut pause, again, enter, view, figures) = (did("pause"), did("again"), did("begin"), did("camera"), did("figures"));
    let (steer, gas, brake, go) = (actions.value("steer"), actions.value("gas"), actions.value("brake"), actions.value("go"));
    let (handbrake, behind, boost, heave) = (actions.pressed("handbrake"), actions.pressed("behind"), actions.pressed("boost"), actions.just_pressed("heave"));
    let escape = world.resource::<ButtonInput<KeyCode>>().just_pressed(KeyCode::Escape);
    let away = world.resource::<Away>().0;
    game.figures ^= figures;
    game.since += real;
    match game.mode {
        Mode::Making => {}
        Mode::Title => {
            // Five seconds to look at how it ended, and then another.
            if world.resource::<Chase>().over.is_none() {
                game.since = 0.0;
            }
            if game.since > 5.0 || world.resource::<Chase>().time > 240.0 {
                begin(world, game, Mode::Title);
            }
            if escape {
                world.resource_mut::<mira::ecs::Events<AppExit>>().send(AppExit);
            } else if enter {
                begin(world, game, Mode::Playing);
            }
        }
        Mode::Playing => {
            if away && !game.alone {
                pause = true;
            }
            let rig = world.resource_mut::<Rig>();
            rig.helicopter ^= view;
            rig.back = behind;
            let throttle = (go + gas - brake).clamp(-1.0, 1.0);
            for mut vehicle in world.query_filtered::<&mut Vehicle, With<Bus>>().iter_mut() {
                vehicle.input = Input { throttle, steer, handbrake, boost };
            }
            world.resource_mut::<Chase>().heave.asked |= heave;
            game.hint = (game.hint - real / 14.0).max(0.0);
            if again {
                begin(world, game, Mode::Playing);
            } else if pause {
                game.mode = Mode::Paused;
                world.resource_mut::<Time>().set_scale(0.0);
            } else if world.resource::<Chase>().over.is_some() {
                (game.mode, game.since) = (Mode::Over, 0.0);
                keep_best(world, game);
            }
        }
        Mode::Paused => {
            if again {
                begin(world, game, Mode::Playing);
            } else if pause || enter {
                game.mode = Mode::Playing;
                world.resource_mut::<Time>().set_scale(1.0);
            }
        }
        Mode::Over => {
            // Slowly at first, to take it in.
            let slow = if game.since < 2.2 { 0.35 } else { 1.0 };
            world.resource_mut::<Time>().set_scale(slow);
            let rig = world.resource_mut::<Rig>();
            rig.helicopter ^= view;
            rig.back = false;
            rig.round = true;
            for mut vehicle in world.query_filtered::<&mut Vehicle, With<Bus>>().iter_mut() {
                vehicle.input = Input { handbrake: true, ..Default::default() };
            }
            if escape {
                begin(world, game, Mode::Title);
            } else if again || enter && game.since > 1.2 {
                begin(world, game, Mode::Playing);
            }
        }
    }
    pace(world, game, real);
}

/// Whether the window has lost the keyboard to another. A resource.
#[derive(Default)]
pub struct Away(pub bool);

pub fn notice(mut focus: EventReader<WindowFocused>, mut away: ResMut<Away>) {
    for event in focus.read() {
        away.0 = !event.0;
    }
}

/// Draws the scene smaller when frames take too long, and larger again when there is room.
fn pace(world: &mut World, game: &mut Game, real: f32) {
    let pace = &mut game.pace;
    pace.frames += 1;
    pace.time += real;
    pace.since += real;
    pace.wait -= real;
    if pace.time < 0.5 {
        return;
    }
    let each = pace.time / pace.frames as f32;
    pace.shown = each;
    (pace.frames, pace.time) = (0, 0.0);
    let post = world.resource_mut::<PostProcess>();
    if pace.since < 1.2 {
        return;
    }
    let was = post.render_scale;
    if let Some((_, scale)) = pace.tried.take().filter(|(before, _)| each > before * 0.97) {
        // Drawing less was no quicker: something else is slow, and it is left alone a while,
        // and longer each time.
        post.render_scale = scale;
        pace.wait = 8.0 * 2f32.powi(pace.vain.min(6));
        pace.vain += 1;
    } else if each > 1.0 / 52.0 && pace.wait <= 0.0 && was > 0.5 {
        pace.tried = Some((each, was));
        post.render_scale = (was - 0.1).max(0.5);
        pace.wait = 1.0;
    } else if each < 1.0 / 58.5 && was < 1.0 && pace.wait < -6.0 {
        post.render_scale = (was + 0.05).min(1.0);
        pace.wait = 0.0;
    }
    if post.render_scale != was {
        pace.since = 0.0;
    }
}

/// How fast the engine turns: a box of five gears, none of them in a hurry.
fn revs(speed: f32, throttle: f32) -> f32 {
    const GEARS: [f32; 6] = [0.0, 6.0, 11.0, 17.0, 24.5, 36.0];
    let speed = speed.abs();
    let gear = (1..5).find(|g| speed < GEARS[*g]).unwrap_or(5);
    let part = ((speed - GEARS[gear - 1]) / (GEARS[gear] - GEARS[gear - 1])).clamp(0.0, 1.0);
    let low = if gear == 1 { 0.0 } else { 0.38 };
    (low + (0.95 - low) * part + throttle.max(0.0) * 0.1).clamp(0.0, 1.0)
}

/// Tells the readouts and the sound how things stand.
pub fn report(world: &mut World) {
    let (mode, alone, making, since, hint, best, figures, now, shown) = {
        let game = world.resource::<Game>();
        (game.mode, game.alone, game.next.is_some(), game.since, game.hint, game.best, game.figures, game.began.elapsed().as_secs_f32(), game.pace.shown)
    };
    let time = world.resource::<Time>().elapsed_secs();
    let scale = world.resource::<PostProcess>().render_scale;
    let mut readout = Readout { now: if alone { time } else { now }, best, ..Default::default() };
    let rig = *world.resource::<Rig>();
    let looking_back = rig.back && !rig.helicopter;
    let bus = world.query_filtered::<(&Transform, &RigidBody, &Vehicle), With<Bus>>().iter().next().map(|(t, b, v)| (*t, b.linear_velocity, v.clone()));
    let Some((at, v, vehicle)) = bus else {
        let models = world.resource::<Game>().models.is_some();
        readout.screen = Screen::Making(if models { (now * 0.12).min(0.5) } else { 0.55 });
        *world.resource_mut::<Readout>() = readout;
        return;
    };
    let chase = world.resource::<Chase>().clone();
    let heading = vehicle::heading(at.rotation);
    let speed = v.length();
    let here = Vec2::new(at.translation.x, at.translation.z);
    readout.screen = match mode {
        Mode::Making => Screen::Making(0.6 + (now * 0.05).min(0.38)),
        Mode::Title => Screen::Title,
        Mode::Paused => Screen::Paused,
        Mode::Over if since > 1.4 => Screen::Over(chase.over.unwrap_or(crate::hud::Ending::EngineOut)),
        _ => Screen::Playing,
    };
    let ground = land::height(at.translation.x, at.translation.z);
    let eye = world.query_filtered::<&Transform, With<Camera>>().iter().next().map_or(Vec3::ZERO, |t| t.translation);

    // Beside the bus, turned so that ahead is up.
    let (s, c) = heading.sin_cos();
    let beside = |p: Vec2| {
        let d = p - here;
        Vec2::new(d.x * c + d.y * s, -d.x * s + d.y * c)
    };
    let mut police = Vec::new();
    let mut sirens = Vec::new();
    let mut ram = None;
    let mut laser = false;
    let mut near = 0;
    for (t, body, cop) in world.query::<(&Transform, &RigidBody, &Cop)>().iter() {
        let place = beside(Vec2::new(t.translation.x, t.translation.z));
        if cop.wrecked.is_some() {
            continue;
        }
        police.push((place, cop.kind));
        near += (t.translation.distance(at.translation) < 12.0) as usize;
        if matches!(cop.job, Job::Warn | Job::Strike) {
            // From where it is seen: looking back, what is behind is up the screen.
            ram = Some(place.x.atan2(-place.y) + if looking_back { std::f32::consts::PI } else { 0.0 });
        }
        laser |= cop.gun.is_some_and(|gun| gun.does != Aim::Rest);
        let kind = match cop.kind {
            crate::hud::Kind::Armour => SirenKind::Armour,
            _ if t.translation.distance(at.translation) < 26.0 && cop.id % 2 == 0 => SirenKind::Yelp,
            _ => SirenKind::Wail,
        };
        sirens.push(Siren { id: cop.id, at: t.translation, kind, engine: if cop.job == Job::Park { 0.0 } else { revs(body.linear_velocity.length() * 0.75, 0.6) } });
    }
    let mut spikes = Vec::new();
    let mut spikes_ahead: Option<f32> = None;
    for strip in world.query::<&Strip>().iter() {
        if strip.passed.is_some() {
            continue;
        }
        let place = beside(Vec2::new(strip.at.x, strip.at.z));
        spikes.push(place);
        let toward = (strip.at - at.translation).dot(v);
        // Those round a prize are looked for when it is near.
        if toward > 0.0 && place.length() < if strip.hits & KEPT != 0 { 90.0 } else { 260.0 } {
            let far = place.length();
            spikes_ahead = Some(spikes_ahead.map_or(far, |near| near.min(far)));
        }
    }
    let prize = world.query::<(&Transform, &Prize)>().iter().next().map(|(at, prize)| (at.translation, prize.kind));
    let prize = prize.map(|(at, kind)| (beside(Vec2::new(at.x, at.z)), kind, camera::in_picture(world, at + Vec3::Y * 7.5)));
    let (i, j) = land::section(here);
    let mut roads = Vec::new();
    for (line, n) in [(land::north(i), j), (land::north(i + 1), j), (land::east(j), i), (land::east(j + 1), i)] {
        let along = line.along(here);
        for step in -8..8 {
            let (a, b) = (along + step as f32 * 25.0, along + (step + 1) as f32 * 25.0);
            let beyond = (((a + b) * 0.5) / land::SECTION).floor() as i32;
            if line.there(if (beyond - n).abs() <= 1 { beyond } else { n }) {
                roads.push([beside(line.at(a)), beside(line.at(b))]);
            }
        }
    }

    let w = &vehicle.wheels;
    let seconds = 15 * 3600 + 6 * 60 + chase.time as u32;
    readout = Readout {
        helicopter: rig.helicopter,
        time_s: chase.time,
        distance_m: chase.distance,
        score: chase.score as u32,
        wrecked: chase.wrecked,
        longest_tilt_s: chase.longest,
        speed: speed.min(99.0),
        throttle: vehicle.input.throttle,
        steer: vehicle.input.steer,
        stage: chase.stage,
        stage_name: STAGES[chase.stage as usize - 1].0.into(),
        heat: chase.heat(),
        tyres: [w[0].tyres[0], w[1].tyres[0], w[2].tyres[0], w[2].tyres[1], w[3].tyres[1], w[3].tyres[0]],
        engine: vehicle.engine,
        body: chase.body,
        tilt: lean(at.rotation),
        tips_at: 0.62,
        boxed: chase.boxed,
        rolled: chase.rolled,
        heave: heave::of_use(lean(at.rotation), speed, near).filter(|of| chase.on && chase.over.is_none() && chase.heave.doing.is_none() && (*of == heave::Use::Up || chase.boxed > 0.05)).map(|of| (of, chase.heave.rest)),
        messages: chase.messages.clone(),
        banner: chase.banner.map(|(stage, age)| (STAGES[stage as usize - 1].0.into(), STAGES[stage as usize - 1].1.into(), age)),
        spikes_ahead,
        ram,
        laser,
        hurt: chase.hurt,
        pops: chase.pops.clone(),
        nitro: [chase.powers.nitro, chase.powers.tank],
        burning: chase.powers.burning,
        bands: [chase.powers.tyres, chase.powers.set],
        blade: [chase.powers.blade, chase.powers.edge],
        prize,
        police,
        roads,
        spikes,
        heading: heading.rem_euclid(TAU),
        camera_heading: rig.heading.rem_euclid(TAU),
        camera_down: rig.down,
        camera_height: eye.y - ground,
        range: eye.distance(at.translation),
        target: here,
        clock: format!("{:02}:{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60, seconds % 60),
        fps: figures.then(|| format!("{:.0} FPS  {:.1} MS  {:.0}%", 1.0 / shown.max(1e-3), shown * 1000.0, scale * 100.0)),
        hint: if alone { 0.0 } else { (hint * 3.0).min(1.0) },
        ..readout
    };
    if rig.helicopter {
        readout.target_at = camera::in_picture(world, at.translation + Vec3::Y);
    }
    *world.resource_mut::<Readout>() = readout;

    let on_made = w.iter().filter(|w| w.touching && matches!(w.ground, Ground::Tarmac)).count() as f32 / 4.0;
    let slip = w.iter().filter(|w| w.touching).map(|w| w.slide).fold(0.0, f32::max);
    let horn = mode == Mode::Playing && world.resource::<Actions>().pressed("horn");
    let quiet = making || matches!(mode, Mode::Making | Mode::Title | Mode::Paused);
    let rim = vehicle.flats() > 0 && on_made > 0.0;
    *world.resource_mut::<Heard>() = Heard {
        throttle: vehicle.input.throttle.max(0.0),
        engine: revs(speed, vehicle.input.throttle),
        speed: speed * if rig.helicopter { 0.6 } else { 1.0 },
        on_road: on_made,
        slip,
        flats: vehicle.flats() as u32,
        grind: (vehicle.scrape / 14.0).min(1.0).max(if rim { (speed / 40.0).min(0.4) } else { 0.0 }),
        horn,
        jet: chase.powers.burning,
        engine_dead: vehicle.engine <= 0.0,
        rotor: if rig.helicopter { 0.8 } else { 0.12 },
        paused: quiet,
        sirens,
    };
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Away>().init_resource::<Rig>();
    app.add_systems(Stage::Startup, bind);
    app.add_systems(Stage::PreUpdate, (notice, control, crate::pilot::drive).chain());
}

/// What comes after everything has been put where it is drawn.
pub fn last(app: &mut App) {
    app.add_systems(Stage::PostUpdate, (camera::follow, crate::flag::stream, report).chain());
}
