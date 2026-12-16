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
//! `Hips`) and without what isn't a letter or a digit (`Left_Arm` is `LeftArm`). A name with
//! no letter or digit at all matches nothing.
//!
//! Rigs whose names differ more than in spelling (`pelvis` and `Hips`, `upperarm_l` and
//! `LeftArm`) are matched by a map of bones ([`BoneMatch`]): each pair says which bone of the
//! clip's skeleton a bone of the one played on follows, before names are matched; a bone
//! mapped to no name rests, and one mapped to a bone the clip's skeleton hasn't is matched by
//! its own name. Names in the map are matched as names are, whatever their spelling.

use glam::{Mat4, Quat};

use super::animation::{AnimationClip, Channel, Property, Skeleton};

/// The most keys a clip retargeted has, on each bone it moves: past this it is sampled
/// evenly instead of at every key the clip had.
const MOST_KEYS: usize = 1024;
/// Bones times keys, at most, worked through for one clip: a file with very many of each is
/// sampled more sparsely rather than holding the game up.
pub(crate) const MOST_WORK: usize = 4_000_000;

/// The most pairs of a map of bones that are looked at.
pub const MOST_MATCHES: usize = 1024;

/// One pair of a map of bones: the bone of the clips' skeleton (`from`) that a bone of the
/// skeleton they are played on (`to`) follows. Empty `from`: that bone rests.
#[derive(Clone, Debug, Default, PartialEq, Eq, crate::reflect::Reflect)]
#[reflect(name = "mira.BoneMatch", default)]
pub struct BoneMatch {
    pub from: String,
    pub to: String,
}

impl BoneMatch {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self { from: from.into(), to: to.into() }
    }
}

/// Each bone of `to`, and the bone of `from` it follows when `from`'s clips are played on it:
/// as the map says where `from` has the bone it names (a map is for every file a model plays,
/// and one made for another rig names bones this one hasn't), or by name; mapped to no name,
/// none. A bone that follows none rests.
pub fn followed(from: &Skeleton, to: &Skeleton, map: &[BoneMatch]) -> Vec<Option<usize>> {
    let mut keys = std::collections::HashMap::new();
    for (node, name) in from.names.iter().enumerate() {
        let key = bone_key(name);
        if !key.is_empty() {
            keys.entry(key).or_insert(node);
        }
    }
    // The map, by the bones of `to` (the first pair for a bone is it).
    let mut mapped: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for pair in map.iter().take(MOST_MATCHES) {
        let key = bone_key(&pair.to);
        if !key.is_empty() {
            mapped.entry(key).or_insert_with(|| bone_key(&pair.from));
        }
    }
    to.names
        .iter()
        .map(|name| {
            let key = bone_key(name);
            match mapped.get(&key) {
                Some(follows) if follows.is_empty() => None,
                Some(follows) => keys.get(follows).or_else(|| keys.get(&key)).copied(),
                None => keys.get(&key).copied(),
            }
        })
        .collect()
}

/// A bone's name as it is matched: see the module.
pub fn bone_key(name: &str) -> String {
    let name = name.rsplit(':').next().unwrap_or(name);
    let key: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    match key.strip_prefix("mixamorig") {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => key,
    }
}

impl AnimationClip {
    /// This clip, made for the skeleton `from`, as it plays on `to`. Bones of `to` with no
    /// bone of the same name in `from` are left as they rest. See the module.
    pub fn retargeted(&self, from: &Skeleton, to: &Skeleton) -> AnimationClip {
        self.retargeted_by(from, to, &[])
    }

    /// As [`retargeted`](Self::retargeted), with a map of bones matched before names are: see
    /// the module.
    pub fn retargeted_by(&self, from: &Skeleton, to: &Skeleton, map: &[BoneMatch]) -> AnimationClip {
        let mut work = MOST_WORK;
        self.retargeted_within(from, to, map, &mut work).unwrap_or_else(|| AnimationClip { name: self.name.clone(), duration: self.duration, channels: Vec::new() })
    }

