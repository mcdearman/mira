//! The game playing itself, for pictures, films and frame rates.
//!
//! ```text
//! field_trip tour <folder> [scene]    # a few pictures of each scene, or of one
//! field_trip film <folder> <scene>    # every frame of one, thirty a second
//! field_trip bench                    # frame rates, with no wait for the screen
//! ```

use std::{path::PathBuf, time::Duration};

use mira::{
    glam::{Quat, Vec2, Vec3},
    prelude::*,
    render::{PostProcess, RenderGraph, Screenshot},
};

use crate::{
    camera::{Photo, Rig},
    chase::{self, Bus, Chase},
    game::Game,
    land,
    pilot::{Pilot, Way},
    powers::{self, Power},
    show, vehicle,
    specs::BUS,
};

/// A stretch of a chase, set up and driven by itself.
#[derive(Clone, Copy)]
struct Scene {
    name: &'static str,
    way: Way,
    pace: f32,
    /// Where it begins: on a road, or in a field.
    road: bool,
    trouble: f32,
    helicopter: bool,
    /// Or from beside the bus: how far right of it, up and back, and how wide, in degrees.
    beside: Option<(Vec3, f32)>,
    /// Seconds in: when its pictures are taken; and for a film, from the first to the last.
    at: &'static [f32],
    seed: u32,
    /// What the bus has to begin with, and what stands how far ahead of it, how well guarded.
    has: Option<Power>,
    ahead: Option<(Power, u8, f32)>,
}

const SCENES: &[Scene] = &[
    Scene { name: "field", way: Way::Fields, pace: 24.0, road: false, trouble: 60.0, helicopter: false, beside: None, at: &[7.0, 11.0], seed: 11, has: None, ahead: None },
    Scene { name: "air", way: Way::Fields, pace: 18.0, road: false, trouble: 170.0, helicopter: true, beside: None, at: &[22.0, 27.0, 32.0], seed: 12, has: None, ahead: None },
    Scene { name: "road", way: Way::Road, pace: 24.0, road: true, trouble: 5.0, helicopter: false, beside: None, at: &[5.0, 9.0], seed: 3, has: None, ahead: None },
    Scene { name: "spikes", way: Way::Road, pace: 21.0, road: true, trouble: 112.0, helicopter: false, beside: None, at: &[10.5, 14.6, 15.4, 16.2, 17.5], seed: 9, has: None, ahead: None },
    Scene { name: "ram", way: Way::Fields, pace: 17.0, road: false, trouble: 45.0, helicopter: false, beside: None, at: &[12.4, 13.0, 13.4, 14.0, 15.0], seed: 5, has: None, ahead: None },
    Scene { name: "flip", way: Way::Over(1.0), pace: 27.0, road: true, trouble: 45.0, helicopter: false, beside: None, at: &[1.2, 2.4, 5.0, 6.0, 6.8, 8.0], seed: 5, has: None, ahead: None },
    Scene { name: "boxed", way: Way::Straight, pace: 0.0, road: false, trouble: 60.0, helicopter: false, beside: Some((Vec3::new(9.0, 6.0, 15.0), 55.0)), at: &[13.0, 16.4, 16.8, 17.4, 18.4], seed: 11, has: None, ahead: None },
    Scene { name: "swat", way: Way::Fields, pace: 17.0, road: false, trouble: 255.0, helicopter: false, beside: None, at: &[14.0, 18.0, 22.0], seed: 14, has: None, ahead: None },
    Scene { name: "nitro", way: Way::Prizes, pace: 16.0, road: false, trouble: 20.0, helicopter: false, beside: None, at: &[2.6, 5.0, 6.2, 8.0, 10.0], seed: 11, has: None, ahead: Some((Power::Nitro, 1, 85.0)) },
    Scene { name: "tyres", way: Way::Straight, pace: 17.0, road: false, trouble: 60.0, helicopter: false, beside: None, at: &[2.6, 3.9, 4.6, 5.6], seed: 13, has: Some(Power::Tyres), ahead: Some((Power::Tyres, 2, 72.0)) },
    Scene { name: "blade", way: Way::Straight, pace: 19.0, road: false, trouble: 60.0, helicopter: false, beside: None, at: &[2.6, 3.7, 3.9, 4.2, 4.8], seed: 13, has: Some(Power::Blade), ahead: Some((Power::Blade, 3, 72.0)) },
    Scene { name: "guarded", way: Way::Prizes, pace: 16.0, road: false, trouble: 200.0, helicopter: true, beside: None, at: &[5.0, 9.0, 13.0], seed: 17, has: None, ahead: Some((Power::Nitro, 4, 150.0)) },
];

enum Kind {
    Pictures(PathBuf),
    Film(PathBuf),
    Bench,
}

