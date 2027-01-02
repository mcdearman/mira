//! Procedural walking: feet that plant on the ground and stay put while the body passes over
//! them, then lift and swing to the next footfall, for any number of legs.
//!
//! A `Gait` sits beside an `Animator`. Each frame, after the clips have posed the skeleton, it
//! measures how fast the entity moves and advances a stride cycle by that much; each leg has
//! its own offset into the cycle and spends `duty` of it on the ground. A planted foot holds
//! its place in the world; a lifted one arcs toward where it will next land, a little ahead of
//! its resting place so that it lands in the middle of its sweep. Two-bone inverse kinematics
//! then bends each leg to put its foot there, keeping the foot's own angle from the clip (plus
//! a curl as it swings). The body rises and falls with the steps, and follows the ground when
//! the feet stand at different heights, as on steps and kerbs. Ground comes from rays into the
//! `PhysicsWorld` when there is one, or else is level with the entity.
//!
//! Two legs may go as people's do instead ([`Gait::person`]): the curves and the footwork of
//! `mira.Walker`, for a model that something else moves about.
//!
//! The clip underneath should leave the legs standing (an idle, breathing and looking about);
//! the gait supplies all the leg motion, at whatever speed the entity is moved.

use glam::{Mat4, Quat, Vec2, Vec3};

use super::{Animator, Skeleton};
use crate::{
    ecs::{Component, Entity, Local, Query, Res, Without},
    physics::{
        walker::{
            body::{turn_between, Body, Build, Ground, Moved, There, DEEP, HIPS, LEG, LEG_LENGTH, TOES},
            Led,
        },
        PhysicsWorld,
    },
    time::Time,
    transform::{GlobalTransform, Parent, Transform},
};

/// The curves people's legs go by: those of `mira.Walker` and of [`Gait::person`], for a game with
/// a way of walking of its own to be made from.
pub mod people {
    pub use crate::physics::walker::curves::{Going, Leg};
}

/// Offsets into the stride cycle of a four-beat walk, for legs in the order left hind, left
/// fore, right hind, right fore: each foot lands a quarter-cycle after the one before.
pub const WALK: [f32; 4] = [0.0, 0.25, 0.5, 0.75];
/// A trot, same order: diagonal pairs move together.
pub const TROT: [f32; 4] = [0.0, 0.5, 0.5, 0.0];
/// Two legs, left and right, half a cycle apart.
pub const BIPED: [f32; 2] = [0.0, 0.5];

/// How a set of legs moves at some speed.
#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.GaitPattern", default)]
pub struct Pattern {
    /// Used from this speed (m/s) up, until a faster pattern takes over.
    pub from_speed: f32,
    /// Ground covered in one full cycle.
    pub stride: f32,
    /// Share of the cycle each foot is on the ground.
    pub duty: f32,
    /// Each leg's offset into the cycle, in the order the legs were added.
    pub phases: Vec<f32>,
    /// How high a foot lifts at the top of its swing (metres).
    pub lift: f32,
    /// The fewest cycles a second while moving at all: slower than `stride` × this, strides
    /// shorten instead.
    pub cadence: f32,
}

/// What is left out of a pattern set from outside: a walk of two legs.
impl Default for Pattern {
    fn default() -> Self {
        Self::new(0.0, 1.2, 0.6, &BIPED, 0.12)
    }
}

impl Pattern {
    /// This pattern with every value a number, and none beyond reason.
    fn within_reason(&mut self) {
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_finite() { value.clamp(least, most) } else { otherwise };
        self.from_speed = within(self.from_speed, 0.0, 1e4, 0.0);
        self.stride = within(self.stride, 0.05, 100.0, 1.2);
        self.duty = within(self.duty, 0.05, 0.95, 0.6);
        self.lift = within(self.lift, 0.0, 10.0, 0.12);
        self.cadence = within(self.cadence, 0.05, 100.0, 0.8);
        for phase in &mut self.phases {
            *phase = if phase.is_finite() { phase.rem_euclid(1.0) } else { 0.0 };
        }
    }

    pub fn new(from_speed: f32, stride: f32, duty: f32, phases: &[f32], lift: f32) -> Self {
        Self { from_speed, stride, duty, phases: phases.to_vec(), lift, cadence: 0.8 }
    }
}

/// One leg: a two-bone chain `upper` → `lower` → `end` that inverse kinematics bends, and the
/// node at its tip that touches the ground (the end and everything under it keep their angle).
#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.Leg", default)]
pub struct Leg {
    /// The bones, by their places in the skeleton (`mira.Animator` lists their names).
    pub upper: usize,
    pub lower: usize,
    pub end: usize,
    pub tip: usize,
    /// Radians the end turns about the body's sideways axis at the top of the swing: positive
    /// curls a hanging foot back, as a hoof flips up behind.
    pub curl: f32,
    /// Moves the point the middle joint bends toward (model space, from where the clip puts it).
    pub pole: Vec3,
    /// Where the tip sits in the rest pose, in model space: worked out from the skeleton as
    /// the leg is first walked.
    #[reflect(skip)]
    rest: Vec3,
    #[reflect(skip)]
    foot: Vec3,
    #[reflect(skip)]
    from: Vec3,
    #[reflect(skip)]
    swing: f32,
    #[reflect(skip)]
    planted: bool,
    #[reflect(skip)]
    ready: bool,
    #[reflect(skip)]
    bend: f32,
}

impl Default for Leg {
    fn default() -> Self {
        Self { upper: 0, lower: 0, end: 0, tip: 0, curl: 0.0, pole: Vec3::ZERO, rest: Vec3::ZERO, foot: Vec3::ZERO, from: Vec3::ZERO, swing: 0.0, planted: true, ready: false, bend: 0.0 }
    }
}

impl Leg {
    /// A leg by node names; `None` if any is missing.
    pub fn new(skeleton: &Skeleton, upper: &str, lower: &str, end: &str, tip: &str) -> Option<Self> {
        let rest = skeleton.globals(&skeleton.rest);
        let tip = skeleton.find(tip)?;
        Some(Self {
            upper: skeleton.find(upper)?,
            lower: skeleton.find(lower)?,
            end: skeleton.find(end)?,
            tip,
            curl: 0.0,
            pole: Vec3::ZERO,
            rest: rest[tip].w_axis.truncate(),
            foot: Vec3::ZERO,
            from: Vec3::ZERO,
            swing: 0.0,
            planted: true,
            ready: false,
            bend: 0.0,
        })
    }