    /// As [`retargeted_by`](Self::retargeted_by), doing at most `work` (bones times keys, taken
    /// off it): sampled more sparsely to keep within it, and not at all (`None`) if that would
    /// be fewer than two keys.
    pub(crate) fn retargeted_within(&self, from: &Skeleton, to: &Skeleton, map: &[BoneMatch], work: &mut usize) -> Option<AnimationClip> {
        let source = followed(from, to, map);
        let count = from.names.len().min(from.parents.len()).min(from.rest.len());
        // Which bones of `from` the clip turns or moves, and moves from place to place.
        let (mut animated, mut translated) = (vec![false; count], vec![false; count]);
        for channel in &self.channels {
            if channel.node < count {
                animated[channel.node] = true;
                translated[channel.node] |= channel.property == Property::Translation;
            }
        }
        // Those it moves, with any above: parents first, down through `order`.
        let mut moved = vec![false; count];
        for &node in from.order.iter().filter(|&&node| node < count) {
            let above = from.parents.get(node).copied().flatten().is_some_and(|parent| moved.get(parent).copied().unwrap_or(false));
            moved[node] = animated[node] || above;
        }
        let follows = |node: usize| source.get(node).copied().flatten().filter(|&from| moved.get(from).copied().unwrap_or(false));
        let bones = to.names.len().min(to.rest.len()).min(to.parents.len());
        let turned: Vec<usize> = (0..bones).filter(|&node| follows(node).is_some()).collect();
        if turned.is_empty() {
            return Some(AnimationClip { name: self.name.clone(), duration: self.duration, channels: Vec::new() });
        }
        // The hips: the highest bone the clip moves from place to place that `to` has.
        let mut depth = vec![0_usize; bones];
        for &node in to.order.iter().filter(|&&node| node < bones) {
            depth[node] = to.parents.get(node).copied().flatten().and_then(|parent| depth.get(parent)).map_or(0, |above| above + 1);
        }
        let hips = turned.iter().copied().filter(|&node| follows(node).is_some_and(|from| translated[from])).min_by_key(|&node| depth[node]);

        // As many keys as the work left allows.
        let size = count + to.names.len();
        let most = MOST_KEYS.min(MOST_WORK.min(*work) / size.max(1));
        if most < 2 {
            *work = 0;
            return None;
        }
        let times = self.key_times(most);
        *work = work.saturating_sub(times.len() * size);
        let from_rest = from.globals(&from.rest);
        let to_rest = to.globals(&to.rest);
        // A bone scaled to nothing has no turn of its own: it is taken as unturned.
        let rotation = |m: &Mat4| Some(m.to_scale_rotation_translation().1).filter(|r| r.is_finite()).unwrap_or(Quat::IDENTITY);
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
                    let turn = (rotation(&parent).inverse() * want).normalize();
                    if turn.is_finite() {
                        local.1 = turn;
                    }
                    if Some(node) == hips {
                        let at = position(&to_rest[node]) + (position(&now[bone]) - position(&from_rest[bone])) * scale;
                        let inverse = parent.inverse();
                        let at = inverse.transform_point3(at);
                        if inverse.is_finite() && at.is_finite() {
                            local.0 = at;
                        }
                    }
                }
                if let Some(slot) = placed.get_mut(node) {
                    *slot = local;
                }
                if let Some(slot) = globals.get_mut(node) {
                    *slot = parent * Mat4::from_scale_rotation_translation(local.2, local.1, local.0);
                }
            }
            for (values, &node) in values.iter_mut().zip(&turned) {
                values.push(placed[node].1.to_array());
            }
            if let Some(hips) = hips {
                let t = placed[hips].0;
                travel.push([t.x, t.y, t.z, 0.0]);
            }
        }
        // A clip that only steps from pose to pose still does.
        let step = !self.channels.is_empty() && self.channels.iter().all(|channel| channel.step);
        let mut channels: Vec<Channel> = turned
            .iter()
            .zip(values)
            .map(|(&node, values)| Channel { node, property: Property::Rotation, times: times.clone(), values, step })
            .collect();
        if let Some(hips) = hips {
            channels.push(Channel { node: hips, property: Property::Translation, times: times.clone(), values: travel, step });
        }
        Some(AnimationClip { name: self.name.clone(), duration: self.duration, channels })
    }

    /// When to sample the clip: at every key it has (within bounds), or evenly at `most` if
    /// that is too many.
    fn key_times(&self, most: usize) -> Vec<f32> {
        let duration = if self.duration.is_finite() { self.duration.max(0.0) } else { 0.0 };
        let most = most.max(2);
        let mut times: Vec<f32> = self.channels.iter().flat_map(|channel| channel.times.iter().copied()).filter(|t| t.is_finite() && (0.0..=duration).contains(t)).collect();
        times.sort_by(f32::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
        if times.len() > most || times.is_empty() {
            let last = (most - 1) as f32;
            times = (0..most).map(|i| duration * i as f32 / last).collect();
        }
        // Just short of the end, which the clip would read as its start again; a key already
        // there or after is not kept, so they stay in order.
        if duration > 0.0 && times.last().is_some_and(|&end| end >= duration) {
            let end = duration * (1.0 - 1e-5);
            times.pop();
            if times.last().is_none_or(|&before| before < end) {
                times.push(end);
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

    /// A rig whose names differ more than in spelling, as Unreal's do from Mixamo's.
    fn unreal() -> Skeleton {
        let still = |t: Vec3| (t, Quat::IDENTITY, Vec3::ONE);
        skeleton(&["root", "pelvis", "spine_01", "upperarm_l"], &[None, Some(0), Some(1), Some(2)], &[still(Vec3::ZERO), still(Vec3::Y), still(Vec3::Y * 0.5), still(Vec3::X * 0.3)])
    }

    /// Bones whose names differ are matched by a map, before names are; one mapped to no
    /// name rests even with a namesake; the map's names are matched whatever their spelling,
    /// the first pair for a bone is it, and only so many pairs are looked at.
    #[test]
    fn bones_whose_names_differ_are_matched_by_a_map() {
        let (from, to) = (mixamo(), unreal());
        let clip = bend();
        assert!(clip.retargeted(&from, &to).channels.is_empty(), "by name, nothing in common");
        let map = [BoneMatch::new("Hips", "pelvis"), BoneMatch::new("mixamorig:Spine", "Spine_01"), BoneMatch::new("left arm", "upperarm_l"), BoneMatch::new("Spine", "upperarm_l")];
        let played = clip.retargeted_by(&from, &to, &map);
        let (from_rest, to_rest) = (from.globals(&from.rest), to.globals(&to.rest));
        for time in [0.0, 0.5, 0.99] {
            let (theirs, ours) = (globals_at(&clip, &from, time), globals_at(&played, &to, time));
            for (bone, follows) in [(1, 0), (2, 1), (3, 2)] {
                let want = turn(&theirs[follows]) * turn(&from_rest[follows]).inverse();
                let got = turn(&ours[bone]) * turn(&to_rest[bone]).inverse();
                assert!(got.angle_between(want) < 1e-3, "bone {bone} at {time}");
            }
        }
        assert!(played.channels.iter().any(|channel| channel.node == 1 && channel.property == Property::Translation), "the pelvis travels as the hips do");
        // Mapped to no name: rests, though Blender's spine is the spine's namesake.
        let resting = clip.retargeted_by(&from, &blender(), &[BoneMatch::new("", "Spine")]);
        assert!(resting.channels.iter().all(|channel| channel.node != 2), "the spine rests");
        assert!(resting.channels.iter().any(|channel| channel.node == 3), "the arm still follows its namesake");
        // A map made for another rig, where this skeleton hasn't the bone it names: matched by
        // name as before (a model's map is for every file it plays; this file's are its own).
        let mut theirs = bend();
        let ue = unreal();
        theirs.channels[2].node = 1;
        let own = theirs.retargeted_by(&ue, &ue, &[BoneMatch::new("Hips", "pelvis")]);
        assert!(own.channels.iter().any(|channel| channel.node == 1 && channel.property == Property::Translation), "the pelvis still travels");
        // Pairs past the most looked at are not.
        let mut long: Vec<BoneMatch> = (0..MOST_MATCHES).map(|at| BoneMatch::new("x", format!("nothing{at}"))).collect();
        long.push(BoneMatch::new("Hips", "pelvis"));
        assert!(clip.retargeted_by(&from, &to, &long).channels.is_empty());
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

    fn finite(clip: &AnimationClip) -> bool {
        clip.channels.iter().all(|channel| channel.values.iter().flatten().all(|v| v.is_finite()) && channel.times.iter().all(|t| t.is_finite()))
    }

    /// A bone scaled to nothing (resting so, in either rig, or keyed so for a moment, as a
    /// prop is hidden) turns no bone's rotation to no number.
    #[test]
    fn a_bone_scaled_to_nothing_leaves_every_turn_a_number() {
        let rig = |spine: Vec3| {
            let mut rig = mixamo();
            rig.rest[1].2 = spine;
            rig
        };
        assert!(finite(&bend().retargeted(&rig(Vec3::ONE), &rig(Vec3::ZERO))));
        assert!(finite(&bend().retargeted(&rig(Vec3::ZERO), &rig(Vec3::ONE))));
        let mut hidden = bend();
        hidden.channels.push(Channel { node: 1, property: Property::Scale, times: vec![0.0, 0.5, 1.0], values: vec![[1.0; 4], [0.0; 4], [1.0; 4]], step: false });
        let played = hidden.retargeted(&mixamo(), &blender());
        assert!(finite(&played) && !played.channels.is_empty());
    }

    /// Names in any script are matched as they are spelt; a name of no letters or digits
    /// (none at all, say) matches nothing, not every other such name.
    #[test]
    fn names_of_no_letters_match_nothing() {
        assert_eq!(bone_key("左腕"), "左腕");
        assert_eq!(bone_key("Épaule_G"), "épauleg");
        let still = (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
        let from = skeleton(&["", "Hips", "--"], &[None, Some(0), Some(1)], &[still; 3]);
        let to = skeleton(&["センター", "上半身", "__", ""], &[None, Some(0), Some(1), Some(2)], &[still; 4]);
        let clip = AnimationClip {
            name: "Turn".into(),
            duration: 1.0,
            channels: vec![
                channel(0, Property::Rotation, vec![Quat::IDENTITY.to_array(), Quat::from_rotation_y(1.0).to_array()]),
                channel(2, Property::Rotation, vec![Quat::IDENTITY.to_array(), Quat::from_rotation_y(1.0).to_array()]),
            ],
        };
        assert!(clip.retargeted(&from, &to).channels.is_empty());
        // The same names in both rigs, in any script, are matched.
        let rig = skeleton(&["センター", "左腕"], &[None, Some(0)], &[still; 2]);
        assert_eq!(clip.retargeted(&rig, &rig).channels.len(), 2);
    }

    /// A clip that steps from pose to pose steps still, rather than being smoothed between.
    #[test]
    fn a_clip_that_steps_still_steps() {
        let mut clip = bend();
        clip.channels.truncate(1);
        clip.channels[0] = Channel {
            node: 1,
            property: Property::Rotation,
            times: vec![0.0, 0.5, 1.0],
            values: vec![Quat::IDENTITY.to_array(), Quat::from_rotation_z(1.0).to_array(), Quat::from_rotation_z(1.0).to_array()],
            step: true,
        };
        let rig = mixamo();
        let played = clip.retargeted(&rig, &rig);
        for time in [0.25, 0.75] {
            let (theirs, ours) = (globals_at(&clip, &rig, time), globals_at(&played, &rig, time));
            assert!(turn(&theirs[1]).angle_between(turn(&ours[1])) < 1e-3, "at {time}");
        }
    }

    /// Keys stay in order, the last moved just short of the end or let go if one is there.
    #[test]
    fn keys_stay_in_order() {
        let mut clip = bend();
        clip.duration = 1000.0;
        clip.channels.truncate(1);
        clip.channels[0].times = vec![0.0, 999.995, 1000.0];
        clip.channels[0].values = vec![Quat::IDENTITY.to_array(); 3];
        let played = clip.retargeted(&mixamo(), &mixamo());
        for channel in &played.channels {
            assert!(channel.times.windows(2).all(|pair| pair[0] < pair[1]), "{:?}", channel.times);
            assert!(channel.times.iter().all(|&t| t < 1000.0));
            assert_eq!(channel.times.len(), channel.values.len());
        }
    }

    /// A long chain of bones with very many channels on its last costs about as much as
    /// reading it: which bones move is worked out once, from the top down.
    #[test]
    fn a_long_chain_with_many_channels_costs_little() {
        let n = 6000;
        let names: Vec<String> = (0..n).map(|i| format!("b{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let parents: Vec<Option<usize>> = (0..n).map(|i: usize| i.checked_sub(1)).collect();
        let chain = skeleton(&names, &parents, &vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); n]);
        let leaf = Channel { node: n - 1, property: Property::Rotation, times: vec![0.0], values: vec![Quat::IDENTITY.to_array()], step: false };
        let clip = AnimationClip { name: "Many".into(), duration: 1.0, channels: vec![leaf; n] };
        let started = std::time::Instant::now();
        let played = clip.retargeted(&chain, &mixamo());
        assert!(played.channels.is_empty());
        assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
    }

    /// The work a clip may take is taken off what is left, and a clip with too little left
    /// for two keys is not made.
    #[test]
    fn work_is_taken_off_what_is_left() {
        let (from, to) = (mixamo(), blender());
        let size = from.names.len() + to.names.len();
        let mut work = size * 10;
        let played = bend().retargeted_within(&from, &to, &[], &mut work).unwrap();
        assert!(played.channels.iter().all(|channel| channel.times.len() <= 10));
        assert!(work < size * 10);
        let mut little = size;
        assert!(bend().retargeted_within(&from, &to, &[], &mut little).is_none());
        assert_eq!(little, 0);
    }
}
