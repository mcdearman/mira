//! What a walk is seen on: the plain figure while there is nothing else, the parts of a game's
//! own, or the bones of a model that has them.

use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};

use super::{
    all,
    body::{Build, Pose, ARM, BONES, CHEST, HEAD, HIPS, LEG, LEG_LENGTH, TOES, WAIST},
    figure, shape, BodyPart, Walker, WalkerBone, WalkerPart, TALL,
};
use crate::{
    asset_server::Model,
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    physics::CharacterController,
    prefab::PrefabInstance,
    reflect::NotSaved,
    render::{retarget::bone_key, Animator, Gait, Material, Mesh, Mesh3d, Skeleton},
    transform::{Children, Name, Parent, Transform},
};

const PARTS: [(BodyPart, &str); BONES] = [
    (BodyPart::Hips, "Hips"),
    (BodyPart::Waist, "Waist"),
    (BodyPart::Chest, "Chest"),
    (BodyPart::Head, "Head"),
    (BodyPart::LeftUpperArm, "Left upper arm"),
    (BodyPart::LeftForearm, "Left forearm"),
    (BodyPart::LeftHand, "Left hand"),
    (BodyPart::RightUpperArm, "Right upper arm"),
    (BodyPart::RightForearm, "Right forearm"),
    (BodyPart::RightHand, "Right hand"),
    (BodyPart::LeftThigh, "Left thigh"),
    (BodyPart::LeftShin, "Left shin"),
    (BodyPart::LeftFoot, "Left foot"),
    (BodyPart::RightThigh, "Right thigh"),
    (BodyPart::RightShin, "Right shin"),
    (BodyPart::RightFoot, "Right foot"),
    (BodyPart::LeftToes, "Left toes"),
    (BodyPart::RightToes, "Right toes"),
];

/// Turns what faces +Z to face -Z, and back.
const ROUND: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);

/// The look a walker was given, or found to have.
#[derive(Default)]
pub(super) struct Look {
    /// It was looked at once already: what was spawned with it is known by now.
    seen: bool,
    made: Vec<Entity>,
    paint: [u32; 3],
    rig: Option<Box<Rig>>,
    /// A skeleton that was looked at and is no person's, as it is put on and by the names that
    /// were asked for: not looked at again.
    not_one: Option<(Arc<Skeleton>, Vec<WalkerBone>, [u32; 16])>,
}

impl Component for Look {}

/// On an entity whose bones a walker moves: its own `mira.Gait` leaves them to it.
pub(crate) struct Led;

impl Component for Led {}

/// The plain figure's meshes, which every one of them shares.
struct Plain([Handle<Mesh>; BONES]);

/// A model with bones that are a person's.
struct Rig {
    entity: Entity,
    skeleton: Arc<Skeleton>,
    asked: Vec<WalkerBone>,
    /// How it is put on the walker, by which it was measured.
    put: Mat4,
    /// Its bones that are moved, and one between the chest and the head.
    bones: [Option<usize>; BONES],
    neck: Option<usize>,
    /// The turn that faces it +Z as it was made.
    faces: Quat,
    build: Build,
    size: f32,
}

/// How an entity is sized, by itself and by all it is under.
fn scale_of(world: &World, mut entity: Entity) -> Vec3 {
    let mut scale = Vec3::ONE;
    for _ in 0..64 {
        scale *= world.get::<Transform>(entity).map_or(Vec3::ONE, |own| own.scale);
        let Some(parent) = world.get::<Parent>(entity) else { break };
        entity = parent.0;
    }
    scale
}

/// From a model's own space to that of a walker it is on or below, in metres and turned as it is.
fn put_on(world: &World, walker: Entity, mut entity: Entity) -> Option<Mat4> {
    let mut put = Mat4::IDENTITY;
    for _ in 0..8 {
        let place = world.get::<Transform>(entity)?;
        if entity == walker {
            return Some(Mat4::from_scale(scale_of(world, walker)) * put);
        }
        put = place.matrix() * put;
        entity = world.get::<Parent>(entity)?.0;
    }
    None
}

