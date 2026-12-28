//! The yard showing itself: the camera flown past each thing in turn for a minute, on a clock
//! of the game's own, while the tour does what a player would (drops things, drives the car
//! into the wall, sets the barrels off).
//!
//! ```text
//! physics_yard --tour                      # once through, then frame rates
//! physics_yard --tour --frames <folder>    # and every frame as a numbered picture, thirty a second
//! physics_yard --tour --pictures <folder>  # and a picture of each thing
//! ```

use std::{path::PathBuf, time::Instant};

use mira::{
    physics::{blast::Blast, RigidBody},
    prelude::*,
    render::Screenshot,
};

use crate::{
    hud::Words,
    yard::{self, Wander, Yard},
};

/// How long the tour is, in seconds of the game's clock.
pub const LENGTH: f32 = 62.0;

/// What the tour does by itself, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The one in the lane goes to stand in the car's way.
    Stand,
    Sheet,
    Cushion,
    Ball,
    Ragdoll,
    /// The car sets off up its lane.
    Drive,
    Barrels,
}

pub const ACTS: [(f32, Act); 7] = [(12.0, Act::Sheet), (18.5, Act::Cushion), (22.5, Act::Ball), (26.0, Act::Stand), (34.0, Act::Ragdoll), (38.0, Act::Drive), (51.0, Act::Barrels)];

/// When the car stops being driven, after it set off.
const DRIVEN: f32 = 6.0;

/// Where the camera is at each moment: the time, where it is, and what it looks at.
const KEYS: [(f32, Vec3, Vec3); 17] = [
    (0.0, Vec3::new(3.0, 2.4, 34.0), Vec3::new(0.0, 1.0, 0.0)),
    (5.0, Vec3::new(-5.0, 1.75, 21.0), Vec3::new(-14.0, 2.2, 2.0)),
    (9.5, Vec3::new(-10.5, 1.7, 16.0), Vec3::new(-15.0, 3.0, -1.0)),
    (12.5, Vec3::new(-5.5, 1.7, 17.0), Vec3::new(-4.0, 0.7, 12.0)),
    (16.0, Vec3::new(-4.5, 1.7, 2.0), Vec3::new(-1.0, 0.8, -6.0)),
    (19.0, Vec3::new(1.5, 1.6, -0.5), Vec3::new(3.0, 0.6, -5.5)),
    (22.5, Vec3::new(-0.5, 1.6, -2.5), Vec3::new(-2.0, 1.1, -7.0)),
    (26.0, Vec3::new(2.5, 1.8, -3.0), Vec3::new(5.5, 2.2, -9.0)),
    (30.5, Vec3::new(9.5, 1.8, -3.5), Vec3::new(6.0, 2.0, -9.0)),
    (34.0, Vec3::new(4.0, 2.0, 19.0), Vec3::new(8.0, 1.4, 14.0)),
    (37.5, Vec3::new(6.0, 1.8, 24.0), Vec3::new(12.0, 1.0, 22.0)),
    (41.0, Vec3::new(6.5, 1.8, 12.0), Vec3::new(12.0, 1.0, 5.0)),
    (46.0, Vec3::new(6.0, 2.2, 0.0), Vec3::new(12.0, 0.6, 1.0)),
    (49.5, Vec3::new(3.0, 2.2, -6.0), Vec3::new(-6.0, 1.0, -16.0)),
    (54.0, Vec3::new(4.5, 3.0, -4.0), Vec3::new(-6.0, 1.5, -15.0)),
    (58.0, Vec3::new(5.0, 1.8, 12.0), Vec3::new(2.0, 1.4, 6.0)),
    (62.0, Vec3::new(9.0, 3.0, 17.0), Vec3::new(14.0, 4.5, -10.0)),
];

/// The parts of the tour, by when each begins, for the frame rates and the words on the screen.
const PARTS: [(f32, &str, &str); 8] = [
    (0.0, "yard", "The yard, in a gusty wind of 6 m/s"),
    (5.0, "cloth", "Cloth: flags, a curtain in a doorway, a sheet falling on a table"),
    (15.0, "soft", "Soft bodies: a jelly, balls, a cushion"),
    (25.0, "ropes", "Ropes: a crate on a swing, a chain"),
    (33.0, "ragdoll", "A ragdoll dropped on a stack of crates"),
    (37.0, "car", "A car: someone knocked down, a pane of glass, a brick wall"),
    (48.0, "barrels", "Barrels that go off, by a stack of crates"),
    (56.0, "smoke", "Smoke from a campfire and a chimney, bending in the wind"),
];

