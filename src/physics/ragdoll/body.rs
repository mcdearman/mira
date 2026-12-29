//! The body a ragdoll is: which parts of a person go as one piece, what each weighs, what it
//! collides as, and how each is joined to the one it hangs from and how far it turns there.
//!
//! All of it is laid out on a walker's [`Build`], the joints of a person who stands facing +Z
//! with their left at +X, in the measure that a leg is 0.85 long; `size` is how many metres one
//! of that is. Each part's body is turned as the bone it is named for is, so that a body turned
//! as nothing is that bone as it was made.

use glam::{Quat, Vec3};

use crate::physics::{
    walker::body::{Build, ARM, BONES, CHEST, HEAD, HIPS, LEG, WAIST},
    JointKind, Shape,
};

/// How many parts a ragdoll has: the hips, the belly, the chest, the head, the upper arms, the
/// forearms with the hands, the thighs, the shins and the feet, each of the left before the right.
pub const PARTS: usize = 14;
pub(crate) const PELVIS: usize = 0;
pub(crate) const BELLY: usize = 1;
pub(crate) const RIBS: usize = 2;
pub(crate) const SKULL: usize = 3;
/// Of the left and then the right.
pub(crate) const UPPER_ARM: [usize; 2] = [4, 5];
/// With the hand.
pub(crate) const FOREARM: [usize; 2] = [6, 7];
pub(crate) const THIGH: [usize; 2] = [8, 9];
pub(crate) const SHIN: [usize; 2] = [10, 11];
/// With the toes.
pub(crate) const FOOT: [usize; 2] = [12, 13];

/// The bone each part is named for, and begins at.
pub(crate) const BONE: [usize; PARTS] = [HIPS, WAIST, CHEST, HEAD, ARM[0], ARM[1], ARM[0] + 1, ARM[1] + 1, LEG[0], LEG[1], LEG[0] + 1, LEG[1] + 1, LEG[0] + 2, LEG[1] + 2];

/// The part each bone goes with: a hand with its forearm, the toes with their foot.
pub(crate) const ON: [usize; BONES] = [PELVIS, BELLY, RIBS, SKULL, 4, 6, 6, 5, 7, 7, 8, 10, 12, 9, 11, 13, 12, 13];

/// What part of the whole each part weighs, as people's do (Dempster's, as Winter gives them).
const SHARE: [f32; PARTS] = [0.142, 0.139, 0.216, 0.081, 0.028, 0.028, 0.022, 0.022, 0.1, 0.1, 0.0465, 0.0465, 0.0145, 0.0145];

/// How strong the joint each part hangs by is, at full muscle, against the weight of the whole
/// held one of the build's measure out (about a metre): the hips and knees bear it, the arms
/// carry less.
const STRONG: [f32; PARTS] = [0.0, 0.35, 0.3, 0.07, 0.07, 0.07, 0.035, 0.035, 0.45, 0.45, 0.35, 0.35, 0.12, 0.12];

/// One part: where its middle is as it was made, in the measure of the build, and what it is, in
/// metres and kilograms.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub middle: Vec3,
    pub shape: Shape,
    /// How the shape is turned in the part's own space.
    pub turn: Quat,
    pub mass: f32,
}

/// How a part hangs from the one before it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub part: usize,
    pub from: usize,
    /// Where the joint is, in the measure of the build.
    pub at: Vec3,
    pub kind: JointKind,
    /// How hard it turns at full muscle, in newton-metres.
    pub strength: f32,
}

/// A person's ragdoll as it is made: every part, and every joint between them.
#[derive(Clone, Debug)]
pub(crate) struct Model {
    pub parts: Vec<Part>,
    pub links: Vec<Link>,
    pub build: Build,
    pub size: f32,
}

/// A capsule from one place to another, and how it is turned to lie that way.
fn limb(from: Vec3, to: Vec3, radius: f32, size: f32) -> (Vec3, Shape, Quat) {
    let along = to - from;
    let long = along.length();
    let turn = along.try_normalize().map_or(Quat::IDENTITY, |way| Quat::from_rotation_arc(Vec3::NEG_Y, way));
    let shape = Shape::Capsule { half_height: (long * 0.5 - radius).max(0.0) * size, radius: radius * size };
    ((from + to) * 0.5, shape, turn)
}

fn side_of(k: usize) -> f32 {
    if k == 0 { 1.0 } else { -1.0 }
}

