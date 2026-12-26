//! How a body goes on two legs, wherever it is taken. Nothing is played back. A foot stays where
//! it is set down until it is lifted, rolls from heel to toe there, and swings the way people's
//! legs do (`curves.rs`); the rest hangs from springs, so that it lags, gives and settles. When
//! one way of moving becomes another, the pose is at once the new one's, and what lay between
//! the two is carried over and dies away (inertialization).
//!
//! Where it goes is not decided here: [`Body::step`] is told where it has been moved to, and asks
//! the ground where its feet can stand.
//!
//! All of it is reckoned for a person whose thigh and shin are 0.85 metres together. Whoever
//! uses it for another measures lengths in that person's: times then go as the square root, so
//! that a child's legs go quicker than a giant's, as they do. It faces +Z here, with its left
//! at +X; `mod.rs` turns that to where the engine's own forward is.

use std::f32::consts::{PI, TAU};

use glam::{Mat3, Quat, Vec2, Vec3};

use super::curves::Going;
use crate::noise::{lerp, smoothstep};

pub(crate) const HIPS: usize = 0;
pub(crate) const WAIST: usize = 1;
pub(crate) const CHEST: usize = 2;
pub(crate) const HEAD: usize = 3;
/// Upper arm, forearm and hand, of the left and then the right.
pub(crate) const ARM: [usize; 2] = [4, 7];
/// Thigh, shin and foot.
pub(crate) const LEG: [usize; 2] = [10, 13];
/// The toes of each foot, from the ball on.
pub(crate) const TOES: [usize; 2] = [16, 17];
pub(crate) const BONES: usize = 18;

/// How far the toes bend before a foot goes over their tip.
const BENDS: f32 = 0.7;
/// How long a leg is, thigh and shin, in the measure everything here is in.
pub(crate) const LEG_LENGTH: f32 = 0.85;
const GRAVITY: f32 = 9.81;
/// How far below its feet the ground is still what it stands on, and not a fall.
pub(crate) const DEEP: f32 = 0.6;

/// A body's measurements: where each joint is as it was made, facing +Z, and what stands on
/// the ground of its feet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Build {
    pub joints: [Vec3; BONES],
    /// How high the hips are when it stands.
    pub stands: f32,
    /// From the ankle to the heel, the ball and the end of the toes, all on the sole.
    pub heel: Vec3,
    pub ball: Vec3,
    pub tip: Vec3,
}

/// The plain one, its arms hanging.
impl Default for Build {
    fn default() -> Self {
        let mut j = [Vec3::ZERO; BONES];
        j[HIPS] = Vec3::new(0.0, 0.97, 0.0);
        j[WAIST] = Vec3::new(0.0, 1.1, -0.01);
        j[CHEST] = Vec3::new(0.0, 1.27, -0.015);
        j[HEAD] = Vec3::new(0.0, 1.52, -0.005);
        let (heel, ball, tip) = (Vec3::new(0.0, -0.095, -0.05), Vec3::new(0.0, -0.095, 0.13), Vec3::new(0.0, -0.095, 0.215));
        for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
            j[ARM[k]] = Vec3::new(side * 0.185, 1.425, -0.015);
            j[ARM[k] + 1] = j[ARM[k]] - Vec3::Y * 0.29;
            j[ARM[k] + 2] = j[ARM[k] + 1] - Vec3::Y * 0.265;
            j[LEG[k]] = Vec3::new(side * 0.092, 0.925, 0.0);
            j[LEG[k] + 1] = j[LEG[k]] - Vec3::Y * 0.435;
            j[LEG[k] + 2] = j[LEG[k] + 1] - Vec3::Y * 0.415;
            j[TOES[k]] = j[LEG[k] + 2] + ball + Vec3::Y * 0.02;
        }
        Self { joints: j, stands: 0.97, heel, ball, tip }
    }
}

impl Build {
    fn between(&self, a: usize, b: usize) -> f32 {
        self.joints[a].distance(self.joints[b])
    }

    /// How far before the ankle the middle of the sole is.
    fn midfoot(&self) -> f32 {
        0.55 * self.ball.z
    }
}

/// How much of itself a body puts into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Manner {
    pub arms: f32,
    pub lean: f32,
    /// How far it goes down on its knees when it lands.
    pub landing: f32,
}

impl Default for Manner {
    fn default() -> Self {
        Self { arms: 1.0, lean: 1.0, landing: 1.0 }
    }
}

/// The ground, as feet ask of it.
pub(crate) trait Ground {
    /// What is at a place, for one whose feet are at a height.
    fn there(&self, at: Vec2, height: f32) -> There;

    /// How high the floor is, where there is one.
    fn floor(&self, at: Vec2, height: f32) -> Option<f32> {
        match self.there(at, height) {
            There::Floor(high) => Some(high),
            There::Wall | There::Nothing => None,
        }
    }
}

/// What there is at a place: a floor, no more than a step up from the feet and the highest that
/// is not; something solid higher than that; or nothing to stand on within reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum There {
    Floor(f32),
    Wall,
    Nothing,
}

/// Where a body has been taken this step, and what it is about.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Moved {
    /// Where its feet are, in the middle between them.
    pub at: Vec3,
    /// Which way it faces, turning from +Z toward +X; which way it means to; and how fast it
    /// turns.
    pub facing: f32,
    pub meant: f32,
    pub turning: f32,
    /// How fast it means to go, and how fast it went over what it stands on.
    pub velocity: Vec2,
    pub went: Vec2,
    pub climb: f32,
    pub afoot: bool,
    /// On its knees, about to jump.
    pub crouching: bool,
}

/// A foot coming down.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Footfall {
    /// Under the ankle, on the ground.
    pub at: Vec3,
    /// 0 for a soft step to 1 at a run, and more after a fall.
    pub hard: f32,
    pub left: bool,
    /// Both feet, from the air.
    pub landing: bool,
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
pub(crate) struct Foot {
    /// Where the sole is on the ground, the way the foot points, and how the ground tips there.
    pub at: Vec3,
    way: f32,
    tips: Quat,
    from: Vec3,
    from_way: f32,
    from_tips: Quat,
    /// How far through its swing, and nothing when it is down.
    pub swing: Option<f32>,
    /// How far through a stride it is while it is down.
    pub phase: f32,
    /// How far the ankle was, as it left, from where the leg's own curve would have it; none
    /// until the swing has been drawn once.
    off: Option<(Vec3, f32)>,
    /// How high the ground is that it is passing over, while it swings.
    under: f32,
}