/// Pictures for `--pictures`, by when they are taken.
const PICTURES: [f32; 10] = [2.0, 10.0, 14.5, 20.5, 28.0, 36.0, 40.5, 43.0, 52.0, 59.0];

/// What the tour leaves behind.
#[derive(Clone, Debug)]
pub enum Out {
    /// Only its frame rates.
    Rates,
    /// Every frame, numbered, at `fps` a second of the game's clock.
    Frames(PathBuf, f32),
    Pictures(PathBuf),
}

/// The tour, while it goes on. A resource.
#[derive(Debug)]
pub struct Tour {
    pub clock: f32,
    pub out: Out,
    /// How many of `ACTS` have been done.
    pub done: usize,
    /// When the car set off.
    pub drove: Option<f32>,
    /// Frames waited for the sky and the grass to come up, and since when.
    waited: u32,
    began: Option<Instant>,
    /// Pictures taken, and whether one is being saved.
    shot: usize,
    saving: bool,
    /// Each frame's time and in which part.
    frames: Vec<(usize, f32)>,
    last: Option<Instant>,
}

impl Tour {
    pub fn new(out: Out) -> Self {
        Self { clock: 0.0, out, done: 0, drove: None, waited: 0, began: None, shot: 0, saving: false, frames: Vec::new(), last: None }
    }

    /// How long a frame is on the game's clock.
    pub fn step(&self) -> f32 {
        match self.out {
            Out::Frames(_, fps) => 1.0 / fps,
            _ => 1.0 / 60.0,
        }
    }

    /// Reads what follows `--tour` on the command line.
    pub fn from_words(args: &[String]) -> anyhow::Result<Option<Self>> {
        if !args.iter().any(|a| a == "--tour") {
            return Ok(None);
        }
        let after = |name: &str| args.iter().position(|a| a == name).and_then(|n| args.get(n + 1)).cloned();
        let folder = |name: &str| -> anyhow::Result<Option<PathBuf>> {
            let Some(folder) = after(name) else { return Ok(None) };
            std::fs::create_dir_all(&folder)?;
            Ok(Some(folder.into()))
        };
        let fps = after("--fps").and_then(|n| n.parse::<f32>().ok()).filter(|n| n.is_finite() && *n >= 1.0).unwrap_or(30.0).min(240.0);
        let out = match (folder("--frames")?, folder("--pictures")?) {
            (Some(frames), _) => Out::Frames(frames, fps),
            (None, Some(pictures)) => Out::Pictures(pictures),
            _ => Out::Rates,
        };
        Ok(Some(Self::new(out)))
    }
}

/// Which part a moment is in.
fn part(t: f32) -> usize {
    PARTS.iter().rposition(|(from, _, _)| t >= *from).unwrap_or(0)
}

/// Does what is due between two moments of the tour, and steers what it steers in between: for
/// the game and for the tests alike.
pub fn act(world: &mut World, tour: &mut Tour, now: f32) {
    while tour.done < ACTS.len() && ACTS[tour.done].0 <= now {
        let what = ACTS[tour.done].1;
        tour.done += 1;
        happen(world, tour, what, now);
    }
    let Some(yard) = world.get_resource::<Yard>().cloned() else { return };
    if let Some(since) = tour.drove {
        drive(world, &yard, now - since);
    }
}

fn happen(world: &mut World, tour: &mut Tour, what: Act, now: f32) {
    let Some(mut yard) = world.get_resource::<Yard>().cloned() else { return };
    match what {
        Act::Stand => {
            if let Some(wander) = yard.people.first().and_then(|p| world.get_mut::<Wander>(*p)) {
                (wander.round, wander.next) = (vec![Vec2::new(yard::IN_LANE.x, yard::IN_LANE.z)], 0);
            }
        }
        Act::Sheet => yard.sheet = Some(yard::drop_sheet(world)),
        Act::Cushion => yard.dropped = Some(yard::drop_on_cushion(world)),
        Act::Ball => {
            let ball = yard::drop_ball(world);
            yard.balls.push(ball);
        }
        Act::Ragdoll => yard.ragdoll = Some(yard::drop_ragdoll(world)),
        Act::Drive => tour.drove = Some(now),
        Act::Barrels => set_off(world, &yard),
    }
    world.insert_resource(yard);
}

