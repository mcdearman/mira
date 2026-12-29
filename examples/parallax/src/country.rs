//! The planet about the eye, made as one goes: which pieces of ground are drawn, the threads
//! that make the next ones, and the stones that lie on them.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Condvar, Mutex, RwLock,
    },
};

use mira::{
    glam::{DVec3, Mat4, Quat, Vec2, Vec3, Vec4},
    prelude::*,
    render::{Lods, Mesh, Surface, SurfaceValues, Water},
};

use crate::{
    globe::{Frame, Spot},
    grass::Meadow,
    land::Land,
    noise::on_every_core,
    pieces::{beyond, choose, period, Key, Piece, Relief, Shape},
    strew::{self, kinds, Lies},
    worlds::{Block, Scenery},
};

/// How long a piece takes to come in, in seconds.
const COMES: f32 = 0.35;
/// How many pieces may be handed to the card in a frame.
const HANDED: usize = 5;
/// How many are kept that are not drawn, for when one turns back.
const KEPT: usize = 700;

/// Work for the threads, each with what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Job {
    Ground(Key),
    Strew(usize, Key),
    /// Grass about a place in the scene, in the frame of that number.
    Grass(i32, i32, u32),
}

enum Done {
    Ground(Box<Piece>, u32),
    Strew(usize, Key, Vec<Lies>),
    Grass(Box<Meadow>, (i32, i32, u32)),
}

/// What the threads work from. The number goes up when the land is changed.
struct Plan {
    land: Land,
    relief: Arc<Relief>,
    sun: DVec3,
    frame: Frame,
    /// How far the frame has gone along: see [`Meadow`].
    gone: Vec2,
    number: u32,
}

struct Shared {
    plan: RwLock<Plan>,
    /// What is wanted, the most wanted last, and what is being made.
    work: Mutex<(Vec<Job>, HashSet<Job>)>,
    wake: Condvar,
    stop: std::sync::atomic::AtomicBool,
}

/// The threads. They stop when it is let go.
struct Crew {
    shared: Arc<Shared>,
    done: Receiver<Done>,
}

impl Drop for Crew {
    fn drop(&mut self) {
        // Under the lock, so that none is between looking and waiting.
        let _work = self.shared.work.lock();
        self.shared.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.shared.wake.notify_all();
    }
}

impl Crew {
    fn new(plan: Plan) -> Self {
        let (send, done) = channel();
        let shared = Arc::new(Shared { plan: RwLock::new(plan), work: Mutex::default(), wake: Condvar::new(), stop: false.into() });
        // One core is left to the game and one to all else.
        let hands = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(2)).clamp(1, 6);
        for _ in 0..hands {
            let (shared, send) = (shared.clone(), send.clone());
            std::thread::spawn(move || Self::work(&shared, &send));
        }
        Self { shared, done }
    }

    fn work(shared: &Shared, send: &Sender<Done>) {
        loop {
            let job = {
                let mut work = shared.work.lock().unwrap();
                loop {
                    if shared.stop.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    if let Some(job) = work.0.pop() {
                        work.1.insert(job);
                        break job;
                    }
                    work = shared.wake.wait(work).unwrap();
                }
            };
            let (land, relief, sun, frame, gone, number) = {
                let plan = shared.plan.read().unwrap();
                (plan.land, plan.relief.clone(), plan.sun, plan.frame, plan.gone, plan.number)
            };
            let done = match job {
                Job::Ground(key) => Done::Ground(Box::new(Piece::make(&land, &relief, sun, key)), number),
                Job::Strew(kind, key) => Done::Strew(kind, key, strew::strewn(&land, kind, key)),
                Job::Grass(x, y, of) => Done::Grass(Box::new(Meadow::about(&land, &frame, Vec2::new(x as f32, y as f32), gone)), (x, y, of)),
            };
            if send.send(done).is_err() {
                return;
            }
        }
    }

    /// Asks for these and nothing else, the most wanted last.
    fn ask(&self, mut jobs: Vec<Job>) {
        let mut work = self.shared.work.lock().unwrap();
        jobs.retain(|job| !work.1.contains(job));
        let any = !jobs.is_empty();
        work.0 = jobs;
        drop(work);
        if any {
            self.shared.wake.notify_all();
        }
    }

    fn taken_in(&self, job: Job) {
        self.shared.work.lock().unwrap().1.remove(&job);
    }
}