impl Foot {
    fn new(at: Vec3, way: f32) -> Self {
        Self { at, way, tips: Quat::IDENTITY, from: at, from_way: way, from_tips: Quat::IDENTITY, swing: None, phase: 0.3, off: None, under: at.y }
    }

    /// Off the ground, from where it is.
    fn lift(&mut self) {
        (self.from, self.from_way, self.from_tips, self.off) = (self.at, self.way, self.tips, None);
        self.under = self.at.y;
    }
}

/// On the feet, or so many seconds in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Afoot,
    Aloft(f32),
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

/// The body's own place and turn, and each foot's, before the bones are hung on them: about the
/// place its feet are said to be, facing +Z.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stance {
    pub hips: Vec3,
    pub turn: Quat,
    pub ankles: [Vec3; 2],
    pub soles: [Quat; 2],
    pub toes: [f32; 2],
}

/// Every bone: where it begins, and how it is turned from how it was made. About the place its
/// feet are said to be, facing +Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pose {
    pub place: [Vec3; BONES],
    pub turn: [Quat; BONES],
}

impl Pose {
    /// Part of the way from this to another.
    pub fn toward(&self, to: &Pose, t: f32) -> Pose {
        Pose { place: std::array::from_fn(|b| self.place[b].lerp(to.place[b], t)), turn: std::array::from_fn(|b| self.turn[b].slerp(to.turn[b], t)) }
    }
}

/// How a body stands and moves.
#[derive(Clone, Debug)]
pub(crate) struct Body {
    pub build: Build,
    pub manner: Manner,
    /// Where it is. Its height is the ground's as a body goes over it: up a stair as up a ramp.
    pub at: Vec3,
    pub facing: f32,
    /// How far that is over where it was said to be.
    over: f32,
    velocity: Vec2,
    climb: f32,
    way: Way,
    push: Vec2,
    turning: f32,
    meant: f32,
    crouching: bool,
    /// Where it looks, over the way it faces: aside and up.
    gaze: Vec2,
    pub feet: [Foot; 2],
    phase: f32,
    /// How much of a gait there is, 0 standing to 1.
    going: f32,
    pub gait: Going,
    /// How steep it is the way it goes, up more than nought.
    pub slope: f32,
    clock: f32,
    /// Which foot leaves the ground last in a running jump, if it is one.
    leads: Option<usize>,
    lean: [Sprung; 2],
    /// How far the hips have sunk on bent knees.
    dip: Sprung,
    /// Each arm: how far forward at the shoulder, how far out, and how far bent.
    arms: [[Sprung; 3]; 2],
    /// Each leg in the air: thigh and knee.
    legs: [[Sprung; 2]; 2],
    twist: Sprung,
    rest: Sprung,
    drop: f32,
    /// How far each foot in the air is behind where its swing would have it.
    short: [Option<Vec2>; 2],
    carried: Option<Carried>,
    changed: Option<f32>,
    last: Option<Stance>,
    looking: [Sprung; 2],
}

pub(crate) fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

/// The level direction of a way one faces.
pub(crate) fn ahead_of(way: f32) -> Vec2 {
    Vec2::new(way.sin(), way.cos())
}

/// The turn that takes one direction to another, and a side of it to a side.
fn aim(from: Vec3, side: Vec3, to: Vec3, to_side: Vec3) -> Quat {
    let frame = |d: Vec3, s: Vec3| {
        let d = d.normalize_or(Vec3::NEG_Y);
        let s = s.reject_from(d).normalize_or(d.any_orthonormal_vector());
        Mat3::from_cols(d, s, d.cross(s))
    };
    Quat::from_mat3(&(frame(to, to_side) * frame(from, side).transpose()))
}