pub struct Tour {
    scenes: Vec<Scene>,
    kind: Kind,
    set: bool,
    t: f32,
    shot: usize,
    frame: u32,
    asked: bool,
    started: Option<(std::time::Instant, u32)>,
}

impl Tour {
    fn of(kind: Kind, name: Option<&str>) -> anyhow::Result<Self> {
        let scenes: Vec<Scene> = SCENES.iter().filter(|scene| name.is_none_or(|name| scene.name == name)).copied().collect();
        anyhow::ensure!(!scenes.is_empty(), "no scene is called that: there are {}", SCENES.iter().map(|s| s.name).collect::<Vec<_>>().join(", "));
        Ok(Self { scenes, kind, set: false, t: 0.0, shot: 0, frame: 0, asked: false, started: None })
    }

    pub fn from_words(args: &[String]) -> anyhow::Result<Option<Self>> {
        let word = |n: usize| args.get(n).map(String::as_str);
        let folder = |n: usize| -> anyhow::Result<PathBuf> {
            let folder = PathBuf::from(word(n).unwrap_or("pictures"));
            std::fs::create_dir_all(&folder)?;
            Ok(folder)
        };
        Ok(match word(0) {
            Some("tour") => Some(Self::of(Kind::Pictures(folder(1)?), word(2))?),
            Some("film") => Some(Self::of(Kind::Film(folder(1)?), Some(word(2).unwrap_or("air")))?),
            Some("bench") => Some(Self::of(Kind::Bench, word(1))?),
            _ => None,
        })
    }
}

fn set_up(world: &mut World, scene: &Scene) {
    show::clear(world);
    chase::begin(world, scene.seed, 0, true);
    let (at, heading) = if scene.road { chase::start() } else { (field(), 0.6) };
    let bus = world.query_filtered::<Entity, With<Bus>>().iter().next().expect("a bus");
    let over = matches!(scene.way, Way::Over(_));
    let (mut t, mut body, collider, v, _) = vehicle::bundle(&BUS, at, heading, if over { 24.0 } else { 12.0 });
    if over {
        // On its way already, as after a bad knock: it takes more than the wheel to put it over.
        (t.rotation, t.translation.y) = (t.rotation * Quat::from_rotation_z(0.6), t.translation.y + 0.55);
        body.angular_velocity = t.forward() * -2.2;
    }
    world.insert(bus, (t, body, collider, v));
    let chase = world.resource_mut::<Chase>();
    chase.trouble = scene.trouble;
    // There is something to see soon.
    chase.ram_in = 9.0;
    if let Some(kind) = scene.has {
        chase.powers.give(kind, 2);
    }
    if let Some((kind, level, far)) = scene.ahead {
        let way = Vec2::new(heading.sin(), -heading.cos());
        powers::put(world, kind, level, at + way * far, -way, 1.0);
    }
    world.insert_resource(Pilot { way: scene.way, pace: scene.pace });
    let rig = world.resource_mut::<Rig>();
    rig.reset();
    rig.helicopter = scene.helicopter;
}

/// A wide open piece of soil near where a run begins.
fn field() -> Vec2 {
    let mut best = (0, Vec2::new(100.0, 100.0));
    for n in 0..900 {
        let at = Vec2::new((n % 30) as f32 * 24.0, (n / 30) as f32 * 24.0) - Vec2::splat(360.0);
        let open = (0..40).filter(|k| {
            let out = Vec2::new(0.56, -0.83) * (*k as f32 * 6.0) + Vec2::new(0.83, 0.56) * ((k % 5) as f32 - 2.0) * 9.0;
            land::spot(at.x + out.x, at.y + out.y).ground == land::Ground::Soil
        });
        let open = open.count();
        if open > best.0 {
            best = (open, at);
        }
    }
    best.1
}

/// Runs before the physics, once the game is ready.
pub fn conduct(world: &mut World) {
    if !world.resource::<Game>().ready() {
        return;
    }
    let Some(mut tour) = world.remove_resource::<Tour>() else { return };
    if tour.conduct(world) {
        world.insert_resource(tour);
    } else {
        world.resource_mut::<mira::ecs::Events<mira::app::AppExit>>().send(mira::app::AppExit);
    }
}