/// The model of a walker's, on it or up to three below it.
fn animated(world: &World, walker: Entity) -> Option<Entity> {
    let mut found = vec![walker];
    for _ in 0..4 {
        if let Some(entity) = found.iter().find(|entity| world.has::<Animator>(**entity)) {
            return Some(*entity);
        }
        found = found.iter().filter_map(|entity| world.get::<Children>(*entity)).flat_map(|below| below.iter().collect::<Vec<_>>()).collect();
        if found.is_empty() {
            return None;
        }
    }
    None
}

/// A bone's name taken apart: which side it is of, and what it is called without that.
fn told(name: &str) -> (Option<usize>, String) {
    let name = name.rsplit(':').next().unwrap_or(name);
    let mut words: Vec<String> = vec![String::new()];
    let mut before = ' ';
    for c in name.chars() {
        // Words are parted by what is no letter, and by a capital after a small one.
        if !c.is_alphabetic() || (c.is_uppercase() && before.is_lowercase()) {
            words.push(String::new());
        }
        if c.is_alphabetic() {
            words.last_mut().expect("there is one").extend(c.to_lowercase());
        }
        before = c;
    }
    let mut side = None;
    // Rigs' own words for "a bone of this rig".
    const NOTHING: [&str; 15] = ["", "bip", "biped", "bone", "bones", "b", "j", "def", "org", "cc", "base", "jnt", "joint", "sk", "character"];
    let kept: String = words
        .iter()
        .filter(|word| match word.as_str() {
            "l" | "left" | "lft" => {
                side = Some(0);
                false
            }
            "r" | "right" | "rgt" => {
                side = Some(1);
                false
            }
            word => !NOTHING.contains(&word),
        })
        .map(String::as_str)
        .collect();
    // Written in one: `leftupleg`, `rthigh`.
    if side.is_none() {
        for (k, full) in ["left", "right"].into_iter().enumerate() {
            if let Some(rest) = kept.strip_prefix(full).or_else(|| kept.strip_suffix(full)).filter(|rest| !rest.is_empty()) {
                return (Some(k), rest.to_owned());
            }
        }
    }
    (side, kept)
}

/// What the parts of each side go by, first the surest.
const SIDED: [(&[&str], [usize; 2]); 7] = [
    (&["thigh", "upleg", "upperleg", "legupper", "hip"], LEG),
    (&["shin", "calf", "lowerleg", "leglower", "knee", "leg"], [LEG[0] + 1, LEG[1] + 1]),
    (&["foot", "ankle"], [LEG[0] + 2, LEG[1] + 2]),
    (&["toebase", "toe", "toes", "ball", "football"], TOES),
    (&["upperarm", "uparm", "armupper", "arm", "shoulder"], ARM),
    (&["forearm", "lowerarm", "armlower", "elbow"], [ARM[0] + 1, ARM[1] + 1]),
    (&["hand", "wrist"], [ARM[0] + 2, ARM[1] + 2]),
];