/// The pieces and stones a place needs, made before it is stood in.
pub struct Stock {
    pub land: Land,
    pub frame: Frame,
    sun: DVec3,
    relief: Arc<Relief>,
    pieces: Vec<Piece>,
    stones: Vec<(usize, Key, Vec<Lies>)>,
}

impl Stock {
    /// Makes all that is seen from a frame's nought, on every core.
    pub fn new(land: Land, frame: Frame, sun: DVec3) -> Self {
        let relief = Arc::new(Relief::new(land));
        let eye = frame.to_planet(Vec3::Y * 2.0);
        let mut made: HashMap<Key, Piece> = HashMap::new();
        loop {
            let (_, ask) = choose(&land, eye, Key::smallest(&land), &|key| made.get(&key).map(|p| p.shape));
            if ask.is_empty() {
                break;
            }
            let new = on_every_core(ask.len(), |i| Piece::make(&land, &relief, sun, ask[i].1));
            made.extend(new.into_iter().map(|piece| (piece.key, piece)));
        }
        let wanted = about(&land, &frame, eye);
        let stones = on_every_core(wanted.len(), |i| (wanted[i].1, wanted[i].2, strew::strewn(&land, wanted[i].1, wanted[i].2)));
        Self { land, frame, sun, relief, pieces: made.into_values().collect(), stones }
    }
}

/// The squares of stones about an eye, each with how far off it is.
fn about(land: &Land, frame: &Frame, eye: DVec3) -> Vec<(f32, usize, Key)> {
    let mut out = Vec::new();
    let way = eye.normalize();
    let high = eye.length() - land.globe.radius;
    let here = land.globe.spot(way);
    let _ = frame;
    for (kind, (size, reach)) in kinds().iter().enumerate() {
        let level = Key::level_of(land, *size);
        let size = Key { level, ..Key::root(0) }.size(land);
        let ground = land.height(here, 8.0) as f64;
        let up = (high - ground).max(0.0);
        if up > *reach {
            continue;
        }
        let far = (reach / size).ceil() as i32;
        let mut seen = HashSet::new();
        for y in -far..=far {
            for x in -far..=far {
                let spot = land.globe.beside(here, mira::glam::DVec2::new(x as f64, y as f64) * size);
                let key = Key::of(land, spot, level);
                let middle = land.globe.way(key.middle(land));
                let away = (middle.distance(way) * land.globe.radius).hypot(up);
                if away - size * 0.7 < *reach && seen.insert(key) {
                    out.push((away as f32 / *reach as f32, kind, key));
                }
            }
        }
    }
    out
}

/// A piece on the card, drawn or not.
struct Held {
    shape: Shape,
    mesh: Handle<Mesh>,
    water: Option<Handle<Mesh>>,
    drawn: Option<Drawn>,
    /// The frame it was last wanted in.
    last: u64,
    /// Of land that has been changed since.
    stale: bool,
}

struct Drawn {
    ground: Entity,
    water: Option<Entity>,
    /// How far it has come in, or gone out, 0 to 1.
    t: f32,
    leaves: bool,
}

/// The land as it lies in a scene: places on its level, and heights over that.
#[derive(Clone, Copy, Debug)]
pub struct Here {
    pub land: Land,
    pub frame: Frame,
}

impl Here {
    /// How high the ground is over the scene's nought.
    pub fn height(&self, p: Vec2) -> f32 {
        let (spot, level) = self.frame.over(&self.land.globe, p);
        (self.land.height(spot, 0.0) as f64 - level) as f32
    }

