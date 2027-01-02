//! Limbs reaching for things: a hand onto a wheel, a handle, a rammer staff; a foot onto a
//! step. Each `Limb` is a two-bone chain bent by inverse kinematics so its end meets a target
//! in the world, blended in and out over the clip underneath, so a keyed or captured action
//! lands its hands where the prop actually is.

use glam::Vec3;

use super::{Animator, Skeleton};
use crate::{
    ecs::{Component, Entity, Local, Query, Res},
    time::Time,
    transform::{GlobalTransform, Parent, Transform},
};

#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.Limb", default)]
pub struct Limb {
    /// The bones, by their places in the skeleton (`mira.Animator` lists their names).
    pub upper: usize,
    pub lower: usize,
    pub end: usize,
    /// Where the end should be, in the world; `None` leaves it to the clip.
    pub target: Option<Vec3>,
    /// How far toward the target, 0 to 1.
    pub weight: f32,
    /// Which way (in the world) the middle joint should bend, added to where the clip puts it:
    /// an elbow out and down, say. Zero keeps the clip's bend.
    pub bend: Vec3,
}

/// What is left out of a limb set from outside is as a limb is made: reaching all the way.
impl Default for Limb {
    fn default() -> Self {
        Self { upper: 0, lower: 0, end: 0, target: None, weight: 1.0, bend: Vec3::ZERO }
    }
}

impl Limb {
    /// A limb by node names; `None` if any is missing.
    pub fn new(skeleton: &Skeleton, upper: &str, lower: &str, end: &str) -> Option<Self> {
        Some(Self {
            upper: skeleton.find(upper)?,
            lower: skeleton.find(lower)?,
            end: skeleton.find(end)?,
            target: None,
            weight: 1.0,
            bend: Vec3::ZERO,
        })
    }

    /// Reaches for `target` (world space), or lets go with `None`.
    pub fn reach(&mut self, target: Option<Vec3>) {
        self.target = target;
    }
}

/// Limbs that reach for targets. Changes of target and weight are eased over `ease` seconds.
/// Only the first 32 limbs reach.
#[derive(Clone, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.Reach", default)]
pub struct Reach {
    pub limbs: Vec<Limb>,
    pub ease: f32,
}

impl Default for Reach {
    fn default() -> Self {
        Self::new()
    }
}

/// The most limbs of one entity that reach.
pub const MOST_LIMBS: usize = 32;

/// How far one limb has eased onto its target, kept by the system rather than in the limb:
/// a `Reach` set again from outside (each frame, by a script that moves the target) goes on
/// easing from where it was.
#[derive(Clone, Copy)]
pub(super) struct Eased {
    bones: (usize, usize, usize),
    blend: f32,
    last: Vec3,
}

impl Component for Reach {}

impl Reach {
    pub fn new() -> Self {
        Self { limbs: Vec::new(), ease: 0.25 }
    }

    pub fn with_limb(mut self, limb: Option<Limb>) -> Self {
        self.limbs.extend(limb);
        self
    }