/// Sets the barrels off: the first that is there goes, and the rest go with it.
pub fn set_off(world: &mut World, yard: &Yard) {
    if let Some(first) = yard.barrels.iter().copied().find(|barrel| world.has::<Blast>(*barrel)) {
        if let Some(blast) = world.get_mut::<Blast>(first) {
            blast.fuse = 0.0;
        }
    }
}

/// The car up its lane: at whoever stands in it, then through the glass and into the wall, and
/// then the brakes.
fn drive(world: &mut World, yard: &Yard, since: f32) {
    let Some(car) = world.get::<Transform>(yard.car).copied() else { return };
    let walker = yard.people.first().copied().filter(|p| !yard::is_down(world, *p));
    let target = walker.and_then(|p| world.get::<Transform>(p)).map(|t| t.translation).filter(|at| at.z < car.translation.z - 1.5).unwrap_or(yard::WALL_AT - Vec3::Z * 4.0);
    let ahead = car.rotation * Vec3::NEG_Z;
    let to = (target - car.translation) * Vec3::new(1.0, 0.0, 1.0);
    let off = ahead.cross(to).y.atan2(ahead.dot(to));
    let going = since < DRIVEN && car.translation.z > yard::WALL_AT.z - 3.0;
    let controls = if going {
        VehicleControls { throttle: 1.0, steer: (-off * 2.5).clamp(-1.0, 1.0), brake: 0.0, handbrake: 0.0 }
    } else {
        VehicleControls { throttle: 0.0, steer: 0.0, brake: 1.0, handbrake: 0.0 }
    };
    if let Some(own) = world.get_mut::<VehicleControls>(yard.car) {
        *own = controls;
    }
}

/// Where the camera is at a moment, and where it looks.
pub fn camera_at(t: f32) -> (Vec3, Vec3) {
    let t = t.clamp(0.0, LENGTH);
    let n = KEYS.iter().rposition(|key| key.0 <= t).unwrap_or(0).min(KEYS.len() - 2);
    let (a, b) = (KEYS[n], KEYS[n + 1]);
    let before = KEYS[n.saturating_sub(1)];
    let after = KEYS[(n + 2).min(KEYS.len() - 1)];
    let s = ((t - a.0) / (b.0 - a.0).max(1e-3)).clamp(0.0, 1.0);
    // Through each key, going on as it came: Catmull and Rom's curve, for times unevenly apart.
    let curve = |p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3| {
        let wide = b.0 - a.0;
        let m1 = (p2 - p0) / (b.0 - before.0).max(1e-3) * wide;
        let m2 = (p3 - p1) / (after.0 - a.0).max(1e-3) * wide;
        let (s2, s3) = (s * s, s * s * s);
        p1 * (2.0 * s3 - 3.0 * s2 + 1.0) + m1 * (s3 - 2.0 * s2 + s) + p2 * (-2.0 * s3 + 3.0 * s2) + m2 * (s3 - s2)
    };
    (curve(before.1, a.1, b.1, after.1), curve(before.2, a.2, b.2, after.2))
}

/// Before the physics, each frame: the clock, what is due, and the game's clock for the next frame.
pub fn conduct(world: &mut World) {
    let Some(mut tour) = world.remove_resource::<Tour>() else { return };
    let goes_on = tour.frame(world);
    world.insert_resource(tour);
    if !goes_on {
        world.resource_mut::<mira::ecs::Events<AppExit>>().send(AppExit);
    }
}