    /// Where to stand to look at rock: `away` metres before the foot of the steepest face that
    /// the sun is on, not too far from the scene's nought. From there, and toward what.
    pub fn before_a_face(&self, away: f32, sun: Vec3) -> (Vec3, Vec3) {
        let toward = Vec2::new(sun.x, sun.z).normalize_or(Vec2::Y);
        let mut best = (0.0, Vec2::Y, 100.0);
        for i in 0..96 {
            let way = Vec2::from_angle(i as f32 * std::f32::consts::TAU / 96.0);
            let lit = (0.25 - way.dot(toward)).max(0.02);
            for j in 0..72 {
                let r = 70.0 + j as f32 * 4.0;
                let h = |r: f32| self.height(way * r);
                let rise = h(r + 14.0) - h(r);
                let worth = rise.min(40.0) * lit / (1.0 + r / 260.0);
                // Not from within the ship.
                if h(r) > 8.0 && worth > best.0 && (r - away).abs() > 16.0 {
                    best = (worth, way, r);
                }
            }
        }
        let (_, way, r) = best;
        let (eye, face) = (way * (r - away), way * (r + 6.0));
        let from = Vec3::new(eye.x, self.height(eye) + 1.8, eye.y);
        (from, Vec3::new(face.x, crate::noise::lerp(from.y, self.height(face), 0.6), face.y))
    }

    /// And the water, where there is any about.
    pub fn water(&self, p: Vec2) -> Option<f32> {
        let (spot, level) = self.frame.over(&self.land.globe, p);
        self.land.stand(spot, 0.0).water.map(|water| (water as f64 - level) as f32)
    }
}

/// What the pieces are drawn with.
#[derive(Clone)]
pub struct Paint {
    pub ground: Material,
    /// What the water is like: each piece of it has a mesh of its own.
    pub water: fn(Handle<Mesh>) -> Water,
    /// For each shape of thing that lies about, its levels of detail.
    pub shapes: Vec<Lods>,
}

pub struct Country {
    pub land: Land,
    /// What the scene is measured from.
    pub frame: Frame,
    crew: Crew,
    paint: Paint,
    held: HashMap<Key, Held>,
    /// The last of a piece that has been made anew, until the new one has come in.
    leaving: Vec<(Handle<Mesh>, Option<Handle<Mesh>>, Drawn)>,
    stones: HashMap<(usize, Key), (Vec<Lies>, Vec<Entity>)>,
    /// What one walks round, near by.
    pub blocks: Vec<Block>,
    blocks_for: Option<Vec3>,
    turn: u64,
    /// Whether grass grows here, where the middle of what is grown is, and of what is asked for.
    grassy: bool,
    grown: Option<(i32, i32, u32)>,
    frames: u32,
    /// What the planet's air, its sun and its weather are like from above: see `air.wgsl`.
    above: [Vec4; 3],
    /// Seen from so high that its waters are painted on it.
    aloft: bool,
    /// How high the ground or the water under the eye is, over the round of the planet.
    low: f32,
    /// How many pieces are still wanted, for whoever waits for them.
    pub wanted: usize,
}

impl Country {
    pub fn new(stock: Stock, paint: Paint, grassy: bool, above: [Vec4; 3], meshes: &mut Assets<Mesh>, commands: &mut Commands) -> Self {
        let Stock { land, frame, sun, relief, pieces, stones } = stock;
        let crew = Crew::new(Plan { land, relief, sun, frame, gone: Vec2::ZERO, number: 0 });
        let mut country = Self { land, frame, crew, paint, held: HashMap::new(), leaving: vec![], stones: HashMap::new(), blocks: vec![], blocks_for: None, turn: 0, grassy, grown: grassy.then_some((0, 0, 0)), frames: 0, wanted: 0, above, aloft: false, low: 0.0 };
        country.low = country.under(country.frame.at);
        for piece in pieces {
            country.hold(piece, meshes);
        }
        let eye = frame.to_planet(Vec3::Y * 2.0);
        let (draw, _) = country.choose(eye, Key::smallest(&land));
        for key in draw {
            if !beyond(&land, eye, &country.held[&key].shape) {
                country.show(key, 1.0, commands);
            }
        }
        for (kind, key, lies) in stones {
            country.lay(kind, key, lies, commands);
        }
        country
    }

    fn choose(&self, eye: DVec3, smallest: u8) -> (Vec<Key>, Vec<(f32, Key)>) {
        choose(&self.land, eye, smallest, &|key| self.held.get(&key).map(|held| held.shape))
    }