impl Model {
    /// Made on a build, `size` metres to one of its measure, weighing `mass` kilograms.
    pub fn new(build: &Build, size: f32, mass: f32) -> Self {
        let j = &build.joints;
        let box_of = |middle: Vec3, half: Vec3| (middle, Shape::Cuboid { half: half * size }, Quat::IDENTITY);
        let mut made: Vec<(Vec3, Shape, Quat)> = Vec::with_capacity(PARTS);
        let hips_wide = (j[LEG[0]].x - j[LEG[1]].x).abs() * 0.5 + 0.045;
        let low = (j[LEG[0]].y + j[LEG[1]].y) * 0.5;
        made.push(box_of(Vec3::new(0.0, (low + j[HIPS].y) * 0.5 + 0.005, j[HIPS].z), Vec3::new(hips_wide, 0.1, 0.095)));
        let belly = j[WAIST].lerp(j[CHEST], 0.5);
        made.push(box_of(belly, Vec3::new(0.115, (j[CHEST].y - j[WAIST].y) * 0.5 - 0.005, 0.08)));
        let shoulders = (j[ARM[0]].y + j[ARM[1]].y) * 0.5 + 0.04;
        let wide = (j[ARM[0]].x - j[ARM[1]].x).abs() * 0.5 - 0.035;
        made.push(box_of(Vec3::new(0.0, (j[CHEST].y + shoulders) * 0.5, j[CHEST].z), Vec3::new(wide, (shoulders - j[CHEST].y) * 0.5, 0.1)));
        // A head is no ball: a ball would roll as it lay.
        made.push(box_of(j[HEAD] + Vec3::new(0.0, 0.125, 0.015), Vec3::new(0.08, 0.115, 0.1)));
        for k in 0..2 {
            made.push(limb(j[ARM[k]], j[ARM[k] + 1], 0.045, size));
        }
        for k in 0..2 {
            // To the fingertips: a hand is about as long as from the wrist to the elbow's half.
            let wrist = j[ARM[k] + 2];
            let tips = wrist + (wrist - j[ARM[k] + 1]).normalize_or(Vec3::NEG_Y) * 0.16;
            made.push(limb(j[ARM[k] + 1], tips, 0.034, size));
        }
        for k in 0..2 {
            made.push(limb(j[LEG[k]], j[LEG[k] + 1], 0.06, size));
        }
        for k in 0..2 {
            made.push(limb(j[LEG[k] + 1], j[LEG[k] + 2], 0.045, size));
        }
        for k in 0..2 {
            let ankle = j[LEG[k] + 2];
            let (sole, top) = (ankle.y + build.heel.y, ankle.y + 0.02);
            let (back, front) = (ankle.z + build.heel.z - 0.02, ankle.z + build.tip.z);
            made.push(box_of(Vec3::new(ankle.x, (sole + top) * 0.5, (back + front) * 0.5), Vec3::new(0.045, (top - sole) * 0.5, (front - back) * 0.5)));
        }
        let parts: Vec<Part> = made.into_iter().zip(SHARE).map(|((middle, shape, turn), share)| Part { middle, shape, turn, mass: mass * share }).collect();

        // A turn a little each way, about which way is up the back.
        let spine = |swing: f32, twist: f32| JointKind::Socket { axis_a: Vec3::Y, axis_b: Vec3::Y, swing, twist: (-twist, twist) };
        let mut links = vec![
            Link { part: BELLY, from: PELVIS, at: j[WAIST], kind: spine(0.35, 0.25), strength: 0.0 },
            Link { part: RIBS, from: BELLY, at: j[CHEST], kind: spine(0.3, 0.3), strength: 0.0 },
            Link { part: SKULL, from: RIBS, at: j[HEAD], kind: spine(0.6, 0.9), strength: 0.0 },
        ];
        for k in 0..2 {
            let side = side_of(k);
            let way = |from: usize, to: usize| (j[to] - j[from]).normalize_or(Vec3::NEG_Y);
            // The shoulder's cone is about out, forward and down; the arm goes up to level
            // out to the side and a little behind, and not into the chest.
            let shoulder = Vec3::new(side * 0.7, -0.5, 0.5).normalize();
            links.push(Link { part: UPPER_ARM[k], from: RIBS, at: j[ARM[k]], kind: JointKind::Socket { axis_a: shoulder, axis_b: way(ARM[k], ARM[k] + 1), swing: 1.4, twist: (-0.8, 0.8) }, strength: 0.0 });
            // An elbow bends the forearm forward, about the arm's own across, and not back.
            links.push(Link { part: FOREARM[k], from: UPPER_ARM[k], at: j[ARM[k] + 1], kind: JointKind::Hinge { axis_a: Vec3::X, axis_b: Vec3::X, limits: Some((-2.5, 0.05)) }, strength: 0.0 });
            // The hip's cone is about forward and down: a leg goes up before far more than it
            // goes back.
            let hip = Vec3::new(side * 0.15, -(0.75f32).cos(), (0.75f32).sin()).normalize();
            links.push(Link { part: THIGH[k], from: PELVIS, at: j[LEG[k]], kind: JointKind::Socket { axis_a: hip, axis_b: way(LEG[k], LEG[k] + 1), swing: 1.1, twist: (-0.5, 0.5) }, strength: 0.0 });
            // A knee bends the shin back.
            links.push(Link { part: SHIN[k], from: THIGH[k], at: j[LEG[k] + 1], kind: JointKind::Hinge { axis_a: Vec3::X, axis_b: Vec3::X, limits: Some((-0.05, 2.4)) }, strength: 0.0 });
            // An ankle: the foot points down further than up, and rolls a little.
            let toes_down = Vec3::new(0.0, -(0.25f32).sin(), (0.25f32).cos());
            links.push(Link { part: FOOT[k], from: SHIN[k], at: j[LEG[k] + 2], kind: JointKind::Socket { axis_a: toes_down, axis_b: Vec3::Z, swing: 0.6, twist: (-0.3, 0.3) }, strength: 0.0 });
        }
        for link in &mut links {
            link.strength = STRONG[link.part] * mass * 9.81 * size;
        }
        Self { parts, links, build: build.clone(), size }
    }

