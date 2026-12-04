//! Retargeting: a clip made for one skeleton played on another, matched bone to bone by name.
//!
//! Each bone of the skeleton played on is turned, in the model's space, as the bone of the
//! same name is turned from where it rests in the clip's own skeleton: so two rigs whose
//! bones point their own axes different ways, or sit under an armature node turned and
//! scaled, still take the same pose, provided they rest in the same pose (both standing in a
//! T, say). The hips (the highest bone the clip moves from place to place) go as far as the
//! clip's do, scaled by how much higher or lower they rest; every other bone keeps its own
//! length.
//!
//! Names are matched without their case, without anything up to a `:` (`mixamorig:Hips` is
//! `Hips`) and without what isn't a letter or a digit (`Left_Arm` is `LeftArm`).

use glam::Mat4;

use super::animation::{AnimationClip, Channel, Property, Skeleton};

/// The most keys a clip retargeted has, on each bone it moves: past this it is sampled
/// evenly instead of at every key the clip had.
const MOST_KEYS: usize = 1024;
/// Bones times keys, at most, worked through for one clip: a file with very many of each is
/// sampled more sparsely rather than holding the game up.
const MOST_WORK: usize = 4_000_000;

/// A bone's name as it is matched: see the module.
pub fn bone_key(name: &str) -> String {
    let name = name.rsplit(':').next().unwrap_or(name);
    let key: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match key.strip_prefix("mixamorig") {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => key,
    }
}

impl AnimationClip {
    /// This clip, made for the skeleton `from`, as it plays on `to`. Bones of `to` with no
    /// bone of the same name in `from` are left as they rest. See the module.
    pub fn retargeted(&self, from: &Skeleton, to: &Skeleton) -> AnimationClip {
        let mut keys = std::collections::HashMap::new();
        for (node, name) in from.names.iter().enumerate() {
            keys.entry(bone_key(name)).or_insert(node);
        }
        // Each bone of `to` and the bone of `from` it follows.
        let source: Vec<Option<usize>> = to.names.iter().map(|name| keys.get(&bone_key(name)).copied().filter(|_| !name.is_empty())).collect();
        let count = from.names.len().min(from.parents.len()).min(from.rest.len());
        let animated = |node: usize| self.channels.iter().any(|channel| channel.node == node);
        // Those of `from` the clip turns or moves, with any above.
        let moved: Vec<bool> = (0..count)
            .map(|node| {
                let mut at = Some(node);
                for _ in 0..=count {
                    match at {
                        Some(bone) if animated(bone) => return true,
                        Some(bone) => at = from.parents.get(bone).copied().flatten(),
                        None => return false,
                    }
                }
                false
            })
            .collect();
        let follows = |node: usize| source.get(node).copied().flatten().filter(|&from| moved.get(from).copied().unwrap_or(false));
        let turned: Vec<usize> = (0..to.names.len().min(to.rest.len())).filter(|&node| follows(node).is_some()).collect();
        // The hips: the highest bone the clip moves from place to place that `to` has.
        let depth = |skeleton: &Skeleton, mut node: usize| {
            let mut depth = 0;
            while let Some(parent) = skeleton.parents.get(node).copied().flatten() {
                node = parent;
                depth += 1;
                if depth > skeleton.parents.len() {
                    break;
                }
            }
            depth
        };
        let hips = turned
            .iter()
            .copied()
            .filter(|&node| follows(node).is_some_and(|from| self.channels.iter().any(|c| c.node == from && c.property == Property::Translation)))
            .min_by_key(|&node| depth(to, node));
        if turned.is_empty() {
            return AnimationClip { name: self.name.clone(), duration: self.duration, channels: Vec::new() };
        }

        let times = self.key_times(count + to.names.len());
        let from_rest = from.globals(&from.rest);
        let to_rest = to.globals(&to.rest);
        let rotation = |m: &Mat4| m.to_scale_rotation_translation().1;
        let position = |m: &Mat4| m.w_axis.truncate();
        // How much bigger `to` is, by how high the hips rest.
        let scale = hips
            .and_then(|hips| {
                let (a, b) = (position(&from_rest[follows(hips)?]).y, position(&to_rest[hips]).y);
                (a.abs() > 1e-4 && b.abs() > 1e-4 && (b / a).is_finite()).then_some(b / a)
            })
            .unwrap_or(1.0);

        let mut values: Vec<Vec<[f32; 4]>> = vec![Vec::with_capacity(times.len()); turned.len()];
        let mut travel: Vec<[f32; 4]> = Vec::with_capacity(times.len());
        let mut pose = from.rest.clone();
        for &time in &times {
            pose.clone_from(&from.rest);
            self.sample(time, &mut pose);
            let now = from.globals(&pose);
            // Down through `to`, parents first, each bone as its own follows.
            let mut placed = to.rest.clone();
            let mut globals = vec![Mat4::IDENTITY; to.names.len()];
            for &node in &to.order {
                let Some(&rest) = to.rest.get(node) else { continue };
                let parent = to.parents.get(node).copied().flatten().and_then(|parent| globals.get(parent).copied()).unwrap_or(Mat4::IDENTITY);
                let mut local = rest;
                if let Some(bone) = follows(node) {
                    let want = rotation(&now[bone]) * rotation(&from_rest[bone]).inverse() * rotation(&to_rest[node]);
                    local.1 = (rotation(&parent).inverse() * want).normalize();
                    if Some(node) == hips {
                        let at = position(&to_rest[node]) + (position(&now[bone]) - position(&from_rest[bone])) * scale;
                        let inverse = parent.inverse();
                        if inverse.is_finite() {
                            local.0 = inverse.transform_point3(at);
                        }
                    }
                }
                placed[node] = local;
                globals[node] = parent * Mat4::from_scale_rotation_translation(local.2, local.1, local.0);
            }
            for (values, &node) in values.iter_mut().zip(&turned) {
                values.push(placed[node].1.to_array());
            }
            if let Some(hips) = hips {
                let t = placed[hips].0;
                travel.push([t.x, t.y, t.z, 0.0]);
            }
        }
        let mut channels: Vec<Channel> = turned
            .iter()
            .zip(values)
            .map(|(&node, values)| Channel { node, property: Property::Rotation, times: times.clone(), values, step: false })
            .collect();
        if let Some(hips) = hips {
            channels.push(Channel { node: hips, property: Property::Translation, times: times.clone(), values: travel, step: false });
        }
        AnimationClip { name: self.name.clone(), duration: self.duration, channels }
    }