    fn hold(&mut self, piece: Piece, meshes: &mut Assets<Mesh>) {
        let held = Held { shape: piece.shape, mesh: meshes.add(piece.ground), water: piece.water.map(|water| meshes.add(water)), drawn: None, last: self.turn, stale: false };
        self.held.insert(piece.key, held);
    }

    /// Where a thing in the planet's own axes is in the scene.
    fn set(&self, middle: DVec3) -> Transform {
        Transform::from_translation(self.frame.to_scene(middle).as_vec3()).with_rotation(self.frame.turned().as_quat())
    }

    /// Draws a piece that is held, from `t` of the way in.
    fn show(&mut self, key: Key, t: f32, commands: &mut Commands) {
        let at = self.set(self.held[&key].shape.middle);
        let held = self.held.get_mut(&key).unwrap();
        let ground = commands.spawn((at, Mesh3d(held.mesh), Material { translucency: comes(t, false), ..self.paint.ground }, Surface::new("parallax::ground"), Scenery)).id();
        let water = held.water.filter(|_| !self.aloft).map(|water| commands.spawn((at, (self.paint.water)(water), Scenery)).id());
        held.drawn = Some(Drawn { ground, water, t, leaves: false });
    }

    fn lay(&mut self, kind: usize, key: Key, lies: Vec<Lies>, commands: &mut Commands) {
        let turned = self.frame.turned().as_quat();
        let entities = lies
            .iter()
            .filter(|one| one.shape < self.paint.shapes.len())
            .map(|one| {
                let at = self.laid(one, turned);
                commands.spawn((at, self.paint.shapes[one.shape].clone(), Surface::new("parallax::rock"), Scenery)).id()
            })
            .collect();
        self.stones.insert((kind, key), (lies, entities));
        self.blocks_for = None;
    }

    fn laid(&self, one: &Lies, turned: Quat) -> Transform {
        Transform::from_translation(self.frame.to_scene(one.at).as_vec3()).with_rotation(turned * one.turn).with_scale(one.scale)
    }

    /// How much of it there is, for whoever measures: what is drawn of the ground, seen or not.
    pub fn tally(&self, world: &World) -> String {
        let meshes = world.resource::<Assets<Mesh>>();
        let drawn: Vec<_> = self.held.values().filter(|held| held.drawn.is_some()).collect();
        let triangles: usize = drawn.iter().filter_map(|held| meshes.get(held.mesh)).map(|mesh| mesh.indices.len() / 3).sum();
        let stones: usize = self.stones.values().map(|(lies, _)| lies.len()).sum();
        format!("{} pieces of ground in {triangles} triangles, {stones} stones", drawn.len())
    }

    pub fn here(&self) -> Here {
        Here { land: self.land, frame: self.frame }
    }