impl Tour {
    fn frame(&mut self, world: &mut World) -> bool {
        let busy = world.get_resource::<Screenshot>().is_some_and(|shot| shot.path.is_some());
        // The sky's first picture and the grass come up while the clock stands.
        let began = *self.began.get_or_insert_with(Instant::now);
        if self.waited < 30 || began.elapsed().as_secs_f32() < 2.5 || (self.saving && busy) {
            self.waited += 1;
            world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_micros(1)));
            self.place(world);
            return true;
        }
        self.saving = false;
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.frames.push((part(self.clock), (now - last).as_secs_f32()));
        }
        world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f32(self.step())));
        self.clock += self.step();
        let clock = self.clock;
        act(world, self, clock);
        self.place(world);
        match &self.out {
            Out::Rates => {}
            Out::Frames(folder, _) => {
                let path = folder.join(format!("{:05}.png", self.frames.len() + 1));
                world.resource_mut::<Screenshot>().request(path);
                self.saving = true;
            }
            Out::Pictures(folder) => {
                if self.shot < PICTURES.len() && clock >= PICTURES[self.shot] {
                    self.shot += 1;
                    let path = folder.join(format!("yard-{:02}-{}.png", self.shot, PARTS[part(clock)].1));
                    println!("{}", path.display());
                    world.resource_mut::<Screenshot>().request(path);
                    self.saving = true;
                }
            }
        }
        if clock < LENGTH {
            return true;
        }
        self.tell(world);
        false
    }

    /// The camera where it is now, and the words for the part it is in.
    fn place(&self, world: &mut World) {
        let (eye, look) = camera_at(self.clock);
        put_camera(world, eye, look, 62f32.to_radians());
        let (from, _, words) = PARTS[part(self.clock)];
        let into = self.clock - from;
        if let Some(shown) = world.get_resource_mut::<Words>() {
            shown.caption = words.to_string();
            shown.captioned = (into / 0.6).min(1.0).min(((PARTS.get(part(self.clock) + 1).map_or(LENGTH, |p| p.0) - self.clock) / 0.6).max(0.0));
        }
    }

    /// Prints how quickly the frames came, in each part and over all.
    fn tell(&self, world: &World) {
        let size = world.get_resource::<Window>().map(|w| w.size()).unwrap_or_default();
        let rate = |times: &[f32]| {
            let mean = times.iter().sum::<f32>() / times.len().max(1) as f32;
            let mut sorted = times.to_vec();
            sorted.sort_by(f32::total_cmp);
            let worst = sorted.get(sorted.len() * 99 / 100).copied().unwrap_or(0.0);
            (1.0 / mean.max(1e-6), mean * 1000.0, worst * 1000.0)
        };
        for (n, (_, name, _)) in PARTS.iter().enumerate() {
            let times: Vec<f32> = self.frames.iter().filter(|(p, _)| *p == n).map(|(_, t)| *t).collect();
            let (fps, mean, worst) = rate(&times);
            println!("FRAMES {name:8} {fps:6.1} a second, {mean:6.2} ms on average, {worst:6.2} ms at the slowest 1 in 100");
        }
        let all: Vec<f32> = self.frames.iter().map(|(_, t)| *t).collect();
        let (fps, mean, worst) = rate(&all);
        println!("FRAMES all      {fps:6.1} a second, {mean:6.2} ms on average, {worst:6.2} ms at the slowest 1 in 100, at {}x{}, {} frames", size.x, size.y, all.len());
        if let Some(stats) = world.get_resource::<FrameStats>() {
            println!("FRAMES the engine's own work: {:.2} ms a frame", stats.mean().as_secs_f32() * 1000.0);
        }
    }
}

/// Puts the camera somewhere, looking at something, so wide.
pub fn put_camera(world: &mut World, eye: Vec3, look: Vec3, wide: f32) {
    let turn = Transform::from_translation(eye).looking_at(look, Vec3::Y).rotation;
    for (mut at, mut global, mut camera) in world.query::<(&mut Transform, &mut GlobalTransform, &mut Camera)>().iter_mut() {
        (at.translation, at.rotation) = (eye, turn);
        global.0 = at.matrix();
        if camera.fov_y != wide {
            camera.fov_y = wide;
        }
    }
}

/// How fast the car goes, in metres a second.
pub fn car_speed(world: &World, yard: &Yard) -> f32 {
    world.get::<RigidBody>(yard.car).map_or(0.0, |body| body.linear_velocity.length())
}