/// Which of a skeleton's bones are which parts of a person.
fn find(skeleton: &Skeleton, gait: Option<&Gait>, asked: &[WalkerBone]) -> [Option<usize>; BONES] {
    let mut bones = [None; BONES];
    let names: Vec<(Option<usize>, String)> = skeleton.names.iter().map(|name| told(name)).collect();
    let by = |side: Option<usize>, called: &[&str]| called.iter().find_map(|called| names.iter().position(|(of, name)| *of == side && name == called));
    bones[HIPS] = by(None, &["hips", "pelvis", "hip"]);
    bones[HEAD] = by(None, &["head"]);
    for (called, bone) in SIDED {
        for k in 0..2 {
            bones[bone[k]] = by(Some(k), called);
        }
    }
    // The legs its own gait walks on are known for certain.
    if let Some(gait) = gait.filter(|gait| gait.legs.len() == 2) {
        let rest = skeleton.globals(&skeleton.rest);
        let known = |bone: usize| (bone < rest.len()).then_some(bone);
        let across = |n: usize| known(gait.legs[n].upper).map_or(0.0, |bone| rest[bone].w_axis.x);
        for (n, leg) in gait.legs.iter().enumerate() {
            let k = if (across(n) >= across(1 - n)) == (n == 0) { n } else { 1 - n };
            (bones[LEG[k]], bones[LEG[k] + 1], bones[LEG[k] + 2]) = (known(leg.upper), known(leg.lower), known(leg.end));
            bones[TOES[k]] = known(leg.tip).filter(|tip| *tip != leg.end);
        }
        bones[HIPS] = gait.body.and_then(known).or(bones[HIPS]);
    }
    for WalkerBone { part, bone } in asked.iter().filter(|own| !own.bone.is_empty()) {
        let named = skeleton.find(bone).or_else(|| skeleton.names.iter().position(|name| bone_key(name) == bone_key(bone)));
        bones[bone_of(*part)] = named.or(bones[bone_of(*part)]);
    }
    // The back, by what it joins: the first bone above the hips on the way to the head or an arm,
    // and the last.
    let parent = |bone: usize| skeleton.parents.get(bone).copied().flatten();
    let above: Vec<usize> = std::iter::successors(bones[HEAD].or(bones[ARM[0]]).and_then(parent), |bone| parent(*bone)).collect();
    let trunk: Vec<usize> = match bones[HIPS].and_then(|hips| above.iter().position(|bone| *bone == hips)) {
        Some(hips) => above[..hips].iter().rev().copied().collect(),
        None => Vec::new(),
    };
    // Not the neck, nor what is above where the arms join.
    let bears = |bone: usize| [ARM[0], ARM[1]].iter().filter_map(|arm| bones[*arm]).all(|arm| std::iter::successors(Some(arm), |bone| parent(*bone)).any(|above| above == bone));
    let trunk: Vec<usize> = trunk.into_iter().filter(|bone| bears(*bone) && !names[*bone].1.contains("neck")).collect();
    if bones[CHEST].is_none() {
        bones[CHEST] = trunk.last().copied();
    }
    if bones[WAIST].is_none() {
        bones[WAIST] = trunk.first().copied().filter(|first| Some(*first) != bones[CHEST]);
    }
    bones
}