    /// Goes on with it all, for an eye in the scene that moves at some speed.
    pub fn follow(&mut self, world: &mut World, eye: Vec3, speed: f32, flies: bool, dt: f32) -> Option<Meadow> {
        self.turn += 1;
        let mut meadow = None;
        self.waters_for(world, self.frame.to_planet(eye), dt);
        let number = self.crew.shared.plan.read().unwrap().number;
        // What has been made. The rest waits where it is, and is taken in next time.
        let mut handed = 0;
        let mut came = Vec::new();
        while handed < HANDED {
            let Ok(done) = self.crew.done.try_recv() else { break };
            handed += matches!(done, Done::Ground(..)) as usize;
            came.push(done);
        }
        let mut commands_for = Vec::new();
        for done in came {
            match done {
                Done::Ground(piece, of) => {
                    let key = piece.key;
                    self.crew.taken_in(Job::Ground(key));
                    if of != number && self.pressed(key) {
                        continue;
                    }
                    let was = self.held.remove(&key);
                    self.hold(*piece, world.resource_mut::<Assets<Mesh>>());
                    if let Some(was) = was {
                        if let Some(drawn) = was.drawn {
                            // The new one comes in as the last goes.
                            commands_for.push(key);
                            self.leaving.push((was.mesh, was.water, Drawn { t: 0.0, leaves: true, ..drawn }));
                        } else {
                            let meshes = world.resource_mut::<Assets<Mesh>>();
                            meshes.remove(was.mesh);
                            was.water.map(|water| meshes.remove(water));
                        }
                    }
                }
                Done::Strew(kind, key, lies) => {
                    self.crew.taken_in(Job::Strew(kind, key));
                    if !self.stones.contains_key(&(kind, key)) {
                        world.with_commands(|commands| self.lay(kind, key, lies, commands));
                    }
                }
                Done::Grass(new, (x, y, of)) => {
                    self.crew.taken_in(Job::Grass(x, y, of));
                    if of == self.frames {
                        self.grown = Some((x, y, of));
                        meadow = Some(*new);
                    }
                }
            }
        }
        world.with_commands(|commands| commands_for.into_iter().for_each(|key| self.show(key, 0.0, commands)));

        // Going fast, the smallest would be gone before they were seen.
        let at = self.frame.to_planet(eye);
        let every = (speed * 0.35).max(1.0);
        let smallest = Key::smallest(&self.land) - (every.log2() - 2.5).clamp(0.0, 5.0) as u8;
        let (draw, mut ask) = self.choose(at, smallest);
        for key in &draw {
            let mut up = Some(*key);
            // What it was cut from is wanted as long as it is.
            while let Some(key) = up {
                match self.held.get_mut(&key) {
                    Some(held) if held.last != self.turn => held.last = self.turn,
                    _ => break,
                }
                up = (key.level > 0).then(|| Key { level: key.level - 1, x: key.x / 2, y: key.y / 2, ..key });
            }
        }
        // What is round the other side is kept, and not drawn.
        let wanted: HashSet<Key> = draw.into_iter().filter(|key| !beyond(&self.land, at, &self.held[key].shape)).collect();
        let new: Vec<Key> = wanted.iter().copied().filter(|key| self.held[key].drawn.is_none()).collect();
        world.with_commands(|commands| new.into_iter().for_each(|key| self.show(key, 0.0, commands)));
        self.pass(world, &wanted, dt);

        ask.extend(self.held.iter().filter(|(_, held)| held.stale && held.drawn.is_some()).map(|(key, _)| (-0.5, *key)));
        ask.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.wanted = ask.len();
        self.stones_about(world, at);
        let mut jobs: Vec<Job> = Vec::new();
        let near = about(&self.land, &self.frame, at);
        let mut lay: Vec<_> = near.into_iter().filter(|(_, kind, key)| !self.stones.contains_key(&(*kind, *key))).collect();
        lay.sort_by(|a, b| b.0.total_cmp(&a.0));
        jobs.extend(lay.iter().map(|(_, kind, key)| Job::Strew(*kind, *key)));
        jobs.extend(ask.iter().map(|(_, key)| Job::Ground(*key)));
        // The nearest stones before the last of the ground.
        jobs.extend(lay.iter().rev().take(2).map(|(_, kind, key)| Job::Strew(*kind, *key)));
        if let Some(job) = self.grass_about(eye, flies) {
            jobs.push(job);
        }
        self.crew.ask(jobs);
        self.keep_few(world);
        meadow
    }

    /// Moves what comes in and goes out on by a moment.
    fn pass(&mut self, world: &mut World, wanted: &HashSet<Key>, dt: f32) {
        let step = dt / COMES;
        let mut gone = Vec::new();
        let mut looks: Vec<(Entity, f32)> = Vec::new();
        for (key, held) in &mut self.held {
            let Some(drawn) = &mut held.drawn else { continue };
            let leaves = !wanted.contains(key);
            if leaves != drawn.leaves {
                // It turns back from as far as it has come.
                drawn.t = 1.0 - drawn.t;
                drawn.leaves = leaves;
            } else if drawn.t >= 1.0 && !leaves {
                continue;
            }
            drawn.t += step;
            looks.push((drawn.ground, comes(drawn.t, leaves)));
            if leaves && drawn.t >= 1.0 {
                let drawn = held.drawn.take().unwrap();
                gone.extend([Some(drawn.ground), drawn.water].into_iter().flatten());
            }
        }
        let mut meshes = Vec::new();
        self.leaving.retain_mut(|(mesh, water, drawn)| {
            drawn.t += step;
            looks.push((drawn.ground, comes(drawn.t, true)));
            if drawn.t >= 1.0 {
                gone.extend([Some(drawn.ground), drawn.water].into_iter().flatten());
                meshes.extend([Some(*mesh), *water].into_iter().flatten());
            }
            drawn.t < 1.0
        });
        for (entity, look) in looks {
            if let Some(material) = world.get_mut::<Material>(entity) {
                material.translucency = look;
            }
        }
        for entity in gone {
            world.despawn(entity);
        }
        for mesh in meshes {
            world.resource_mut::<Assets<Mesh>>().remove(mesh);
        }
    }