    /// Both arms of a 3ds Max biped- or Rocketbox-style rig (`L UpperArm`, `L Forearm`,
    /// `L Hand` under a prefix such as `"Bip01 "`), left then right.
    pub fn arms(skeleton: &Skeleton, prefix: &str) -> Self {
        let arm = |side: &str| Limb::new(skeleton, &format!("{prefix}{side} UpperArm"), &format!("{prefix}{side} Forearm"), &format!("{prefix}{side} Hand"));
        Self::new().with_limb(arm("L")).with_limb(arm("R"))
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn reach(
    time: Res<Time>,
    mut reachers: Query<(Entity, &Transform, Option<&GlobalTransform>, Option<&Parent>, Option<&crate::transform::Interpolate>, &mut Reach, &mut Animator)>,
    mut eased: Local<std::collections::HashMap<(Entity, usize), Eased>>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.1);
    let mut kept = std::collections::HashMap::with_capacity(eased.len());
    for (entity, transform, global, parent, interpolate, mut reach, mut animator) in &mut reachers {
        let reach = &mut *reach;
        let model = match (parent, global) {
            (Some(_), Some(global)) => global.0,
            // Drawn between its ticks, if it is.
            _ => crate::transform::Interpolate::drawn(transform, interpolate).matrix(),
        };
        let inverse = model.inverse();
        let rate = 1.0 - (-dt / reach.ease.max(1e-3) * 3.0).exp();
        let mut changed = false;
        let bones = animator.skeleton.rest.len();
        for (index, limb) in reach.limbs.iter().enumerate().take(MOST_LIMBS) {
            // Set from outside (an agent, a script), a limb may name bones the skeleton hasn't,
            // or say what is no number: such a limb reaches for nothing.
            if [limb.upper, limb.lower, limb.end].iter().any(|&bone| bone >= bones) {
                continue;
            }
            let target = limb.target.filter(|target| target.is_finite());
            let weight = if limb.weight.is_nan() { 0.0 } else { limb.weight.clamp(0.0, 1.0) };
            // Where it had eased to, if it is the same limb as before.
            let bones_of = (limb.upper, limb.lower, limb.end);
            let mut now = eased
                .get(&(entity, index))
                .copied()
                .filter(|before| before.bones == bones_of && before.blend.is_finite() && before.last.is_finite())
                .unwrap_or(Eased { bones: bones_of, blend: 0.0, last: Vec3::ZERO });
            let goal = if target.is_some() { weight } else { 0.0 };
            now.blend += (goal - now.blend) * rate;
            if let Some(t) = target {
                // Follow a moving target closely, but ease onto a new one.
                now.last = if now.blend < 0.02 { t } else { now.last.lerp(t, rate.max(0.5)) };
            }
            kept.insert((entity, index), now);
            if now.blend < 1e-3 {
                continue;
            }
            let g = animator.globals();
            let end = g[limb.end].w_axis.truncate();
            let elbow = g[limb.lower].w_axis.truncate();
            let want = end.lerp(inverse.transform_point3(now.last), now.blend);
            let bend = if limb.bend.is_finite() { limb.bend } else { Vec3::ZERO };
            let pole = elbow + (want - end) * 0.5 + inverse.transform_vector3(bend);
            if !want.is_finite() || !pole.is_finite() {
                continue;
            }
            animator.reach(limb.upper, limb.lower, limb.end, want, pole);
            changed = true;
        }
        if changed {
            animator.rebuild();
        }
    }
    // Those of limbs and entities gone are let go.
    *eased = kept;
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use glam::{Mat4, Quat};

    use super::*;
    use crate::ecs::{Schedule, World};

    #[test]
    fn a_hand_eases_onto_its_target_and_lets_go() {
        // A shoulder 1.5 m up with an arm hanging down; the figure stands at x = 2.
        let skeleton = Arc::new(Skeleton {
            names: vec!["root".into(), "Bip01 R UpperArm".into(), "Bip01 R Forearm".into(), "Bip01 R Hand".into()],
            parents: vec![None, Some(0), Some(1), Some(2)],
            rest: vec![
                (Vec3::Y * 1.5, Quat::IDENTITY, Vec3::ONE),
                (Vec3::new(-0.2, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
                (Vec3::new(0.0, -0.3, -0.01), Quat::IDENTITY, Vec3::ONE),
                (Vec3::new(0.0, -0.28, 0.01), Quat::IDENTITY, Vec3::ONE),
            ],
            order: vec![0, 1, 2, 3],
            joints: vec![0, 1, 2, 3],
            inverse_bind: vec![Mat4::IDENTITY; 4],
        });
        let mut world = World::new();
        world.insert_resource(Time::default());
        let mut reach = Reach::arms(&skeleton, "Bip01 ");
        assert_eq!(reach.limbs.len(), 1);
        let target = Vec3::new(1.6, 1.3, -0.35);
        reach.limbs[0].reach(Some(target));
        let e = world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), reach, Animator::new(skeleton.clone(), Vec::new())));
        let mut schedule = Schedule::default();
        schedule.add_systems((|mut a: Query<&mut Animator>| for mut a in &mut a { a.update(1.0 / 60.0) }, super::reach));
        schedule.initialize(&mut world);
        let hand = |world: &World| world.get::<Transform>(e).unwrap().matrix().transform_point3(world.get::<Animator>(e).unwrap().globals()[3].w_axis.truncate());
        let mut run = |world: &mut World, frames: usize| {
            for _ in 0..frames {
                world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
                schedule.run(world);
            }
        };
        run(&mut world, 2);
        assert!(hand(&world).distance(target) > 0.1, "should ease in, not snap");
        run(&mut world, 60);
        assert!(hand(&world).distance(target) < 0.01, "hand at {}", hand(&world));
        world.get_mut::<Reach>(e).unwrap().limbs[0].reach(None);
        run(&mut world, 60);
        assert!(hand(&world).distance(Vec3::new(1.8, 0.92, 0.0)) < 0.02, "should hang again, at {}", hand(&world));
    }