impl Rig {
    fn new(world: &World, walker: Entity, entity: Entity, asked: &[WalkerBone]) -> Option<Self> {
        let skeleton = world.get::<Animator>(entity)?.skeleton.clone();
        let put = put_on(world, walker, entity)?;
        let mut bones = find(&skeleton, world.get::<Gait>(entity), asked);
        let rest = skeleton.globals(&skeleton.rest);
        let at = |bone: usize| put.transform_point3(rest[bone].w_axis.truncate());
        let legs = [0, 1].map(|k| Some([at(bones[LEG[k]]?), at(bones[LEG[k] + 1]?), at(bones[LEG[k] + 2]?)]));
        let ([Some(left), Some(right)], Some(hips)) = (legs, bones[HIPS].map(at)) else { return None };
        // Facing as its legs say: left from right, and up as the walker is.
        let across = (left[0] - right[0]).with_y(0.0);
        let faces = Quat::from_rotation_y(-across.cross(Vec3::Y).x.atan2(across.cross(Vec3::Y).z));
        let long = |leg: [Vec3; 3]| leg[0].distance(leg[1]) + leg[1].distance(leg[2]);
        let reach = (long(left) + long(right)) * 0.5;
        let ankle = (left[2].y + right[2].y) * 0.5;
        // One that lies down as it was made, or has no legs to speak of, is no one to walk.
        if across.length() < 1e-4 || !(reach.is_finite() && reach > 1e-3) || left[0].y - ankle < reach * 0.5 {
            return None;
        }
        let size = reach / LEG_LENGTH;
        // It was made standing on its own floor, or its soles are a little below its lowest bone.
        let toes = TOES.map(|toes| bones[toes].map(at));
        let lowest = toes.iter().flatten().map(|p| p.y).fold(ankle, f32::min);
        let own = put.w_axis.y;
        let floor = if (-0.01..0.25).contains(&((lowest - own) / size)) { own } else { lowest - 0.02 * size };
        let middle = ((left[0] + right[0]) * 0.5).with_y(floor);
        let made = |p: Vec3| faces * (p - middle) / size;

        // What it lacks is where a plain one has it.
        let mut build = Build::default();
        let plain = build.joints;
        for (bone, joint) in bones.iter().zip(&mut build.joints) {
            if let Some(bone) = bone {
                *joint = made(at(*bone));
            }
        }
        for (bone, from) in [(CHEST, HIPS), (WAIST, HIPS), (HEAD, CHEST)] {
            if bones[bone].is_none() {
                build.joints[bone] = build.joints[from] + plain[bone] - plain[from];
            }
        }
        for k in 0..2 {
            // An arm that isn't whole is left alone.
            if (0..3).any(|n| bones[ARM[k] + n].is_none()) {
                for n in 0..3 {
                    bones[ARM[k] + n] = None;
                    build.joints[ARM[k] + n] = build.joints[CHEST] + plain[ARM[k] + n] - plain[CHEST];
                }
            }
            if bones[TOES[k]].is_none() {
                build.joints[TOES[k]] = build.joints[LEG[k] + 2] + plain[TOES[k]] - plain[LEG[k] + 2];
            }
        }
        let high = -(ankle - floor) / size;
        let ball = [0, 1].into_iter().filter(|k| bones[TOES[*k]].is_some()).map(|k| (build.joints[TOES[k]] - build.joints[LEG[k] + 2]).with_y(0.0).length()).reduce(|a, b| (a + b) * 0.5).filter(|far| *far > 0.02).unwrap_or(build.ball.z);
        (build.heel, build.ball, build.tip) = (Vec3::new(0.0, high, -0.38 * ball), Vec3::new(0.0, high, ball), Vec3::new(0.0, high, 1.6 * ball));
        // The knees a little bent, as no one stands with them locked.
        build.stands = -high + LEG_LENGTH * 0.9765 + (hips.y - (left[0].y + right[0].y) * 0.5) / size;

        // Those it was asked to leave to the clips are measured all the same.
        for own in asked.iter().filter(|own| own.bone.is_empty()) {
            bones[bone_of(own.part)] = None;
        }
        let parent = |bone: usize| skeleton.parents.get(bone).copied().flatten();
        let neck = bones[HEAD].and_then(parent).filter(|neck| Some(*neck) != bones[CHEST] && bones[CHEST].is_some());
        Some(Self { entity, skeleton, asked: asked.to_vec(), put, bones, neck, faces, build, size })
    }

    /// Whether it is still what it was when it was measured.
    fn holds(&self, world: &World, walker: Entity, asked: &[WalkerBone]) -> bool {
        world.get::<Animator>(self.entity).is_some_and(|animator| Arc::ptr_eq(&animator.skeleton, &self.skeleton)) && self.asked == asked && put_on(world, walker, self.entity) == Some(self.put)
    }