    /// Takes away the stones that are too far off, and finds the ones that are in the way.
    fn stones_about(&mut self, world: &mut World, eye: DVec3) {
        let land = &self.land;
        // As far as they are asked for by, and a little more: see `about`.
        let way = eye.normalize();
        let up = (eye.length() - land.globe.radius - land.height(land.globe.spot(way), 8.0) as f64).max(0.0);
        let far: Vec<_> = self
            .stones
            .keys()
            .filter(|(kind, key)| {
                let away = (land.globe.way(key.middle(land)).distance(way) * land.globe.radius).hypot(up);
                away - key.size(land) > kinds()[*kind].1 * 1.2 + 400.0 * (*kind as f64 / 2.0)
            })
            .copied()
            .collect();
        for which in far {
            for entity in self.stones.remove(&which).unwrap().1 {
                world.despawn(entity);
            }
            self.blocks_for = None;
        }
        let at = self.frame.to_scene(eye).as_vec3();
        if self.blocks_for.is_none_or(|was| was.distance(at) > 12.0) {
            self.blocks_for = Some(at);
            self.blocks = self.stones.values().flat_map(|(lies, _)| lies).filter_map(|one| one.bulk).map(|bulk| bulk.block(&self.frame)).filter(|block| block.at.distance(Vec2::new(at.x, at.z)) < 40.0 + block.wide).collect();
        }
    }

    /// Whether the grass that is grown is too far behind, and where it should be grown.
    fn grass_about(&self, eye: Vec3, flies: bool) -> Option<Job> {
        const EVERY: f32 = 32.0;
        if !self.grassy || flies {
            return None;
        }
        let to = ((eye.x / EVERY).round() as i32 * EVERY as i32, (eye.z / EVERY).round() as i32 * EVERY as i32);
        let far = |(x, y): (i32, i32)| Vec2::new(eye.x - x as f32, eye.z - y as f32).abs().max_element();
        match self.grown {
            Some((x, y, of)) if of == self.frames && far((x, y)) < 30.0 => None,
            _ if eye.y > 400.0 => None,
            _ => Some(Job::Grass(to.0, to.1, self.frames)),
        }
    }

    /// Lets go of the pieces that have not been wanted for longest.
    fn keep_few(&mut self, world: &mut World) {
        let idle = self.held.values().filter(|held| held.drawn.is_none() && held.last != self.turn).count();
        if idle <= KEPT {
            return;
        }
        let mut old: Vec<(u64, Key)> = self.held.iter().filter(|(key, held)| held.drawn.is_none() && held.last != self.turn && key.level > 0).map(|(key, held)| (held.last, *key)).collect();
        old.sort_unstable();
        let meshes = world.resource_mut::<Assets<Mesh>>();
        for (_, key) in old.into_iter().take(idle - KEPT * 3 / 4) {
            let held = self.held.remove(&key).unwrap();
            meshes.remove(held.mesh);
            held.water.map(|water| meshes.remove(water));
        }
    }

    /// Whether a piece has any of the ground the ship has pressed level.
    fn pressed(&self, key: Key) -> bool {
        self.land.pad.is_some_and(|pad| Self::near(&self.land, pad.spot, key))
    }