    fn bones(&self) -> [usize; 4] {
        [self.upper, self.lower, self.end, self.tip]
    }

    pub fn with_curl(mut self, curl: f32) -> Self {
        self.curl = curl;
        self
    }

    /// Where the foot is now, in the world.
    pub fn foot(&self) -> Vec3 {
        self.foot
    }

    pub fn is_planted(&self) -> bool {
        self.planted
    }
}

/// Legs that step for themselves over the ground as the entity moves. Only the first 16 legs
/// step; a gait naming bones the skeleton hasn't, or with no pattern, does nothing.
#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.Gait", default)]
pub struct Gait {
    pub legs: Vec<Leg>,
    /// Slowest first; the fastest whose `from_speed` the entity exceeds is used.
    pub patterns: Vec<Pattern>,
    /// A node near the root that carries the body (the pelvis): it bobs, and follows the
    /// ground under the feet.
    pub body: Option<usize>,
    /// How far the body dips each footfall, as a share of the lift.
    pub bob: f32,
    /// How long a step takes when standing and shuffling a foot back under the body (seconds).
    pub step_time: f32,
    /// How far (as a share of the stride) a standing foot may be from its resting place before
    /// it steps back.
    pub tolerance: f32,
    /// 0 leaves the clip alone, 1 is fully procedural.
    pub weight: f32,
    /// Take each foot's resting place from the clip rather than the rest pose: the clip sets
    /// the stance and moves the feet, and the gait only keeps a planted foot from sliding and
    /// steps it when the clip (or the body's motion) carries it too far. For characters whose
    /// clips already move their feet.
    pub follow_clip: bool,
    /// Whether two legs go as people's do: down on the heel, over the foot and off the toes, with
    /// a stride as long as people take at that speed, up and down stairs too. `patterns` and the
    /// legs' `curl` are for other ways of going, and are not looked at. The model faces +Z.
    pub person: bool,
    #[reflect(skip)]
    walks: Option<Box<Walks>>,
    #[reflect(skip)]
    phase: f32,
    #[reflect(skip)]
    speed: f32,
    #[reflect(skip)]
    last: Option<Vec3>,
    #[reflect(skip)]
    body_offset: f32,
    /// Whether the walk has been here before: a gait put in another's place (set from
    /// outside) hasn't, and is given back where its feet were.
    #[reflect(skip)]
    kept: bool,
}

impl Component for Gait {}

/// Where a gait is in its walk, kept by the system: a gait set again from outside (each frame
/// by a script, or one value of it by an agent) is given back where it was, for the legs that
/// name the same bones, rather than putting its feet back under the body.
#[derive(Clone)]
pub(crate) struct Stride {
    phase: f32,
    speed: f32,
    last: Option<Vec3>,
    body_offset: f32,
    legs: Vec<([usize; 4], Leg)>,
    walks: Option<Box<Walks>>,
}

impl Stride {
    fn of(gait: &Gait) -> Self {
        Self {
            phase: gait.phase,
            speed: gait.speed,
            last: gait.last,
            body_offset: gait.body_offset,
            legs: gait.legs.iter().take(MOST_LEGS).map(|leg| (leg.bones(), leg.clone())).collect(),
            walks: gait.walks.clone(),
        }
    }

    fn give_back(&self, gait: &mut Gait) {
        (gait.phase, gait.speed, gait.last, gait.body_offset) = (self.phase, self.speed, self.last, self.body_offset);
        gait.walks.clone_from(&self.walks);
        for (leg, (bones, was)) in gait.legs.iter_mut().zip(&self.legs) {
            if leg.bones() == *bones {
                (leg.rest, leg.foot, leg.from, leg.swing, leg.planted, leg.ready, leg.bend) = (was.rest, was.foot, was.from, was.swing, was.planted, was.ready, was.bend);
            }
        }
    }
}

/// What is left out of a gait set from outside is as one is made.
impl Default for Gait {
    fn default() -> Self {
        Self::new(Pattern::default())
    }
}

/// The most legs of one entity that step.
pub const MOST_LEGS: usize = 16;

impl Gait {
    pub fn new(pattern: Pattern) -> Self {
        Self {
            legs: Vec::new(),
            patterns: vec![pattern],
            body: None,
            bob: 0.25,
            step_time: 0.3,
            tolerance: 0.25,
            weight: 1.0,
            follow_clip: false,
            person: false,
            walks: None,
            phase: 0.0,
            speed: 0.0,
            last: None,
            body_offset: 0.0,
            kept: false,
        }
    }

    pub fn with_pattern(mut self, pattern: Pattern) -> Self {
        self.patterns.push(pattern);
        self.patterns.sort_by(|a, b| a.from_speed.total_cmp(&b.from_speed));
        self
    }

    /// Adds a leg if it was found.
    pub fn with_leg(mut self, leg: Option<Leg>) -> Self {
        self.legs.extend(leg);
        self
    }

    pub fn with_body(mut self, skeleton: &Skeleton, name: &str) -> Self {
        self.body = skeleton.find(name);
        self
    }

    /// Four legs, Rocketbox- or 3ds Max biped-style names under a prefix (`"horse "`): hind
    /// legs `L Thigh`/`L Calf`/`L Foot`, fore legs `L UpperArm`/`L Forearm`/`L Hand`, feet
    /// ending at the named tips. Legs are added left hind, left fore, right hind, right fore.
    pub fn quadruped(skeleton: &Skeleton, prefix: &str, hind_tip: &str, fore_tip: &str, walk: Pattern) -> Self {
        let n = |s: &str, side: &str| format!("{prefix}{side} {s}");
        let hind = |side: &str| Leg::new(skeleton, &n("Thigh", side), &n("Calf", side), &n("Foot", side), &n(hind_tip, side)).map(|l| l.with_curl(0.5));
        let fore = |side: &str| Leg::new(skeleton, &n("UpperArm", side), &n("Forearm", side), &n("Hand", side), &n(fore_tip, side)).map(|l| l.with_curl(1.1));
        Gait::new(walk)
            .with_leg(hind("L"))
            .with_leg(fore("L"))
            .with_leg(hind("R"))
            .with_leg(fore("R"))
            .with_body(skeleton, &format!("{prefix}Pelvis"))
    }