    /// Bends the bones as the pose has them.
    fn bend(&self, animator: &mut Animator, pose: &Pose, place: impl Fn(Vec3) -> Vec3) {
        let skeleton = &self.skeleton;
        if animator.pose.len() != skeleton.rest.len() {
            animator.pose.clone_from(&skeleton.rest);
        }
        let back = self.put.inverse();
        let (_, turned, _) = self.put.to_scale_rotation_translation();
        let (after, before) = (turned.inverse() * ROUND, self.faces * turned);
        let neck = pose.turn[CHEST].slerp(pose.turn[HEAD], 0.45);
        let mut of = vec![None; skeleton.rest.len()];
        for (part, bone) in self.bones.iter().enumerate() {
            if let Some(bone) = bone {
                of[*bone] = Some(pose.turn[part]);
            }
        }
        if let Some(neck_bone) = self.neck {
            of[neck_bone].get_or_insert(neck);
        }
        // Each bone's turn as it was made, and as it is, down from the root.
        let mut made = vec![Quat::IDENTITY; skeleton.rest.len()];
        let mut now = vec![(Mat4::IDENTITY, Quat::IDENTITY); skeleton.rest.len()];
        for &bone in &skeleton.order {
            let parent = skeleton.parents[bone];
            made[bone] = parent.map_or(Quat::IDENTITY, |parent| made[parent]) * skeleton.rest[bone].1;
            let (above, turn) = parent.map_or((Mat4::IDENTITY, Quat::IDENTITY), |parent| now[parent]);
            let local = &mut animator.pose[bone];
            if let Some(wanted) = of[bone] {
                local.1 = (turn.inverse() * after * wanted * before * made[bone]).normalize();
            }
            if Some(bone) == self.bones[HIPS] {
                local.0 = above.inverse().transform_point3(back.transform_point3(place(pose.place[HIPS])));
            }
            now[bone] = (above * Mat4::from_scale_rotation_translation(local.2, local.1, local.0), (turn * local.1).normalize());
        }
        animator.rebuild();
    }
}

/// They are in the same order.
fn bone_of(part: BodyPart) -> usize {
    part as usize
}

/// What a walker's body measures, and how many metres one is: by its model's bones, or as the
/// plain figure is.
pub(super) fn build(world: &World, entity: Entity, height: f32) -> (Build, f32) {
    match world.get::<Look>(entity).and_then(|look| look.rig.as_ref()) {
        Some(rig) => (rig.build.clone(), rig.size),
        None => (Build::default(), height / TALL),
    }
}

/// Whether it has a look of its own.
fn has_own(world: &World, walker: Entity, look: &Look) -> bool {
    let shows = |entity: Entity| world.has::<Mesh3d>(entity) || world.has::<Model>(entity) || world.has::<PrefabInstance>(entity) || world.has::<Animator>(entity);
    look.rig.is_some() || shows(walker) || world.get::<Children>(walker).is_some_and(|below| below.iter().any(|entity| !look.made.contains(&entity) && (shows(entity) || world.has::<WalkerPart>(entity))))
}

fn undo(world: &mut World, look: &mut Look) {
    for part in look.made.drain(..) {
        world.despawn(part);
    }
}

fn let_go(world: &mut World, look: &mut Look) {
    if let Some(rig) = look.rig.take() {
        world.remove::<Led>(rig.entity);
    }
}

/// Before a walker is no longer one.
pub(super) fn take_off(world: &mut World, entity: Entity) {
    if let Some(mut look) = world.remove::<Look>(entity) {
        undo(world, &mut look);
        let_go(world, &mut look);
    }
}

fn bits(walker: &Walker) -> [u32; 3] {
    [walker.color.r, walker.color.g, walker.color.b].map(f32::to_bits)
}

fn painting(walker: &Walker) -> Material {
    Material { color: walker.color, roughness: 0.42, ..Default::default() }
}

fn make(world: &mut World, entity: Entity, walker: &Walker) -> Vec<Entity> {
    if !world.contains_resource::<Plain>() {
        let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() else { return Vec::new() };
        let plain = Plain(shape::figure().map(|mesh| meshes.add(mesh)));
        world.insert_resource(plain);
    }
    let meshes = world.resource::<Plain>().0;
    let paint = painting(walker);
    PARTS
        .iter()
        .zip(meshes)
        .map(|((part, name), mesh)| world.spawn((Transform::IDENTITY, Parent(entity), Name::new(*name), NotSaved, Mesh3d(mesh), paint, WalkerPart { part: *part })))
        .collect()
}

