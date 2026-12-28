//! How the traveller moves: on foot, in the air, and on the pack's two jets. Nothing is played
//! back. A foot stays where it is set down until it is lifted, rolls from heel to toe there, and
//! swings the way people's legs do (by the engine's curves); the rest hangs from springs, so that it lags,
//! gives and settles. When one way of moving becomes another, the pose is at once the new one's,
//! and what lay between the two is carried over and dies away (inertialization).

use mira::{
    glam::{Mat3, Mat4, Quat, Vec2, Vec3},
    render::gait::people::{Going, Leg},
};

use crate::{
    swim,
    noise::{lerp, smoothstep},
    shapes::{PI, TAU},
};

pub const HIPS: usize = 0;
pub const SPINE: usize = 1;
pub const CHEST: usize = 2;
pub const HEAD: usize = 3;
/// Upper arm, forearm and hand, of the left and then the right.
pub const ARM: [usize; 2] = [4, 7];
/// Thigh, shin and foot.
pub const LEG: [usize; 2] = [10, 13];
/// The coat's skirts: front left and right, back left and right.
pub const SKIRT: usize = 16;
/// The toes of each foot, from the ball on.
pub const TOE: usize = 20;
/// The pack's two arms with their handles, its nozzles, and the flames under them.
pub const GRIP: usize = 22;
pub const NOZZLE: usize = 24;
pub const FLAME: usize = 26;
pub const BONES: usize = 28;

pub const THIGH: f32 = 0.435;
pub const SHIN: f32 = 0.415;
pub const UPPER: f32 = 0.29;
pub const FORE: f32 = 0.265;
/// How far out the arms hang as the body is made, from straight down.
const SPREAD: f32 = 0.7;
/// How high the ankle is over the sole, and how far before it the ball of the foot and behind it
/// the heel.
pub const ANKLE: f32 = 0.095;
const BALL: Vec3 = Vec3::new(0.0, -ANKLE, 0.13);
const HEEL: Vec3 = Vec3::new(0.0, -ANKLE, -0.05);
/// The end of the toes, over which a foot goes last; and how far the toes bend before it does.
const TIP: Vec3 = Vec3::new(0.0, -ANKLE, 0.215);
const BENDS: f32 = 0.7;
/// How far before the ankle the middle of the sole is.
const MIDFOOT: f32 = 0.072;

/// Faces +z, with the left hand at +x. Where each bone begins.
pub fn joints() -> [Vec3; BONES] {
    let mut j = [Vec3::ZERO; BONES];
    j[HIPS] = Vec3::new(0.0, 0.97, 0.0);
    j[SPINE] = Vec3::new(0.0, 1.1, -0.01);
    j[CHEST] = Vec3::new(0.0, 1.27, -0.015);
    j[HEAD] = Vec3::new(0.0, 1.52, -0.005);
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let out = Vec3::new(side * SPREAD.sin(), -SPREAD.cos(), 0.0);
        j[ARM[k]] = Vec3::new(side * 0.185, 1.425, -0.015);
        j[ARM[k] + 1] = j[ARM[k]] + out * UPPER;
        j[ARM[k] + 2] = j[ARM[k] + 1] + out * FORE;
        j[LEG[k]] = Vec3::new(side * 0.092, 0.925, 0.0);
        j[LEG[k] + 1] = j[LEG[k]] - Vec3::Y * THIGH + Vec3::Z * 0.004;
        j[LEG[k] + 2] = Vec3::new(side * 0.096, ANKLE, -0.012);
        j[TOE + k] = j[LEG[k] + 2] + BALL + Vec3::Y * 0.02;
        j[GRIP + k] = Vec3::new(side * 0.215, 1.2, -0.235);
        j[NOZZLE + k] = Vec3::new(side * 0.205, 1.075, -0.285);
        j[FLAME + k] = Vec3::new(side * 0.205, 0.965, -0.285);
    }
    for (k, (x, z)) in [(0.12, 0.1), (-0.12, 0.1), (0.12, -0.1), (-0.12, -0.1)].into_iter().enumerate() {
        j[SKIRT + k] = Vec3::new(x, 0.98, z);
    }
    j
}

/// Where a hand holds its handle when the pack's arms are down, as the body is made.
pub fn handle(k: usize) -> Vec3 {
    Vec3::new(if k == 0 { 0.265 } else { -0.265 }, 1.075, 0.225)
}

/// Something on a spring.
#[derive(Clone, Copy, Debug, Default)]
struct Sprung {
    x: f32,
    v: f32,
}

impl Sprung {
    /// Moves toward a place. `quick` is how fast it swings, in radians a second, and `holds` how
    /// much it is held back: 1 goes there without passing it.
    fn go(&mut self, to: f32, quick: f32, holds: f32, dt: f32) -> f32 {
        let steps = (dt * quick * 12.0).ceil().clamp(1.0, 32.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            self.v += ((to - self.x) * quick * quick - 2.0 * holds * quick * self.v) * h;
            self.x += self.v * h;
        }
        self.x
    }
}

/// A foot: down where it was put, or on its way to the next place.
#[derive(Clone, Copy, Debug)]
struct Foot {
    /// Where the sole is on the ground, the way the foot points, and how the ground tips there.
    at: Vec3,
    way: f32,
    tips: Quat,
    from: Vec3,
    from_way: f32,
    from_tips: Quat,
    /// How far through its swing, and nothing when it is down.
    swing: Option<f32>,
    /// How far through a stride it is while it is down.
    phase: f32,
    /// How far the ankle was, as it left, from where the leg's own curve would have it; none
    /// until the swing has been drawn once.
    off: Option<(Vec3, f32)>,
}

/// A foot coming down.
#[derive(Clone, Copy, Debug)]
pub struct Footfall {
    pub at: Vec3,
    /// 0 for a soft step to 1 at a run, and more after a fall.
    pub hard: f32,
    pub left: bool,
    /// Both feet, from the air.
    pub landing: bool,
}

/// What is wanted of the traveller.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wish {
    /// Which way, no longer than one.
    pub go: Vec2,
    pub run: bool,
    /// To jump, this moment; and in the air to light the pack.
    pub leap: bool,
    /// While the pack is lit: up, or down. In a jump, holding up lights it.
    pub rise: f32,
    /// To fly in at a door, however low that takes one.
    pub in_at: bool,
}

/// The place one moves in.
pub struct Ground<'a> {
    /// The floor at a place, for one whose feet are at a height: the highest that is no more
    /// than a step above them.
    pub floor: &'a dyn Fn(Vec2, f32) -> f32,
    /// How far outside what stands in the way one is on foot there; less than nought is in it.
    pub free: &'a dyn Fn(Vec2, f32) -> f32,
    /// The same for the middle of a body in the air.
    pub clear: &'a dyn Fn(Vec3) -> f32,
    /// On a stair, the middle of the tread that is there and how far apart treads are.
    pub tread: &'a dyn Fn(Vec2, f32) -> Option<(Vec2, f32)>,
    /// How high the water stands at a place, if there is any about.
    pub water: &'a dyn Fn(Vec2) -> Option<f32>,
}

/// On the feet, or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Afoot,
    /// Seconds in the air.
    Aloft(f32),
    /// On the pack.
    Flying(f32),
    /// Out of one's depth.
    Swimming(f32),
}

/// Something of the pose that is carried over from one way of moving to the next.
#[derive(Clone, Copy, Debug)]
struct Carried {
    hips: Vec3,
    turn: Quat,
    ankles: [Vec3; 2],
    soles: [Quat; 2],
    t: f32,
    long: f32,
}

/// The body's own place and turn, and each foot's, before the bones are hung on them.
#[derive(Clone, Copy, Debug)]
struct Stance {
    hips: Vec3,
    turn: Quat,
    ankles: [Vec3; 2],
    soles: [Quat; 2],
    toes: [f32; 2],
    /// Where the wrists are from the shoulders, by the chest's own ways, while one swims.
    wrists: Option<[Vec3; 2]>,
}

/// How the traveller stands and moves.
pub struct Traveller {
    pub at: Vec3,
    /// Which way they face, turning from +z toward +x.
    pub facing: f32,
    pub velocity: Vec2,
    pub climb: f32,
    pub way: Way,
    push: Vec2,
    turning: f32,
    /// Where they mean to face, and how far that is.
    meant: f32,
    feet: [Foot; 2],
    phase: f32,
    /// How much of a gait there is, 0 standing to 1.
    going: f32,
    gait: Going,
    slope: f32,
    clock: f32,
    /// Seconds into the crouch before a jump.
    crouch: Option<f32>,
    /// Which foot leaves the ground last in a running jump, if it is one.
    leads: Option<usize>,
    lean: [Sprung; 2],
    /// How far the hips have sunk on bent knees.
    dip: Sprung,
    skirts: [Sprung; 4],
    /// Each arm: how far forward at the shoulder, how far out, and how far bent.
    arms: [[Sprung; 3]; 2],
    /// Each leg in the air: thigh and knee.
    legs: [[Sprung; 2]; 2],
    twist: Sprung,
    rest: Sprung,
    rests: f32,
    drop: f32,
    /// How far the pack's arms are down, how hard it burns, and where the jets point.
    pub pack: f32,
    pub thrust: f32,
    vector: [Sprung; 2],
    /// How long they have been in a hurry on the pack, and whether they mean to come down.
    haste: f32,
    sets_down: bool,
    /// How far each foot in the air is behind where its swing would have it.
    short: [Option<Vec2>; 2],
    carried: Option<Carried>,
    changed: Option<f32>,
    last: Option<Stance>,
    /// Where the hands reach to, and how far they have got.
    pub reach: [Option<Vec3>; 2],
    reached: [(Vec3, f32); 2],
    /// The way they look, over the way they face: aside and up.
    pub gaze: Vec2,
    looking: [Sprung; 2],
    /// How deep the water is that they stand in, over the soles of their feet; and how high it is.
    pub deep: f32,
    pub level: Option<f32>,
    /// How far through a stroke, and how much one is swimming: 0 on land to 1.
    pub stroke: f32,
    swims: f32,
    wrists: Option<[Vec3; 2]>,
    /// How fast they were going down as they struck the water, until someone asks.
    pub struck: Option<f32>,
}

pub const WALK: f32 = 1.55;
pub const RUN: f32 = 4.4;
/// On the pack, going gently and going fast, and how fast it climbs.
pub const CRUISE: f32 = 8.0;
pub const DASH: f32 = 16.0;
/// And as fast as the pack ever goes, high up and given time.
pub const FASTEST: f32 = 120.0;
pub const RISE: f32 = 5.5;
const GRAVITY: f32 = 9.81;
/// Swimming, gently and hard.
pub const SWIM: f32 = 0.85;
pub const CRAWL: f32 = 1.35;
/// How deep the water is in which one no longer stands; where one stands again; and how far one's
/// feet would be under the water if one stood in it as high as one floats.
const AFLOAT: f32 = 1.34;
const AGROUND: f32 = 1.2;
pub const FLOATS: f32 = 1.3;
/// How high a step is taken without a jump.
pub const STEP: f32 = 0.45;

pub fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

fn toward(way: f32) -> Vec2 {
    Vec2::new(way.sin(), way.cos())
}

/// The turn that takes one direction to another, and a side of it to a side.
fn aim(from: Vec3, side: Vec3, to: Vec3, to_side: Vec3) -> Quat {
    let frame = |d: Vec3, s: Vec3| {
        let d = d.normalize();
        let s = s.reject_from(d).normalize_or(d.any_orthonormal_vector());
        Mat3::from_cols(d, s, d.cross(s))
    };
    Quat::from_mat3(&(frame(to, to_side) * frame(from, side).transpose()))
}

/// Where the middle joint of a limb is that reaches from one place toward another, bending
/// the way `pole` points; and the end it can reach.
fn bend(root: Vec3, end: Vec3, a: f32, b: f32, pole: Vec3) -> (Vec3, Vec3) {
    let d = (end - root).length().clamp((a - b).abs() + 1e-3, (a + b) * 0.9995);
    let way = (end - root).normalize_or(Vec3::NEG_Y);
    let along = (a * a - b * b + d * d) / (2.0 * d);
    let out = (a * a - along * along).max(0.0).sqrt();
    let side = pole.reject_from(way).normalize_or(way.any_orthonormal_vector());
    (root + way * along + side * out, root + way * d)
}