    /// Two legs (`L Thigh`/`L Calf`/`L Foot` to the named tip), left then right.
    pub fn biped(skeleton: &Skeleton, prefix: &str, tip: &str, walk: Pattern) -> Self {
        let n = |s: &str, side: &str| format!("{prefix}{side} {s}");
        let leg = |side: &str| Leg::new(skeleton, &n("Thigh", side), &n("Calf", side), &n("Foot", side), &n(tip, side)).map(|l| l.with_curl(0.4));
        Gait::new(walk).with_leg(leg("L")).with_leg(leg("R")).with_body(skeleton, &format!("{prefix}Pelvis"))
    }

    /// Going as people do (see [`Gait::person`]).
    pub fn as_a_person(mut self) -> Self {
        self.person = true;
        self
    }

    /// How fast the entity was last measured to move over the ground.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Forgets where the feet were, after a teleport.
    pub fn reset(&mut self) {
        self.last = None;
        self.speed = 0.0;
        self.walks = None;
        for leg in &mut self.legs {
            leg.ready = false;
        }
    }

    /// Whether it can walk on a skeleton of `bones` bones: every leg's bones, and the body's,
    /// are there, and it has a pattern.
    fn fits(&self, bones: usize) -> bool {
        let legs = self.legs.iter().take(MOST_LEGS).all(|leg| [leg.upper, leg.lower, leg.end, leg.tip].iter().all(|&bone| bone < bones));
        legs && self.body.is_none_or(|body| body < bones) && !self.patterns.is_empty()
    }

    /// Every value a number, and none beyond reason: set from outside (an agent, a script),
    /// it may be anything.
    fn within_reason(&mut self) {
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_finite() { value.clamp(least, most) } else { otherwise };
        self.weight = within(self.weight, 0.0, 1.0, 0.0);
        self.bob = within(self.bob, 0.0, 10.0, 0.25);
        self.step_time = within(self.step_time, 0.05, 10.0, 0.3);
        self.tolerance = within(self.tolerance, 0.0, 100.0, 0.25);
        for pattern in &mut self.patterns {
            pattern.within_reason();
        }
        self.patterns.sort_by(|a, b| a.from_speed.total_cmp(&b.from_speed));
        for leg in &mut self.legs {
            leg.curl = within(leg.curl, -10.0, 10.0, 0.0);
            if !leg.pole.is_finite() {
                leg.pole = Vec3::ZERO;
            }
        }
    }

    fn pattern(&self) -> &Pattern {
        self.patterns.iter().rev().find(|p| self.speed >= p.from_speed).unwrap_or(&self.patterns[0])
    }
}

fn ground(physics: Option<&PhysicsWorld>, p: Vec3, level: f32) -> f32 {
    physics
        // Only fixed scenery is ground: not the walker's own collider, nor anyone else's.
        .and_then(|w| w.raycast_where(Vec3::new(p.x, level + 1.0, p.z), Vec3::NEG_Y, 3.0, |_, moving| !moving))
        .filter(|hit| hit.normal.y > 0.3)
        .map_or(level, |hit| hit.point.y)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// How the two legs of a person go, and where they have got to.
#[derive(Clone, Debug)]
struct Walks {
    body: Body,
    /// The bones it was measured by, which of the legs is the left, and how the model was scaled.
    bones: ([[usize; 4]; 2], Option<usize>),
    left: usize,
    scale: f32,
    /// How many metres one is, in the measure of the walk.
    size: f32,
    facing: f32,
}

/// The ground for a person: fixed scenery and nothing that moves, or level with the entity.
struct Scenery<'a> {
    physics: Option<&'a PhysicsWorld>,
    level: f32,
    size: f32,
}

impl Ground for Scenery<'_> {
    fn there(&self, at: Vec2, height: f32) -> There {
        let Some(physics) = self.physics else { return There::Floor(self.level / self.size) };
        const STEP: f32 = 0.42;
        let from = Vec3::new(at.x, height + STEP, at.y) * self.size;
        match physics.raycast_where(from, Vec3::NEG_Y, (STEP + DEEP) * self.size, |_, moving| !moving) {
            Some(hit) if hit.distance <= 1e-5 => There::Wall,
            Some(hit) if hit.normal.y > 0.35 => There::Floor(hit.point.y / self.size),
            // Nothing to stand on is as good as level: whatever moves it is not told of edges.
            _ => There::Floor(self.level / self.size),
        }
    }
}

impl Walks {
    /// Measured from the skeleton at rest, which stands on the model's own ground.
    fn new(gait: &Gait, skeleton: &Skeleton, scale: f32, root: Vec3, facing: f32) -> Option<Self> {
        let rest = skeleton.globals(&skeleton.rest);
        let at = |bone: usize| rest[bone].w_axis.truncate() * scale;
        let left = if at(gait.legs[0].upper).x >= at(gait.legs[1].upper).x { 0 } else { 1 };
        let long = |leg: &Leg| at(leg.upper).distance(at(leg.lower)) + at(leg.lower).distance(at(leg.end));
        let reach = (long(&gait.legs[0]) + long(&gait.legs[1])) * 0.5;
        if !(reach.is_finite() && reach > 1e-3) {
            return None;
        }
        let size = reach / LEG_LENGTH;
        let mut build = Build::default();
        let middle = (at(gait.legs[0].upper) + at(gait.legs[1].upper)) * 0.5;
        build.joints[HIPS] = gait.body.map_or(middle, at) / size;
        let (mut high, mut ball) = (0.0, 0.0);
        for k in 0..2 {
            let leg = &gait.legs[if k == 0 { left } else { 1 - left }];
            for (bone, joint) in [(leg.upper, LEG[k]), (leg.lower, LEG[k] + 1), (leg.end, LEG[k] + 2)] {
                build.joints[joint] = at(bone) / size;
            }
            high += at(leg.end).y / size * 0.5;
            ball += (at(leg.tip) - at(leg.end)).with_y(0.0).length() / size * 0.5;
            build.joints[TOES[k]] = if leg.tip == leg.end { build.joints[LEG[k] + 2] + build.ball } else { at(leg.tip) / size };
        }
        let ball = if ball > 0.02 { ball } else { build.ball.z };
        (build.heel, build.ball, build.tip) = (Vec3::new(0.0, -high, -0.38 * ball), Vec3::new(0.0, -high, ball), Vec3::new(0.0, -high, 1.6 * ball));
        build.stands = high + LEG_LENGTH * 0.9765 + build.joints[HIPS].y - middle.y / size;
        let bones = ([gait.legs[0].bones(), gait.legs[1].bones()], gait.body);
        Some(Self { body: Body::new(build, root / size, facing, (root.x * 3.7 + root.z * 5.3).rem_euclid(90.0)), bones, left, scale, size, facing })
    }
}