    fn arm() -> Arc<Skeleton> {
        arm_with_hand(Vec3::new(0.0, -0.28, 0.01))
    }

    /// The arm, with the hand this far below the forearm.
    fn arm_with_hand(hand: Vec3) -> Arc<Skeleton> {
        Arc::new(Skeleton {
            names: vec!["root".into(), "Bip01 R UpperArm".into(), "Bip01 R Forearm".into(), "Bip01 R Hand".into()],
            parents: vec![None, Some(0), Some(1), Some(2)],
            rest: vec![
                (Vec3::Y * 1.5, Quat::IDENTITY, Vec3::ONE),
                (Vec3::new(-0.2, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
                (Vec3::new(0.0, -0.3, -0.01), Quat::IDENTITY, Vec3::ONE),
                (hand, Quat::IDENTITY, Vec3::ONE),
            ],
            order: vec![0, 1, 2, 3],
            joints: vec![0, 1, 2, 3],
            inverse_bind: vec![Mat4::IDENTITY; 4],
        })
    }

    /// A reach set from outside (an agent, a script) may name bones the skeleton hasn't, or
    /// say what is no number: such limbs reach for nothing, and the pose stays numbers.
    #[test]
    fn a_reach_set_from_outside_reaches_for_nothing_it_cannot() {
        use crate::reflect::Reflect;
        let skeleton = arm();
        let mut world = World::new();
        world.insert_resource(Time::default());
        // As JSON gives it: a hand that isn't there.
        let named = crate::reflect::json::parse(r#"{"limbs": [{"upper": 1, "lower": 2, "end": 99, "target": [1.0, 1.0, 1.0], "weight": 1.0}]}"#).unwrap();
        let mut reach = Reach::from_value(&named).unwrap();
        // And what no JSON says, but a script might.
        let wild = |target: Vec3, weight: f32, bend: Vec3| Limb { upper: 1, lower: 2, end: 3, target: Some(target), weight, bend };
        reach.limbs.push(wild(Vec3::NAN, 1.0, Vec3::ZERO));
        reach.limbs.push(wild(Vec3::new(1.6, 1.3, -0.35), f32::NAN, Vec3::ZERO));
        reach.limbs.push(wild(Vec3::new(1.6, 1.3, -0.35), f32::INFINITY, Vec3::splat(f32::NAN)));
        reach.limbs.push(wild(Vec3::splat(f32::INFINITY), 1.0, Vec3::ZERO));
        let e = world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), reach, Animator::new(skeleton, Vec::new())));
        let mut schedule = Schedule::default();
        schedule.add_systems((|mut a: Query<&mut Animator>| for mut a in &mut a { a.update(1.0 / 60.0) }, super::reach));
        schedule.initialize(&mut world);
        for _ in 0..30 {
            world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
            schedule.run(&mut world);
        }
        let pose = &world.get::<Animator>(e).unwrap().pose;
        assert!(pose.iter().all(|(t, r, s)| t.is_finite() && r.is_finite() && s.is_finite()), "{pose:?}");
    }

    /// An animator is read by name (what it can play, its bones, what plays), and never set.
    #[test]
    fn an_animator_is_read_by_name_and_never_set() {
        use crate::reflect::{Reflect, Value};
        let walk = Arc::new(crate::render::AnimationClip { name: "Walk_Armature".into(), duration: 1.25, channels: Vec::new() });
        let animator = Animator::new(arm(), vec![walk]);
        let seen = animator.to_value();
        assert_eq!(seen.get_path("clips.0.name"), Some(&Value::Text("Walk_Armature".into())));
        assert_eq!(seen.get_path("bones.3"), Some(&Value::Text("Bip01 R Hand".into())));
        assert_eq!(seen.field("playing"), Some(&Value::Text("Walk_Armature".into())), "its own name, which names it alone");
        // Idle and Idle_2: the second, playing, reads as itself, not as the first.
        let idle = |name: &str| Arc::new(crate::render::AnimationClip { name: name.into(), duration: 1.0, channels: Vec::new() });
        let mut both = Animator::new(arm(), vec![idle("Idle"), idle("Idle_2")]);
        both.play("Idle_2", 0.0, 0.0);
        let read = both.to_value();
        let Some(Value::Text(name)) = read.field("playing") else { panic!("{read:?}") };
        assert_eq!(both.clip(name), Some(1));
        assert!(Animator::from_value(&seen).is_err());
        // With no clips at all, nothing plays (it used to fall over).
        assert_eq!(Animator::new(arm(), Vec::new()).to_value().field("playing"), Some(&Value::Text(String::new())));
    }