/// Where the middle joint of a limb is that reaches from one place toward another, bending
/// the way `pole` points; and the end it can reach.
fn bend(root: Vec3, end: Vec3, a: f32, b: f32, pole: Vec3) -> (Vec3, Vec3) {
    let furthest = (a + b) * 0.9995;
    let d = (end - root).length().clamp(((a - b).abs() + 1e-3).min(furthest), furthest);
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

fn level(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

/// 1 for the left and -1 for the right.
fn side_of(k: usize) -> f32 {
    if k == 0 { 1.0 } else { -1.0 }
}

/// What there is to stand on about a place, along a line through it.
#[derive(Clone, Copy, Debug)]
struct Tread {
    /// How far the edge behind is, and the one ahead, where there are any near; and how much
    /// higher it is beyond each.
    behind: Option<(f32, f32)>,
    ahead: Option<(f32, f32)>,
}

impl Tread {
    /// As far as edges are looked for, and how high one is that a foot must mind.
    const FAR: f32 = 0.6;
    const EDGE: f32 = 0.045;

    fn about(ground: &dyn Ground, at: Vec2, height: f32, dir: Vec2) -> Option<Self> {
        let here = ground.floor(at, height)?;
        let look = |way: Vec2, far: f32| ground.floor(at + way * far, height);
        // Level or a slope a little way about: nothing to mind. Asked everywhere, of every foot.
        let flat = |far: f32| matches!((look(dir, far), look(-dir, far)), (Some(a), Some(b)) if (a + b - 2.0 * here).abs() < 0.03 && (a - b).abs() < far * 2.0 * 0.6);
        if flat(0.17) && flat(0.32) {
            return Some(Self { behind: None, ahead: None });
        }
        let edge = |way: Vec2| {
            const BY: f32 = 0.05;
            // The slope it lies on, by what is close.
            let (mut was, mut far, mut rise) = (here, 0.0, 0.0f32);
            while far < Self::FAR {
                let next = far + BY;
                let there = match ground.there(at + way * next, height) {
                    There::Floor(high) => high,
                    There::Wall => was + 1.0,
                    There::Nothing => was - 1.0,
                };
                if (there - was - rise).abs() > Self::EDGE {
                    // Between the two: nearer by halves.
                    let (mut low, mut high) = (far, next);
                    for _ in 0..3 {
                        let middle = (low + high) * 0.5;
                        let same = look(way, middle).is_some_and(|h| (h - was - rise * (middle - far) / BY).abs() < Self::EDGE * 0.6);
                        if same { low = middle } else { high = middle }
                    }
                    return Some(((low + high) * 0.5, there - was));
                }
                rise = there - was;
                (was, far) = (there, next);
            }
            None
        };
        Some(Self { behind: edge(-dir), ahead: edge(dir) })
    }

    /// If it is a step of a stair, how far ahead its middle is, how far apart its steps are, and
    /// how high.
    fn stair(&self) -> Option<(f32, f32, f32)> {
        let ((back, below), (front, above)) = (self.behind?, self.ahead?);
        let apart = back + front;
        (below * above < 0.0 && (0.16..0.62).contains(&apart)).then_some(((front - back) * 0.5, apart, below.abs().min(above.abs())))
    }

    /// How far to move a foot along so that enough of it stands: its toes clear of what rises
    /// before it, and the ball of it on what falls away.
    fn hold(&self, build: &Build) -> f32 {
        let most = self.ahead.map_or(1.0, |(far, rise)| far - if rise > 0.0 { build.tip.z + 0.05 } else { build.ball.z * 0.8 });
        let least = self.behind.map_or(-1.0, |(far, _)| 0.015 - build.heel.z - far);
        if most < least { (most + least) * 0.5 } else { 0.0f32.clamp(least, most) }.clamp(-0.22, 0.22)
    }
}

impl Body {
    /// One standing. `seed` sets its breath and its fidgets apart from another's.
    pub fn new(build: Build, at: Vec3, facing: f32, seed: f32) -> Self {
        let foot = |side: f32| {
            let across = Vec2::new(facing.cos(), -facing.sin()) * side * 0.1;
            Foot::new(at + Vec3::new(across.x, 0.0, across.y), facing + side * 0.2)
        };
        Self {
            build,
            manner: Manner::default(),
            at,
            facing,
            over: 0.0,
            velocity: Vec2::ZERO,
            climb: 0.0,
            way: Way::Afoot,
            push: Vec2::ZERO,
            turning: 0.0,
            meant: facing,
            crouching: false,
            gaze: Vec2::ZERO,
            feet: [foot(1.0), foot(-1.0)],
            phase: 0.0,
            going: 0.0,
            gait: Going::default(),
            slope: 0.0,
            clock: seed,
            leads: None,
            lean: Default::default(),
            dip: Default::default(),
            arms: [[Sprung { x: 0.03, v: 0.0 }, Sprung { x: 0.17, v: 0.0 }, Sprung { x: 0.25, v: 0.0 }]; 2],
            legs: Default::default(),
            twist: Default::default(),
            rest: Default::default(),
            drop: 0.0,
            short: [None; 2],
            carried: None,
            changed: None,
            last: None,
            looking: Default::default(),
        }
    }

    pub fn afoot(&self) -> bool {
        self.way == Way::Afoot
    }

    /// How far through its stride the left foot is.
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// How fast it was last taken up, or down.
    pub fn climbing(&self) -> f32 {
        self.climb
    }

    /// Has it look somewhere, over the way it faces: aside and up, in radians.
    pub fn look(&mut self, gaze: Vec2) {
        self.gaze = gaze;
    }

    /// Which foot is the one to jump from, and whether that is how one jumps at this speed.
    fn leading(&self) -> usize {
        if self.phase < 0.5 { 0 } else { 1 }
    }

    /// To its left, level.
    fn left(&self) -> Vec2 {
        Vec2::new(self.facing.cos(), -self.facing.sin())
    }

    fn change(&mut self, way: Way, long: f32) {
        self.way = way;
        self.changed = Some(long);
    }

    /// Taken along by what it stands on: turned about a place, and moved.
    pub fn carry(&mut self, turned: Quat, about: Vec3, by: Vec3) {
        let ahead = turned * Vec3::Z;
        let yaw = ahead.x.atan2(ahead.z);
        let to = |p: Vec3| about + turned * (p - about) + by;
        self.at = to(self.at);
        self.facing += yaw;
        self.meant += yaw;
        for foot in &mut self.feet {
            (foot.at, foot.from) = (to(foot.at), to(foot.from));
            foot.under += by.y;
            foot.way += yaw;
            foot.from_way += yaw;
        }
        let level_turn = |v: Vec2| level(turned * Vec3::new(v.x, 0.0, v.y));
        (self.velocity, self.push) = (level_turn(self.velocity), level_turn(self.push));
        for short in self.short.iter_mut().flatten() {
            *short = level_turn(*short);
        }
        for (off, _) in self.feet.iter_mut().filter_map(|foot| foot.off.as_mut()) {
            *off = turned * *off;
        }
    }

    /// Measured anew: what was one is `by` now, in the same place.
    pub fn measured(&mut self, build: Build, by: f32) {
        self.build = build;
        self.at *= by;
        for foot in &mut self.feet {
            (foot.at, foot.from, foot.under) = (foot.at * by, foot.from * by, foot.under * by);
        }
    }

    /// Moves on by a moment, to where it has been taken.
    pub fn step(&mut self, dt: f32, moved: &Moved, ground: &dyn Ground) -> Vec<Footfall> {
        if dt <= 0.0 {
            return vec![];
        }
        // In short steps where they are long.
        let parts = (dt * 45.0).ceil().clamp(1.0, 16.0) as usize;
        let (from, facing) = (Vec3::new(self.at.x, self.at.y - self.over, self.at.z), self.facing);
        let mut falls = vec![];
        for n in 1..=parts {
            let t = n as f32 / parts as f32;
            let part = Moved { at: from.lerp(moved.at, t), facing: facing + turn_between(facing, moved.facing) * t, ..*moved };
            self.part(dt / parts as f32, &part, ground, &mut falls);
        }
        falls.retain(|fall| fall.at.is_finite());
        falls
    }

    fn part(&mut self, dt: f32, moved: &Moved, ground: &dyn Ground, falls: &mut Vec<Footfall>) {
        self.clock += dt;
        let push = (moved.velocity - self.velocity) / dt;
        self.push += (push - self.push) * (1.0 - (-16.0 * dt).exp());
        (self.facing, self.meant, self.turning) = (moved.facing, moved.meant, moved.turning);
        (self.velocity, self.crouching) = (moved.velocity, moved.crouching);
        match (self.way, moved.afoot) {
            (Way::Afoot, false) => {
                if moved.climb > 1.0 {
                    self.leads = (moved.went.length() > 1.0).then_some(self.leading());
                    self.dip.v = 2.2;
                    self.change(Way::Aloft(0.0), 0.2);
                } else {
                    // Off an edge.
                    self.leads = Some(self.leading());
                    self.change(Way::Aloft(0.3), 0.3);
                }
            }
            (Way::Aloft(_), true) => falls.push(self.land(moved, ground)),
            _ => {}
        }
        self.climb = moved.climb;
        if self.afoot() {
            self.on_foot(dt, moved, ground, falls);
        } else {
            if let Way::Aloft(t) = &mut self.way {
                *t += dt;
            }
            self.over *= (-9.0 * dt).exp();
            self.at = moved.at + Vec3::Y * self.over;
            self.slope = 0.0;
        }
        self.settle(dt);
    }

    fn on_foot(&mut self, dt: f32, moved: &Moved, ground: &dyn Ground, falls: &mut Vec<Footfall>) {
        let here = level(moved.at);
        let height = self.at.y;
        let speed = moved.went.length();
        let dir = if speed > 0.1 { moved.went / speed } else { ahead_of(self.facing) };
        let under = ground.floor(here, height).unwrap_or(moved.at.y);
        // How steep it is the way it goes, and the floor about it: a body goes up a stair as if
        // up a ramp. Asked from step to step outward, so that it is ground one could walk to and
        // not beyond an edge that is a fall.
        let mut about = [under; 9];
        for way in [-1.0f32, 1.0] {
            let mut last = under;
            for (n, far) in [0.1f32, 0.2, 0.32, 0.45].into_iter().enumerate() {
                last = ground.floor(here + dir * far * way, last).unwrap_or(last);
                about[if way > 0.0 { 5 + n } else { 3 - n }] = last;
            }
        }
        let steep = |n: usize, far: f32| ((about[4 + n] - about[4 - n]) / (2.0 * far)).clamp(-1.0, 1.0);
        let slope = if moved.velocity.length() < 0.05 { 0.0 } else { (steep(3, 0.32) + steep(4, 0.45)) * 0.5 };
        self.slope += (slope - self.slope) * (1.0 - (-9.0 * dt).exp());
        let tread = Tread::about(ground, here, height, dir);
        let stair = tread.and_then(|tread| tread.stair());
        let mean = if speed > 0.1 || stair.is_some() { about[1..8].iter().sum::<f32>() / 7.0 } else { under };
        let rise = mean - height;
        self.at = Vec3::new(here.x, if rise.abs() > 1.0 { mean } else { height + rise * (1.0 - (-15.0 * dt).exp()) }, here.y);
        self.over = self.at.y - moved.at.y;

        self.going += (smoothstep(0.08, 0.75, speed) - self.going) * (1.0 - (-10.0 * dt).exp());
        let much = if stair.is_some() { 1.0 } else { 0.55 };
        self.gait = Going::new(speed, smoothstep(0.18, 0.5, self.slope) * much, smoothstep(0.18, 0.5, -self.slope) * much);
        self.walk(dt, speed, moved.went, stair, ground, falls);
    }

    /// Both feet, from the air.
    fn land(&mut self, moved: &Moved, ground: &dyn Ground) -> Footfall {
        let hit = (-self.climb).max(0.0);
        let speed = moved.went.length();
        self.at = moved.at + Vec3::Y * self.over;
        self.dip.v = -hit.min(7.5) * 0.92 * self.manner.landing;
        // The feet stay where they came down, and a run goes on from the leading one.
        let down = self.last;
        let turn = Quat::from_rotation_y(self.facing);
        for k in 0..2 {
            let side = side_of(k);
            let p = down.map_or(self.at + turn * Vec3::new(side * 0.1, 0.0, 0.0), |s| self.at + turn * s.ankles[k]);
            let here = level(self.at);
            let near = here + (level(p) - here).clamp_length_max(0.42);
            let floor = ground.floor(near, moved.at.y);
            let near = if floor.is_some() { near } else { near.lerp(here, 0.6) };
            let mut foot = Foot::new(Vec3::new(near.x, floor.or_else(|| ground.floor(near, moved.at.y)).unwrap_or(moved.at.y), near.y), self.facing + side * 0.14);
            foot.phase = 0.25;
            self.feet[k] = foot;
        }
        self.phase = if self.leads == Some(0) { 0.5 } else { 0.0 } + 0.02;
        self.going = smoothstep(0.08, 0.75, speed);
        self.leads = None;
        self.short = [None; 2];
        self.change(Way::Afoot, 0.16);
        Footfall { at: self.at, hard: (0.45 + hit * 0.14).min(1.6), left: true, landing: true }
    }

    /// What hangs and follows.
    fn settle(&mut self, dt: f32) {
        let speed = self.velocity.length();
        let (ahead, left) = (ahead_of(self.facing), self.left());
        let push = Vec2::new(self.push.dot(left), self.push.dot(ahead));
        let turned = self.turning * speed;
        let run = self.gait.run;
        // The body leans so that its weight and its push are in one line.
        let (want, quick) = match self.way {
            Way::Afoot => (
                Vec2::new(
                    ((push.x * 0.4 + turned) / GRAVITY).atan() * 0.62,
                    (push.y / GRAVITY).atan() * 0.62 + speed * 0.014 + run * 0.06 + self.slope.max(0.0) * 0.26 + self.slope.min(0.0) * 0.08 + if self.crouching { 0.24 } else { 0.0 },
                ) * self.manner.lean,
                10.0,
            ),
            Way::Aloft(_) => (Vec2::new(0.0, 0.1 + 0.03 * speed - 0.02 * self.climb.min(0.0)), 8.0),
        };
        let most = Vec2::new(0.34, 0.42);
        let want = want.clamp(-most * 0.75, most);
        self.lean[0].go(want.x, quick, 0.85, dt);
        self.lean[1].go(want.y, quick, 0.85, dt);

        self.dip.go(if self.crouching { -0.2 } else { 0.0 }, if self.crouching { 20.0 } else { 12.5 }, 0.78, dt);
        self.dip.x = self.dip.x.clamp(-0.46, 0.05);

        // The chest goes on ahead of the hips into a turn.
        let into = turn_between(self.facing, self.meant).clamp(-1.4, 1.4) * 0.42;
        self.twist.go(into, 13.0, 0.9, dt);

        // Standing, the weight goes to one foot, and after a while to the other.
        let one = if (self.clock * 0.13).sin() > 0.0 { 1.0 } else { -1.0 };
        let stood = self.afoot() && self.going < 0.05;
        self.rest.go(if stood { one } else { 0.0 }, 2.6, 1.0, dt);

        self.swing_arms(dt);

        // The eyes are first in any turn.
        let gaze = self.gaze.clamp(Vec2::new(-1.0, -0.6), Vec2::new(1.0, 0.5));
        let idle = (1.0 - self.going) * if self.gaze.length() < 0.05 { 1.0 } else { 0.25 };
        let wanders = Vec2::new((self.clock * 0.37).sin() * (self.clock * 0.83).sin() * 0.3, 0.05 * (self.clock * 0.51).sin()) * idle;
        self.looking[0].go(gaze.x + wanders.x, 11.0, 0.9, dt);
        self.looking[1].go(gaze.y + wanders.y, 11.0, 0.9, dt);
    }

    fn swing_arms(&mut self, dt: f32) {
        let g = self.gait;
        let (go, run) = (self.going, g.run);
        let breath = (self.clock * 1.35).sin();
        for k in 0..2 {
            let side = side_of(k);
            // With the other leg; and a little early, for the springs it hangs on are late.
            let own = (TAU * (self.phase + if k == 0 { 0.5 } else { 0.0 } + lerp(0.05, 0.07, run))).cos() * self.manner.arms;
            let (to, quick, holds) = match self.way {
                Way::Afoot => {
                    let wide = lerp(0.1 + 0.17 * (g.speed / 1.5).min(1.4), 0.6, run) * (1.0 - 0.45 * g.up.max(g.down));
                    let forward = lerp(-0.06, -0.24, run) * go + own * wide * go + (1.0 - go) * (0.03 + 0.012 * breath + self.rest.x * side * 0.03);
                    let elbow = lerp(lerp(0.2, 0.36 + 0.2 * own, go), 1.55 + 0.26 * own, run);
                    let deep = (-self.dip.x * 3.0).clamp(0.0, 1.0);
                    let out = lerp(0.17, 0.13, go) + 0.05 * run + deep * 0.35 + (1.0 - go) * 0.012 * (self.clock * 0.7 + side).sin();
                    // Back before a jump, forward to balance after a fall.
                    let back = if self.crouching { -0.75 } else { deep * 0.5 };
                    ([forward + back, out, (elbow + deep * 0.5).max(0.06)], 21.0, 0.72)
                }
                Way::Aloft(t) => {
                    let up = smoothstep(-2.5, 2.5, self.climb);
                    let first = match self.leads {
                        Some(l) if l == k => -0.5,
                        Some(_) => 0.75,
                        None => 0.0,
                    };
                    ([lerp(0.25, 0.62, up) + first * 0.7, lerp(0.85, 0.58, up) + 0.05 * (t * 9.0 + side).sin(), lerp(0.6, 1.1, up)], 13.0, 0.7)
                }
            };
            for (s, to) in self.arms[k].iter_mut().zip(to) {
                s.go(to, quick, holds, dt);
            }
            if self.afoot() {
                self.legs[k] = [Sprung { x: 0.05, v: 0.0 }, Sprung { x: 0.12, v: 0.0 }];
                continue;
            }
            // The legs in the air: straight as they leave, drawn up at the top, reaching for the
            // ground at last.
            let up = smoothstep(1.2, 3.2, self.climb);
            let down = smoothstep(-1.2, -3.6, self.climb);
            let tuck = (1.0 - up) * (1.0 - down);
            let (thigh, knee) = match self.leads {
                // One leg forward, one behind.
                Some(l) if l != k => (lerp(1.05, 0.62, down), lerp(1.15, 0.3, down)),
                Some(_) => (lerp(-0.35, 0.05, down), lerp(0.7, 0.55, 1.0 - down)),
                None => (0.02 + 0.62 * tuck + 0.36 * down, 0.06 + 1.05 * tuck + 0.46 * down + if k == 0 { 0.1 * tuck } else { 0.0 }),
            };
            self.legs[k][0].go(thigh, 17.0, 0.9, dt);
            self.legs[k][1].go(knee.max(0.03), 17.0, 0.9, dt);
            self.legs[k][1].x = self.legs[k][1].x.max(0.02);
        }
    }

    /// Lifts and sets down the feet.
    fn walk(&mut self, dt: f32, speed: f32, went: Vec2, stair: Option<(f32, f32, f32)>, ground: &dyn Ground, falls: &mut Vec<Footfall>) {
        let gait = self.gait;
        let height = self.at.y;
        // Where there is nothing, a foot goes down a little way and no further.
        let floor = |p: Vec2, height: f32| ground.floor(p, height).unwrap_or(height - 0.06);
        let here = level(self.at);
        let (ahead, left) = (ahead_of(self.facing), self.left());
        // How the ground tips under a sole: on a slope, but not at the edge of a step.
        let tips = |p: Vec2| {
            let e = 0.1;
            let d = Vec2::new(floor(p + Vec2::X * e, height) - floor(p - Vec2::X * e, height), floor(p + Vec2::Y * e, height) - floor(p - Vec2::Y * e, height)) / (2.0 * e);
            if d.length() < 0.03 || d.length() > 0.8 { Quat::IDENTITY } else { Quat::from_rotation_arc(Vec3::Y, Vec3::new(-d.x, 1.0, -d.y).normalize()) }
        };
        let arrived = [0, 1].map(|k| self.short[k].take().map(|by| level(self.feet[k].at) + by));
        self.pivot();
        // What a foot in the air passes over, a little before it does: up quickly, and down again
        // once it is past.
        if let Some(last) = self.last {
            let home = Quat::from_rotation_y(self.facing);
            for k in 0..2 {
                if self.feet[k].swing.is_none() {
                    continue;
                }
                let ankle = level(self.at + home * last.ankles[k]);
                let below = [self.build.heel.z, self.build.tip.z + 0.07, self.build.tip.z + 0.15].map(|far| ground.floor(ankle + ahead * far, height).unwrap_or(f32::MIN)).into_iter().fold(self.feet[k].from.y.min(self.feet[k].at.y), f32::max);
                let under = &mut self.feet[k].under;
                *under += (below - *under).clamp(-1.6 * dt, 5.0 * dt);
            }
        }
        let midfoot = self.build.midfoot();
        if speed > 0.12 {
            let run = gait.run;
            // On a stair every step is a tread, or two at a run.
            let stride = match stair {
                Some((_, apart, _)) if gait.up + gait.down > 0.3 => 2.0 * apart * if speed > 1.15 { 2.0 } else { 1.0 },
                _ => gait.stride(),
            };
            let bears = gait.bears();
            if self.feet.iter().all(|f| f.swing.is_none()) && self.going < 0.35 {
                // From a stand: the foot that is behind goes first, or the one inside the turn.
                let behind = |k: usize| (level(self.feet[k].at) - here).dot(went.normalize_or_zero());
                let inside = turn_between(self.facing, self.meant);
                let first = if inside.abs() > 0.6 { if inside > 0.0 { 0 } else { 1 } } else if behind(0) < behind(1) { 0 } else { 1 };
                let own = (self.phase + first as f32 * 0.5).fract();
                if own < bears - 0.02 || own > bears + 0.1 {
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
            let (thigh, shin) = (self.build.between(LEG[0], LEG[0] + 1), self.build.between(LEG[0] + 1, LEG[0] + 2));
            let lands = gait.leg(0.0).ankle(thigh, shin).0 * (stride / gait.stride()).min(1.0) + lerp(0.012, 0.05, run);
            let others = [0, 1].map(|k: usize| self.feet[k].at.y);
            for k in 0..2 {
                let side = side_of(k);
                let own = |phase: f32| (phase + k as f32 * 0.5).fract();
                let (p, was) = (own(self.phase), own(before));
                let foot = &mut self.feet[k];
                // On from where it was in its swing, and down as its stride begins anew: how much
                // of a stride a foot is down for changes with speed, and one on its way is not
                // taken to have arrived by that. One still in the air from a stand comes down in
                // no more than a swing's time.
                let gone = (self.phase - before).rem_euclid(1.0);
                let on = foot.swing.map(|t| {
                    let left = (1.0 - was).min(if was < bears { (1.0 - bears) * (1.0 - t) } else { 1.0 });
                    t + (1.0 - t) * (gone / left.max(1e-4)).min(1.0)
                });
                foot.phase = p;
                if on.is_some_and(|t| was > p || t >= 1.0) {
                    foot.swing = None;
                    foot.off = None;
                    // Where it has got to, if it could not get all the way.
                    if let Some(at) = arrived[k] {
                        foot.at = Vec3::new(at.x, floor(at, height), at.y);
                    }
                    falls.push(Footfall { at: foot.at, hard: lerp(0.35, 1.0, run), left: k == 0, landing: false });
                }
                let t = match on {
                    Some(t) if foot.swing.is_some() => t,
                    None if p >= bears => {
                        foot.lift();
                        ((p - bears) / (1.0 - bears)).min(0.15)
                    }
                    _ => continue,
                };
                foot.swing = Some(t);
                let to_go = (1.0 - t) * (1.0 - bears) * time;
                let narrow = lerp(0.078, 0.036, run);
                let way = went / speed.max(0.01);
                let place = here + went * to_go + way * lands + left * side * narrow - ahead * 0.012;
                let then = height + (self.slope * speed * to_go).max(-0.3);
                let above = height + (self.slope * speed * to_go).max(0.0);
                let (from, beside, build) = (foot.from.y, others[1 - k], &self.build);
                // Moved to where it stands well: the whole foot on the tread, if it is a stair.
                let seat = |mut place: Vec2| {
                    // Where there is no ground, or a step too high to see over, back to what there is.
                    if let Some(back) = [0.0, 0.14, 0.28].into_iter().find(|back| ground.floor(place - ahead * back, above).is_some()) {
                        place -= ahead * back;
                    }
                    let mut tread = Tread::about(ground, place, then, ahead);
                    if let Some((_, apart, riser)) = tread.and_then(|tread| tread.stair()) {
                        // A tread higher or lower than the other foot, or two at a run, and no
                        // further, however long a stride they came with.
                        let most = riser * if speed > 1.75 { 2.4 } else { 1.4 };
                        if (floor(place, above) - beside).abs() > most {
                            place -= ahead * apart;
                            tread = Tread::about(ground, place, then, ahead);
                        }
                    }
                    let Some(tread) = tread else { return place };
                    let Some((middle, ..)) = tread.stair() else { return place + ahead * tread.hold(build) };
                    // Going down, a little over its edge; and going up, its toes clear of the next.
                    let falls = from - floor(place, above);
                    let (lower, higher) = (smoothstep(0.05, 0.15, falls), smoothstep(0.05, 0.15, -falls));
                    place + ahead * (middle - (midfoot - 0.052 * lower + 0.045 * higher))
                };
                // Never out of the leg's reach, however one has slowed or turned.
                let hip = here + went * to_go;
                let within = |place: Vec2, more: f32| hip + (place - hip).clamp_length_max(lands + 0.12 + more);
                let place = seat(within(place, 0.0));
                let next = Vec3::new(place.x, floor(place, above), place.y);
                // What was settled late in the swing is changed little, and never half way
                // between one step and another.
                let firm = smoothstep(0.55, 0.95, t);
                let level_with = (next.y - foot.at.y).abs() < 0.04;
                if t <= 0.02 || (!level_with && firm < 0.3) {
                    foot.at = next;
                } else if level_with {
                    foot.at = next.lerp(foot.at, firm);
                }
                let reached = within(level(foot.at), 0.16);
                if reached.distance(level(foot.at)) > 1e-3 {
                    foot.at = next;
                }
                foot.at.y = floor(level(foot.at), above);
                foot.way = self.facing + self.turning * to_go * 0.6 + side * lerp(0.11, 0.04, run);
                foot.tips = tips(level(foot.at));
            }
            return;
        }
        // Standing: a foot left behind steps under the body, one at a time.
        for k in 0..2 {
            let side = side_of(k);
            let mut place = here + left * side * 0.112 + ahead * if k == 0 { 0.04 } else { -0.045 };
            match stair {
                Some((middle, ..)) => place = here + ahead * (middle - midfoot) + left * side * 0.112,
                // At an edge, on the near side of it.
                None if ground.floor(place, height).is_none() => place = place.lerp(here, 0.7),
                None => {}
            }
            let way = self.facing + side * 0.2;
            let other = self.feet[1 - k].swing;
            let foot = &mut self.feet[k];
            let ends = Vec3::new(place.x, floor(place, height), place.y);
            match foot.swing {
                Some(t) => {
                    let t = t + dt / 0.36;
                    foot.at = ends.lerp(foot.at, smoothstep(0.7, 1.0, t));
                    foot.at.y = floor(level(foot.at), height);
                    foot.way = way;
                    foot.tips = tips(level(foot.at));
                    foot.swing = (t < 1.0).then_some(t);
                    if t >= 1.0 {
                        if let Some(at) = arrived[k] {
                            foot.at = Vec3::new(at.x, floor(at, height), at.y);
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
                        foot.lift();
                        foot.swing = Some(0.0);
                    }
                }
            }
            foot.phase = 0.3;
        }
    }

    /// A foot that is down turns on its ball when the body has turned further than a leg can.
    fn pivot(&mut self) {
        let (facing, ball) = (self.facing, self.build.ball.with_y(0.0));
        for (k, foot) in self.feet.iter_mut().enumerate().filter(|(_, f)| f.swing.is_none()) {
            let side = side_of(k);
            let out = turn_between(facing, foot.way) * side;
            // Further out than in.
            let over = (out - 0.95).max(0.0) + (out + 0.45).min(0.0);
            if over != 0.0 {
                let on = foot.at + Quat::from_rotation_y(foot.way) * ball;
                foot.way -= over * side;
                foot.at = (on - Quat::from_rotation_y(foot.way) * ball).with_y(foot.at.y);
            }
        }
    }

    /// Where a foot's ankle is, when its sole is at a place, turned and pitched so (toes up is
    /// more than nought): it turns about its ball or its heel. And how it is turned.
    fn ankle(build: &Build, at: Vec3, way: f32, tips: Quat, pitch: f32) -> (Vec3, Quat) {
        let flat = tips * Quat::from_rotation_y(way);
        let turn = flat * Quat::from_rotation_x(-pitch);
        // About the heel; or about the ball as far as the toes bend, and then over their tip.
        let first = Quat::from_rotation_x((-pitch).min(BENDS));
        let pivot = if pitch < 0.0 { build.ball } else { build.heel };
        let mut ankle = pivot - first * pivot;
        if -pitch > BENDS {
            ankle = build.tip + Quat::from_rotation_x(-pitch - BENDS) * (ankle - build.tip);
        }
        (at + flat * (Vec3::Y * -build.ball.y + ankle), turn)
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
        let build = self.build.clone();
        let j = &build.joints;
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
        let mut hips = Vec3::new(over + aside * 0.3, build.stands - sinks + bob + (0.0145 + breath * 0.0015) * (1.0 - go) + self.dip.x, surge + ahead * 0.2 + self.dip.x * 0.28 - 0.008);
        // They turn with the leg that swings, and drop on its side.
        let turns = lerp(0.085 + 0.02 * gait.speed.min(2.0), 0.15, run) * go * (1.0 - 0.4 * climbs);
        let drops = lerp(0.062, 0.075, run) * go * wave(1.0, lerp(0.14, 0.15, run)) + self.rest.x * 0.075 * (1.0 - go);
        let hip_turn = Quat::from_rotation_y(-turns * wave(1.0, lerp(0.0, -0.07, run))) * Quat::from_rotation_z(drops - aside * 0.45) * Quat::from_rotation_x(ahead * 0.35 + run * 0.07 - self.dip.x * 0.7);
        let hip = |k: usize, hips: Vec3| hips + hip_turn * (j[LEG[k]] - j[HIPS]);
        let bones = |k: usize| (build.between(LEG[k], LEG[k] + 1), build.between(LEG[k] + 1, LEG[k] + 2));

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
                feet[k] = Self::ankle(&build, foot.at, foot.way, foot.tips, pitch);
                toes[k] = (-pitch).clamp(0.0, BENDS);
            }
        }
        // Low enough for every leg that bears.
        let reach = |k: usize, hips: Vec3, ankle: Vec3| {
            let h = hip(k, hips);
            let (thigh, shin) = bones(k);
            let flat = Vec2::new(h.x - ankle.x, h.z - ankle.z).length();
            h.y - ankle.y - (((thigh + shin) * 0.9965).powi(2) - flat * flat).max(0.04).sqrt()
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
            let left = Self::ankle(&build, foot.from, foot.from_way, foot.from_tips, lift_pitch);
            let lands = Self::ankle(&build, foot.at, foot.way, foot.tips, gait.leg(0.0).sole * go);
            let ease = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
            // Plainly over the ground, for a step taken from a stand.
            let mut plain = left.0.lerp(lands.0, ease);
            plain.y += 0.075 * (PI * t.powf(0.85)).sin().max(0.0);
            let plain_pitch = lift_pitch * (1.0 - smoothstep(0.0, 0.4, t)) - 0.32 * (PI * (t * 1.5).min(1.0)).sin() * (1.0 - go) + gait.leg(0.0).sole * go * smoothstep(0.6, 1.0, t);
            // As people's legs go.
            let phase = bears + t * (1.0 - bears);
            let leg = gait.leg(phase);
            let (thigh, shin) = bones(k);
            let on_curve = |phase: f32, hips: Vec3| {
                let (z, y) = gait.leg(phase).ankle(thigh, shin);
                world(hip(k, hips) + Vec3::new((j[LEG[k] + 2] - j[LEG[k]]).x * (1.0 - run), y, z))
            };
            let now = on_curve(phase, hips);
            let (off, off_pitch) = *foot.off.get_or_insert_with(|| {
                let was = self.last.map_or(left.0, |s| world(s.ankles[k]));
                (was - now, lift_pitch - leg.sole)
            });
            let to_go = (1.0 - t) * (1.0 - bears) * gait.stride() / speed.max(0.3);
            let at_last = on_curve(1.0, hips) + Vec3::Y * (bobs(0.0) - bob) + Vec3::new(self.velocity.x, self.slope * speed, self.velocity.y) * to_go.min(0.8);
            let mut curved = now + off * dying(t * 1.15) + (lands.0 - at_last) * ease;
            // Over the edges of steps between here and there.
            let (low, high) = (foot.from.y, foot.at.y);
            let over = if high > low { lerp(low, high, smoothstep(0.02, 0.42, t)) } else { lerp(low, high, smoothstep(0.5, 0.98, t)) };
            let over = over.max(foot.under);
            let mut pitch = leg.sole + off_pitch * dying(t * 1.15);
            pitch = lerp(plain_pitch, pitch, smoothstep(0.2, 0.7, go));
            curved = plain.lerp(curved, smoothstep(0.2, 0.7, go));
            let way = foot.from_way + turn_between(foot.from_way, foot.way) * ease;
            let flat = foot.from_tips.slerp(foot.tips, ease) * Quat::from_rotation_y(way);
            let turn = flat * Quat::from_rotation_x(-pitch);
            // The lowest of heel, ball and toes clears the ground, and touches it only at the ends.
            toes[k] = (-lift_pitch).clamp(0.0, BENDS) * (1.0 - smoothstep(0.0, 0.4, t));
            let joint = j[TOES[k]] - j[LEG[k] + 2];
            let end = joint + Quat::from_rotation_x(-toes[k]) * (build.tip - joint);
            let lowest = [build.heel, build.ball, end].map(|p| (turn * p).y).into_iter().fold(0.0f32, f32::min);
            let clears = 0.016 * smoothstep(0.0, 0.2, t) * smoothstep(1.0, 0.85, t) + climbs * 0.03 * (PI * t).sin();
            let short = over + clears - (curved.y + lowest);
            // Softly, so that nothing is struck.
            let softly = smoothstep(0.0, 0.12, t) * smoothstep(1.0, 0.9, t);
            curved.y += lerp(short.max(0.0), 0.5 * (short + (short * short + 0.0004).sqrt()), softly);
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
            self.feet[k] = foot;
        }
        self.short = foot_short;
        let ankles = [0, 1].map(|k| stands(feet[k].0, self.at));
        let soles = [0, 1].map(|k| home * feet[k].1);
        Stance { hips, turn: hip_turn, ankles, soles, toes }
    }

    /// The hips and the feet with nothing under them.
    fn hanging(&self) -> Stance {
        let j = &self.build.joints;
        let (aside, ahead) = (self.lean[0].x, self.lean[1].x);
        let hips = Vec3::new(0.0, self.build.stands + self.dip.x * 0.5, 0.0);
        let turn = Quat::from_rotation_x(ahead) * Quat::from_rotation_z(-aside);
        let mut stance = Stance { hips, turn, ankles: [Vec3::ZERO; 2], soles: [Quat::IDENTITY; 2], toes: [0.0; 2] };
        // The body turns about its middle and not its feet.
        stance.hips += Vec3::Y * 0.12 - turn * Vec3::Y * 0.12;
        for k in 0..2 {
            let side = side_of(k);
            let leg = super::curves::Leg { thigh: self.legs[k][0].x, knee: self.legs[k][1].x, sole: 0.0 };
            let (z, y) = leg.ankle(self.build.between(LEG[k], LEG[k] + 1), self.build.between(LEG[k] + 1, LEG[k] + 2));
            // Legs hang more upright than the body that is tipped forward.
            let hang = Quat::IDENTITY.slerp(turn, 0.5);
            stance.ankles[k] = stance.hips + turn * (j[LEG[k]] - j[HIPS]) + hang * Vec3::new(side * 0.02, y, z);
            let points = lerp(0.75, 0.12, smoothstep(-1.0, -3.0, self.climb));
            stance.soles[k] = hang * Quat::from_rotation_y(side * 0.12) * Quat::from_rotation_x(leg.knee - leg.thigh + points);
        }
        stance
    }

    /// The hips and the feet now, about its own place.
    pub fn stance(&mut self, dt: f32) -> Stance {
        let mut stance = if self.afoot() { self.planted(dt) } else { self.hanging() };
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
        stance
    }

    /// Which way a knee bends: with the foot, and more with the body.
    pub fn knee_way(&self, k: usize, stance: &Stance) -> Vec3 {
        let side = side_of(k);
        let go = if self.afoot() { self.going } else { 0.0 };
        let front = (stance.soles[k] * Vec3::Z).with_y(0.0).normalize_or(Vec3::Z);
        let body = stance.turn * Vec3::Z;
        (front * 0.45 + body * 1.15 + Vec3::X * side * (0.05 + self.rest.x * side * -0.12 * (1.0 - go) - self.dip.x * 0.7)).normalize_or(Vec3::Z)
    }

    /// Every bone, where it is and how it is turned.
    pub fn pose(&mut self, dt: f32) -> Pose {
        let stance = self.stance(dt);
        let build = self.build.clone();
        let j = &build.joints;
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
        // What the chest is to be, facing the way one goes: the waist is half way to it.
        let upper = Quat::from_rotation_y(counter + self.twist.x * up + self.looking[0].x * 0.14)
            * Quat::from_rotation_x(ahead * if self.afoot() { 1.0 } else { 0.86 } + nods + breath * 0.008 + 0.02 - self.dip.x * 1.5 * up)
            * Quat::from_rotation_z(-aside * 0.85 - 0.4 * lerp(0.05, 0.06, run) * go * wave(1.0, 0.14) - self.rest.x * 0.05 * (1.0 - go) * up);
        let middle = hip_turn.slerp(upper, 0.5);
        let hang = |parent: usize, child: usize, place: &mut [Vec3; BONES], turn: &[Quat; BONES]| {
            place[child] = place[parent] + turn[parent] * (j[child] - j[parent]);
        };
        hang(HIPS, WAIST, &mut place, &turn);
        turn[WAIST] = middle;
        hang(WAIST, CHEST, &mut place, &turn);
        turn[CHEST] = upper;
        hang(CHEST, HEAD, &mut place, &turn);
        // The head keeps level, and looks where they look.
        let level = Quat::from_rotation_y(self.looking[0].x * 0.85 + self.twist.x * 0.5 * up) * Quat::from_rotation_x(-self.looking[1].x * 0.8 + run * 0.05 + 0.03 + ahead * 0.12) * Quat::from_rotation_z(-aside * 0.25 + 0.012 * go * wave(1.0, 0.1));
        turn[HEAD] = upper.slerp(level, if self.afoot() { 0.88 } else { 0.7 });

        for k in 0..2 {
            let side = side_of(k);
            // Leg.
            let (thigh, shin, foot) = (LEG[k], LEG[k] + 1, LEG[k] + 2);
            let h = hips + hip_turn * (j[thigh] - j[HIPS]);
            let sole = stance.soles[k];
            let pole = self.knee_way(k, &stance);
            let (knee, ankle) = bend(h, stance.ankles[k], build.between(thigh, shin), build.between(shin, foot), pole);
            place[thigh] = h;
            turn[thigh] = aim(j[shin] - j[thigh], Vec3::Z, knee - h, pole);
            place[shin] = knee;
            turn[shin] = aim(j[foot] - j[shin], Vec3::Z, ankle - knee, pole);
            place[foot] = ankle;
            turn[foot] = sole;
            place[TOES[k]] = ankle + sole * (j[TOES[k]] - j[foot]);
            turn[TOES[k]] = sole * Quat::from_rotation_x(-stance.toes[k]);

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
            let elbow = place[upper_arm] + down * build.between(upper_arm, fore);
            let wrist = elbow + lower * build.between(fore, hand);
            let pole = (elbow - place[upper_arm].lerp(wrist, 0.5)).normalize_or(back);
            // As it was made the arm is straight, and its elbow would point back.
            turn[upper_arm] = aim(j[fore] - j[upper_arm], Vec3::NEG_Z, elbow - place[upper_arm], pole);
            place[fore] = elbow;
            turn[fore] = aim(j[hand] - j[fore], Vec3::NEG_Z, wrist - elbow, pole);
            place[hand] = wrist;
            // A hand is the last to follow.
            let trails = (-self.arms[k][0].v * 0.035).clamp(-0.35, 0.35);
            turn[hand] = turn[fore] * Quat::from_axis_angle(Vec3::Z, side * 0.08) * Quat::from_rotation_x(-trails);
        }
        for p in &mut place {
            p.y += self.over;
        }
        Pose { place, turn }
    }
}