impl Tour {
    fn conduct(&mut self, world: &mut World) -> bool {
        let Some(scene) = self.scenes.first().copied() else { return false };
        let busy = world.resource::<Screenshot>().path.is_some();
        if !self.set {
            self.set = true;
            set_up(world, &scene);
            (self.t, self.shot, self.asked, self.frame) = (0.0, 0, false, 0);
            // Land there.
            world.resource_mut::<Time>().set_scale(1.0);
        }
        // The land and what stands on it come up while everything waits.
        if !crate::world::ready(world) || self.frame < 4 {
            self.frame += 1;
            world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_micros(1)));
            return true;
        }
        self.t += world.resource::<Time>().delta_secs();
        // Whoever is driving presses the key when there is something to press it for.
        let chase = world.resource_mut::<Chase>();
        chase.heave.asked |= chase.rolled > 0.2 || chase.boxed > 0.4;
        if let Some((from, wide)) = scene.beside {
            let bus = world.query_filtered::<&Transform, With<Bus>>().iter().next().map_or(Transform::IDENTITY, |at| *at);
            let turn = Quat::from_rotation_y(-vehicle::heading(bus.rotation));
            world.insert_resource(Photo { from: turn * from, to: Vec3::Y * 0.6, wide: wide.to_radians() });
        }
        match &self.kind {
            Kind::Bench => {
                // Once only: being told to follow the clock begins it again from nothing.
                if self.started.is_none() {
                    world.resource_mut::<Time>().set_fixed_step(None);
                }
                let since = self.started.get_or_insert((std::time::Instant::now(), 0));
                since.1 += 1;
                let long = since.0.elapsed().as_secs_f32();
                // The first seconds are for things to come up in.
                if self.shot == 0 && long > 6.0 {
                    self.shot = 1;
                    self.started = Some((std::time::Instant::now(), 0));
                } else if self.shot == 1 && long > 8.0 {
                    let each = long / since.1 as f32;
                    tell(world, scene.name, each);
                    self.started = None;
                    self.next(world);
                }
            }
            Kind::Pictures(folder) => {
                let due = scene.at[self.shot];
                if busy {
                    return true;
                }
                if self.asked {
                    self.asked = false;
                    self.shot += 1;
                    if self.shot >= scene.at.len() {
                        self.next(world);
                    }
                    return true;
                }
                // Quickly to within a second of it, and then frame by frame.
                let near = due - self.t;
                let step = if near > 0.7 { 1.0 / 20.0 } else { 1.0 / 60.0 };
                world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f32(step)));
                world.resource_mut::<PostProcess>().render_scale = if near > 0.7 { 0.5 } else { 1.0 };
                if near <= 0.0 {
                    let path = folder.join(format!("{}-{}.png", scene.name, self.shot + 1));
                    println!("{}", path.display());
                    world.resource_mut::<Screenshot>().request(path);
                    self.asked = true;
                }
            }
            Kind::Film(folder) => {
                let (from, to) = (scene.at[0] - 1.0, scene.at[scene.at.len() - 1] + 1.0);
                let near = from - self.t;
                let step = if near > 0.7 { 1.0 / 20.0 } else { 1.0 / 30.0 };
                world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f32(step)));
                world.resource_mut::<PostProcess>().render_scale = if near > 0.7 { 0.5 } else { 1.0 };
                if near <= 0.0 {
                    self.shot += 1;
                    world.resource_mut::<Screenshot>().request(folder.join(format!("{:05}.png", self.shot)));
                }
                if self.t > to {
                    self.next(world);
                }
            }
        }
        true
    }

    fn next(&mut self, world: &mut World) {
        self.scenes.remove(0);
        self.set = false;
        world.remove_resource::<Photo>();
        self.shot = 0;
    }
}

fn tell(world: &mut World, name: &str, each: f32) {
    let size = world.get_resource::<Window>().map_or(Default::default(), |w| w.size());
    let scale = world.resource::<PostProcess>().render_scale;
    let vehicles = world.query::<&vehicle::Vehicle>().iter().count();
    let puffs = world.resource::<Particles>().len();
    println!("BENCH {name}: {:.1} frames a second, {:.2} ms, at {}x{} drawn at {:.0}%, {vehicles} vehicles, {puffs} puffs", 1.0 / each, each * 1000.0, size.x, size.y, scale * 100.0);
    let passes = world.resource_mut::<RenderGraph>().describe().unwrap_or_default();
    let list = |mut all: Vec<(Duration, String)>| {
        all.sort_by(|a, b| b.cmp(a));
        all.iter().take(6).map(|(took, name)| format!("{name} {:.2} ms", took.as_secs_f32() * 1000.0)).collect::<Vec<_>>().join(", ")
    };
    println!("BENCH   on the card: {}", list(passes.iter().filter_map(|p| p.on_card.map(|took| (took, p.name.to_string()))).collect()));
    println!("BENCH   recording: {}", list(passes.iter().filter_map(|p| p.took.map(|took| (took, p.name.to_string()))).collect()));
    let work = world.resource::<mira::live::FrameStats>().mean();
    println!("BENCH   the engine's own work: {:.2} ms", work.as_secs_f32() * 1000.0);
}