    /// Runs the reach (and the clip under it) for `frames` frames of a sixtieth, setting the
    /// reach from `each` first, if given, as a script does each frame.
    fn run_reach(world: &mut World, frames: usize, each: Option<&dyn Fn(&mut World)>) {
        let mut schedule = Schedule::default();
        schedule.add_systems((|mut a: Query<&mut Animator>| for mut a in &mut a { a.update(1.0 / 60.0) }, super::reach));
        schedule.initialize(world);
        for _ in 0..frames {
            if let Some(each) = each {
                each(world);
            }
            world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.0 / 60.0));
            schedule.run(world);
        }
    }

    /// A reach set again by name every frame, as a script moving its target does, gets there:
    /// how far it has eased is kept by the system, not lost with each set.
    #[test]
    fn a_reach_set_again_each_frame_gets_there() {
        use crate::reflect::Reflect;
        let mut world = World::new();
        world.insert_resource(Time::default());
        let target = Vec3::new(1.6, 1.3, -0.35);
        let set = Reach::arms(&arm(), "Bip01 ");
        let e = world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), set, Animator::new(arm(), Vec::new())));
        let each = move |world: &mut World| {
            let mut value = world.get::<Reach>(e).unwrap().to_value();
            if let Some(crate::reflect::Value::List(limbs)) = value.field_mut("limbs") {
                if let Some(slot) = limbs[0].field_mut("target") {
                    *slot = Some(target).to_value();
                }
            }
            world.insert(e, Reach::from_value(&value).unwrap());
        };
        run_reach(&mut world, 90, Some(&each));
        let hand = world.get::<Transform>(e).unwrap().matrix().transform_point3(world.get::<Animator>(e).unwrap().globals()[3].w_axis.truncate());
        assert!(hand.distance(target) < 0.01, "hand at {hand}");
    }

    /// What JSON leaves out of a limb or a reach is as one is made: reaching all the way,
    /// easing over a quarter of a second.
    #[test]
    fn what_is_left_out_is_as_a_reach_is_made() {
        use crate::reflect::Reflect;
        let read = Reach::from_value(&crate::reflect::json::parse(r#"{"limbs": [{"upper": 1, "lower": 2, "end": 3, "target": [1.0, 1.0, 1.0]}]}"#).unwrap()).unwrap();
        assert_eq!((read.limbs[0].weight, read.ease), (1.0, 0.25));
    }

    /// Bones too short to tell their lengths apart, and targets too far off to measure, bend
    /// the limb without falling over, and the far target is reached for the way it is.
    #[test]
    fn short_bones_and_far_targets_are_reached_for() {
        let mut animator = Animator::new(arm_with_hand(Vec3::new(0.0, -1e-5, 0.0)), Vec::new());
        animator.reach(1, 2, 3, Vec3::new(1.0, 1.0, 1.0), Vec3::Z);
        assert!(animator.pose.iter().all(|(t, r, s)| t.is_finite() && r.is_finite() && s.is_finite()));
        let mut animator = Animator::new(arm(), Vec::new());
        animator.reach(1, 2, 3, Vec3::new(1e30, 1.5, 0.0), Vec3::Z);
        let g = animator.globals();
        let way = (g[3].w_axis.truncate() - g[1].w_axis.truncate()).normalize();
        assert!(way.x > 0.9, "toward the target, not down: {way}");
    }

    /// Only so many limbs reach, however many are said.
    #[test]
    fn only_so_many_limbs_reach() {
        let mut world = World::new();
        world.insert_resource(Time::default());
        let mut reach = Reach::new();
        reach.limbs = vec![Limb { upper: 1, lower: 2, end: 3, target: Some(Vec3::new(1.6, 1.3, -0.35)), ..Default::default() }; 5_000];
        world.spawn((Transform::IDENTITY, reach, Animator::new(arm(), Vec::new())));
        let started = std::time::Instant::now();
        run_reach(&mut world, 5, None);
        assert!(started.elapsed() < Duration::from_millis(250), "{:?}", started.elapsed());
    }
}