/// Two legs, by the curves people's go by, and the hips over them. What is above the hips stays
/// as the clip has it.
fn as_people_do(gait: &mut Gait, animator: &mut Animator, model: Mat4, physics: Option<&PhysicsWorld>, dt: f32) {
    let root = model.w_axis.truncate();
    let ahead = model.transform_vector3(Vec3::Z);
    let facing = if ahead.x.abs() + ahead.z.abs() > 1e-6 { ahead.x.atan2(ahead.z) } else { 0.0 };
    let scale = model.y_axis.truncate().length();
    if !root.is_finite() || !(1e-6..1e6).contains(&scale) {
        return;
    }
    // Thrown far off, or for the first time: standing there.
    let gone = gait.last.map_or(Vec3::ZERO, |last| root - last);
    let bones = ([gait.legs[0].bones(), gait.legs[1].bones()], gait.body);
    if gait.last.is_none() || gone.length() / dt > 20.0 || gait.walks.as_ref().is_none_or(|walks| walks.bones != bones || (walks.scale - scale).abs() > 1e-3 * scale) {
        let Some(walks) = Walks::new(gait, &animator.skeleton, scale, root, facing) else { return };
        gait.walks = Some(Box::new(walks));
        (gait.last, gait.speed) = (Some(root), 0.0);
    }
    let gone = gait.last.replace(root).map_or(Vec3::ZERO, |last| root - last);
    let weight = gait.weight;
    let Some(walks) = &mut gait.walks else { return };
    let size = walks.size;
    let second = size.sqrt().recip();
    let step = dt * second;
    let went = Vec2::new(gone.x, gone.z) / size / step;
    let turning = turn_between(walks.facing, facing) / step;
    walks.facing = facing;
    let moved = Moved { at: root / size, facing, meant: facing, turning: turning.clamp(-6.5, 6.5), velocity: went, went, climb: 0.0, afoot: true, crouching: false };
    walks.body.step(step, &moved, &Scenery { physics, level: root.y, size });
    let stance = walks.body.stance(step);
    gait.speed = went.length() / second;

    // From the body's own frame to the model's.
    let inverse = model.inverse();
    let turn = Quat::from_rotation_y(facing);
    let place = |p: Vec3| inverse.transform_point3((walks.body.at + turn * p) * size);
    let into = inverse.to_scale_rotation_translation().1 * turn;
    let turned = |q: Quat| (into * q * into.inverse()).normalize();
    let part = |q: Quat| Quat::IDENTITY.slerp(q, weight);
    let skeleton = animator.skeleton.clone();
    let rest = skeleton.globals(&skeleton.rest);
    if let Some(body) = gait.body {
        // By as much as the walk moves them, over what the clip does.
        let still = rest[body].w_axis.truncate();
        animator.shift(body, (place(stance.hips) - still) * weight);
        let turns = part(turned(stance.turn));
        animator.turn(body, turns);
        let bears = |bone: usize| gait.legs.iter().any(|leg| std::iter::successors(Some(leg.upper), |bone| skeleton.parents[*bone]).any(|above| above == bone));
        for bone in (0..skeleton.parents.len()).filter(|bone| skeleton.parents[*bone] == Some(body)) {
            if !bears(bone) {
                animator.turn(bone, turns.inverse());
            }
        }
    }
    let left = walks.left;
    for k in 0..2 {
        let leg = &mut gait.legs[if k == 0 { left } else { 1 - left }];
        let now = animator.globals();
        let point = |bone: usize| now[bone].w_axis.truncate();
        let ankle = point(leg.end).lerp(place(stance.ankles[k]), weight);
        let bend = into * walks.body.knee_way(k, &stance);
        let middle = (point(leg.upper) + ankle) * 0.5;
        animator.reach(leg.upper, leg.lower, leg.end, ankle, middle + bend * point(leg.upper).distance(ankle).max(1e-3));
        // The foot as it rolls, from how it stands at rest.
        let own = |bone: usize, of: &[Mat4]| of[bone].to_scale_rotation_translation().1;
        let sole = turned(stance.soles[k]);
        let wanted = sole * own(leg.end, &rest);
        animator.turn(leg.end, part((wanted * own(leg.end, &animator.globals()).inverse()).normalize()));
        if leg.tip != leg.end && stance.toes[k] > 0.0 {
            animator.turn(leg.tip, part(sole * turned(Quat::from_rotation_x(-stance.toes[k])) * sole.inverse()));
        }
        leg.planted = walks.body.feet[k].swing.is_none();
        leg.foot = model.transform_point3(animator.globals()[leg.tip].w_axis.truncate());
    }
    animator.rebuild();
}