    /// Where a joint is in each of the parts it joins, in metres in their own spaces.
    pub fn anchors(&self, link: &Link) -> (Vec3, Vec3) {
        ((link.at - self.parts[link.from].middle) * self.size, (link.at - self.parts[link.part].middle) * self.size)
    }

    /// Where a part is, and how it is turned, for a bone it goes with that is where it is and
    /// turned so.
    pub fn place_of(&self, bone: usize, (at, turn): (Vec3, Quat)) -> (Vec3, Quat) {
        let part = ON[bone];
        // The part's own bone, or one it carries as it was made.
        (at + turn * (self.parts[part].middle - self.build.joints[bone]) * self.size, turn)
    }

    /// Where a bone is, and how it is turned, on its part where that is; `carried` is how it is
    /// turned against the part.
    pub fn bone_of(&self, bone: usize, (at, turn): (Vec3, Quat), carried: Quat) -> (Vec3, Quat) {
        let part = ON[bone];
        (at + turn * (self.build.joints[bone] - self.parts[part].middle) * self.size, turn * carried)
    }

    /// How high each part's middle is as it stands, 0 at the soles and 1 at the top of the head.
    pub fn height_of(&self, part: usize) -> f32 {
        let soles = self.build.joints[LEG[0] + 2].y + self.build.heel.y;
        let top = self.build.joints[HEAD].y + 0.26;
        ((self.parts[part].middle.y - soles) / (top - soles)).clamp(0.0, 1.0)
    }
}

/// Every bone as it was made, its hips at a place and turned so: a ragdoll stood up.
pub(crate) fn standing(build: &Build, size: f32, hips: Vec3, turn: Quat) -> [(Vec3, Quat); BONES] {
    std::array::from_fn(|bone| (hips + turn * (build.joints[bone] - build.joints[HIPS]) * size, turn))
}

/// The bone each hangs from.
const PARENT: [usize; BONES] = [HIPS, HIPS, WAIST, CHEST, CHEST, ARM[0], ARM[0] + 1, CHEST, ARM[1], ARM[1] + 1, HIPS, LEG[0], LEG[0] + 1, HIPS, LEG[1], LEG[1] + 1, LEG[0] + 2, LEG[1] + 2];

/// As one who has just fainted on their feet stands, a moment before they go: the knees giving,
/// the back and the head a little forward. Its hips at a place and turned so.
pub(crate) fn slumped(build: &Build, size: f32, hips: Vec3, turn: Quat) -> [(Vec3, Quat); BONES] {
    let j = &build.joints;
    // Each bone's turn against the one it hangs from: about the body's across, forward more than
    // nought for the back and the head, the shin back for a knee.
    let mut bend = [0.0f32; BONES];
    (bend[WAIST], bend[CHEST], bend[HEAD]) = (0.06, 0.04, 0.12);
    for k in 0..2 {
        (bend[LEG[k]], bend[LEG[k] + 1], bend[LEG[k] + 2]) = (-0.2, 0.4, -0.2);
        (bend[ARM[k]], bend[ARM[k] + 1]) = (-0.1, -0.3);
    }
    let mut out = [(hips, turn); BONES];
    // Every bone comes after the one it hangs from.
    for bone in 1..BONES {
        let parent = PARENT[bone];
        let (at, turned) = out[parent];
        out[bone] = (at + turned * (j[bone] - j[parent]) * size, (turned * Quat::from_rotation_x(bend[bone])).normalize());
    }
    out
}