    fn near(land: &Land, spot: Spot, key: Key) -> bool {
        let size = key.size(land);
        size / 64.0 < 5.0 && land.globe.apart(key.middle(land), spot) < size * 0.72 + 12.0
    }

    /// Changes the land, where the ship has come down or gone from. The ground about both
    /// places is made anew.
    pub fn press(&mut self, world: &mut World, land: Land) {
        let spots: Vec<Spot> = [self.land.pad, land.pad].into_iter().flatten().map(|pad| pad.spot).collect();
        for (key, held) in &mut self.held {
            held.stale |= spots.iter().any(|spot| Self::near(&land, *spot, *key));
        }
        let gone: Vec<_> = self.stones.keys().filter(|(_, key)| spots.iter().any(|spot| land.globe.apart(key.middle(&land), *spot) < key.size(&land) * 0.72 + 12.0)).copied().collect();
        for which in gone {
            for entity in self.stones.remove(&which).unwrap().1 {
                world.despawn(entity);
            }
        }
        self.land = land;
        self.blocks_for = None;
        let mut plan = self.crew.shared.plan.write().unwrap();
        plan.land = land;
        plan.relief = Arc::new(Relief::new(land));
        plan.number += 1;
    }

    /// Measures the scene from another frame, and gives what everything in it is moved by.
    pub fn reframe(&mut self, world: &mut World, frame: Frame) -> Mat4 {
        let by = shift(&self.frame, &frame);
        self.frame = frame;
        self.frames += 1;
        {
            let mut plan = self.crew.shared.plan.write().unwrap();
            plan.frame = frame;
            let went = by.transform_point3(Vec3::ZERO);
            plan.gone -= Vec2::new(went.x, went.z).round();
        }
        self.replace(world);
        self.blocks_for = None;
        by
    }

    /// Goes on with a scene that is measured from the ship while the ship flies: everything out of doors is put
    /// where it now is from there.
    pub fn carry(&mut self, world: &mut World, frame: Frame) {
        self.frame = frame;
        self.crew.shared.plan.write().unwrap().frame = frame;
        self.replace(world);
        self.blocks_for = None;
    }

    /// How high the ground or the water under a place is, over the round of the planet.
    fn under(&self, at: DVec3) -> f32 {
        let stand = self.land.stand(self.land.globe.spot(at.normalize()), 8.0);
        stand.high.max(stand.water.unwrap_or(f32::MIN)).max(0.0)
    }

    /// The same under the eye, which follows it over hills at its ease.
    pub fn low(&self) -> f32 {
        self.low
    }

    /// Its waters are drawn as waters only from near by.
    fn waters_for(&mut self, world: &mut World, eye: DVec3, dt: f32) {
        let low = self.under(eye);
        self.low = if (low - self.low).abs() > 3000.0 { low } else { self.low + (low - self.low) * (1.0 - (-1.5 * dt).exp()) };
        let high = eye.length() - self.land.globe.radius - self.low as f64;
        let aloft = if self.aloft { high > 1250.0 } else { high > 1500.0 };
        if aloft != self.aloft {
            self.aloft = aloft;
            let at: Vec<_> = self.held.iter().filter(|(_, held)| held.drawn.is_some() && held.water.is_some()).map(|(key, held)| (*key, self.set(held.shape.middle))).collect();
            for (key, at) in at {
                let held = self.held.get_mut(&key).unwrap();
                let drawn = held.drawn.as_mut().unwrap();
                match drawn.water.take() {
                    Some(water) => {
                        world.despawn(water);
                    }
                    None if !aloft => drawn.water = Some(world.with_commands(|commands| commands.spawn((at, (self.paint.water)(held.water.unwrap()), Scenery)).id())),
                    None => {}
                }
            }
        }
    }

    /// How far the frame has gone along since the world was first stood in: see [`Meadow`].
    pub fn gone(&self) -> Vec2 {
        self.crew.shared.plan.read().unwrap().gone
    }

    /// Grass has been grown for where the scene is measured from now.
    pub fn has_grown(&mut self, gone: Vec2) {
        self.crew.shared.plan.write().unwrap().gone = gone;
        self.grown = self.grassy.then_some((0, 0, self.frames));
    }