#[allow(clippy::type_complexity)]
pub(crate) fn walk(
    time: Res<Time>,
    physics: Option<Res<PhysicsWorld>>,
    mut walkers: Query<(Entity, &Transform, Option<&GlobalTransform>, Option<&Parent>, Option<&crate::transform::Interpolate>, &mut Gait, &mut Animator), Without<Led>>,
    mut strides: Local<std::collections::HashMap<Entity, Stride>>,
) {
    let dt = time.delta_secs().clamp(1e-4, 0.1);
    let physics = physics.as_deref();
    let mut seen = std::collections::HashMap::with_capacity(strides.len());
    for (entity, transform, global, parent, interpolate, mut gait, mut animator) in &mut walkers {
        let gait = &mut *gait;
        let bones = animator.skeleton.rest.len();
        if gait.legs.is_empty() || !gait.fits(bones) {
            continue;
        }
        gait.within_reason();
        // Put in another's place: given back where it was.
        if !std::mem::replace(&mut gait.kept, true) {
            if let Some(stride) = strides.get(&entity) {
                stride.give_back(gait);
            }
        }
        if gait.weight <= 0.0 {
            // Off: forget the feet, so they start afresh from wherever the clip has them.
            gait.reset();
            continue;
        }
        if gait.person && gait.legs.len() == 2 {
            let model = match (parent, global) {
                (Some(_), Some(global)) => global.0,
                // Drawn between its ticks, if it is.
            _ => crate::transform::Interpolate::drawn(transform, interpolate).matrix(),
            };
            as_people_do(gait, &mut animator, model, physics, dt);
            seen.insert(entity, Stride::of(gait));
            continue;
        }
        // Where each leg's tip rests, for legs walked for the first time (made from data, it
        // isn't known until now).
        let resting = gait.legs.iter().take(MOST_LEGS).any(|leg| !leg.ready).then(|| animator.skeleton.globals(&animator.skeleton.rest));
        // Where it is in the world: a horse between the shafts goes where its cart goes.
        let model = match (parent, global) {
            (Some(_), Some(global)) => global.0,
            // Drawn between its ticks, if it is.
            _ => crate::transform::Interpolate::drawn(transform, interpolate).matrix(),
        };
        let inverse = model.inverse();
        let root = model.w_axis.truncate();
        // How fast, and which way, the entity moves.
        let velocity = gait.last.map_or(Vec3::ZERO, |last| (root - last) / dt);
        gait.last = Some(root);
        let flat = Vec3::new(velocity.x, 0.0, velocity.z);
        let measured = if flat.length() > 20.0 { 0.0 } else { flat.length() };
        gait.speed += (measured - gait.speed) * (1.0 - (-dt * 10.0).exp());
        let pattern = gait.pattern().clone();
        let moving = gait.speed > 0.05;
        // Slower, the stride shortens rather than the steps growing slow and long: the cycle
        // never drops below the pattern's cadence.
        let cadence = (gait.speed / pattern.stride.max(0.05)).max(pattern.cadence);
        let stride = gait.speed / cadence;
        if moving {
            gait.phase = (gait.phase + cadence * dt).fract();
        }
        let heading = flat.normalize_or(Vec3::new(model.z_axis.x, 0.0, model.z_axis.z).normalize_or(Vec3::Z));
        let swing_ahead = heading * stride * pattern.duty * 0.5;
        let swinging = gait.legs.iter().filter(|l| !l.planted).count();
        let mut lift_budget = (gait.legs.len() / 2).max(1).saturating_sub(swinging);
        let mut ground_sum = 0.0;
        let mut dip: f32 = 0.0;
        // How far the body must come down for every leg to reach its foot (negative: how far it
        // could rise), from where it was.
        let mut reach_drop = f32::NEG_INFINITY;
        let clip = animator.globals();
        let start = gait.body_offset;

        let count = gait.legs.len().min(MOST_LEGS);
        for (i, leg) in gait.legs.iter_mut().enumerate().take(MOST_LEGS) {
            if let (false, Some(resting)) = (leg.ready, &resting) {
                leg.rest = resting[leg.tip].w_axis.truncate();
            }
            // Its resting place on the ground now, and where it would land from a swing.
            // Standing where the clip stands it (foot locking), or where the rest pose does.
            let rest = model.transform_point3(if gait.follow_clip { clip[leg.tip].w_axis.truncate() } else { leg.rest });
            let lift_above = rest.y - root.y;
            let rest_ground = Vec3::new(rest.x, ground(physics, rest, root.y) + lift_above, rest.z);
            if !leg.ready {
                leg.foot = rest_ground;
                leg.from = rest_ground;
                leg.planted = true;
                leg.ready = true;
            }
            let landing = if moving { rest_ground + swing_ahead } else { rest_ground };
            let landing = Vec3::new(landing.x, ground(physics, landing, root.y) + lift_above, landing.z);
            let phase = (gait.phase + pattern.phases.get(i).copied().unwrap_or(i as f32 / count as f32)).fract();
            // A foot left far behind (the walker was shoved, or teleported) can't be reached:
            // put it back under the body rather than stretch the leg after it.
            if leg.planted && Vec2::new(leg.foot.x - rest_ground.x, leg.foot.z - rest_ground.z).length() > pattern.stride.min(stride.max(0.3) * 1.5).max(0.2) {
                leg.foot = landing;
            }
            if moving {
                let in_swing = phase >= pattern.duty;
                if in_swing && leg.planted {
                    leg.planted = false;
                    leg.from = leg.foot;
                }
                if !in_swing && !leg.planted {
                    leg.planted = true;
                    leg.foot = landing;
                }
                if in_swing {
                    leg.swing = ((phase - pattern.duty) / (1.0 - pattern.duty).max(1e-3)).clamp(0.0, 1.0);
                }
            } else if leg.planted {
                // Standing: step back under the body when turned or pushed out of place.
                let off = Vec3::new(leg.foot.x - rest_ground.x, 0.0, leg.foot.z - rest_ground.z).length();
                if off > pattern.stride * gait.tolerance && lift_budget > 0 {
                    lift_budget -= 1;
                    leg.planted = false;
                    leg.from = leg.foot;
                    leg.swing = 0.0;
                }
            } else {
                leg.swing += dt / gait.step_time.max(0.05);
                if leg.swing >= 1.0 {
                    leg.planted = true;
                    leg.foot = landing;
                }
            }
            let mut curl = 0.0;
            if !leg.planted {
                let s = leg.swing;
                let arc = (s * std::f32::consts::PI).sin();
                let height = if moving { pattern.lift } else { pattern.lift * 0.6 };
                leg.foot = leg.from.lerp(landing, smooth(s)) + Vec3::Y * height * arc;
                curl = leg.curl * arc;
            } else {
                // Weight settling onto a newly planted foot dips the body.
                dip = dip.max(1.0 - (phase / pattern.duty.max(1e-3) * 4.0).min(1.0));
            }
            ground_sum += rest_ground.y - lift_above;
            leg.bend = curl;
            {
                let hip = model.transform_point3(clip[leg.upper].w_axis.truncate()) + Vec3::Y * start;
                let point = |n: usize| model.transform_point3(clip[n].w_axis.truncate());
                let length = point(leg.upper).distance(point(leg.lower)) + point(leg.lower).distance(point(leg.end));
                let ankle = leg.foot + (point(leg.end) - point(leg.tip));
                let across = Vec2::new(ankle.x - hip.x, ankle.z - hip.z).length();
                // As straight as the clip holds it, if straighter than a comfortable stride.
                let reach = (length * 0.97).max(point(leg.upper).distance(point(leg.end)));
                if across < reach {
                    // Crouch a little for a long reach, never a lot: past that the foot steps.
                    reach_drop = reach_drop.max(((hip.y - ankle.y) - (reach * reach - across * across).sqrt()).min(length * 0.06));
                }
            }
        }

        // The body follows the ground beneath the feet, and dips as weight comes onto a foot.
        let mean_ground = ground_sum / count as f32;
        let settle = (mean_ground - root.y) - if moving { pattern.lift * gait.bob * dip } else { 0.0 };
        gait.body_offset += (settle - gait.body_offset) * (1.0 - (-dt * 12.0).exp());
        // Coming down for a long reach can't wait for smoothing, or the foot would slip.
        if reach_drop.is_finite() {
            gait.body_offset = gait.body_offset.min(start - reach_drop);
        }
        if let Some(body) = gait.body {
            let offset = inverse.transform_vector3(Vec3::Y * gait.body_offset * gait.weight);
            animator.shift(body, offset);
        }

        // Bend each leg to its foot.
        let sideways = Vec3::X;
        for leg in gait.legs.iter().take(MOST_LEGS) {
            let curl = leg.bend;
            let g = animator.globals();
            let (end, tip) = (g[leg.end].w_axis.truncate(), g[leg.tip].w_axis.truncate());
            let bend = Quat::from_axis_angle(sideways, curl * gait.weight);
            let foot_model = inverse.transform_point3(leg.foot);
            let clip_tip = tip;
            let want_tip = clip_tip.lerp(foot_model, gait.weight);
            let want_end = want_tip - bend * (tip - end);
            let knee = g[leg.lower].w_axis.truncate();
            animator.reach(leg.upper, leg.lower, leg.end, want_end, knee + (want_end - end) * 0.5 + leg.pole);
            if curl != 0.0 {
                animator.turn(leg.end, bend);
            }
        }
        animator.rebuild();
        seen.insert(entity, Stride::of(gait));
    }
    // Those of gaits gone are let go.
    *strides = seen;
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use glam::Mat4;

    use super::*;
    use crate::ecs::{Schedule, World};

    /// A pelvis a metre up with two straight legs (hip, knee, ankle, toe) either side.
    fn walker() -> Arc<Skeleton> {
        let mut names = vec!["Pelvis".to_string()];
        let mut parents = vec![None];
        let mut rest = vec![(Vec3::Y, Quat::IDENTITY, Vec3::ONE)];
        for side in ["L", "R"] {
            let x = if side == "L" { 0.15 } else { -0.15 };
            let base = names.len();
            for (k, (name, t)) in [
                ("Thigh", Vec3::new(x, 0.0, 0.0)),
                ("Calf", Vec3::new(0.0, -0.45, 0.02)),
                ("Foot", Vec3::new(0.0, -0.45, -0.02)),
                ("Toe0", Vec3::new(0.0, -0.08, 0.1)),
            ]
            .into_iter()
            .enumerate()
            {
                names.push(format!("{side} {name}"));
                parents.push(Some(if k == 0 { 0 } else { base + k - 1 }));
                rest.push((t, Quat::IDENTITY, Vec3::ONE));
            }
        }
        let n = names.len();
        Arc::new(Skeleton { names, parents, rest, order: (0..n).collect(), joints: (0..n).collect(), inverse_bind: vec![Mat4::IDENTITY; n] })
    }

    #[test]
    fn planted_feet_stay_put_while_the_body_walks_on() {
        let skeleton = walker();
        let mut world = World::new();
        world.insert_resource(Time::default());
        let gait = Gait::biped(&skeleton, "", "Toe0", Pattern::new(0.0, 1.2, 0.6, &BIPED, 0.1));
        assert_eq!(gait.legs.len(), 2);
        let entity = world.spawn((Transform::IDENTITY, gait, Animator::new(skeleton.clone(), Vec::new())));
        let mut schedule = Schedule::default();
        schedule.add_systems((|mut a: Query<&mut Animator>| {
            for mut a in &mut a {
                a.update(1.0 / 60.0);
            }
        }, walk));
        schedule.initialize(&mut world);
        let frame = |world: &mut World, schedule: &mut Schedule| {
            world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
            schedule.run(world);
        };
        // Stand still: the feet settle on the ground under the hips.
        for _ in 0..10 {
            frame(&mut world, &mut schedule);
        }
        let toe = |world: &World, leg: usize| {
            let a = world.get::<Animator>(entity).unwrap();
            let t = world.get::<Transform>(entity).unwrap().matrix();
            let tip = world.get::<Gait>(entity).unwrap().legs[leg].tip;
            t.transform_point3(a.globals()[tip].w_axis.truncate())
        };
        // The toe stands as high above the ground as it does in the rest pose.
        assert!((toe(&world, 0).y - 0.02).abs() < 0.01, "left toe at {}", toe(&world, 0));

        // Walk forward at 1.2 m/s for three seconds, watching the feet.
        let mut planted_drift: f32 = 0.0;
        let mut swings = 0;
        let mut last = [None, None];
        let mut highest: f32 = 0.0;
        for _ in 0..180 {
            world.get_mut::<Transform>(entity).unwrap().translation.z += 1.2 / 60.0;
            frame(&mut world, &mut schedule);
            for (leg, last) in last.iter_mut().enumerate() {
                let planted = world.get::<Gait>(entity).unwrap().legs[leg].is_planted();
                let p = toe(&world, leg);
                highest = highest.max(p.y);
                match (planted, *last) {
                    (true, Some(Some(q))) => planted_drift = planted_drift.max(p.distance(q)),
                    (false, Some(Some(_))) => swings += 1,
                    _ => {}
                }
                *last = Some(planted.then_some(p));
            }
        }
        assert!(planted_drift < 0.01, "a planted foot slid {planted_drift} m");
        assert!(swings >= 4, "only {swings} steps in 3 s");
        assert!(highest > 0.05 && highest < 0.2, "feet lifted {highest} m");
        // And it kept up: the feet are near the body, not left behind.
        let body = world.get::<Transform>(entity).unwrap().translation;
        for leg in 0..2 {
            assert!((toe(&world, leg).z - body.z).abs() < 0.8, "foot {leg} at {} with the body at {body}", toe(&world, leg));
        }
    }

    /// Runs the gait (and the clip under it) on `entity` for `frames` frames of a sixtieth,
    /// walking it forward at `speed`.
    fn walked(world: &mut World, entity: crate::ecs::Entity, frames: usize, speed: f32) {
        let mut schedule = Schedule::default();
        schedule.add_systems((|mut a: Query<&mut Animator>| {
            for mut a in &mut a {
                a.update(1.0 / 60.0);
            }
        }, walk));
        schedule.initialize(world);
        for _ in 0..frames {
            world.get_mut::<Transform>(entity).unwrap().translation.z += speed / 60.0;
            world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
            schedule.run(world);
        }
    }

    /// A gait made from data, as a scene, an agent or a script gives it, walks as the one it
    /// was saved from: its legs' resting places are worked out from the skeleton.
    #[test]
    fn a_gait_made_from_data_walks_as_one_made_in_code() {
        use crate::reflect::Reflect;
        let skeleton = walker();
        let made = Gait::biped(&skeleton, "", "Toe0", Pattern::new(0.0, 1.2, 0.6, &BIPED, 0.1));
        let read = Gait::from_value(&crate::reflect::json::parse(&crate::reflect::json::to_line(&made.to_value())).unwrap()).unwrap();
        let mut world = World::new();
        world.insert_resource(Time::default());
        let a = world.spawn((Transform::IDENTITY, made, Animator::new(skeleton.clone(), Vec::new())));
        let b = world.spawn((Transform::from_xyz(5.0, 0.0, 0.0), read, Animator::new(skeleton.clone(), Vec::new())));
        walked(&mut world, a, 1, 0.0);
        for _ in 0..90 {
            for entity in [a, b] {
                world.get_mut::<Transform>(entity).unwrap().translation.z += 1.2 / 60.0;
            }
            walked(&mut world, a, 1, 0.0);
        }
        let feet = |entity| world.get::<Gait>(entity).unwrap().legs.iter().map(Leg::foot).collect::<Vec<_>>();
        for (here, there) in feet(a).into_iter().zip(feet(b)) {
            assert!((there - here - Vec3::new(5.0, 0.0, 0.0)).length() < 1e-3, "{here} and {there}");
        }
    }

    /// A gait set from outside may name bones the skeleton hasn't, have no pattern, or say
    /// what is no number: it walks nothing it can't, falls over on nothing, and the pose stays
    /// numbers.
    #[test]
    fn a_gait_set_from_outside_walks_nothing_it_cannot() {
        use crate::reflect::Reflect;
        let skeleton = walker();
        let mut world = World::new();
        world.insert_resource(Time::default());
        let mut wild = Vec::new();
        wild.push(Gait::from_value(&crate::reflect::json::parse(r#"{"legs": [{"upper": 1, "lower": 2, "end": 3, "tip": 99}]}"#).unwrap()).unwrap());
        wild.push(Gait::from_value(&crate::reflect::json::parse(r#"{"legs": [{"upper": 1, "lower": 2, "end": 3, "tip": 4}], "patterns": []}"#).unwrap()).unwrap());
        wild.push(Gait::from_value(&crate::reflect::json::parse(r#"{"legs": [{"upper": 1, "lower": 2, "end": 3, "tip": 4}], "body": 99}"#).unwrap()).unwrap());
        let mut numbers = Gait::biped(&skeleton, "", "Toe0", Pattern::new(f32::NAN, f32::INFINITY, f32::NAN, &[f32::NAN, f32::INFINITY], f32::NEG_INFINITY));
        (numbers.weight, numbers.bob, numbers.step_time, numbers.tolerance) = (f32::NAN, f32::INFINITY, f32::NAN, f32::NEG_INFINITY);
        numbers.legs[0].curl = f32::NAN;
        numbers.legs[1].pole = Vec3::splat(f32::INFINITY);
        wild.push(numbers);
        let mut weighted = Gait::biped(&skeleton, "", "Toe0", Pattern::default());
        weighted.weight = 1.0;
        weighted.legs = vec![weighted.legs[0].clone(); 1000];
        wild.push(weighted);
        let entities: Vec<_> = wild.into_iter().map(|gait| world.spawn((Transform::IDENTITY, gait, Animator::new(skeleton.clone(), Vec::new())))).collect();
        let started = std::time::Instant::now();
        walked(&mut world, entities[0], 60, 1.2);
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        for entity in entities {
            let pose = &world.get::<Animator>(entity).unwrap().pose;
            assert!(pose.iter().all(|(t, r, s)| t.is_finite() && r.is_finite() && s.is_finite()), "{pose:?}");
        }
    }

    /// A gait set again by name every frame (a script fading its weight) walks as one left
    /// alone: it steps, and a planted foot stays planted. And one value of it set by an agent
    /// mid-stride moves no foot more than a frame of walking does.
    #[test]
    fn a_gait_set_again_walks_on_from_where_it_was() {
        use crate::reflect::Reflect;
        let skeleton = walker();
        let mut world = World::new();
        world.insert_resource(Time::default());
        let gait = Gait::biped(&skeleton, "", "Toe0", Pattern::new(0.0, 1.2, 0.6, &BIPED, 0.1));
        let entity = world.spawn((Transform::IDENTITY, gait, Animator::new(skeleton.clone(), Vec::new())));
        let toe = |world: &World, leg: usize| {
            let a = world.get::<Animator>(entity).unwrap();
            let t = world.get::<Transform>(entity).unwrap().matrix();
            let tip = world.get::<Gait>(entity).unwrap().legs[leg].tip;
            t.transform_point3(a.globals()[tip].w_axis.truncate())
        };
        // One schedule throughout, as a game has: what the system keeps, it keeps.
        let mut schedule = Schedule::default();
        schedule.add_systems((|mut a: Query<&mut Animator>| {
            for mut a in &mut a {
                a.update(1.0 / 60.0);
            }
        }, walk));
        schedule.initialize(&mut world);
        let mut frame = |world: &mut World, speed: f32| {
            world.get_mut::<Transform>(entity).unwrap().translation.z += speed / 60.0;
            world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
            schedule.run(world);
        };
        for _ in 0..10 {
            frame(&mut world, 0.0);
        }
        let (mut swings, mut slid, mut was): (usize, f32, Vec<(bool, Vec3)>) = (0, 0.0, Vec::new());
        for _ in 0..180 {
            let again = Gait::from_value(&world.get::<Gait>(entity).unwrap().to_value()).unwrap();
            world.insert(entity, again);
            frame(&mut world, 1.2);
            let now: Vec<(bool, Vec3)> = (0..2).map(|leg| (world.get::<Gait>(entity).unwrap().legs[leg].is_planted(), toe(&world, leg))).collect();
            for (leg, (planted, at)) in now.iter().enumerate() {
                match was.get(leg) {
                    Some((true, before)) if *planted => slid = slid.max(at.distance(*before)),
                    Some((true, _)) => swings += 1,
                    _ => {}
                }
            }
            was = now;
        }
        assert!(swings >= 4, "{swings} steps");
        assert!(slid < 0.01, "a planted foot slid {slid}");
    }

    /// Asked to go as people do, two legs land on their heels and leave by their toes, stay
    /// where they are between, and take longer strides the faster they are taken. The upper body
    /// is the clip's still.
    #[test]
    fn two_legs_asked_to_go_as_a_persons_do() {
        let skeleton = {
            let mut own = (*walker()).clone();
            own.names.push("Chest".into());
            own.parents.push(Some(0));
            own.rest.push((Vec3::Y * 0.3, Quat::IDENTITY, Vec3::ONE));
            let n = own.names.len();
            (own.order, own.joints, own.inverse_bind) = ((0..n).collect(), (0..n).collect(), vec![Mat4::IDENTITY; n]);
            Arc::new(own)
        };
        let mut strides = vec![];
        for speed in [1.0f32, 1.6, 4.0] {
            let mut world = World::new();
            world.insert_resource(Time::default());
            let gait = Gait::biped(&skeleton, "", "Toe0", Pattern::default()).as_a_person();
            let entity = world.spawn((Transform::IDENTITY, gait, Animator::new(skeleton.clone(), Vec::new())));
            let mut schedule = Schedule::default();
            schedule.add_systems((|mut a: Query<&mut Animator>| {
                for mut a in &mut a {
                    a.update(1.0 / 60.0);
                }
            }, walk));
            schedule.initialize(&mut world);
            let mut frame = |world: &mut World, speed: f32| {
                world.get_mut::<Transform>(entity).unwrap().translation.z += speed / 60.0;
                world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
                schedule.run(world);
            };
            for _ in 0..90 {
                frame(&mut world, speed);
            }
            let bone = |world: &World, name: &str| world.get::<Transform>(entity).unwrap().matrix() * world.get::<Animator>(entity).unwrap().globals()[skeleton.find(name).unwrap()];
            let standing = |world: &World| [0, 1].map(|k| world.get::<Gait>(entity).unwrap().legs[k].is_planted());
            let (mut was, mut landed, mut lands, mut leaves, mut slid) = (standing(&world), vec![], vec![], vec![], 0.0f32);
            let mut before = ["L Foot", "R Foot"].map(|name| bone(&world, name));
            for _ in 0..240 {
                frame(&mut world, speed);
                for (k, side) in ["L", "R"].into_iter().enumerate() {
                    let planted = world.get::<Gait>(entity).unwrap().legs[k].is_planted();
                    let foot = bone(&world, &format!("{side} Foot"));
                    let toes_up = |foot: Mat4| foot.transform_vector3(Vec3::Z).normalize().y;
                    if planted && !was[k] {
                        lands.push(toes_up(foot));
                        landed.push(foot.w_axis.z);
                    }
                    if !planted && was[k] {
                        leaves.push(toes_up(before[k]));
                    }
                    // Flat, in the middle of its bearing: it stays.
                    if planted && was[k] && toes_up(foot).abs() < 0.02 && toes_up(before[k]).abs() < 0.02 {
                        slid = slid.max(foot.w_axis.truncate().distance(before[k].w_axis.truncate()));
                        assert!((bone(&world, &format!("{side} Toe0")).w_axis.y - 0.02).abs() < 0.012);
                    }
                    (was[k], before[k]) = (planted, foot);
                }
            }
            assert!(lands.len() > 4 && lands.iter().all(|up| *up > 0.05), "at {speed} they land {lands:?}");
            assert!(leaves.len() > 4 && leaves.iter().all(|up| *up < -0.3), "at {speed} they leave {leaves:?}");
            assert!(slid < 0.006, "at {speed} a foot slides {slid} a frame");
            strides.push(landed.windows(2).map(|pair| pair[1] - pair[0]).sum::<f32>() / (landed.len() - 1) as f32);
            // What the pelvis turns, the chest doesn't.
            let chest = bone(&world, "Chest").transform_vector3(Vec3::Z);
            assert!(chest.z > 0.9999, "{chest}");
        }
        assert!(strides[0] < strides[1] - 0.08 && strides[1] < strides[2] - 0.3, "{strides:?}");
    }

    /// And only where it is asked: a gait saved before there was such a thing is as it was.
    #[test]
    fn a_gait_is_no_persons_unless_it_says_so() {
        use crate::reflect::Reflect;
        let read = Gait::from_value(&crate::reflect::json::parse(r#"{"legs": []}"#).unwrap()).unwrap();
        assert!(!read.person && Gait::from_value(&read.as_a_person().to_value()).unwrap().person);
    }
}