/// The share of something that is left a part `t` of the way through its dying.
fn dying(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// How much of a body is before the water it goes through, in metres across, over the density of
/// water and half its weight: what drag takes, for each metre it is deep.
const FRONT: f32 = 0.3 * 1000.0 * 0.5 / 85.0;

/// What is left of a pace one would have on land, in water so deep: drag takes the cube of the
/// speed, and people have some eighty watts to spare for it at a walk, and at the most four hundred.
fn wades(speed: f32, deep: f32, run: bool) -> f32 {
    if deep < 0.02 || speed < 0.05 {
        return 1.0;
    }
    let most = (if run { 380.0f32 } else { 80.0 } / (0.5 * 1000.0 * 0.3 * deep.min(1.4))).cbrt();
    (1.0 + (speed / most).powi(3)).powf(-1.0 / 3.0)
}

fn level(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

impl Traveller {
    pub fn new(at: Vec3, facing: f32) -> Self {
        let foot = |side: f32| {
            let across = Vec2::new(facing.cos(), -facing.sin()) * side * 0.1;
            let p = at + Vec3::new(across.x, 0.0, across.y);
            Foot { at: p, way: facing, tips: Quat::IDENTITY, from: p, from_way: facing, from_tips: Quat::IDENTITY, swing: None, phase: 0.3, off: None }
        };
        Self {
            at,
            facing,
            velocity: Vec2::ZERO,
            climb: 0.0,
            way: Way::Afoot,
            push: Vec2::ZERO,
            turning: 0.0,
            meant: facing,
            feet: [foot(1.0), foot(-1.0)],
            phase: 0.0,
            going: 0.0,
            gait: Going::default(),
            slope: 0.0,
            clock: 0.0,
            crouch: None,
            leads: None,
            lean: Default::default(),
            dip: Default::default(),
            skirts: Default::default(),
            arms: [[Sprung::default(), Sprung { x: 0.17, v: 0.0 }, Sprung { x: 0.25, v: 0.0 }]; 2],
            legs: Default::default(),
            twist: Default::default(),
            rest: Default::default(),
            rests: 3.0,
            drop: 0.0,
            pack: 0.0,
            thrust: 0.0,
            vector: Default::default(),
            haste: 0.0,
            sets_down: false,
            short: [None; 2],
            carried: None,
            changed: None,
            last: None,
            reach: [None; 2],
            reached: [(at, 0.0); 2],
            gaze: Vec2::ZERO,
            looking: Default::default(),
            deep: 0.0,
            level: None,
            stroke: 0.0,
            swims: 0.0,
            wrists: None,
            struck: None,
        }
    }

    pub fn flying(&self) -> bool {
        matches!(self.way, Way::Flying(_))
    }

    /// The scene has been moved under them, and they with it: every place they know of is where
    /// it was on the ground, and they face and go the same way over it.
    pub fn shift(&mut self, by: Mat4) {
        let ahead = by.transform_vector3(Vec3::Z);
        let turn = ahead.x.atan2(ahead.z);
        let place = |p: &mut Vec3| *p = by.transform_point3(*p);
        let way = |v: &mut Vec2| {
            let w = by.transform_vector3(Vec3::new(v.x, 0.0, v.y));
            *v = Vec2::new(w.x, w.z);
        };
        place(&mut self.at);
        way(&mut self.velocity);
        way(&mut self.push);
        self.facing = turn_between(0.0, self.facing + turn);
        self.meant = turn_between(0.0, self.meant + turn);
        for foot in &mut self.feet {
            place(&mut foot.at);
            place(&mut foot.from);
            foot.way += turn;
            foot.from_way += turn;
        }
        self.reach.iter_mut().flatten().for_each(place);
        self.reached.iter_mut().for_each(|(p, _)| place(p));
        self.short.iter_mut().flatten().for_each(way);
    }

    pub fn afoot(&self) -> bool {
        self.way == Way::Afoot
    }

    pub fn swimming(&self) -> bool {
        matches!(self.way, Way::Swimming(_))
    }

    /// To their left, level.
    fn left(&self) -> Vec2 {
        Vec2::new(self.facing.cos(), -self.facing.sin())
    }

    fn change(&mut self, way: Way, long: f32) {
        self.way = way;
        self.changed = Some(long);
    }

    /// Moves on by a moment, as wished, in the place given.
    pub fn step(&mut self, dt: f32, wish: Wish, ground: &Ground) -> Vec<Footfall> {
        if dt <= 0.0 {
            return vec![];
        }
        // In short steps where frames are long, so that a jump is as high however few there are.
        // And no step so long that a wall could be in the middle of it.
        let parts = (dt * 45.0).max(dt * self.velocity.length() / 0.9).ceil().max(1.0) as usize;
        if parts > 1 {
            return (0..parts).flat_map(|i| self.step(dt / parts as f32, Wish { leap: wish.leap && i == 0, ..wish }, ground)).collect();
        }
        self.clock += dt;
        let was = self.velocity;
        self.level = (ground.water)(level(self.at));
        self.deep = self.level.map_or(0.0, |water| (water - self.at.y).max(0.0));
        let above = self.at.y;
        let mut falls = match self.way {
            Way::Afoot => self.on_foot(dt, &wish, ground),
            Way::Aloft(t) => self.in_the_air(dt, t, &wish, ground),
            Way::Flying(t) => self.on_the_pack(dt, t, &wish, ground),
            Way::Swimming(t) => self.in_the_water(dt, t, &wish, ground),
        };
        // Through the surface, from above.
        if let Some(water) = self.level.filter(|water| above > *water && self.at.y <= *water) {
            let floor = (ground.floor)(level(self.at), self.at.y);
            if self.climb < -0.8 && water - floor > 0.05 || falls.iter().any(|f| f.landing) {
                self.struck = Some((above - self.at.y) / dt);
            }
        }
        let push = (self.velocity - was) / dt;
        self.push += (push - self.push) * (1.0 - (-16.0 * dt).exp());
        self.settle(dt, &wish);
        falls.retain(|f| f.at.is_finite());
        falls
    }

    /// Goes to a place unless something is in the way, and slides along it if so.
    fn slide(&mut self, next: Vec2, free: &dyn Fn(Vec2) -> f32) -> Vec2 {
        let from = level(self.at);
        let mut next = next;
        for _ in 0..3 {
            let into = free(next);
            if into >= 0.0 {
                break;
            }
            let e = 0.02;
            let slope = Vec2::new(free(next + Vec2::X * e) - free(next - Vec2::X * e), free(next + Vec2::Y * e) - free(next - Vec2::Y * e));
            next += slope.normalize_or_zero() * (-into + 0.001);
        }
        if free(next) < -0.05 && free(from) > free(next) {
            next = from;
        }
        next
    }

    fn on_foot(&mut self, dt: f32, wish: &Wish, ground: &Ground) -> Vec<Footfall> {
        let here = level(self.at);
        let height = self.at.y;
        let floor = |p: Vec2| (ground.floor)(p, height);
        let speed = self.velocity.length();
        let toward_ = if wish.go.length() > 0.1 { wish.go.normalize() } else { self.velocity.normalize_or_zero() };

        // How steep it is the way one goes: people slow down on a stair, and lean into a hill.
        let steep = |far: f32| ((floor(here + toward_ * far) - floor(here - toward_ * far)) / (2.0 * far)).clamp(-1.0, 1.0);
        let stair = (ground.tread)(here, height).is_some();
        let slope = if toward_ == Vec2::ZERO { 0.0 } else { (steep(0.3) + steep(0.45)) * 0.5 };
        self.slope += (slope - self.slope) * (1.0 - (-9.0 * dt).exp());
        let slower = 1.0 / (1.0 + if self.slope > 0.0 { 2.0 * self.slope } else { -1.1 * self.slope });

        let mut want = wish.go.clamp_length_max(1.0) * if wish.run { RUN } else { WALK } * slower;
        // Water is pushed aside: what one can give is soon used up, the sooner the deeper it is.
        let deep = self.deep;
        want *= wades(want.length(), deep, wish.run);
        // One who means to go the other way brakes first, and one who turns sharply slows.
        if speed > 1.8 && want != Vec2::ZERO {
            let along = want.normalize().dot(self.velocity / speed);
            want *= lerp(0.45, 1.0, smoothstep(-0.2, 0.75, along));
        }
        // From a stand one turns first, most of the way, and then goes.
        let aside = turn_between(self.facing, wish.go.x.atan2(wish.go.y)).abs();
        if speed < 1.0 && wish.go != Vec2::ZERO {
            want *= lerp(1.0, 0.16, smoothstep(1.0, 1.9, aside));
        }
        if self.crouch.is_some() {
            want *= 0.9;
        }
        // The feet push so hard and no harder, and the push itself takes a moment to come.
        let gives = want.dot(self.velocity) < self.velocity.length_squared();
        let need = (want - self.velocity) * if gives { 9.0 } else { 6.5 };
        let hardest = if gives { lerp(5.5, 8.5, smoothstep(1.5, 3.5, speed)) } else { 6.0 };
        self.velocity += need.clamp_length_max(hardest) * dt;
        // And it holds back whoever comes into it faster than that.
        self.velocity /= 1.0 + self.velocity.length() * FRONT * deep.min(1.4) * dt * 3.0;
        if wish.go == Vec2::ZERO && self.velocity.length() < 0.06 {
            self.velocity = Vec2::ZERO;
        }

        let next = self.slide(here + self.velocity * dt, &|p| (ground.free)(p, height));
        let went = (next - here) / dt;
        self.velocity = self.velocity.clamp_length_max(went.length() + 0.4);
        let speed = went.length();
        let under = floor(next);
        if under < height - 0.6 {
            // Off an edge.
            self.at = Vec3::new(next.x, height, next.y);
            self.climb = 0.0;
            self.crouch = None;
            self.leads = Some(if self.phase < 0.5 { 0 } else { 1 });
            self.change(Way::Aloft(0.3), 0.3);
            return vec![];
        }
        // The body goes up a stair as if up a ramp: by the floor about it and not only under it.
        let about: f32 = if speed > 0.1 || stair {
            let dir = if speed > 0.1 { went / speed } else { toward(self.facing) };
            let all = [-0.32f32, -0.2, -0.1, 0.0, 0.1, 0.2, 0.32].map(|o| floor(next + dir * o)).map(|h| if (h - under).abs() < 0.6 { h } else { under });
            all.iter().sum::<f32>() / all.len() as f32
        } else {
            under
        };
        let rise = about - height;
        self.at = Vec3::new(next.x, if rise.abs() > 1.0 { about } else { height + rise * (1.0 - (-15.0 * dt).exp()) }, next.y);

        self.face(dt, wish.go, speed);
        self.going += (smoothstep(0.08, 0.75, speed) - self.going) * (1.0 - (-10.0 * dt).exp());
        let much = if stair { 1.0 } else { 0.55 };
        // In shallow water the feet are lifted clear of it; in deeper it is not worth it.
        let clears = 0.5 * smoothstep(0.05, 0.26, deep) * smoothstep(0.8, 0.45, deep);
        self.gait = Going::new(speed, (smoothstep(0.18, 0.5, self.slope) * much).max(clears), smoothstep(0.18, 0.5, -self.slope) * much);
        if deep > AFLOAT && self.level.is_some_and(|water| water - under > AFLOAT) {
            // The ground is gone from under the feet.
            self.climb = 0.0;
            self.crouch = None;
            self.stroke = 0.0;
            self.change(Way::Swimming(0.0), 0.7);
            return vec![];
        }

        let mut falls = self.walk(dt, speed, went, ground);
        // A jump: down on the knees first, and longer from a stand.
        if wish.leap && self.crouch.is_none() {
            self.crouch = Some(0.0);
        }
        if let Some(t) = self.crouch {
            let long = lerp(0.17, 0.06, smoothstep(1.0, 3.0, speed));
            if t + dt < long {
                self.crouch = Some(t + dt);
            } else {
                self.crouch = None;
                self.climb = lerp(3.45, 3.15, smoothstep(1.0, 3.5, speed)) * (1.0 - 0.45 * smoothstep(0.2, 1.1, deep));
                self.leads = (speed > 1.0).then_some(if self.phase < 0.5 { 0 } else { 1 });
                self.dip.v = 2.2;
                falls.push(Footfall { at: self.at, hard: 0.5, left: true, landing: false });
                self.change(Way::Aloft(0.0), 0.2);
            }
        }
        falls
    }

    /// Turns to face the way one goes: the hips after the head and the chest.
    fn face(&mut self, dt: f32, wish: Vec2, speed: f32) {
        let go = self.velocity;
        if wish.length() > 0.1 {
            // At speed the way one goes is the way one faces; from a stand, the way one means to.
            let means = wish.normalize();
            let blend = if speed > 0.1 { means.lerp(go / go.length().max(0.01), smoothstep(1.6, 3.2, speed)) } else { means };
            self.meant = if blend.length() > 0.05 { blend.x.atan2(blend.y) } else { self.meant };
        } else if speed > 0.5 {
            self.meant = go.x.atan2(go.y);
        }
        let left = turn_between(self.facing, self.meant);
        let quick = lerp(9.5, 8.0, smoothstep(2.0, 4.0, speed));
        let most = lerp(6.5, 4.6, smoothstep(1.0, 4.0, speed));
        self.turning += (left * quick * quick - 2.0 * quick * self.turning) * dt.min(0.05);
        self.turning = self.turning.clamp(-most, most);
        self.facing = turn_between(0.0, self.facing + self.turning * dt);
    }

    fn in_the_air(&mut self, dt: f32, t: f32, wish: &Wish, ground: &Ground) -> Vec<Footfall> {
        self.way = Way::Aloft(t + dt);
        if (wish.leap && t > 0.12) || (wish.rise > 0.5 && t > 0.32) {
            self.climb = self.climb.max(-3.0);
            self.change(Way::Flying(0.0), 0.35);
        }
        self.climb = (self.climb - GRAVITY * dt).max(-22.0);
        self.sinks(dt);
        // There is little to push against.
        let want = wish.go.clamp_length_max(1.0) * if wish.run { RUN } else { WALK };
        if wish.go != Vec2::ZERO {
            self.velocity += (want - self.velocity).clamp_length_max(3.5) * dt;
        }
        self.face(dt, wish.go * 0.0, 0.0);
        self.move_through(dt, ground)
    }

    fn on_the_pack(&mut self, dt: f32, t: f32, wish: &Wish, ground: &Ground) -> Vec<Footfall> {
        self.way = Way::Flying(t + dt);
        self.sets_down = wish.rise < 0.0 || wish.go.length() < 0.1;
        let lit = smoothstep(0.0, 0.25, t);
        let floor = (ground.floor)(level(self.at), self.at.y);
        // Over water it is the water one is near.
        let height = (self.at.y - self.level.map_or(floor, |water| water.max(floor))).max(0.0);
        // Held to it, and with room beneath, the pack goes faster and faster.
        self.haste = if wish.run && wish.go.length() > 0.5 && !wish.in_at { self.haste + dt } else { (self.haste - dt * 3.0).max(0.0) };
        let more = (4.0 * (self.haste - 2.0).max(0.0).powf(1.5)).min((height - 5.0).max(0.0) * 1.3).min(FASTEST - DASH);
        let fast = if wish.run { DASH + more } else { CRUISE };
        // Near a floor one goes gently.
        let want = wish.go.clamp_length_max(1.0) * fast * lerp(0.55, 1.0, smoothstep(0.3, 3.0, height));
        let gives = want.dot(self.velocity) < self.velocity.length_squared();
        self.velocity += ((want - self.velocity) * if gives { 1.5 } else { 1.9 }).clamp_length_max(13.0 + 0.3 * self.velocity.length()) * dt;
        // It hangs in the air, never quite still.
        let hangs = 0.16 * (self.clock * 1.9).sin() + 0.07 * (self.clock * 4.3).sin();
        let mut up = wish.rise * RISE * if wish.run { 1.5 } else { 1.0 } + hangs * (1.0 - wish.rise.abs());
        if wish.rise < 0.0 {
            // Down gently at the last.
            up *= lerp(0.24, 1.0, smoothstep(0.2, 3.5, height));
        }
        // Over land that rises before one, one rises too, unless one means to come down.
        if !self.sets_down && !wish.in_at {
            let over = [0.25f32, 0.6].map(|t| {
                let ahead = level(self.at) + self.velocity * t;
                let land = (ground.floor)(ahead, self.at.y).max((ground.water)(ahead).unwrap_or(f32::MIN));
                (land + 1.3 - self.at.y - self.climb * 0.1) / t
            });
            up = up.max(over[0].max(over[1]).min(26.0));
        }
        // Lit in a jump, it carries on upward.
        if t < 0.5 && wish.rise >= 0.0 {
            up = up.max(2.4);
        }
        let was = self.climb;
        self.climb += ((up - self.climb) * 3.4).clamp(-GRAVITY, 14.0 + 1.2 * self.velocity.length()) * lit * dt - GRAVITY * (1.0 - lit) * dt;
        self.sinks(dt);
        let lifts = ((self.climb - was) / dt + GRAVITY) / GRAVITY;
        let burns = (0.42 * lifts + 0.012 * self.velocity.length() + 0.09 * wish.rise.max(0.0)).clamp(0.12, 1.0) * lit.max(0.35);
        self.thrust += (burns - self.thrust) * (1.0 - (-12.0 * dt).exp());
        let speed = self.velocity.length();
        self.meant = if wish.go.length() > 0.1 { wish.go.x.atan2(wish.go.y) } else { self.meant };
        let left = turn_between(self.facing, self.meant);
        self.turning += (left * 16.0 - 2.0 * 4.4 * self.turning) * dt.min(0.05);
        self.turning = self.turning.clamp(-2.8, 2.8);
        self.facing = turn_between(0.0, self.facing + self.turning * dt);
        let _ = speed;
        self.move_through(dt, ground)
    }

    /// Goes through the air, round what is in the way, and comes down.
    fn move_through(&mut self, dt: f32, ground: &Ground) -> Vec<Footfall> {
        const MIDDLE: f32 = 0.95;
        let from = self.at;
        let mut next = self.at + Vec3::new(self.velocity.x, self.climb, self.velocity.y) * dt;
        let clear = ground.clear;
        for _ in 0..4 {
            let p = next + Vec3::Y * MIDDLE;
            let into = clear(p);
            if into >= 0.0 {
                break;
            }
            let e = 0.03;
            let out = Vec3::new(clear(p + Vec3::X * e) - clear(p - Vec3::X * e), clear(p + Vec3::Y * e) - clear(p - Vec3::Y * e), clear(p + Vec3::Z * e) - clear(p - Vec3::Z * e)).normalize_or_zero();
            next += out * (-into + 0.002);
            // What went into the wall is lost, and the rest slides on.
            let v = Vec3::new(self.velocity.x, self.climb, self.velocity.y);
            let v = v - out * v.dot(out).min(0.0);
            (self.velocity, self.climb) = (Vec2::new(v.x, v.z), v.y);
        }
        if clear(next + Vec3::Y * MIDDLE) < -0.1 && clear(from + Vec3::Y * MIDDLE) > clear(next + Vec3::Y * MIDDLE) {
            next = from.with_y(next.y.min(from.y));
            self.velocity = Vec2::ZERO;
        }
        self.at = next;
        let floor = (ground.floor)(level(next), from.y.max(next.y));
        // Deep enough in, and the water bears one up.
        if let Some(water) = (ground.water)(level(next)) {
            let under = water - self.at.y;
            if water - floor > AFLOAT && under > 0.75 && self.climb < 0.3 && !matches!(self.way, Way::Flying(t) if t < 1.0) {
                self.crouch = None;
                self.leads = None;
                self.stroke = 0.0;
                self.change(Way::Swimming(0.0), 0.45);
                return vec![];
            }
        }
        // Skimming the ground on the way somewhere is not landing.
        let skims = matches!(self.way, Way::Flying(_)) && !self.sets_down;
        if self.at.y > floor || self.climb > 0.05 || skims {
            if self.at.y < floor {
                self.at.y = floor;
                self.climb = if skims { self.climb.max(1.2) } else { self.climb };
            }
            return vec![];
        }
        let hit = -self.climb;
        let speed = self.velocity.length();
        self.at.y = floor;
        self.climb = 0.0;
        self.crouch = None;
        self.dip.v = -hit.min(7.5) * 0.92;
        if speed > RUN * 1.25 {
            self.velocity *= RUN * 1.25 / speed;
        }
        self.plant(ground, speed);
        self.change(Way::Afoot, 0.16);
        vec![Footfall { at: self.at, hard: (0.45 + hit * 0.14).min(1.6), left: true, landing: true }]
    }

    /// What water does to one who falls into it, or goes through it: by how much of them is in.
    fn sinks(&mut self, dt: f32) {
        let within = (self.deep / 1.5).min(1.0);
        if within > 0.0 {
            self.climb = (self.climb + GRAVITY * within * dt) / (1.0 + self.climb.abs() * 1.7 * within * dt);
            self.velocity /= 1.0 + self.velocity.length() * 1.1 * within * dt;
        }
    }

    /// Swims, or keeps up where they are.
    fn in_the_water(&mut self, dt: f32, t: f32, wish: &Wish, ground: &Ground) -> Vec<Footfall> {
        self.way = Way::Swimming(t + dt);
        let here = level(self.at);
        let floor = (ground.floor)(here, self.at.y);
        let Some(water) = self.level else {
            self.change(Way::Aloft(0.3), 0.3);
            return vec![];
        };
        if water - floor < AGROUND {
            // The feet have found the ground: one stands up where one is, and nothing leaps.
            let up = floor - self.at.y;
            self.at.y = floor;
            if let Some(last) = &mut self.last {
                last.hips.y -= up;
                last.ankles.iter_mut().for_each(|ankle| ankle.y -= up);
            }
            self.climb = 0.0;
            self.plant(ground, self.velocity.length());
            self.change(Way::Afoot, 0.7);
            return vec![Footfall { at: self.at, hard: 0.2, left: true, landing: false }];
        }
        if (wish.leap || wish.rise > 0.5) && t > 0.5 {
            // The pack takes one out of it.
            self.climb = self.climb.max(1.2);
            self.change(Way::Flying(0.0), 0.5);
            return vec![];
        }
        let speed = self.velocity.length();
        let going = smoothstep(0.1, 0.5, speed);
        self.stroke += dt * lerp(0.95, swim::often(speed), going);
        // Each stroke drives one on, and between them one glides.
        let want = wish.go.clamp_length_max(1.0) * if wish.run { CRAWL } else { SWIM } * lerp(1.0, 0.72 + 0.28 * swim::drives(self.stroke), going);
        let gives = want.dot(self.velocity) < self.velocity.length_squared();
        self.velocity += ((want - self.velocity) * if gives { 1.3 } else { 2.2 }).clamp_length_max(1.7) * dt;
        self.velocity /= 1.0 + speed * 0.12 * dt;
        let height = self.at.y;
        let next = self.slide(here + self.velocity * dt, &|p| (ground.free)(p, height));
        let went = (next - here) / dt;
        self.velocity = self.velocity.clamp_length_max(went.length() + 0.2);
        // Borne up, and a little past, and back.
        let to = water - FLOATS + 0.012 * (TAU * self.stroke).sin();
        self.climb += (to - self.at.y) * 10.0 * dt;
        self.climb /= 1.0 + (2.3 + 1.6 * self.climb.abs()) * dt;
        self.at = Vec3::new(next.x, (self.at.y + self.climb * dt).max(floor), next.y);
        self.meant = if wish.go.length() > 0.1 { wish.go.x.atan2(wish.go.y) } else { self.meant };
        let left = turn_between(self.facing, self.meant);
        self.turning += (left * 9.0 - 2.0 * 3.0 * self.turning) * dt.min(0.05);
        self.turning = self.turning.clamp(-1.9, 1.9);
        self.facing = turn_between(0.0, self.facing + self.turning * dt);
        self.going = 0.0;
        vec![]
    }

    /// The feet are put down as they come, and a run goes on from the leading one.
    fn plant(&mut self, ground: &Ground, speed: f32) {
        let down = self.last;
        let turn = Quat::from_rotation_y(self.facing);
        for k in 0..2 {
            let side = if k == 0 { 1.0 } else { -1.0 };
            let p = down.map_or(self.at + turn * Vec3::new(side * 0.1, 0.0, 0.0), |s| self.at + turn * s.ankles[k]);
            let near = level(self.at) + (level(p) - level(self.at)).clamp_length_max(0.42);
            let foot = &mut self.feet[k];
            foot.at = Vec3::new(near.x, (ground.floor)(near, self.at.y), near.y);
            foot.way = self.facing + side * 0.14;
            foot.tips = Quat::IDENTITY;
            foot.swing = None;
            foot.off = None;
            foot.phase = 0.25;
        }
        self.phase = if self.leads == Some(0) { 0.5 } else { 0.0 } + 0.02;
        self.going = smoothstep(0.08, 0.75, speed);
        self.leads = None;
    }

    /// What hangs and follows.
    fn settle(&mut self, dt: f32, wish: &Wish) {
        let speed = self.velocity.length();
        let (ahead, left) = (toward(self.facing), self.left());
        let push = Vec2::new(self.push.dot(left), self.push.dot(ahead));
        let turned = self.turning * speed;
        let run = self.gait.run;
        // The body leans so that its weight and its push are in one line.
        let (want, quick) = match self.way {
            Way::Afoot => (
                Vec2::new(
                    ((push.x * 0.4 + turned) / GRAVITY).atan() * 0.62,
                    (push.y / GRAVITY).atan() * 0.62 + speed * 0.014 + run * 0.06 + self.slope.max(0.0) * 0.26 + smoothstep(0.25, 1.1, self.deep) * speed.min(1.4) * 0.2 + self.slope.min(0.0) * 0.08 + if self.crouch.is_some() { 0.24 } else { 0.0 },
                ),
                10.0,
            ),
            // Upright as long as one stays, and laid out along the water as one goes.
            Way::Swimming(_) => (Vec2::new(turned * 0.12, lerp(0.14, 1.2, smoothstep(0.12, 0.6, speed)) - 0.1 * swim::rises(self.stroke) * smoothstep(0.2, 0.6, speed)), 3.6),
            Way::Aloft(_) => (Vec2::new(0.0, 0.1 + 0.03 * speed - 0.02 * self.climb.min(0.0)), 8.0),
            Way::Flying(_) => {
                let v = Vec2::new(self.velocity.dot(left), self.velocity.dot(ahead));
                (Vec2::new(v.x * 0.045 + push.x * 0.032 + turned * 0.03, v.y * 0.042 + push.y * 0.034 + 0.05), 5.5)
            }
        };
        let most = if self.swimming() { Vec2::new(0.5, 1.8) } else if self.flying() { Vec2::new(0.75, 1.0) } else { Vec2::new(0.34, 0.42) };
        let want = want.clamp(-most * if self.flying() { 0.7 } else { 0.75 }, most);
        self.lean[0].go(want.x, quick, 0.85, dt);
        self.lean[1].go(want.y, quick, 0.85, dt);

        self.dip.go(if self.crouch.is_some() { -0.2 } else { 0.0 }, if self.crouch.is_some() { 20.0 } else { 12.5 }, 0.78, dt);
        self.dip.x = self.dip.x.clamp(-0.46, 0.05);

        // The chest goes on ahead of the hips into a turn.
        let ahead_of = turn_between(self.facing, self.meant).clamp(-1.4, 1.4) * 0.42;
        self.twist.go(ahead_of, 13.0, 0.9, dt);

        // Standing, the weight goes to one foot, and after a while to the other.
        self.rests -= dt;
        if self.rests < 0.0 {
            self.rests = 6.0 + 4.0 * (self.clock * 7.7).sin().abs();
            self.rest.v += 0.0;
            self.meant += 0.0;
        }
        let one = if (self.clock * 0.13).sin() > 0.0 { 1.0 } else { -1.0 };
        let stood = self.afoot() && self.going < 0.05 && self.pack < 0.5;
        self.rest.go(if stood { one } else { 0.0 }, 2.6, 1.0, dt);

        self.swing_arms(dt, wish);
        self.swing_skirts(dt, speed);

        self.pack += ((if self.flying() { 1.0 } else { 0.0 }) - self.pack) * (1.0 - (-if self.flying() { 9.0 } else { 5.0f32 } * dt).exp());
        if !self.flying() {
            self.thrust *= (-9.0 * dt).exp();
        }
        self.vector[0].go((push.x * 0.03).clamp(-0.35, 0.35), 14.0, 0.7, dt);
        self.vector[1].go((push.y * 0.03 + speed * 0.012).clamp(-0.35, 0.45), 14.0, 0.7, dt);

        for k in 0..2 {
            let (place, much) = &mut self.reached[k];
            if let Some(to) = self.reach[k] {
                *place = if *much < 0.02 { to } else { place.lerp(to, 1.0 - (-7.0 * dt).exp()) };
                *much += (1.0 - *much) * (1.0 - (-5.0 * dt).exp());
            } else {
                *much *= (-5.0 * dt).exp();
            }
        }
        // The eyes are first in any turn.
        let gaze = self.gaze.clamp(Vec2::new(-1.0, -0.6), Vec2::new(1.0, 0.5));
        let idle = (1.0 - self.going) * if self.gaze.length() < 0.05 { 1.0 } else { 0.25 };
        let wanders = Vec2::new((self.clock * 0.37).sin() * (self.clock * 0.83).sin() * 0.3, 0.05 * (self.clock * 0.51).sin()) * idle;
        self.looking[0].go(gaze.x + wanders.x, 11.0, 0.9, dt);
        self.looking[1].go(gaze.y + wanders.y, 11.0, 0.9, dt);
    }

    fn swing_arms(&mut self, dt: f32, wish: &Wish) {
        let g = self.gait;
        let (go, run) = (self.going, g.run);
        let breath = (self.clock * 1.35).sin();
        for k in 0..2 {
            let side = if k == 0 { 1.0 } else { -1.0 };
            // With the other leg; and a little early, for the springs it hangs on are late.
            let own = (TAU * (self.phase + if k == 0 { 0.5 } else { 0.0 } + lerp(0.05, 0.07, run))).cos();
            let (to, quick, holds) = match self.way {
                Way::Afoot => {
                    let wide = lerp(0.1 + 0.17 * (g.speed / 1.5).min(1.4), 0.6, run) * (1.0 - 0.45 * g.up.max(g.down));
                    let forward = lerp(-0.06, -0.24, run) * go + own * wide * go + (1.0 - go) * (0.03 + 0.012 * breath + self.rest.x * side * 0.03);
                    let elbow = lerp(lerp(0.2, 0.36 + 0.2 * own, go), 1.55 + 0.26 * own, run);
                    let deep = (-self.dip.x * 3.0).clamp(0.0, 1.0);
                    let out = lerp(0.17, 0.13, go) + 0.05 * run + deep * 0.35 + (1.0 - go) * 0.012 * (self.clock * 0.7 + side).sin();
                    // Back before a jump, forward to balance after a fall.
                    let back = if self.crouch.is_some() { -0.75 } else { deep * 0.5 };
                    // In deep water the arms are held up out of it, and out for balance.
                    let up = smoothstep(0.62, 1.05, self.deep);
                    let sways = 0.12 * own * go;
                    let (quick, holds) = (lerp(21.0, 9.0, up), lerp(0.72, 0.95, up));
                    ([lerp(forward + back, 0.62 + sways, up), lerp(out, 0.62, up), lerp(elbow + deep * 0.5, 1.15 - sways, up)], quick, holds)
                }
                Way::Aloft(t) => {
                    let up = smoothstep(-2.5, 2.5, self.climb);
                    let first = match self.leads {
                        Some(l) if l == k => -0.5,
                        Some(_) => 0.75,
                        None => 0.0,
                    };
                    ([lerp(0.35, 0.95, up) + first * 0.7, lerp(0.85, 0.45, up) + 0.05 * (t * 9.0 + side).sin(), lerp(0.6, 0.8, up)], 13.0, 0.7)
                }
                Way::Flying(_) => ([0.35 + wish.rise * 0.05, 0.32, 1.0], 9.0, 0.8),
                Way::Swimming(_) => ([0.5, 0.5, 0.8], 7.0, 0.9),
            };
            for (s, to) in self.arms[k].iter_mut().zip(to) {
                s.go(to, quick, holds, dt);
            }
            // The legs in the air.
            let (thigh, knee, quick, holds) = match self.way {
                Way::Flying(_) => {
                    // They trail, one bent more than the other, and swing as the body is pushed.
                    let (ahead, v) = (toward(self.facing), self.velocity);
                    let drag = v.dot(ahead) * 0.02 + self.push.dot(ahead) * 0.022;
                    let own = 0.09 * (self.clock * 1.7 + k as f32 * 2.2).sin();
                    (0.2 - drag + if k == 0 { 0.1 } else { -0.05 } + own, 0.42 + if k == 0 { 0.32 } else { 0.0 } + (v.length() * 0.012).min(0.25) - own * 0.6 - self.climb * 0.015, 6.5, 0.45)
                }
                _ => {
                    // Straight as they leave, drawn up at the top, reaching for the ground at last.
                    let up = smoothstep(1.2, 3.2, self.climb);
                    let down = smoothstep(-1.2, -3.6, self.climb);
                    let tuck = (1.0 - up) * (1.0 - down);
                    let (a, b) = match self.leads {
                        // One leg forward, one behind.
                        Some(l) if l != k => (lerp(1.05, 0.62, down), lerp(1.15, 0.3, down)),
                        Some(_) => (lerp(-0.35, 0.05, down), lerp(0.7, 0.55, 1.0 - down)),
                        None => (0.02 + 0.62 * tuck + 0.36 * down, 0.06 + 1.05 * tuck + 0.46 * down + if k == 0 { 0.1 * tuck } else { 0.0 }),
                    };
                    (a, b, 17.0, 0.9)
                }
            };
            if self.afoot() {
                self.legs[k] = [Sprung { x: 0.05, v: 0.0 }, Sprung { x: 0.12, v: 0.0 }];
            } else {
                self.legs[k][0].go(thigh, quick, holds, dt);
                self.legs[k][1].go(knee.max(0.03), quick, holds, dt);
                self.legs[k][1].x = self.legs[k][1].x.max(0.02);
            }
        }
    }

    /// Lifts and sets down the feet.
    fn walk(&mut self, dt: f32, speed: f32, went: Vec2, ground: &Ground) -> Vec<Footfall> {
        let mut falls = vec![];
        let gait = self.gait;
        let height = self.at.y;
        let floor = |p: Vec2| (ground.floor)(p, height);
        let here = level(self.at);
        let (ahead, left) = (toward(self.facing), self.left());
        // How the ground tips under a sole: on a slope, but not at the edge of a step.
        let tips = |p: Vec2| {
            let e = 0.1;
            let d = Vec2::new(floor(p + Vec2::X * e) - floor(p - Vec2::X * e), floor(p + Vec2::Y * e) - floor(p - Vec2::Y * e)) / (2.0 * e);
            if d.length() < 0.03 || d.length() > 0.8 { Quat::IDENTITY } else { Quat::from_rotation_arc(Vec3::Y, Vec3::new(-d.x, 1.0, -d.y).normalize()) }
        };
        let on_stair = (ground.tread)(here, height);
        let arrived = [0, 1].map(|k| self.short[k].take().map(|by| level(self.feet[k].at) + by));
        self.pivot();
        if speed > 0.12 {
            let run = gait.run;
            // On a stair every step is a tread, or two at a run.
            let stride = match on_stair {
                Some((_, apart)) if gait.up + gait.down > 0.3 => 2.0 * apart * if speed > 1.15 { 2.0 } else { 1.0 },
                _ => gait.stride(),
            };
            let bears = gait.bears();
            if self.feet.iter().all(|f| f.swing.is_none()) && self.going < 0.35 {
                // From a stand: the foot that is behind goes first, or the one inside the turn.
                let behind = |k: usize| (level(self.feet[k].at) - here).dot(went.normalize_or_zero());
                let inside = turn_between(self.facing, self.meant);
                let first = if inside.abs() > 0.6 { if inside > 0.0 { 0 } else { 1 } } else if behind(0) < behind(1) { 0 } else { 1 };
                if (self.phase + first as f32 * 0.5).fract() < bears - 0.02 || (self.phase + first as f32 * 0.5).fract() > bears + 0.1 {
                    self.phase = (bears + first as f32 * 0.5).fract();
                }
            }
            // A foot that has been left out of reach, by a turn or a stop, is taken up at once.
            for k in 0..2 {
                if self.feet.iter().all(|f| f.swing.is_none()) && level(self.feet[k].at).distance(here) > 0.52 && (self.phase + k as f32 * 0.5).fract() < bears - 0.02 {
                    self.phase = (bears - 1e-3 + k as f32 * 0.5).fract();
                }
            }
            let before = self.phase;
            self.phase = (self.phase + speed * dt / stride).fract();
            let time = stride / speed;
            // The foot comes down as far ahead of the hips as the leg's own curve has it.
            let lands = gait.leg(0.0).ankle(THIGH, SHIN).0 * (stride / gait.stride()).min(1.0) + lerp(0.012, 0.05, run);
            for k in 0..2 {
                let side = if k == 0 { 1.0 } else { -1.0 };
                let own = |phase: f32| (phase + k as f32 * 0.5).fract();
                let (p, was) = (own(self.phase), own(before));
                let foot = &mut self.feet[k];
                if p < bears {
                    if foot.swing.is_some() || was > p {
                        if foot.swing.take().is_some() {
                            // Where it has got to, if it could not get all the way.
                            if let Some(at) = arrived[k] {
                                foot.at = Vec3::new(at.x, floor(at), at.y);
                            }
                            falls.push(Footfall { at: foot.at, hard: lerp(0.35, 1.0, run), left: k == 0, landing: false });
                        }
                        foot.off = None;
                    }
                    foot.phase = p;
                } else {
                    if foot.swing.is_none() {
                        (foot.from, foot.from_way, foot.from_tips, foot.off) = (foot.at, foot.way, foot.tips, None);
                    }
                    let t = (p - bears) / (1.0 - bears);
                    foot.swing = Some(t);
                    foot.phase = p;
                    let to_go = (1.0 - t) * (1.0 - bears) * time;
                    let narrow = lerp(0.078, 0.036, run);
                    let way = went / speed.max(0.01);
                    let mut place = here + went * to_go + way * lands + left * side * narrow - ahead * 0.012;
                    if let Some((middle, _)) = (ground.tread)(place, height + self.slope * speed * to_go) {
                        // The whole foot on the tread.
                        // Going down, a little over its edge.
                        let lower = smoothstep(0.05, 0.15, foot.from.y - (ground.floor)(middle, height));
                        place = place.lerp(middle - ahead * (MIDFOOT - 0.052 * lower), 0.95);
                    }
                    let next = Vec3::new(place.x, (ground.floor)(place, height + (self.slope * speed * to_go).max(0.0)), place.y);
                    // What was settled late in the swing is changed little.
                    let firm = smoothstep(0.55, 0.95, t);
                    foot.at = if t > 0.02 { next.lerp(foot.at, firm) } else { next };
                    // And never out of the leg's reach, however one has slowed or turned.
                    let hip = here + went * to_go;
                    let near = hip + (level(foot.at) - hip).clamp_length_max(lands + 0.12);
                    foot.at = Vec3::new(near.x, foot.at.y, near.y);
                    foot.at.y = (ground.floor)(level(foot.at), height + (self.slope * speed * to_go).max(0.0));
                    foot.way = self.facing + self.turning * to_go * 0.6 + side * lerp(0.11, 0.04, run);
                    foot.tips = tips(level(foot.at));
                }
            }
        } else {
            // Standing: a foot left behind steps under the body, one at a time.
            for k in 0..2 {
                let side = if k == 0 { 1.0 } else { -1.0 };
                let mut place = here + left * side * 0.112 + ahead * if k == 0 { 0.04 } else { -0.045 };
                if let Some((middle, _)) = (ground.tread)(here, height) {
                    place = middle + left * side * 0.112 - ahead * MIDFOOT;
                }
                let way = self.facing + side * 0.2;
                let other = self.feet[1 - k].swing;
                let foot = &mut self.feet[k];
                let ends = Vec3::new(place.x, floor(place), place.y);
                match foot.swing {
                    Some(t) => {
                        let t = t + dt / 0.36;
                        foot.at = ends.lerp(foot.at, smoothstep(0.7, 1.0, t));
                        foot.at.y = floor(level(foot.at));
                        foot.way = way;
                        foot.tips = tips(level(foot.at));
                        foot.swing = (t < 1.0).then_some(t);
                        if t >= 1.0 {
                            if let Some(at) = arrived[k] {
                                foot.at = Vec3::new(at.x, floor(at), at.y);
                            }
                            foot.off = None;
                            falls.push(Footfall { at: foot.at, hard: 0.18, left: k == 0, landing: false });
                        }
                    }
                    None => {
                        let off = level(foot.at).distance(place);
                        let turned = turn_between(foot.way, way).abs();
                        // The one that is worse off goes first, the other when it is half down.
                        if other.is_none_or(|t| t > 0.62 && (off > 0.2 || turned > 0.6)) && (off > 0.1 || turned > 0.42) {
                            (foot.from, foot.from_way, foot.from_tips, foot.off) = (foot.at, foot.way, foot.tips, None);
                            foot.swing = Some(0.0);
                        }
                    }
                }
                foot.phase = 0.3;
            }
        }
        falls
    }

    /// A foot that is down turns on its ball when the body has turned further than a leg can.
    fn pivot(&mut self) {
        let facing = self.facing;
        for (k, foot) in self.feet.iter_mut().enumerate().filter(|(_, f)| f.swing.is_none()) {
            let side = if k == 0 { 1.0 } else { -1.0 };
            let out = turn_between(facing, foot.way) * side;
            // Further out than in.
            let over = (out - 0.95).max(0.0) + (out + 0.45).min(0.0);
            if over != 0.0 {
                let ball = foot.at + Quat::from_rotation_y(foot.way) * BALL.with_y(0.0);
                foot.way -= over * side;
                foot.at = (ball - Quat::from_rotation_y(foot.way) * BALL.with_y(0.0)).with_y(foot.at.y);
            }
        }
    }

    fn swing_skirts(&mut self, dt: f32, speed: f32) {
        // Each flap hangs from the hips and is pushed by the thigh before or behind it.
        let run = self.gait.run;
        for k in 0..4 {
            let leg = k % 2;
            let blown = 0.03 * (self.clock * 1.7 + k as f32 * 1.9).sin() + 0.02 * (self.clock * 4.1 + k as f32).sin() * (1.0 + speed.min(6.0));
            let thigh = if self.afoot() { self.gait.leg(self.phase + leg as f32 * 0.5).thigh * self.going } else { self.legs[leg][0].x };
            let air = if self.afoot() { 0.0 } else { (-self.climb * 0.07).clamp(-0.12, 0.8) };
            // Water lifts them, and they follow slowly.
            let floats = if self.swimming() { 0.3 } else { 0.5 * smoothstep(0.5, 0.95, self.deep) };
            let rest = if k < 2 { floats } else { -floats } + if k < 2 { (thigh * lerp(0.75, 0.5, run)).max(-0.06) + (-self.dip.x * 1.6).max(0.0) + air } else { (thigh * 0.55).min(0.0) - air } - if self.afoot() { if k < 2 { 0.0 } else { speed * 0.045 + run * 0.1 } } else { (speed * 0.045).min(0.7) * if k < 2 { 0.35 } else { 1.0 } } + blown * if self.flying() { 1.8 } else { 1.0 };
            let slow = smoothstep(0.5, 0.8, self.deep);
            self.skirts[k].go(rest.clamp(-1.0, 1.15), lerp(12.2, 4.0, slow), lerp(0.53, 0.9, slow), dt);
        }
    }

    /// Where a foot's ankle is, when its sole is at a place, turned and pitched so (toes up is
    /// more than nought): it turns about its ball or its heel. And how it is turned.
    fn ankle(at: Vec3, way: f32, tips: Quat, pitch: f32) -> (Vec3, Quat) {
        let flat = tips * Quat::from_rotation_y(way);
        let turn = flat * Quat::from_rotation_x(-pitch);
        // About the heel; or about the ball as far as the toes bend, and then over their tip.
        let first = Quat::from_rotation_x((-pitch).min(BENDS));
        let pivot = if pitch < 0.0 { BALL } else { HEEL };
        let mut ankle = pivot - first * pivot;
        if -pitch > BENDS {
            ankle = TIP + Quat::from_rotation_x(-pitch - BENDS) * (ankle - TIP);
        }
        (at + flat * (Vec3::Y * ANKLE + ankle), turn)
    }

    /// How far a foot that is down is pitched at a part of the stride.
    fn rolls(&self, phase: f32) -> f32 {
        let bears = self.gait.bears();
        let sole = self.gait.leg(phase).sole;
        let lands = self.gait.leg(0.0).sole;
        if phase < bears * 0.45 {
            // Down from the heel, or from the ball on the way down a stair.
            lands * (1.0 - smoothstep(0.0, bears * 0.2, phase)) * self.going
        } else {
            (sole + 0.035).min(0.0) * smoothstep(bears * 0.45, bears * 0.65, phase) * self.going
        }
    }

    /// The hips and the feet while one is on them.
    fn planted(&mut self, dt: f32) -> Stance {
        let j = joints();
        let home = Quat::from_rotation_y(-self.facing);
        let gait = self.gait;
        let (go, run, bears) = (self.going, gait.run, gait.bears());
        let climbs = gait.up.max(gait.down);
        let wave = |times: f32, late: f32| (TAU * times * (self.phase - late)).cos();
        let breath = (self.clock * 1.35).sin();
        let (aside, ahead) = (self.lean[0].x, self.lean[1].x);

        // The hips: lowest with both feet down at a walk, and with one down at a run.
        let bobs = |phase: f32| -lerp(0.0215 * (gait.speed / 1.35).min(1.35), 0.043, run) * (TAU * 2.0 * (phase - lerp(0.05, bears * 0.5, run))).cos() * go * (1.0 - 0.6 * climbs);
        let bob = bobs(self.phase);
        let over = lerp(0.021, 0.009, run) * wave(1.0, bears * 0.5) * go + self.rest.x * 0.034 * (1.0 - go);
        let surge = 0.011 * (TAU * 2.0 * (self.phase - 0.05)).sin() * go * (1.0 - run * 0.5);
        let sinks = lerp(0.004, lerp(0.009, 0.038, run), go) + 0.02 * climbs * go + self.rest.x.abs() * 0.006 * (1.0 - go);
        let mut hips = Vec3::new(over + aside * 0.3, j[HIPS].y - sinks + bob + breath * 0.0015 * (1.0 - go) + self.dip.x, surge + ahead * 0.2 + self.dip.x * 0.28 - 0.008);
        // They turn with the leg that swings, and drop on its side.
        let turns = lerp(0.085 + 0.02 * gait.speed.min(2.0), 0.15, run) * go * (1.0 - 0.4 * climbs);
        let drops = lerp(0.062, 0.075, run) * go * wave(1.0, lerp(0.14, 0.15, run)) + self.rest.x * 0.075 * (1.0 - go);
        let hip_turn = Quat::from_rotation_y(-turns * wave(1.0, lerp(0.0, -0.07, run))) * Quat::from_rotation_z(drops - aside * 0.45) * Quat::from_rotation_x(ahead * 0.35 + run * 0.07 - self.dip.x * 0.7);
        let hip = |k: usize, hips: Vec3| hips + hip_turn * (j[LEG[k]] - j[HIPS]);

        // The feet, in the world: those that are down first.
        let speed = self.velocity.length();
        let mut feet = [(Vec3::ZERO, Quat::IDENTITY); 2];
        let mut toes = [0.0; 2];
        let stands = |p: Vec3, at: Vec3| home * (p - at);
        for k in 0..2 {
            let foot = self.feet[k];
            if foot.swing.is_none() {
                let mut pitch = self.rolls(foot.phase);
                // The heel of the leg at rest comes up a little.
                if go < 0.3 {
                    pitch -= (-self.dip.x - 0.12).max(0.0) * 1.6;
                }
                feet[k] = Self::ankle(foot.at, foot.way, foot.tips, pitch);
                toes[k] = (-pitch).clamp(0.0, BENDS);
            }
        }
        // Low enough for every leg that bears.
        let reach = |k: usize, hips: Vec3, ankle: Vec3| {
            let h = hip(k, hips);
            let flat = Vec2::new(h.x - ankle.x, h.z - ankle.z).length();
            h.y - ankle.y - (((THIGH + SHIN) * 0.9965).powi(2) - flat * flat).max(0.04).sqrt()
        };
        let mut need: f32 = 0.0;
        for k in 0..2 {
            if self.feet[k].swing.is_none() {
                need = need.max(reach(k, hips, stands(feet[k].0, self.at)));
            }
        }
        let need = need.clamp(0.0, 0.5);
        self.drop = if need > self.drop { lerp(self.drop, need, 1.0 - (-60.0 * dt).exp()) } else { self.drop + (need - self.drop) * (1.0 - (-12.0 * dt).exp()) };
        hips.y -= self.drop;

        let mut foot_short = [None; 2];
        // Those in the air: along the leg's own curve, bent to leave from where the foot was and
        // to come down where it is going.
        for k in 0..2 {
            let mut foot = self.feet[k];
            let Some(t) = foot.swing else { continue };
            let turn_home = Quat::from_rotation_y(self.facing);
            let world = |local: Vec3| self.at + turn_home * local;
            let lift_pitch = self.rolls(bears - 1e-3);
            let left = Self::ankle(foot.from, foot.from_way, foot.from_tips, lift_pitch);
            let lands = Self::ankle(foot.at, foot.way, foot.tips, gait.leg(0.0).sole * go);
            let ease = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
            // Plainly over the ground, for a step taken from a stand.
            let mut plain = left.0.lerp(lands.0, ease);
            plain.y += 0.075 * (PI * t.powf(0.85)).sin().max(0.0);
            let plain_pitch = lift_pitch * (1.0 - smoothstep(0.0, 0.4, t)) - 0.32 * (PI * (t * 1.5).min(1.0)).sin() * (1.0 - go) + gait.leg(0.0).sole * go * smoothstep(0.6, 1.0, t);
            // As people's legs go.
            let phase = bears + t * (1.0 - bears);
            let leg = gait.leg(phase);
            let on_curve = |phase: f32, hips: Vec3| {
                let (z, y) = gait.leg(phase).ankle(THIGH, SHIN);
                world(hip(k, hips) + Vec3::new((j[LEG[k] + 2] - j[LEG[k]]).x * (1.0 - run), y, z))
            };
            let now = on_curve(phase, hips);
            if foot.off.is_none() {
                let was = self.last.map_or(left.0, |s| world(s.ankles[k]));
                foot.off = Some((was - now, lift_pitch - leg.sole));
            }
            let (off, off_pitch) = foot.off.unwrap();
            let to_go = (1.0 - t) * (1.0 - bears) * gait.stride() / speed.max(0.3);
            let at_last = on_curve(1.0, hips) + Vec3::Y * (bobs(0.0) - bob) + Vec3::new(self.velocity.x, self.slope * speed, self.velocity.y) * to_go.min(0.8);
            let mut curved = now + off * dying(t * 1.15) + (lands.0 - at_last) * ease;
            // Over the edges of steps between here and there.
            let (low, high) = (foot.from.y, foot.at.y);
            let over = if high > low { lerp(low, high, smoothstep(0.02, 0.42, t)) } else { lerp(low, high, smoothstep(0.5, 0.98, t)) };
            let mut pitch = leg.sole + off_pitch * dying(t * 1.15);
            pitch = lerp(plain_pitch, pitch, smoothstep(0.2, 0.7, go));
            curved = plain.lerp(curved, smoothstep(0.2, 0.7, go));
            let way = foot.from_way + turn_between(foot.from_way, foot.way) * ease;
            let flat = foot.from_tips.slerp(foot.tips, ease) * Quat::from_rotation_y(way);
            let turn = flat * Quat::from_rotation_x(-pitch);
            // The lowest of heel and toe clears the ground, and touches it only at the ends.
            let lowest = [HEEL, BALL + Vec3::Z * 0.08].map(|p| (turn * p).y).into_iter().fold(0.0f32, f32::min);
            let clears = 0.016 * smoothstep(0.0, 0.2, t) * smoothstep(1.0, 0.85, t) + climbs * 0.03 * (PI * t).sin();
            let short = over + clears - (curved.y + lowest);
            // Softly, so that nothing is struck.
            curved.y += 0.5 * (short + (short * short + 0.0004).sqrt()) * smoothstep(0.0, 0.12, t) * smoothstep(1.0, 0.9, t) + short.max(0.0) * smoothstep(0.9, 1.0, t);
            // No leg is thrown quicker than one can throw it, whatever has just been asked.
            if let Some(last) = self.last.filter(|_| dt > 0.0) {
                let was = world(last.ankles[k]);
                let most = (3.6 + 1.9 * speed.max(self.push.length() * 0.1)) * dt;
                let by = curved - was;
                if by.length() > most {
                    let got = was + by * (most / by.length());
                    foot_short[k] = Some(level(got - curved) * smoothstep(0.5, 1.0, t));
                    curved = got.with_y(got.y.max(curved.y.min(got.y + 0.05)));
                }
            }
            feet[k] = (curved, turn);
            toes[k] = (-lift_pitch).clamp(0.0, BENDS) * (1.0 - smoothstep(0.0, 0.4, t));
            self.feet[k] = foot;
        }
        self.short = foot_short;
        let ankles = [0, 1].map(|k| stands(feet[k].0, self.at));
        let soles = [0, 1].map(|k| home * feet[k].1);
        Stance { hips, turn: hip_turn, ankles, soles, toes, wrists: None }
    }

    /// The hips and the feet with nothing under them.
    fn hanging(&mut self) -> Stance {
        let j = joints();
        let (aside, ahead) = (self.lean[0].x, self.lean[1].x);
        let hips = Vec3::new(0.0, j[HIPS].y + self.dip.x * 0.5, 0.0);
        let turn = Quat::from_rotation_x(ahead) * Quat::from_rotation_z(-aside);
        let mut stance = Stance { hips, turn, ankles: [Vec3::ZERO; 2], soles: [Quat::IDENTITY; 2], toes: [0.0; 2], wrists: None };
        // The body turns about its middle and not its feet.
        stance.hips += Vec3::Y * 0.12 - turn * Vec3::Y * 0.12;
        let floats = self.flying();
        for k in 0..2 {
            let side = if k == 0 { 1.0 } else { -1.0 };
            let leg = Leg { thigh: self.legs[k][0].x, knee: self.legs[k][1].x, sole: 0.0 };
            let (z, y) = leg.ankle(THIGH, SHIN);
            let out = if floats { 0.05 } else { 0.02 };
            // Legs hang more upright than the body that is tipped forward.
            let hang = Quat::IDENTITY.slerp(turn, if floats { 0.72 } else { 0.5 });
            stance.ankles[k] = stance.hips + turn * (j[LEG[k]] - j[HIPS]) + hang * Vec3::new(side * out, y, z);
            let reaches = smoothstep(-1.0, -3.0, self.climb);
            let points = if floats { 0.5 } else { lerp(0.75, 0.12, reaches) };
            stance.soles[k] = hang * Quat::from_rotation_y(side * 0.12) * Quat::from_rotation_x(leg.knee - leg.thigh + points);
            stance.toes[k] = 0.0;
        }
        stance
    }

    /// The body in the water, hung from its shoulders, which are just under it.
    fn afloat(&mut self) -> Stance {
        let j = joints();
        let (aside, ahead) = (self.lean[0].x, self.lean[1].x);
        let along = smoothstep(0.3, 1.0, ahead);
        let turn = Quat::from_rotation_x(ahead) * Quat::from_rotation_z(-aside);
        let shoulders = Vec3::new(0.0, FLOATS - 0.055 + 0.045 * swim::rises(self.stroke) * along, 0.2 * along);
        let hips = shoulders - turn * Vec3::Y * (j[ARM[0]].y - j[HIPS].y);
        let mut stance = Stance { hips, turn, ankles: [Vec3::ZERO; 2], soles: [Quat::IDENTITY; 2], toes: [0.0; 2], wrists: None };
        let stroke = swim::breast(self.stroke);
        let mut wrists = [Vec3::ZERO; 2];
        for k in 0..2 {
            let side = if k == 0 { 1.0 } else { -1.0 };
            let tread = swim::tread(self.stroke, k);
            let out = Vec3::new(side, 1.0, 1.0);
            let leg = tread.ankle.lerp(stroke.ankle, along) * out;
            stance.ankles[k] = hips + turn * (j[LEG[k]] - j[HIPS] + leg);
            wrists[k] = tread.wrist.lerp(stroke.wrist, along) * out;
            let points = lerp(tread.points, stroke.points, along);
            // The sole follows the shin, which leans as the ankle is behind the knee or before it.
            let shin = (-leg.z * 0.9).atan2(-leg.y) * 1.2;
            stance.soles[k] = turn * Quat::from_rotation_y(side * (0.25 + 1.6 * (leg.x.abs() - 0.1).max(0.0))) * Quat::from_rotation_x(shin + points);
        }
        stance.wrists = Some(wrists);
        stance
    }

    /// Every bone, from where it was made to where it is, about the traveller's place.
    pub fn pose(&mut self, dt: f32) -> Vec<Mat4> {
        let j = joints();
        let home = Quat::from_rotation_y(-self.facing);
        let mut stance = if self.afoot() { self.planted(dt) } else if self.swimming() { self.afloat() } else { self.hanging() };
        self.swims += (if self.swimming() { 1.0 } else { 0.0 } - self.swims) * (1.0 - (-5.0 * dt).exp());
        if stance.wrists.is_some() {
            self.wrists = stance.wrists;
        }
        if let (Some(long), Some(last)) = (self.changed.take(), self.last) {
            self.carried = Some(Carried {
                hips: last.hips - stance.hips,
                turn: last.turn * stance.turn.inverse(),
                ankles: [0, 1].map(|k| last.ankles[k] - stance.ankles[k]),
                soles: [0, 1].map(|k| last.soles[k] * stance.soles[k].inverse()),
                t: 0.0,
                long,
            });
        }
        if let Some(c) = &mut self.carried {
            let much = dying(c.t / c.long);
            stance.hips += c.hips * much;
            stance.turn = Quat::IDENTITY.slerp(c.turn, much) * stance.turn;
            for k in 0..2 {
                stance.ankles[k] += c.ankles[k] * much;
                stance.soles[k] = Quat::IDENTITY.slerp(c.soles[k], much) * stance.soles[k];
            }
            c.t += dt;
            if c.t >= c.long {
                self.carried = None;
            }
        }
        if dt > 0.0 || self.last.is_none() {
            self.last = Some(stance);
        }

        let gait = self.gait;
        let (go, run) = (self.going * if self.afoot() { 1.0 } else { 0.0 }, gait.run);
        let climbs = gait.up.max(gait.down);
        let wave = |times: f32, late: f32| (TAU * times * (self.phase - late)).cos();
        let breath = (self.clock * 1.35).sin();
        let (aside, ahead) = (self.lean[0].x, self.lean[1].x);
        let (hips, hip_turn) = (stance.hips, stance.turn);

        let mut place = [Vec3::ZERO; BONES];
        let mut turn = [Quat::IDENTITY; BONES];
        (place[HIPS], turn[HIPS]) = (hips, hip_turn);
        // The back takes the lean and turns against the hips, a little after them.
        let counter = lerp(0.075 + 0.025 * gait.speed.min(2.0), 0.21, run) * go * (1.0 - 0.5 * climbs) * wave(1.0, lerp(0.03, -0.02, run));
        let nods = (lerp(0.018, 0.045, run) * wave(2.0, lerp(0.1, 0.12, run)) - 0.01) * go;
        let up = if self.afoot() { 1.0 } else { 0.35 };
        let hand_up = self.reached[0].1.max(self.reached[1].1);
        // What the chest is to be, facing the way one goes: the spine is half way to it.
        let upper = Quat::from_rotation_y(counter + self.twist.x * up + self.looking[0].x * 0.14)
            * Quat::from_rotation_x(ahead * if self.afoot() { 1.0 } else { 0.86 } + nods + hand_up * 0.1 + breath * 0.008 + 0.02 - self.dip.x * 1.5 * up)
            * Quat::from_rotation_z(-aside * 0.85 - 0.4 * lerp(0.05, 0.06, run) * go * wave(1.0, 0.14) - self.rest.x * 0.05 * (1.0 - go) * up);
        let middle = hip_turn.slerp(upper, 0.5);
        let hang = |parent: usize, child: usize, place: &mut [Vec3; BONES], turn: &[Quat; BONES]| {
            place[child] = place[parent] + turn[parent] * (j[child] - j[parent]);
        };
        hang(HIPS, SPINE, &mut place, &turn);
        turn[SPINE] = middle;
        hang(SPINE, CHEST, &mut place, &turn);
        turn[CHEST] = upper;
        hang(CHEST, HEAD, &mut place, &turn);
        // The head keeps level, and looks where they look.
        let level = Quat::from_rotation_y(self.looking[0].x * 0.85 + self.twist.x * 0.5 * up) * Quat::from_rotation_x(-self.looking[1].x * 0.8 + run * 0.05 + 0.03 + ahead * 0.12) * Quat::from_rotation_z(-aside * 0.25 + 0.012 * go * wave(1.0, 0.1));
        turn[HEAD] = upper.slerp(level, lerp(if self.afoot() { 0.88 } else { 0.7 }, 0.93, self.swims));

        for k in 0..2 {
            let side = if k == 0 { 1.0 } else { -1.0 };
            // Leg.
            let h = hips + hip_turn * (j[LEG[k]] - j[HIPS]);
            let (ankle, sole) = (stance.ankles[k], stance.soles[k]);
            let front = (sole * Vec3::Z).with_y(0.0).normalize_or(Vec3::Z);
            let body = hip_turn * Vec3::Z;
            let pole = (front * 0.45 + body * 1.15 + Vec3::X * side * (0.05 + self.rest.x * side * -0.12 * (1.0 - go) - self.dip.x * 0.7)).normalize();
            let (knee, ankle) = bend(h, ankle, THIGH, SHIN, pole);
            let (thigh, shin, foot) = (LEG[k], LEG[k] + 1, LEG[k] + 2);
            place[thigh] = h;
            turn[thigh] = aim(j[shin] - j[thigh], Vec3::Z, knee - h, pole);
            place[shin] = knee;
            turn[shin] = aim(j[foot] - j[shin], Vec3::Z, ankle - knee, pole);
            place[foot] = ankle;
            turn[foot] = sole;
            place[TOE + k] = ankle + sole * (j[TOE + k] - j[foot]);
            turn[TOE + k] = sole * Quat::from_rotation_x(-stance.toes[k]);

            // Arm.
            let (upper_arm, fore, hand) = (ARM[k], ARM[k] + 1, ARM[k] + 2);
            place[upper_arm] = place[CHEST] + turn[CHEST] * (j[upper_arm] - j[CHEST]);
            let [swing, away, flex] = [0, 1, 2].map(|i| self.arms[k][i].x);
            // Arms hang from the shoulders and not with the back's whole lean.
            let steady = if self.afoot() { Quat::from_rotation_y(counter * 0.45 + self.twist.x * 0.8) * Quat::from_rotation_x(ahead * 0.35) } else { Quat::IDENTITY.slerp(turn[CHEST], 0.8) };
            let down = steady * Vec3::new(side * away.sin(), -swing.cos() * away.cos(), swing.sin() * away.cos()).normalize();
            let hinge = steady * Vec3::new(-1.0, 0.0, side * -0.32).normalize();
            let back = hinge.cross(down).normalize();
            let back = if back.dot(steady * Vec3::Z) > 0.0 { -back } else { back };
            let across = 0.2 * (0.4 + run * (0.8 + swing.max(0.0)));
            let lower = (down * flex.cos() - back * flex.sin() - steady * Vec3::X * side * flex.sin() * across).normalize();
            let mut elbow = place[upper_arm] + down * UPPER;
            let mut wrist = elbow + lower * FORE;
            if let Some(wrists) = self.wrists.filter(|_| self.swims > 0.01) {
                let ease = smoothstep(0.0, 1.0, self.swims);
                // They keep to the water whatever the chest does.
                let along = Quat::from_rotation_x(ahead * 1.26);
                let target = place[upper_arm] + along * wrists[k];
                (elbow, wrist) = bend(place[upper_arm], wrist.lerp(target, ease), UPPER, FORE, back.lerp(along * Vec3::new(side * 0.8, -0.45, -0.3), ease));
            }
            let (to, much) = self.reached[k];
            if much > 0.001 {
                let ease = much * much * (3.0 - 2.0 * much);
                let target = wrist.lerp(home * (to - self.at) + Vec3::new(0.0, 0.035, -0.09), ease);
                (elbow, wrist) = bend(place[upper_arm], target, UPPER, FORE, back.lerp(Vec3::new(side * 0.7, -0.75, -0.25), ease));
            }
            // Hands on the pack's handles.
            let holds = smoothstep(0.45, 0.95, self.pack);
            if holds > 0.0 {
                let held = place[CHEST] + turn[CHEST] * (handle(k) + Vec3::new(0.0, 0.01, -0.055) - j[CHEST]);
                (elbow, wrist) = bend(place[upper_arm], wrist.lerp(held, holds), UPPER, FORE, back.lerp(turn[CHEST] * Vec3::new(side * 0.75, -0.5, -0.45), holds));
            }
            let pole = (elbow - place[upper_arm].lerp(wrist, 0.5)).normalize_or(back);
            // As it was made the arm is straight, and its elbow would point back.
            turn[upper_arm] = aim(j[fore] - j[upper_arm], Vec3::NEG_Z, elbow - place[upper_arm], pole);
            place[fore] = elbow;
            turn[fore] = aim(j[hand] - j[fore], Vec3::NEG_Z, wrist - elbow, pole);
            place[hand] = wrist;
            // A hand is the last to follow.
            let trails = (-self.arms[k][0].v * 0.035).clamp(-0.35, 0.35) * (1.0 - holds);
            turn[hand] = turn[fore] * Quat::from_axis_angle(Vec3::Z, side * (0.08 + much * -0.35)) * Quat::from_rotation_x(-trails);

            // The pack's own parts.
            let (chest, turned) = (place[CHEST], turn[CHEST]);
            let hung = |b: usize| chest + turned * (j[b] - j[CHEST]);
            place[GRIP + k] = hung(GRIP + k);
            turn[GRIP + k] = turn[CHEST] * Quat::from_rotation_x((1.0 - self.pack) * 1.42);
            place[NOZZLE + k] = hung(NOZZLE + k);
            turn[NOZZLE + k] = turn[CHEST] * Quat::from_rotation_x(0.12 - self.vector[1].x * 0.6 - ahead * 0.25 * self.pack) * Quat::from_rotation_z(self.vector[0].x + side * 0.06);
            place[FLAME + k] = place[NOZZLE + k] + turn[NOZZLE + k] * (j[FLAME + k] - j[NOZZLE + k]);
            turn[FLAME + k] = turn[NOZZLE + k];
        }
        for k in 0..4 {
            let b = SKIRT + k;
            place[b] = hips + hip_turn * (j[b] - j[HIPS]);
            let aside = if k % 2 == 0 { 1.0 } else { -1.0 };
            let angle = self.skirts[k].x;
            turn[b] = hip_turn.slerp(Quat::IDENTITY, 0.5) * Quat::from_rotation_x(-angle) * Quat::from_rotation_z(aside * 0.16 * angle.abs());
        }
        let burns = self.burns();
        (0..BONES)
            .map(|b| {
                let scale = if (GRIP..GRIP + 2).contains(&b) {
                    // The arms slide into themselves as they fold away.
                    Vec3::new(lerp(0.6, 1.0, self.pack), lerp(0.6, 1.0, self.pack), lerp(0.42, 1.0, self.pack))
                } else if b >= FLAME { Vec3::new(lerp(0.55, 1.0, burns), burns.max(1e-3), lerp(0.55, 1.0, burns)) * if burns > 0.01 { 1.0 } else { 1e-3 } } else { Vec3::ONE };
                Mat4::from_scale_rotation_translation(scale, turn[b], place[b]) * Mat4::from_translation(-j[b])
            })
            .collect()
    }

    /// How long the flames are, 0 to 1: they flicker.
    pub fn burns(&self) -> f32 {
        let t = self.clock;
        self.thrust * (0.92 + 0.05 * (t * 61.0).sin() + 0.04 * (t * 97.0).sin())
    }

    /// Where the traveller stands in the world.
    pub fn stands(&self) -> mira::prelude::Transform {
        mira::prelude::Transform::from_translation(self.at).with_rotation(Quat::from_rotation_y(self.facing))
    }

    /// How far through its stride the left foot is.
    pub fn phase(&self) -> f32 {
        self.phase
    }

    pub fn tell(&self) -> String {
        format!("{:?} {:?} v {} climb {} feet {:?} {:?} {:?} {:?} phase {} going {}", self.way, self.at, self.velocity, self.climb, self.feet[0].at, self.feet[0].swing, self.feet[1].at, self.feet[1].swing, self.phase, self.going)
    }

    /// A place on the body as it was made, in the world, from the pose given.
    pub fn on(&self, pose: &[Mat4], bone: usize, p: Vec3) -> Vec3 {
        self.stands().matrix().transform_point3(pose[bone].transform_point3(p))
    }

    /// The eyes.
    pub fn eyes(&self, pose: &[Mat4]) -> Vec3 {
        self.on(pose, HEAD, Vec3::new(0.0, 1.665, 0.05))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: Ground = Ground { floor: &|_, _| 0.0, free: &|_, _| 9.0, clear: &|_| 9.0, tread: &|_, _| None, water: &|_| None };
    const DT: f32 = 1.0 / 60.0;

    fn ahead(run: bool) -> Wish {
        Wish { go: Vec2::Y, run, ..Default::default() }
    }

    /// Where a joint is in the world, and how far the knees are bent.
    fn joint(t: &Traveller, pose: &[Mat4], b: usize) -> Vec3 {
        t.on(pose, b, joints()[b])
    }

    fn knee(t: &Traveller, pose: &[Mat4], k: usize) -> f32 {
        let [h, n, a] = [0, 1, 2].map(|i| joint(t, pose, LEG[k] + i));
        (n - h).angle_between(a - n).to_degrees()
    }

    /// Goes for some seconds, and checks what holds of any movement.
    fn go(t: &mut Traveller, wish: Wish, ground: &Ground, seconds: f32) -> (Vec<Vec<Mat4>>, Vec<Footfall>) {
        let (mut poses, mut falls) = (vec![], vec![]);
        for i in 0..(seconds / DT) as usize {
            let wish = Wish { leap: wish.leap && i == 0, ..wish };
            falls.extend(t.step(DT, wish, ground));
            poses.push(t.pose(DT));
            assert!(poses.last().unwrap().iter().all(|m| m.is_finite()), "{}", t.tell());
        }
        (poses, falls)
    }

    /// The ball of a foot that is down stays where it is, at a walk and at a run.
    #[test]
    fn feet_stay_put_while_they_bear() {
        // The ball goes up at the last, over the tip of the toes, which stays.
        for run in [false, true] {
            let mut t = Traveller::new(Vec3::ZERO, 0.0);
            let mut was: [Option<Vec3>; 2] = [None; 2];
            let mut falls = 0;
            for i in 0..420 {
                falls += t.step(DT, ahead(run), &LEVEL).len();
                let pose = t.pose(DT);
                for k in 0..2 {
                    let (tip, heel) = (t.on(&pose, TOE + k, joints()[LEG[k] + 2] + TIP), t.on(&pose, LEG[k] + 2, joints()[LEG[k] + 2] + HEEL));
                    let ball = if t.feet[k].phase > 0.2 { tip } else { heel };
                    let down = t.feet[k].swing.is_none();
                    if let (Some(was), true, true) = (was[k], down && (t.feet[k].phase - 0.2).abs() > 0.05, i > 90) {
                        assert!(was.distance(ball) < 0.02, "run {run}: a foot slid from {was} to {ball}");
                    }
                    was[k] = down.then_some(ball);
                    assert!(ball.y > -0.03, "run {run}: a foot is in the ground: {ball}");
                }
            }
            assert!((t.velocity.y - if run { RUN } else { WALK }).abs() < 0.1);
            assert!((9..30).contains(&falls), "{falls} steps in seven seconds");
        }
    }

    /// Knees bend about as people's do: nearly straight at a walk where the foot lands, and
    /// bent through sixty degrees and more as it swings.
    #[test]
    fn knees_go_as_peoples_do() {
        for (run, most, least) in [(false, 58.0..78.0, 0.0..14.0), (true, 95.0..130.0, 3.0..32.0)] {
            let mut t = Traveller::new(Vec3::ZERO, 0.0);
            go(&mut t, ahead(run), &LEVEL, 3.0);
            let mut bends = vec![];
            for _ in 0..180 {
                t.step(DT, ahead(run), &LEVEL);
                let pose = t.pose(DT);
                bends.push(knee(&t, &pose, 0));
            }
            let (low, high) = (bends.iter().copied().fold(f32::MAX, f32::min), bends.iter().copied().fold(0.0, f32::max));
            assert!(most.contains(&high) && least.contains(&low), "run {run}: from {low} to {high}");
        }
    }

    /// No joint is thrown about, whatever is asked: starting, stopping, turning round, jumping,
    /// flying and coming down.
    #[test]
    fn nothing_jerks() {
        let wishes = [
            (ahead(false), 1.2),
            (Wish::default(), 1.0),
            (Wish { go: Vec2::NEG_Y, ..Default::default() }, 1.0),
            (Wish { go: Vec2::X, run: true, ..Default::default() }, 1.2),
            (Wish { go: Vec2::NEG_X, run: true, ..Default::default() }, 1.2),
            (Wish { leap: true, ..Default::default() }, 1.4),
            (Wish { go: Vec2::Y, run: true, ..Default::default() }, 1.0),
            (Wish { go: Vec2::Y, run: true, leap: true, ..Default::default() }, 1.4),
            (Wish { go: Vec2::Y, leap: true, rise: 1.0, ..Default::default() }, 3.0),
            (Wish { go: Vec2::X, run: true, ..Default::default() }, 2.0),
            (Wish { rise: -1.0, ..Default::default() }, 6.0),
            (Wish::default(), 1.0),
        ];
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        let mut last: Option<Vec<Vec3>> = None;
        let mut worst = (0.0f32, String::new());
        for (n, (wish, long)) in wishes.into_iter().enumerate() {
            for i in 0..(long / DT) as usize {
                t.step(DT, Wish { leap: wish.leap && i == 0, ..wish }, &LEVEL);
                let pose = t.pose(DT);
                // About the traveller's own place and way.
                let now: Vec<Vec3> = [HIPS, CHEST, HEAD, ARM[0] + 1, ARM[0] + 2, ARM[1] + 2, LEG[0] + 1, LEG[1] + 1, LEG[0] + 2, LEG[1] + 2].map(|b| pose[b].transform_point3(joints()[b])).to_vec();
                if let Some(was) = &last {
                    for (b, (a, c)) in was.iter().zip(&now).enumerate() {
                        let quick = a.distance(*c) / DT;
                        if quick > worst.0 {
                            worst = (quick, format!("joint {b} at {quick:.1} m/s, in part {n}, {i} frames in: {}", t.tell()));
                        }
                    }
                }
                last = Some(now);
            }
        }
        assert!(t.afoot(), "{}", t.tell());
        // A sprinter's foot goes back under the body at about nine.
        assert!(worst.0 < 12.0, "{}", worst.1);
    }

    #[test]
    fn standing_still_is_still() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        go(&mut t, Wish::default(), &LEVEL, 2.0);
        let a = t.pose(DT);
        t.step(DT, Wish::default(), &LEVEL);
        let b = t.pose(DT);
        for (x, y) in a.iter().zip(&b) {
            assert!(x.transform_point3(Vec3::Y).distance(y.transform_point3(Vec3::Y)) < 0.004);
        }
    }

    /// One stops within a step or two, with the feet side by side.
    #[test]
    fn stopping_takes_a_step_or_two() {
        for (run, within) in [(false, 0.6), (true, 1.9)] {
            let mut t = Traveller::new(Vec3::ZERO, 0.0);
            go(&mut t, ahead(run), &LEVEL, 3.0);
            let from = t.at.z;
            go(&mut t, Wish::default(), &LEVEL, 2.5);
            assert!(t.velocity == Vec2::ZERO && t.at.z - from < within, "run {run}: {} m", t.at.z - from);
            assert!(t.feet.iter().all(|f| f.swing.is_none()) && (t.feet[0].at.z - t.feet[1].at.z).abs() < 0.25, "{}", t.tell());
        }
    }

    #[test]
    fn one_slides_along_a_wall_and_not_through_it() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        let wall = Ground { free: &|p, _| 1.0 - p.y, ..LEVEL };
        go(&mut t, Wish { go: Vec2::new(0.64, 0.76), ..Default::default() }, &wall, 4.0);
        assert!(t.at.z < 1.02 && t.at.x > 2.0, "{}", t.at);
    }

    /// A jump goes up more than half a metre and comes down on both feet.
    #[test]
    fn a_jump_goes_up_and_comes_down() {
        for run in [false, true] {
            let mut t = Traveller::new(Vec3::ZERO, 0.0);
            let along = if run { ahead(true) } else { Wish::default() };
            go(&mut t, along, &LEVEL, 2.0);
            let mut top: f32 = 0.0;
            let mut landed = 0;
            for i in 0..90 {
                landed += t.step(DT, Wish { leap: i == 0, ..along }, &LEVEL).iter().filter(|f| f.landing).count();
                t.pose(DT);
                top = top.max(t.at.y);
            }
            assert!((0.45..0.75).contains(&top), "{top}");
            assert!(landed == 1 && t.afoot() && t.at.y.abs() < 1e-3, "{}", t.tell());
        }
    }

    /// Held, the key for a jump lights the pack, which climbs, hangs, and sets down softly.
    #[test]
    fn the_pack_flies_and_lands() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        go(&mut t, Wish { leap: true, rise: 1.0, ..Default::default() }, &LEVEL, 3.0);
        assert!(t.flying() && t.at.y > 6.0, "{}", t.tell());
        let high = t.at.y;
        go(&mut t, Wish::default(), &LEVEL, 4.0);
        assert!(t.flying() && (t.at.y - high).abs() < 2.2, "it hangs: {} from {high}", t.at.y);
        go(&mut t, ahead(true), &LEVEL, 3.0);
        assert!(t.velocity.y > DASH * 0.9, "{}", t.velocity);
        let (_, falls) = go(&mut t, Wish { rise: -1.0, ..Default::default() }, &LEVEL, 12.0);
        let land = falls.iter().find(|f| f.landing).expect("it never came down");
        assert!(t.afoot() && land.hard < 0.9, "it came down at {}", land.hard);
        assert!(t.thrust < 0.01);
    }

    /// And as well where frames are few.
    #[test]
    fn the_pack_lights_at_ten_frames_a_second() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        for i in 0..30 {
            t.step(0.1, Wish { leap: i == 2, rise: if i >= 2 { 1.0 } else { 0.0 }, ..Default::default() }, &LEVEL);
            t.pose(0.1);
        }
        assert!(t.flying() && t.at.y > 5.0, "{}", t.tell());
    }

    /// Walking off an edge one falls, and lands on what is below.
    #[test]
    fn off_an_edge_one_falls() {
        let cliff = Ground { floor: &|p, _| if p.y < 1.0 { 0.0 } else { -4.0 }, ..LEVEL };
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        let (_, falls) = go(&mut t, ahead(false), &cliff, 3.0);
        assert!(t.afoot() && (t.at.y + 4.0).abs() < 1e-3, "{}", t.tell());
        assert!(falls.iter().any(|f| f.landing && f.hard > 0.8));
    }

    /// In the air one goes round what is solid, and not into it.
    #[test]
    fn a_wall_stops_one_who_flies() {
        let wall = Ground { clear: &|p| 6.0 - p.z, ..LEVEL };
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        go(&mut t, Wish { leap: true, rise: 1.0, ..ahead(true) }, &wall, 5.0);
        assert!(t.at.z < 6.05 && t.at.y > 3.0, "{}", t.tell());
    }

    /// At full speed over rolling country one goes on evenly, however many frames there are: up
    /// and over what rises, never set down by it, and never stopped or thrown back.
    #[test]
    fn full_speed_over_hills_is_even() {
        let high = |z: f32| 9.0 * (z * 0.045).sin() + 2.0 * (z * 0.21).sin();
        let floor = |p: Vec2, _: f32| high(p.y);
        // The land is a wall to one who would be in it.
        let clear = |m: Vec3| (m.y - 0.95 + STEP - high(m.z)) * 0.7;
        let hills = Ground { floor: &floor, clear: &clear, ..LEVEL };
        for frames in [[60.0f32, 60.0], [25.0, 25.0], [12.0, 12.0], [40.0, 11.0]] {
            let mut t = Traveller::new(Vec3::ZERO, 0.0);
            let mut slowest = f32::MAX;
            let mut clock = 0.0;
            for k in 0..(40.0 * (frames[0] + frames[1]) * 0.5) as usize {
                let dt = 1.0 / frames[k % 2];
                clock += dt;
                let was = t.at;
                t.step(dt, Wish { leap: k == 0, rise: if clock < 1.2 { 1.0 } else { 0.0 }, ..ahead(true) }, &hills);
                if clock > 6.0 {
                    slowest = slowest.min((t.at.z - was.z) / dt);
                    assert!(t.flying(), "set down after {clock} s: {}", t.tell());
                    assert!(t.at.y >= high(t.at.z) - 0.02, "in the ground: {}", t.tell());
                    assert!((t.at.y - was.y).abs() < 40.0 * dt, "it leaps: {} to {}", was.y, t.at.y);
                }
            }
            assert!(slowest > 7.0, "slowed to {slowest} at {frames:?} frames a second");
        }
    }

    /// High up, and given time, the pack goes far faster than near the ground.
    #[test]
    fn the_pack_goes_faster_and_faster() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        go(&mut t, Wish { leap: true, rise: 1.0, ..Default::default() }, &LEVEL, 3.0);
        go(&mut t, Wish { rise: 1.0, ..ahead(true) }, &LEVEL, 16.0);
        assert!(t.velocity.length() > 80.0 && t.velocity.length() < FASTEST + 1.0, "{}", t.velocity);
        go(&mut t, Wish::default(), &LEVEL, 8.0);
        assert!(t.velocity.length() < 1.0, "it stops: {}", t.velocity);
    }

    /// Up a stair each foot comes down on a tread, one after the other, and stays above it.
    #[test]
    fn feet_go_from_tread_to_tread() {
        const GOING: f32 = 0.295;
        const RISER: f32 = 0.19;
        let up = |p: Vec2| ((p.y - 1.0) / GOING).floor().clamp(-1.0, 19.0) + 1.0;
        for down in [false, true] {
            let height = move |p: Vec2| if down { (20.0 - up(p)) * RISER } else { up(p) * RISER };
            let stairs = Ground {
                floor: &move |p, _| height(p),
                tread: &move |p: Vec2, _| {
                    let k = ((p.y - 1.0) / GOING).floor();
                    (0.0..19.0).contains(&k).then(|| (Vec2::new(p.x, 1.0 + (k + 0.5) * GOING), GOING))
                },
                ..LEVEL
            };
            // A heel may brush the edge it has just left, which gives.
            let mut t = Traveller::new(Vec3::Y * height(Vec2::ZERO), 0.0);
            let mut steps = vec![];
            for i in 0..60 * 14 {
                for f in t.step(DT, ahead(false), &stairs) {
                    steps.push(f.at);
                }
                let pose = t.pose(DT);
                for k in 0..2 {
                    let sole = [HEEL, BALL].map(|p| t.on(&pose, LEG[k] + 2, joints()[LEG[k] + 2] + p));
                    for p in sole {
                        assert!(p.y > height(level(p)) - 0.09, "down {down}, frame {i}: a foot is {} into the stair at {p}: {}", height(level(p)) - p.y, t.tell());
                    }
                }
            }
            let on: Vec<f32> = steps.iter().filter(|p| (1.5..6.0).contains(&p.z)).map(|p| p.z).collect();
            assert!(on.len() >= 13, "{on:?}");
            for pair in on.windows(2) {
                assert!((pair[1] - pair[0] - GOING).abs() < 0.12, "down {down}: a step of {}: {on:?}", pair[1] - pair[0]);
            }
        }
    }

    /// A shore that goes down along z, one in ten, to three metres under the water.
    const SHORE: Ground = Ground { floor: &|p, _| (-p.y * 0.1).clamp(-3.0, 0.0), water: &|_| Some(0.0), ..LEVEL };

    #[test]
    fn water_slows_a_walk_the_more_the_deeper_it_is() {
        for run in [false, true] {
            let mut last = 9.0;
            for deep in [0.0, 0.15, 0.45, 0.8, 1.2] {
                let pool = Ground { floor: &|_, _| 0.0, water: &|_| Some(deep), ..LEVEL };
                let mut t = Traveller::new(Vec3::ZERO, 0.0);
                go(&mut t, ahead(run), &pool, 4.0);
                let speed = t.velocity.length();
                println!("{deep} m deep: {speed:.2} m/s");
                assert!(speed < last, "{speed} at {deep}");
                assert!(t.afoot() && speed > 0.45);
                last = speed;
            }
            assert!(last < if run { 1.6 } else { 0.95 }, "{last}");
        }
    }

    #[test]
    fn one_wades_in_and_swims_and_comes_out_again() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        let mut was: Option<Vec<Vec3>> = None;
        let mut worst: f32 = 0.0;
        let mut check = |poses: &[Vec<Mat4>], ts: &[Vec3], facing: f32| {
            for (pose, at) in poses.iter().zip(ts) {
                let turn = Quat::from_rotation_y(facing);
                let now: Vec<Vec3> = (0..FLAME).map(|b| *at + turn * pose[b].transform_point3(joints()[b])).collect();
                if let Some(was) = &was {
                    worst = worst.max(now.iter().zip(was).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max));
                }
                was = Some(now);
            }
        };
        let (mut swam, mut deepest) = (false, 0.0f32);
        for i in 0..(34.0 / DT) as usize {
            t.step(DT, ahead(false), &SHORE);
            let pose = t.pose(DT);
            check(std::slice::from_ref(&pose), &[t.at], t.facing);
            swam |= t.swimming();
            deepest = deepest.max(-t.at.y);
            if t.swimming() && i as f32 * DT > 28.0 {
                // The head is out of the water, and the body lies along it.
                assert!(t.eyes(&pose).y > 0.02 && t.eyes(&pose).y < 0.4, "{}", t.eyes(&pose));
                let (hips, neck) = (joint(&t, &pose, HIPS), joint(&t, &pose, HEAD));
                assert!((neck.y - hips.y).abs() < 0.42 && hips.y < 0.0, "{hips} {neck}");
                let hands = [0, 1].map(|k| joint(&t, &pose, ARM[k] + 2).y);
                assert!(hands.iter().all(|y| (-0.6..0.04).contains(y)), "the hands stay in the water: {hands:?} at {}", t.stroke);
            }
        }
        assert!(swam && t.swimming() && t.at.z > 14.0, "{}", t.tell());
        assert!(deepest < 1.6);
        let speed = t.velocity.length();
        assert!((0.5..1.1).contains(&speed), "{speed}");
        // A hand goes some two metres a second in a stroke: nothing goes further in a moment.
        assert!(worst < 5.5 * DT, "something leaps {worst} m in a moment");
        // Staying where they are, they come upright.
        let (poses, _) = go(&mut t, Wish::default(), &SHORE, 5.0);
        let (hips, neck) = (joint(&t, poses.last().unwrap(), HIPS), joint(&t, poses.last().unwrap(), HEAD));
        let shoulder = joint(&t, poses.last().unwrap(), ARM[0]).y;
        assert!((-0.14..0.0).contains(&shoulder), "just under the water: {shoulder}, {}", t.tell());
        assert!(t.velocity.length() < 0.15 && neck.y - hips.y > 0.45, "{hips} {neck}");
        // And back to the land.
        go(&mut t, Wish { go: Vec2::NEG_Y, run: true, ..Default::default() }, &SHORE, 26.0);
        assert!(t.afoot() && t.at.z < 6.0, "{}", t.tell());
    }

    #[test]
    fn one_who_falls_in_comes_up_and_floats() {
        let deep = Ground { floor: &|_, _| -4.0, water: &|_| Some(0.0), ..LEVEL };
        let mut t = Traveller::new(Vec3::new(0.0, 4.0, 0.0), 0.0);
        t.way = Way::Aloft(0.5);
        let mut lowest = 0.0f32;
        let mut struck = None;
        for _ in 0..(6.0 / DT) as usize {
            t.step(DT, Wish::default(), &deep);
            t.pose(DT);
            lowest = lowest.min(t.at.y);
            struck = struck.or(t.struck.take());
        }
        assert!(struck.is_some_and(|v| (7.0..10.0).contains(&v)), "they struck it at {struck:?}");
        assert!(t.swimming() && (-3.2..-1.5).contains(&lowest), "down to {lowest}");
        assert!((t.at.y + FLOATS).abs() < 0.04, "{}", t.tell());
        // The pack takes them out.
        for i in 0..(2.0 / DT) as usize {
            t.step(DT, Wish { leap: i == 0, rise: 1.0, ..Default::default() }, &deep);
        }
        assert!(t.flying() && t.at.y > 1.0, "{}", t.tell());
    }
}