    /// When to sample the clip, retargeting it to `bones` bones: at every key it has (within
    /// bounds), or evenly if that is too many.
    fn key_times(&self, bones: usize) -> Vec<f32> {
        let duration = if self.duration.is_finite() { self.duration.max(0.0) } else { 0.0 };
        let most = MOST_KEYS.min(MOST_WORK / bones.max(1)).max(2);
        let mut times: Vec<f32> = self.channels.iter().flat_map(|channel| channel.times.iter().copied()).filter(|t| t.is_finite() && (0.0..=duration).contains(t)).collect();
        times.sort_by(f32::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
        if times.len() > most || times.is_empty() {
            let last = (most - 1) as f32;
            times = (0..most).map(|i| duration * i as f32 / last).collect();
        }
        // Just short of the end, which the clip would read as its start again.
        if let Some(end) = times.last_mut() {
            if *end >= duration && duration > 0.0 {
                *end = duration * (1.0 - 1e-5);
            }
        }
        times
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    use glam::{Quat, Vec3};

    use super::*;

    fn skeleton(names: &[&str], parents: &[Option<usize>], rest: &[(Vec3, Quat, Vec3)]) -> Skeleton {
        Skeleton {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            parents: parents.to_vec(),
            rest: rest.to_vec(),
            order: (0..names.len()).collect(),
            joints: Vec::new(),
            inverse_bind: Vec::new(),
        }
    }

    /// A rig standing up: hips 1 high, a spine above, an arm out to the side.
    fn mixamo() -> Skeleton {
        let still = |t: Vec3| (t, Quat::IDENTITY, Vec3::ONE);
        skeleton(
            &["mixamorig:Hips", "mixamorig:Spine", "mixamorig:LeftArm"],
            &[None, Some(0), Some(1)],
            &[still(Vec3::Y), still(Vec3::Y * 0.5), still(Vec3::X * 0.3)],
        )
    }

    /// The same rig as Blender makes it, twice the size: under an armature turned to stand
    /// up and scaled a hundredth, and with each bone's own axes pointing other ways.
    fn blender() -> Skeleton {
        let armature = (Vec3::ZERO, Quat::from_rotation_x(-FRAC_PI_2), Vec3::splat(0.01));
        // In the armature's space z is up: the hips 200 up.
        let hips = (Vec3::new(0.0, 0.0, 200.0), Quat::from_rotation_z(FRAC_PI_2), Vec3::ONE);
        let spine = (Vec3::new(0.0, 0.0, 100.0), Quat::from_rotation_y(0.7), Vec3::ONE);
        let arm = (Vec3::new(30.0, 0.0, 0.0), Quat::from_rotation_x(-1.1), Vec3::ONE);
        skeleton(&["Armature", "Hips", "Spine", "Left_Arm", "Tail"], &[None, Some(0), Some(1), Some(2), Some(1)], &[armature, hips, spine, arm, (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)])
    }

    fn channel(node: usize, property: Property, values: Vec<[f32; 4]>) -> Channel {
        let times = (0..values.len()).map(|i| i as f32 / (values.len() - 1).max(1) as f32).collect();
        Channel { node, property, times, values, step: false }
    }

    /// A second of the spine bending an eighth about z, the arm turning a quarter about y,
    /// and the hips going 3 forward.
    fn bend() -> AnimationClip {
        let q = |q: Quat| q.to_array();
        AnimationClip {
            name: "Bend".into(),
            duration: 1.0,
            channels: vec![
                channel(1, Property::Rotation, vec![q(Quat::IDENTITY), q(Quat::from_rotation_z(FRAC_PI_4))]),
                channel(2, Property::Rotation, vec![q(Quat::IDENTITY), q(Quat::from_rotation_y(FRAC_PI_2))]),
                channel(0, Property::Translation, vec![[0.0, 1.0, 0.0, 0.0], [0.0, 1.0, 3.0, 0.0]]),
            ],
        }
    }

    fn globals_at(clip: &AnimationClip, skeleton: &Skeleton, time: f32) -> Vec<Mat4> {
        let mut pose = skeleton.rest.clone();
        clip.sample(time, &mut pose);
        skeleton.globals(&pose)
    }

    fn turn(m: &Mat4) -> Quat {
        m.to_scale_rotation_translation().1
    }

    #[test]
    fn bones_are_matched_by_name_whatever_their_spelling() {
        assert_eq!(bone_key("mixamorig:LeftArm"), "leftarm");
        assert_eq!(bone_key("Left_Arm"), "leftarm");
        assert_eq!(bone_key("left arm"), "leftarm");
        assert_eq!(bone_key("mixamorigLeftArm"), "leftarm");
        assert_eq!(bone_key("Bip01 L Thigh"), "bip01lthigh");
        assert_eq!(bone_key("mixamorig"), "mixamorig");
    }

    /// Each bone of the other rig turns in the model's space as its namesake does, however its
    /// own axes point; the bone without a namesake rests.
    #[test]
    fn a_clip_takes_the_same_pose_on_another_rig() {
        let (from, to) = (mixamo(), blender());
        let clip = bend();
        let played = clip.retargeted(&from, &to);
        let (from_rest, to_rest) = (from.globals(&from.rest), to.globals(&to.rest));
        for time in [0.0, 0.3, 0.5, 0.99] {
            let (theirs, ours) = (globals_at(&clip, &from, time), globals_at(&played, &to, time));
            for (bone, namesake) in [(1, 0), (2, 1), (3, 2)] {
                let want = turn(&theirs[namesake]) * turn(&from_rest[namesake]).inverse();
                let got = turn(&ours[bone]) * turn(&to_rest[bone]).inverse();
                assert!(got.angle_between(want) < 1e-3, "bone {bone} at {time}: turned {got:?}, not {want:?}");
            }
            let tail = |globals: &[Mat4]| globals[1].inverse() * globals[4];
            assert!(tail(&ours).abs_diff_eq(tail(&to_rest), 1e-4), "the tail has no namesake, and rests on the hips");
        }
        assert!(played.channels.iter().all(|channel| channel.node != 0 && channel.node != 4), "the armature and the tail are not moved");
    }

    /// The hips go as far as the clip's, times how much higher they rest; the other bones
    /// keep their own lengths.
    #[test]
    fn the_hips_travel_as_far_as_the_rig_is_big() {
        let (from, to) = (mixamo(), blender());
        let played = bend().retargeted(&from, &to);
        let at = |time: f32| globals_at(&played, &to, time)[1].w_axis.truncate();
        let went = at(0.99) - at(0.0);
        assert!((went - Vec3::new(0.0, 0.0, 6.0 * 0.99)).length() < 1e-2, "{went}");
        assert!((at(0.0).y - 2.0).abs() < 1e-3, "{}", at(0.0));
        // The spine stays 1 above the hips, as long as this rig's is.
        let globals = globals_at(&played, &to, 0.5);
        let spine = globals[2].w_axis.truncate() - globals[1].w_axis.truncate();
        assert!((spine.length() - 1.0).abs() < 1e-3, "{spine}");
    }

    /// Played on the skeleton it was made for, a clip retargeted is the clip.
    #[test]
    fn a_clip_retargeted_to_its_own_rig_is_unchanged() {
        let from = mixamo();
        let clip = bend();
        let played = clip.retargeted(&from, &from);
        for time in [0.0, 0.25, 0.5, 0.75] {
            let (theirs, ours) = (globals_at(&clip, &from, time), globals_at(&played, &from, time));
            for (a, b) in theirs.iter().zip(&ours) {
                assert!(a.abs_diff_eq(*b, 1e-4), "at {time}: {a} and {b}");
            }
        }
    }

    /// No bone in common: nothing is moved. A clip of very many keys, or keys that are no
    /// numbers, or no length, is sampled within bounds.
    #[test]
    fn clips_with_nothing_in_common_or_too_much_are_made_within_bounds() {
        let (from, to) = (mixamo(), blender());
        let other = skeleton(&["Wing"], &[None], &[(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)]);
        assert!(bend().retargeted(&from, &other).channels.is_empty());
        let keys = 1_000_000;
        let mut many = bend();
        many.channels[0].times = (0..keys).map(|i| i as f32 / keys as f32).collect();
        many.channels[0].values = vec![Quat::IDENTITY.to_array(); keys];
        many.channels[1].times[0] = f32::NAN;
        let played = many.retargeted(&from, &to);
        assert!(played.channels.iter().all(|channel| channel.times.len() <= MOST_KEYS && channel.times.iter().all(|t| t.is_finite())));
        for duration in [f32::NAN, 0.0, -1.0, f32::INFINITY] {
            let mut odd = bend();
            odd.duration = duration;
            let played = odd.retargeted(&from, &to);
            assert!(played.channels.iter().all(|channel| channel.times.iter().all(|t| t.is_finite()) && channel.values.iter().flatten().all(|v| v.is_finite())), "{duration}");
        }
    }

    /// Two people of the Paris models, from the same kind of rig and differently built: the
    /// one's run played by the other takes the same pose, and on its own rig it is unchanged.
    #[test]
    fn a_run_is_played_by_someone_who_has_none() {
        let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("res/paris/models");
        let mut server = crate::asset_server::AssetServer::new(&models);
        let (mut meshes, mut images) = (crate::assets::Assets::default(), crate::assets::Assets::default());
        let boy = server.load_gltf("boy1.glb", &mut meshes, &mut images).unwrap();
        let citizen = server.load_gltf("citizen.glb", &mut meshes, &mut images).unwrap();
        let run = boy.clips.iter().find(|clip| clip.name == "run").unwrap();
        assert!(citizen.clips.iter().all(|clip| clip.name != "run"));
        let skeleton = citizen.skeleton.as_ref().unwrap();
        let played = run.retargeted(&boy.nodes, skeleton);
        assert!(!played.channels.is_empty());
        let (from_rest, to_rest) = (boy.nodes.globals(&boy.nodes.rest), skeleton.globals(&skeleton.rest));
        let thigh = |skeleton: &Skeleton| skeleton.find("Bip01 L Thigh").unwrap();
        for time in [0.1, run.duration * 0.5] {
            let (theirs, ours) = (globals_at(run, &boy.nodes, time), globals_at(&played, skeleton, time));
            let (a, b) = (thigh(&boy.nodes), thigh(skeleton));
            let want = turn(&theirs[a]) * turn(&from_rest[a]).inverse();
            let got = turn(&ours[b]) * turn(&to_rest[b]).inverse();
            assert!(got.angle_between(want) < 1e-2, "the thigh at {time}");
        }
        let again = run.retargeted(&boy.nodes, &boy.nodes);
        for time in [0.1, run.duration * 0.5] {
            let (theirs, ours) = (globals_at(run, &boy.nodes, time), globals_at(&again, &boy.nodes, time));
            for (a, b) in theirs.iter().zip(&ours) {
                assert!(a.abs_diff_eq(*b, 1e-2), "at {time}: {a} and {b}");
            }
        }
    }
}