    /// The ship goes, and the grass does not go with it.
    pub fn leaves_grass(&mut self, world: &mut World) {
        if self.grown.take().is_some() {
            crate::grass::grow(world, None);
        }
    }

    pub fn grassy(&self) -> bool {
        self.grassy
    }

    /// Puts everything where the frame says it is.
    fn replace(&mut self, world: &mut World) {
        let mut set: Vec<(Entity, Transform)> = Vec::new();
        for (middle, drawn) in self.held.values().filter_map(|held| held.drawn.as_ref().map(|drawn| (held.shape.middle, drawn))) {
            let at = self.set(middle);
            set.push((drawn.ground, at));
            set.extend(drawn.water.map(|water| (water, at)));
        }
        // The last of a piece made anew is where the new one is, to a hair; and gone in a moment.
        let turned = self.frame.turned().as_quat();
        for (lies, entities) in self.stones.values() {
            let shapes = self.paint.shapes.len();
            set.extend(lies.iter().filter(|one| one.shape < shapes).zip(entities).map(|(one, entity)| (*entity, self.laid(one, turned))));
        }
        for (entity, at) in set {
            if let Some(place) = world.get_mut::<Transform>(entity) {
                *place = at;
            }
        }
        let gone: Vec<_> = std::mem::take(&mut self.leaving);
        for (mesh, water, drawn) in gone {
            world.despawn(drawn.ground);
            drawn.water.map(|water| world.despawn(water));
            let meshes = world.resource_mut::<Assets<Mesh>>();
            meshes.remove(mesh);
            water.map(|water| meshes.remove(water));
        }
    }

    /// What the ground's shader is told of the planet.
    pub fn values(&self) -> SurfaceValues {
        let middle = self.frame.middle();
        let high = self.frame.at.length() - self.land.globe.radius;
        let turn_back = Quat::from_mat3(&self.frame.turn.as_mat3());
        let [air, sunlight, kind] = self.above;
        SurfaceValues([middle.as_vec3().extend(self.land.globe.radius as f32), Vec4::new(period(&self.land) as f32, self.low, 0.0, high as f32), Vec4::ZERO, Vec4::ZERO, turn_back.into(), kind.with_x(self.aloft as i32 as f32), air, sunlight])
    }

    /// Every mesh it holds, to be let go with the world it is of.
    pub fn meshes(self) -> Vec<Handle<Mesh>> {
        self.held.into_values().flat_map(|held| [Some(held.mesh), held.water]).chain(self.leaving.into_iter().flat_map(|(mesh, water, _)| [Some(mesh), water])).flatten().collect()
    }
}

/// How the shader is told how far a piece has come in or gone out: above nought it comes, below
/// it goes, and nought is all there.
fn comes(t: f32, leaves: bool) -> f32 {
    match (t >= 1.0, leaves) {
        (true, false) => 0.0,
        (_, false) => t.max(0.001),
        (_, true) => -t.clamp(0.001, 1.0),
    }
}

/// What moves a thing from where it is in one frame to where it is in another.
pub fn shift(from: &Frame, to: &Frame) -> Mat4 {
    let turn = to.turn.transpose() * from.turn;
    Mat4::from_translation(to.to_scene(from.at).as_vec3()) * Mat4::from_mat3(turn.as_mat3())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{land::HOME, worlds::Choice};

    #[test]
    fn a_place_is_made_in_good_time() {
        for world in 0..4 {
            let land = Land::new(Choice { world, late: false, seed: 0 });
            let frame = Frame::standing(&land.globe, HOME, 0.0, 0.0);
            let started = std::time::Instant::now();
            let stock = Stock::new(land, frame, DVec3::new(0.3, 0.4, 0.8).normalize());
            let vertices: usize = stock.pieces.iter().map(|p| p.ground.vertices.len()).sum();
            println!("world {world}: {} pieces, {vertices} vertices, {} stones, in {:.1} s", stock.pieces.len(), stock.stones.iter().map(|s| s.2.len()).sum::<usize>(), started.elapsed().as_secs_f32());
            assert!(stock.pieces.len() < 2600);
        }
    }
}
