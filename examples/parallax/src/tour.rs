//! The tour: the demo playing itself, for pictures, films and frame rates. It asks for the
//! same things the keys do, walks where they would, and stops to take photographs.
//!
//! `parallax tour <folder>` takes the pictures, `parallax film <folder>` saves every frame of
//! one walk, and `parallax bench` says how long frames take in each place.

use std::path::PathBuf;

use mira::{
    glam::{Vec2, Vec3},
    prelude::*,
    render::{Screenshot, Space},
};

use crate::{
    game::{Asked, Game},
    worlds::Choice,
};

/// One thing after another.
#[derive(Clone, Debug)]
pub enum Do {
    /// Go on foot to a place, straight there.
    Walk(f32, f32),
    Run(f32, f32),
    /// Turn the camera: which way, in degrees from +z toward +x, and up.
    Look(f32, f32),
    Wait(f32),
    /// To the desk, choose, and go; it is done when the ship has set down.
    Travel(Choice),
    /// The same, and stop part of the way.
    Depart(Choice),
    Arrive,
    /// A photograph from a place, toward another; how wide in degrees.
    Photo(&'static str, Vec3, Vec3, Space, f32),
    /// One from where the game's own camera is.
    Snap(&'static str),
    /// One of rock, from so many metres before the face of it, so many degrees wide.
    Rock(&'static str, f32, f32),
    /// Measures frames for some seconds.
    Measure(&'static str, f32),
    /// Draws the scene at a part of the window's size, as the game does where it is slow.
    Scale(f32),
    Try(&'static str),
}

pub struct Tour {
    steps: std::collections::VecDeque<Do>,
    kind: Kind,
    /// Seconds into the step, or frames into a photograph.
    t: f32,
    frames: u32,
    shot: u32,
    started: Option<std::time::Instant>,
    since: std::time::Instant,
    /// How many frames a picture is given to settle.
    settle: u32,
}

enum Kind {
    Pictures(PathBuf),
    Film(PathBuf),
    Bench,
}

const DOWNS: Choice = Choice { world: 0, late: false, seed: 7 };
const DOWNS_LATE: Choice = Choice { late: true, ..DOWNS };
const KHARIS: Choice = Choice { world: 1, ..DOWNS };
const KHARIS_LATE: Choice = Choice { late: true, ..KHARIS };
const ANSA: Choice = Choice { world: 2, ..DOWNS };
const ANSA_LATE: Choice = Choice { late: true, ..ANSA };
const SOMEWHERE: Choice = Choice { world: 3, late: false, seed: 2718 };

/// Where to begin for a set of steps.
pub fn first(name: &str) -> Choice {
    match name.trim_start_matches("rock-") {
        "downs-late" => DOWNS_LATE,
        "kharis" => KHARIS,
        "kharis-late" => KHARIS_LATE,
        "ansa" => ANSA,
        "ansa-late" => ANSA_LATE,
        "uncharted" => SOMEWHERE,
        _ => DOWNS,
    }
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

impl Tour {
    fn new(kind: Kind, steps: Vec<Do>) -> Self {
        Self { steps: steps.into(), kind, t: 0.0, frames: 0, shot: 0, started: None, since: std::time::Instant::now(), settle: std::env::var("PARALLAX_SETTLE").ok().and_then(|v| v.parse().ok()).unwrap_or(26) }
    }

    /// The pictures of one part of the tour.
    pub fn pictures(folder: PathBuf, part: &str) -> Self {
        use Do::*;
        use Space::*;
        let world = |name: &'static str, near: &'static str| vec![Walk(1.0, 5.2), Walk(1.2, 6.0), Wait(1.0), Photo(name, v(3.5, 1.75, -7.2), v(0.3, 1.35, 3.0), Outside, 52.0), Look(8.0, 1.0), Wait(1.0), Snap(near)];
        let rock = |far: &'static str, near: &'static str, close: &'static str| vec![Wait(0.3), Rock(far, 120.0, 50.0), Rock(near, 38.0, 60.0), Rock(close, 5.0, 60.0)];
        let steps = match part {
            "case" => vec![
                Wait(0.3),
                Photo("case", v(3.1, 1.6, -6.2), v(-0.4, 1.2, 1.0), Outside, 50.0),
                Photo("case-front", v(-3.4, 1.5, 4.8), v(0.2, 1.1, -1.4), Outside, 46.0),
            ],
            "mask" => {
                // Its middle, and pictures from outside the glass and from within it.
                let m = v(0.0, 1.55, -0.62);
                vec![
                    Wait(0.3),
                    Photo("mask-front", v(0.0, 1.62, 1.75), m, Outside, 17.0),
                    Photo("mask-face", v(0.05, 1.63, 0.0), v(0.0, 1.655, -0.56), Outside, 30.0),
                    Photo("mask-face-aside", v(-0.42, 1.66, -0.10), v(0.0, 1.64, -0.6), Outside, 30.0),
                    Photo("mask-three-quarter", v(-1.25, 1.66, 1.15), m, Outside, 18.0),
                    Photo("mask-side", v(-2.5, 1.62, -0.6), m, Outside, 18.0),
                    Photo("mask-back", v(0.35, 1.68, -2.95), m, Outside, 18.0),
                    Photo("mask-case", v(1.5, 1.62, 3.3), v(0.0, 1.2, -0.7), Outside, 44.0),
                ]
            }
            "door" => vec![
                Walk(0.7, 2.4),
                Wait(2.2),
                Photo("door", v(2.5, 1.62, 5.6), v(-0.25, 1.15, -1.0), Outside, 50.0),
                Photo("door-aside", v(4.6, 1.5, 1.7), v(-0.3, 1.15, -0.9), Outside, 48.0),
                Walk(0.0, 0.4),
                Walk(0.0, -1.4),
                Look(180.0, -2.0),
                Wait(0.6),
                Snap("threshold"),
                Photo("from-within", v(0.2, 1.62, -3.3), v(0.0, 1.35, 1.0), Room, 66.0),
            ],
            "hall" => vec![
                Walk(0.7, 2.4),
                Wait(1.6),
                Walk(0.0, 0.4),
                Walk(0.0, -5.2),
                Look(180.0, 3.0),
                Wait(1.0),
                Photo("hall", v(1.35, 2.05, -3.6), v(-0.6, 3.1, -19.5), Room, 70.0),
                Walk(0.0, -12.9),
                Wait(1.2),
                Photo("desk", v(1.75, 1.95, -10.9), v(-0.35, 1.5, -15.4), Room, 58.0),
                Photo("gallery", v(-9.0, 7.0, -30.2), v(2.5, 2.4, -13.0), Room, 66.0),
                Photo("shelves", v(-10.4, 1.7, -14.2), v(-15.0, 1.9, -20.4), Room, 60.0),
            ],
            "voyage" => vec![Walk(0.7, 2.4), Wait(1.6), Walk(0.0, 0.4), Walk(0.0, -12.9), Depart(KHARIS), Wait(8.3), Photo("under-way", v(1.6, 1.75, -9.7), v(-0.2, 2.3, -17.0), Room, 64.0), Photo("under-way-door", v(-0.5, 1.7, -6.0), v(0.0, 1.35, 1.0), Room, 52.0), Arrive, Walk(0.0, -6.0), Walk(0.0, -2.0), Wait(1.5), Look(0.0, 0.0), Wait(0.8), Snap("arrived")],
            "traveller" => vec![Walk(1.9, 5.4), Wait(1.0), Photo("standing", v(2.9, 1.5, 3.0), v(1.85, 1.05, 5.5), Outside, 42.0), Walk(-1.0, 4.9), Photo("walking", v(-0.7, 1.35, 2.2), v(-1.0, 0.95, 4.9), Outside, 46.0), Run(-7.0, 5.0), Photo("running", v(-6.9, 1.2, 1.4), v(-7.0, 0.95, 5.0), Outside, 46.0)],
            "downs" => world("downs", "downs-near"),
            "downs-late" => world("downs-late", "downs-late-near"),
            "kharis" => world("kharis", "kharis-near"),
            "kharis-late" => world("kharis-late", "kharis-late-near"),
            "ansa" => world("ansa", "ansa-near"),
            "ansa-late" => world("ansa-late", "ansa-late-near"),
            "rock-downs-late" => rock("rock-downs-late-far", "rock-downs-late", "rock-downs-late-close"),
            "rock-kharis" => rock("rock-kharis-far", "rock-kharis", "rock-kharis-close"),
            "rock-kharis-late" => rock("rock-kharis-late-far", "rock-kharis-late", "rock-kharis-late-close"),
            "rock-ansa" => rock("rock-ansa-far", "rock-ansa", "rock-ansa-close"),
            "rock-ansa-late" => rock("rock-ansa-late-far", "rock-ansa-late", "rock-ansa-late-close"),
            "rock-uncharted" => rock("rock-uncharted-far", "rock-uncharted", "rock-uncharted-close"),
            "uncharted" => world("uncharted", "uncharted-near"),
            other => {
                eprintln!("no part of the tour is called {other}");
                vec![]
            }
        };
        Self::new(Kind::Pictures(folder), steps)
    }

    /// One walk, every frame of it: round the case, in at the door, to the desk.
    pub fn film(folder: PathBuf) -> Self {
        use Do::*;
        Self::new(Kind::Film(folder), vec![Wait(0.4), Walk(1.4, 4.6), Look(188.0, 0.0), Walk(0.1, 2.0), Look(180.0, 2.0), Walk(0.0, 0.2), Walk(0.0, -6.0), Look(172.0, 9.0), Walk(0.0, -11.4), Wait(1.5)])
    }

    pub fn bench() -> Self {
        use Do::*;
        Self::new(
            Kind::Bench,
            vec![
                Wait(3.0),
                Measure("the Downs, outside", 6.0),
                Scale(0.5),
                Measure("the Downs, outside", 4.0),
                Scale(1.0),
                Walk(0.7, 2.4),
                Wait(1.6),
                Measure("before the open door", 5.0),
                Scale(0.5),
                Measure("before the open door", 4.0),
                Scale(1.0),
                Walk(0.0, 0.4),
                Walk(0.0, -5.2),
                Look(180.0, 3.0),
                Measure("the hall", 6.0),
                Scale(0.5),
                Measure("the hall", 4.0),
                Scale(1.0),
                Walk(0.0, -12.9),
                Travel(KHARIS),
                Walk(0.0, -5.0),
                Walk(0.0, 0.5),
                Walk(0.6, 5.0),
                Look(10.0, 0.0),
                Measure("Kharis, outside", 6.0),
                Scale(0.5),
                Measure("Kharis, outside", 4.0),
                Scale(1.0),
                Walk(0.0, 0.4),
                Walk(0.0, -5.2),
                Walk(0.0, -12.9),
                Travel(DOWNS),
                Walk(0.0, -5.0),
                Walk(0.0, 0.5),
                Walk(0.6, 5.0),
                Look(10.0, 0.0),
                Measure("Downs again", 3.0),
                Try("reflections"),
                Measure("Downs without reflections", 3.0),
                Try("screen tracing"),
                Measure("Downs without screen tracing", 3.0),
                Try("mask"),
                Measure("Downs without mask", 3.0),
                Try("grass"),
                Measure("Downs without grass", 3.0),
                Try("shadows"),
                Measure("Downs without shadows", 3.0),
                Try("figure"),
                Measure("Downs without figure", 3.0),
            ],
        )
    }

    /// Whether every frame is to last the same, whatever the clock says.
    pub fn even(&self) -> Option<f32> {
        match self.kind {
            Kind::Pictures(_) => Some(1.0 / 30.0),
            Kind::Film(_) => Some(1.0 / 24.0),
            Kind::Bench => None,
        }
    }

    fn done(&mut self) {
        log::info!("{:?} took {} frames and {:.1?}", self.steps.front(), self.frames, self.since.elapsed());
        self.since = std::time::Instant::now();
        self.steps.pop_front();
        (self.t, self.frames) = (0.0, 0);
    }

    /// Takes a frame. Gives false when there is nothing more to do.
    pub fn lead(&mut self, world: &mut World, game: &mut Game, dt: f32) -> bool {
        // Between photographs there is no need to see every moment.
        let moments = match self.kind {
            Kind::Film(_) => 1,
            _ if game.away() => 8,
            _ => 2000,
        };
        let mut asked = Asked::default();
        let mut photo = None;
        for moment in 0..moments {
            let Some(step) = self.steps.front().cloned() else { break };
            // What is measured goes at its own pace, and all else gets there at once.
            let dt = if matches!(self.kind, Kind::Bench) && !matches!(step, Do::Measure(..)) { 1.0 / 30.0 } else { dt };
            asked = Asked::default();
            self.t += dt;
            let turn_to = |yaw: f32, pitch: f32, game: &Game| {
                let by = (yaw - game.orbit.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                let most = 2.4 * dt;
                (Vec2::new(-(by * 3.0 * dt).clamp(-most, most), -((pitch - game.orbit.pitch) * 3.0 * dt).clamp(-most, most)), by.abs() + (pitch - game.orbit.pitch).abs())
            };
            match step {
                Do::Walk(x, z) | Do::Run(x, z) => {
                    let to = Vec2::new(x, z) - Vec2::new(game.who.at.x, game.who.at.z);
                    if to.length() < 0.16 || self.t > 24.0 {
                        if self.t > 24.0 {
                            log::error!("the tour was stopped on its way to {x}, {z}, at {}", game.who.at);
                        }
                        self.done();
                        continue;
                    }
                    // The camera comes round behind; the way is the way whatever it does.
                    let way = to.x.atan2(to.y);
                    let slow = matches!(self.kind, Kind::Film(_));
                    if !slow || to.length() > 1.0 {
                        asked.turn = turn_to(way, -0.05, game).0 * if slow { 0.6 } else { 1.0 };
                    }
                    let yaw = game.orbit.yaw - asked.turn.x;
                    let (ahead, right) = (Vec2::new(yaw.sin(), yaw.cos()), Vec2::new(-yaw.cos(), yaw.sin()));
                    let d = to.normalize();
                    asked.go = Vec2::new(d.dot(right), d.dot(ahead));
                    asked.run = matches!(step, Do::Run(..));
                }
                Do::Look(yaw, pitch) => {
                    let (turn, left) = turn_to(yaw.to_radians(), pitch.to_radians(), game);
                    asked.turn = turn;
                    if left < 0.02 || self.t > 4.0 {
                        self.done();
                    }
                }
                Do::Wait(s) => {
                    if self.t >= s {
                        self.done();
                    }
                }
                Do::Travel(choice) | Do::Depart(choice) => {
                    if self.frames == 0 {
                        self.frames = 1;
                        game.charting = true;
                        game.choice = choice;
                        game.go(world);
                        if matches!(step, Do::Travel(_)) {
                            break;
                        }
                    }
                    if matches!(step, Do::Depart(_)) || !game.away() {
                        self.done();
                    }
                }
                Do::Arrive => {
                    // Something else is making the world: give it its time.
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    if !game.away() {
                        self.done();
                        break;
                    }
                }
                Do::Photo(..) | Do::Rock(..) | Do::Snap(_) => {
                    if moment > 0 {
                        break;
                    }
                }
                Do::Measure(..) => {
                    if moment > 0 {
                        break;
                    }
                }
                Do::Scale(scale) => {
                    world.resource_mut::<PostProcess>().render_scale = scale;
                    self.done();
                }
                Do::Try(what) => {
                    match what {
                        "reflections" => world.resource_mut::<mira::render::ScreenTracing>().reflections = 0.0,
                        "screen tracing" => *world.resource_mut::<mira::render::ScreenTracing>() = Default::default(),
                        "shadows" => world.resource_mut::<mira::render::ShadowSettings>().enabled = false,
                        "grass" => crate::grass::grow(world, None),
                        "mask" => {
                            let gone: Vec<mira::ecs::Entity> = world.query::<(mira::ecs::Entity, &mira::render::Lods, &Transform)>().iter().filter(|(_, _, t)| t.translation.length() < 2.5 && t.translation.y > 0.8).map(|(e, _, _)| e).collect();
                            println!("BENCH {} of the mask go", gone.len());
                            gone.into_iter().for_each(|e| { world.despawn(e); });
                        }
                        "figure" => {
                            let gone: Vec<mira::ecs::Entity> = world.query::<(mira::ecs::Entity, &crate::traveller::Bodily)>().iter().map(|(e, _)| e).collect();
                            gone.into_iter().for_each(|e| { world.despawn(e); });
                        }
                        _ => {
                            let gone: Vec<mira::ecs::Entity> = world.query::<(mira::ecs::Entity, &mira::render::PointLight)>().iter().map(|(e, _)| e).collect();
                            println!("BENCH {} lights go", gone.len());
                            gone.into_iter().for_each(|e| { world.despawn(e); });
                        }
                    }
                    self.done();
                }
            }
            if !matches!(step, Do::Photo(..) | Do::Rock(..) | Do::Snap(_)) {
                game.tick(world, dt, asked);
                game.who.pose(dt);
            }
        }
        let _ = asked;
        // What is asked of the drawing itself.
        match self.steps.front().cloned() {
            Some(step @ (Do::Photo(..) | Do::Rock(..) | Do::Snap(_))) => {
                let name = match step {
                    Do::Photo(name, at, to, space, wide) => {
                        photo = Some((Transform::from_translation(at).looking_at(to, Vec3::Y), space, wide));
                        name
                    }
                    Do::Rock(name, away, wide) => {
                        let (at, to) = game.here.land.before_a_face(away, crate::worlds::Look::of(game.here.choice).sky.sun);
                        photo = Some((Transform::from_translation(at).looking_at(to, Vec3::Y), Space::Outside, wide));
                        name
                    }
                    Do::Snap(name) => name,
                    _ => unreachable!(),
                };
                self.frames += 1;
                if self.frames == 3 {
                    log::info!("{name}: {}", game.who.tell());
                }
                // Held still while the frames settle.
                if let Kind::Pictures(folder) = &self.kind {
                    if self.frames == self.settle {
                        let path = folder.join(format!("{name}.png"));
                        log::warn!("{}", path.display());
                        world.resource_mut::<Screenshot>().request(path);
                    }
                }
                if self.frames > self.settle + 1 && world.resource::<Screenshot>().path.is_none() || !matches!(self.kind, Kind::Pictures(_)) {
                    self.done();
                }
            }
            Some(Do::Measure(name, long)) => {
                self.frames += 1;
                if self.frames == 20 {
                    self.started = Some(std::time::Instant::now());
                }
                if let Some(from) = self.started.filter(|s| s.elapsed().as_secs_f32() > long) {
                    let each = from.elapsed().as_secs_f32() / (self.frames - 20) as f32;
                    let window = world.get_resource::<Window>().map_or(Default::default(), |w| w.size());
                    let line = format!("BENCH {name}: {:.1} frames a second, {:.2} ms, at {}x{}, drawn at {:.0}%", 1.0 / each, each * 1000.0, window.x, window.y, world.resource::<PostProcess>().render_scale * 100.0);
                    println!("{line}");
                    let mut on: Vec<_> = world.resource_mut::<mira::render::RenderGraph>().describe().unwrap_or_default().into_iter().filter_map(|pass| pass.took.map(|took| (took, pass.name))).collect();
                    on.sort_by(|a, b| b.cmp(a));
                    println!("BENCH   recording: {:?}", &on[..on.len().min(5)]);
                    // What the card spent it on, where the card says.
                    let mut passes: Vec<_> = world.resource_mut::<mira::render::RenderGraph>().describe().unwrap_or_default().into_iter().filter_map(|pass| pass.on_card.map(|took| (took, pass.name))).collect();
                    passes.sort_by(|a, b| b.cmp(a));
                    let costly: Vec<_> = passes.iter().take(6).map(|(took, name)| format!("{name} {:.2} ms", took.as_secs_f32() * 1000.0)).collect();
                    println!("BENCH   on the card: {}", if costly.is_empty() { "it does not say".into() } else { costly.join(", ") });
                    self.started = None;
                    self.done();
                }
            }
            _ => {}
        }
        if let (Kind::Film(folder), false) = (&self.kind, self.steps.is_empty()) {
            self.shot += 1;
            world.resource_mut::<Screenshot>().request(folder.join(format!("{:05}.png", self.shot)));
        }
        // On the way to a photograph the drawing may be coarse: nobody sees it.
        if matches!(self.kind, Kind::Pictures(_)) {
            world.resource_mut::<PostProcess>().render_scale = if self.frames > 0 { 1.0 } else { 0.25 };
        }
        game.show(world, if photo.is_some() || self.frames > 0 && self.even().is_some() { 0.0 } else { dt }, photo);
        if self.steps.is_empty() && world.resource::<Screenshot>().path.is_none() {
            world.resource_mut::<Events<AppExit>>().send(AppExit);
            return false;
        }
        true
    }
}