/// Every frame, before it is worked out where things are: the look found, or the plain one made
/// or taken off as it should be, and every part put in its place.
pub(super) fn follow(world: &mut World) {
    for entity in all(world) {
        dress(world, entity);
    }
    let parts: Vec<Entity> = world.storage::<WalkerPart>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in parts {
        let place = (|| {
            let bone = bone_of(world.get::<WalkerPart>(entity)?.part);
            let walker = world.get::<Parent>(entity)?.0;
            let figure = figure(world, walker)?;
            let height = world.get::<CharacterController>(walker)?.height;
            // Scaled to nothing, it is nothing whatever its parts are.
            let scale = Vec3::from_array(scale_of(world, walker).to_array().map(|s| if s.is_finite() && s.abs() > 1e-6 { s } else { 1.0 }));
            let made = world.get::<Look>(walker).is_some_and(|look| look.made.contains(&entity));
            let at = figure.local(figure.shown.place[bone], height) / scale;
            Some((at, ROUND * figure.shown.turn[bone] * ROUND.inverse(), made.then_some(Vec3::splat(figure.size) / scale)))
        })();
        if let (Some((at, turn, size)), Some(transform)) = (place, world.get_mut::<Transform>(entity)) {
            (transform.translation, transform.rotation) = (at, turn);
            if let Some(size) = size {
                transform.scale = size;
            }
        }
    }
}

fn dress(world: &mut World, entity: Entity) {
    let Some(mut look) = world.get_mut::<Look>(entity).map(std::mem::take) else { return };
    let walker = world.get::<Walker>(entity).cloned().unwrap_or_default();
    if std::mem::replace(&mut look.seen, true) {
        if look.rig.as_ref().is_some_and(|rig| !rig.holds(world, entity, &walker.bones)) {
            let_go(world, &mut look);
        }
        if look.rig.is_none() {
            find_rig(world, entity, &walker, &mut look);
        }
        let wanted = walker.plain && !has_own(world, entity, &look);
        if !wanted {
            undo(world, &mut look);
        } else if look.made.is_empty() {
            (look.made, look.paint) = (make(world, entity, &walker), bits(&walker));
        } else if look.paint != bits(&walker) {
            look.paint = bits(&walker);
            for part in &look.made {
                world.insert(*part, painting(&walker));
            }
        }
    }
    if let Some(kept) = world.get_mut::<Look>(entity) {
        *kept = look;
    }
}

fn find_rig(world: &mut World, entity: Entity, walker: &Walker, look: &mut Look) {
    let Some(model) = animated(world, entity) else { return };
    let Some(skeleton) = world.get::<Animator>(model).map(|animator| animator.skeleton.clone()) else { return };
    let put = put_on(world, entity, model).unwrap_or_default().to_cols_array().map(f32::to_bits);
    let known = look.not_one.as_ref().filter(|(not, asked, _)| Arc::ptr_eq(not, &skeleton) && *asked == walker.bones);
    if known.is_some_and(|(.., was)| *was == put) {
        return;
    }
    let said = known.is_some();
    match Rig::new(world, entity, model, &walker.bones) {
        Some(rig) => {
            world.insert(model, Led);
            look.rig = Some(Box::new(rig));
        }
        None => {
            if !said {
                log::warn!("the model of walker {entity:?} has no hips and two legs that are known by their names: it plays its own clips. Say which bones they are in `bones` of its mira.Walker");
            }
            look.not_one = Some((skeleton, walker.bones.clone(), put));
        }
    }
}

/// After the clips have posed them: the bones of every walker's model.
pub(crate) fn pose_rigs(world: &mut World) {
    for entity in all(world) {
        let Some(rig) = world.get_mut::<Look>(entity).and_then(|look| look.rig.take()) else { continue };
        let height = world.get::<CharacterController>(entity).map_or(TALL, |own| own.height);
        if let Some((shown, size)) = figure(world, entity).map(|figure| (figure.shown, figure.size)) {
            if let Some(animator) = world.get_mut::<Animator>(rig.entity) {
                rig.bend(animator, &shown, |p| {
                    let p = p * size;
                    Vec3::new(-p.x, p.y - height * 0.5, -p.z)
                });
            }
        }
        if let Some(look) = world.get_mut::<Look>(entity) {
            look.rig = Some(rig);
        }
    }
}
