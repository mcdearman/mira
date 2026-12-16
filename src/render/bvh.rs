//! Motion recordings in the BVH format (Biovision Hierarchy): what motion capture records,
//! from suits, from cameras and from phone apps, and what libraries of recorded motion (the
//! CMU library, say) are kept in. A recording is a skeleton and one clip of it moving.
//!
//! A recording is read as a model file is: its skeleton is the file's nodes, so its clip is
//! [retargeted](super::retarget) to any model that names it in its `animations`, and it plays
//! on its own as an animated rig, drawn as a figure of bones.
//!
//! The skeleton rests as the file's offsets place its joints, unturned, which for most
//! recordings is a T. Distances are in the file's own units (often centimetres): retargeted,
//! the hips go as far as the recording's times how much higher the model's rest, so the units
//! don't matter; played on its own, the rig is as big as the file says.

use glam::{Mat4, Quat, Vec3};

use super::{
    animation::{AnimationClip, Channel, Property, SkinWeights, Skeleton},
    mesh::{Mesh, Vertex},
};

/// The most joints a recording may have.
pub const MOST_JOINTS: usize = 1024;
/// The most numbers of motion a recording may have (frames times channels).
pub const MOST_VALUES: usize = 64 << 20;

/// A recording read: its skeleton and the one clip of it moving.
#[derive(Debug)]
pub struct Recording {
    pub skeleton: Skeleton,
    pub clip: AnimationClip,
}

/// One number of a frame of motion, and what it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Position(usize),
    Rotation(usize),
}

/// Reads a recording from the text of a BVH file. The clip is called `name`.
pub fn parse(text: &str, name: &str) -> anyhow::Result<Recording> {
    let mut words = Words::new(text);
    words.expect("HIERARCHY")?;

    let mut names: Vec<String> = Vec::new();
    let mut parents: Vec<Option<usize>> = Vec::new();
    let mut offsets: Vec<Vec3> = Vec::new();
    // Each joint's numbers in a frame, in the order the frame gives them.
    let mut axes: Vec<Vec<Axis>> = Vec::new();
    // The joints whose braces are open, innermost last.
    let mut open: Vec<usize> = Vec::new();
    let mut roots = 0;

    loop {
        let word = words.next().ok_or_else(|| anyhow::anyhow!("the file ends inside its HIERARCHY"))?;
        match word.to_ascii_uppercase().as_str() {
            "ROOT" | "JOINT" | "END" => {
                let end = word.eq_ignore_ascii_case("END");
                if word.eq_ignore_ascii_case("ROOT") {
                    anyhow::ensure!(open.is_empty(), "a ROOT inside another joint");
                    roots += 1;
                } else {
                    anyhow::ensure!(!open.is_empty(), "a {word} outside any ROOT");
                }
                let parent = open.last().copied();
                let joint_name = if end {
                    words.expect("Site")?;
                    // Named for the joint it ends, so retargeting matches it to nothing else.
                    format!("{}_end", parent.map(|p| names[p].as_str()).unwrap_or_default())
                } else {
                    // A name may have spaces in it: everything up to the brace.
                    let mut joint_name = String::new();
                    while let Some(part) = words.peek().filter(|w| *w != "{") {
                        if !joint_name.is_empty() {
                            joint_name.push(' ');
                        }
                        joint_name.push_str(part);
                        words.next();
                    }
                    anyhow::ensure!(!joint_name.is_empty(), "a {word} with no name");
                    joint_name
                };
                anyhow::ensure!(names.len() < MOST_JOINTS, "more than {MOST_JOINTS} joints");
                words.expect("{")?;
                names.push(joint_name);
                parents.push(parent);
                offsets.push(Vec3::ZERO);
                axes.push(Vec::new());
                open.push(names.len() - 1);
            }
            "OFFSET" => {
                let joint = *open.last().ok_or_else(|| anyhow::anyhow!("an OFFSET outside any joint"))?;
                offsets[joint] = Vec3::new(words.number()?, words.number()?, words.number()?);
            }
            "CHANNELS" => {
                let joint = *open.last().ok_or_else(|| anyhow::anyhow!("CHANNELS outside any joint"))?;
                let count = words.number()? as usize;
                anyhow::ensure!(count <= 9, "{} has {count} channels; at most 9 are read", names[joint]);
                for _ in 0..count {
                    let channel = words.next().ok_or_else(|| anyhow::anyhow!("the file ends in {}'s CHANNELS", names[joint]))?;
                    let axis = match channel.to_ascii_lowercase().as_str() {
                        "xposition" => Axis::Position(0),
                        "yposition" => Axis::Position(1),
                        "zposition" => Axis::Position(2),
                        "xrotation" => Axis::Rotation(0),
                        "yrotation" => Axis::Rotation(1),
                        "zrotation" => Axis::Rotation(2),
                        _ => anyhow::bail!("{} has a channel `{channel}`, which is none of X, Y or Z position or rotation", names[joint]),
                    };
                    axes[joint].push(axis);
                }
            }
            "}" => {
                open.pop().ok_or_else(|| anyhow::anyhow!("a `}}` with no joint open"))?;
            }
            "MOTION" => {
                anyhow::ensure!(open.is_empty(), "MOTION before {} is closed", names[open[open.len() - 1]]);
                break;
            }
            _ => anyhow::bail!("`{word}` in the HIERARCHY, where a joint, OFFSET, CHANNELS or `}}` was expected"),
        }
    }
    anyhow::ensure!(roots > 0, "a HIERARCHY with no ROOT");

    words.expect("Frames:")?;
    let frames = words.number()?;
    anyhow::ensure!(frames >= 0.0 && frames.fract() == 0.0, "{frames} frames");
    let frames = frames as usize;
    words.expect("Frame")?;
    words.expect("Time:")?;
    let frame_time = words.number()?;
    anyhow::ensure!(frame_time.is_finite() && frame_time > 0.0, "a Frame Time of {frame_time}");

    let per_frame: usize = axes.iter().map(Vec::len).sum();
    anyhow::ensure!(
        frames.saturating_mul(per_frame) <= MOST_VALUES,
        "{frames} frames of {per_frame} numbers: more than {MOST_VALUES} numbers"
    );
    let mut values = Vec::with_capacity(frames * per_frame);
    for _ in 0..frames * per_frame {
        values.push(words.number().map_err(|err| anyhow::anyhow!("frame {}: {err}", values.len() / per_frame.max(1)))?);
    }

    // Read so, each joint rests where its offset puts it, unturned.
    let count = names.len();
    let skeleton = Skeleton {
        rest: offsets.iter().map(|offset| (*offset, Quat::IDENTITY, Vec3::ONE)).collect(),
        // Joints were read parents first.
        order: (0..count).collect(),
        joints: (0..count).collect(),
        inverse_bind: Vec::new(),
        names,
        parents,
    };
    let inverse_bind = skeleton.globals(&skeleton.rest).iter().map(Mat4::inverse).collect();
    let skeleton = Skeleton { inverse_bind, ..skeleton };

    // Each joint's numbers, frame by frame, made into keys.
    let times: Vec<f32> = (0..frames).map(|frame| frame as f32 * frame_time).collect();
    let mut channels = Vec::new();
    let mut first = 0;
    for (joint, axes) in axes.iter().enumerate() {
        let frame_values = |frame: usize| &values[frame * per_frame + first..frame * per_frame + first + axes.len()];
        if axes.iter().any(|axis| matches!(axis, Axis::Position(_))) {
            let keys = (0..frames)
                .map(|frame| {
                    // An axis the recording doesn't move stays where the offset puts it.
                    let mut at = offsets[joint].to_array();
                    for (axis, value) in axes.iter().zip(frame_values(frame)) {
                        if let Axis::Position(i) = axis {
                            at[*i] = *value;
                        }
                    }
                    [at[0], at[1], at[2], 0.0]
                })
                .collect();
            channels.push(Channel { node: joint, property: Property::Translation, times: times.clone(), values: keys, step: false });
        }
        if axes.iter().any(|axis| matches!(axis, Axis::Rotation(_))) {
            let keys = (0..frames)
                .map(|frame| {
                    // Turned about each axis in the order the file lists them, the first
                    // outermost: `Zrotation Xrotation Yrotation` is Z then X then Y.
                    let mut turn = Quat::IDENTITY;
                    for (axis, value) in axes.iter().zip(frame_values(frame)) {
                        if let Axis::Rotation(i) = axis {
                            let radians = value.to_radians();
                            turn *= match i {
                                0 => Quat::from_rotation_x(radians),
                                1 => Quat::from_rotation_y(radians),
                                _ => Quat::from_rotation_z(radians),
                            };
                        }
                    }
                    turn.normalize().to_array()
                })
                .collect();
            channels.push(Channel { node: joint, property: Property::Rotation, times: times.clone(), values: keys, step: false });
        }
        first += axes.len();
    }
    let duration = times.last().copied().unwrap_or(0.0).max(frame_time);
    Ok(Recording { skeleton, clip: AnimationClip { name: name.to_owned(), duration, channels } })
}

impl Recording {
    /// A figure of the skeleton's bones, to see the recording by: from each joint to each of
    /// its children, a bone shaped as a long pyramid on a short one, moved by the joint. The
    /// mesh rests as the skeleton does; `None` for a skeleton with no bones.
    pub fn figure(&self) -> Option<(Mesh, SkinWeights)> {
        let skeleton = &self.skeleton;
        let globals = skeleton.globals(&skeleton.rest);
        let places: Vec<Vec3> = globals.iter().map(|global| global.w_axis.truncate()).collect();
        let (low, high) = places.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(low, high), p| (low.min(*p), high.max(*p)));
        let size = (high - low).max_element();
        let mut mesh = Mesh::default();
        let mut weights = SkinWeights { joints: Vec::new(), weights: Vec::new() };
        for (child, parent) in skeleton.parents.iter().enumerate() {
            let Some(parent) = *parent else { continue };
            let (from, to) = (places[parent], places[child]);
            let length = from.distance(to);
            if length <= size * 1e-4 {
                continue;
            }
            let along = (to - from) / length;
            let side = along.any_orthonormal_vector();
            let up = along.cross(side);
            // As wide as a seventh of its length, but no wider than a twenty-fourth of the
            // figure: a short bone (a hip, a collarbone) is not a lump.
            let width = (length / 7.0).min(size / 24.0);
            let waist = from + along * (length * 0.2);
            let corners = [side, up, -side, -up].map(|way| waist + way * width);
            for i in 0..4 {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                for [p, q, r] in [[from, b, a], [a, b, to]] {
                    let normal = (q - p).cross(r - p).normalize_or_zero();
                    for corner in [p, q, r] {
                        mesh.indices.push(mesh.vertices.len() as u32);
                        mesh.vertices.push(Vertex::new(corner, normal, glam::Vec2::ZERO));
                        weights.joints.push([parent as u16, 0, 0, 0]);
                        weights.weights.push([1.0, 0.0, 0.0, 0.0]);
                    }
                }
            }
        }
        (!mesh.indices.is_empty()).then_some((mesh, weights))
    }
}

/// Writes a recording of `skeleton` moving: for each frame, each node's place in the model
/// (`skeleton.globals` of its pose then, or of the model moved as a whole), `frame_time`
/// seconds apart.
///
/// Its joints are written unturned at rest, square to the model, each where it rests in the
/// model: so read again, the recording rests as the skeleton does, however that skeleton's
/// bones are turned at rest, and plays each bone turned from its rest as it was, which is what
/// retargeting matches. A joint is written with positions only if it moves from place to place
/// (the roots always); scale is not kept. A joint with no children ends in a short end of its
/// own, half as long as the bone to it, for the figure.
pub fn write(skeleton: &Skeleton, frames: &[Vec<Mat4>], frame_time: f32) -> String {
    use std::fmt::Write;
    let count = skeleton.names.len().min(skeleton.parents.len()).min(skeleton.rest.len());
    let rest = skeleton.globals(&skeleton.rest);
    let parts = |global: &Mat4| {
        let (_, turn, place) = global.to_scale_rotation_translation();
        (turn.normalize(), place)
    };
    let rest: Vec<(Quat, Vec3)> = rest.iter().take(count).map(parts).collect();
    let parent = |node: usize| skeleton.parents[node].filter(|&p| p < count);
    let offset = |node: usize| match parent(node) {
        Some(p) => rest[node].1 - rest[p].1,
        None => rest[node].1,
    };
    // Each frame: each joint turned from its rest, in the model.
    let turned: Vec<Vec<(Quat, Vec3)>> = frames
        .iter()
        .map(|globals| {
            (0..count)
                .map(|node| {
                    let (turn, place) = globals.get(node).map_or(rest[node], parts);
                    ((turn * rest[node].0.inverse()).normalize(), place)
                })
                .collect()
        })
        .collect();
    // Where each joint is from its parent, in the parent's turned frame.
    let placed = |frame: &[(Quat, Vec3)], node: usize| match parent(node) {
        Some(p) => frame[p].0.inverse() * (frame[node].1 - frame[p].1),
        None => frame[node].1,
    };
    let size = rest.iter().map(|(_, place)| place.length()).fold(0.0_f32, f32::max).max(1e-6);
    let moves: Vec<bool> = (0..count)
        .map(|node| parent(node).is_none() || turned.iter().any(|frame| placed(frame, node).distance(offset(node)) > size * 1e-4))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
    for node in 0..count {
        if let Some(p) = parent(node) {
            children[p].push(node);
        }
    }
    // Names others can read: no spaces or braces, and none empty.
    let names: Vec<String> = (0..count)
        .map(|node| {
            let name: String = skeleton.names[node].chars().map(|c| if c.is_whitespace() || c == '{' || c == '}' { '_' } else { c }).collect();
            if name.is_empty() { format!("joint{node}") } else { name }
        })
        .collect();

    let mut text = String::from("HIERARCHY\n");
    let mut written = Vec::with_capacity(count);
    let mut stack: Vec<(usize, usize, bool)> = (0..count).filter(|&node| parent(node).is_none()).rev().map(|node| (node, 0, false)).collect();
    while let Some((node, depth, closing)) = stack.pop() {
        let indent = "  ".repeat(depth);
        if closing {
            if children[node].is_empty() {
                let end = offset(node) * 0.5;
                let _ = writeln!(text, "{indent}  End Site\n{indent}  {{\n{indent}    OFFSET {} {} {}\n{indent}  }}", end.x, end.y, end.z);
            }
            let _ = writeln!(text, "{indent}}}");
            continue;
        }
        written.push(node);
        let at = offset(node);
        let kind = if parent(node).is_none() { "ROOT" } else { "JOINT" };
        let channels = if moves[node] { "6 Xposition Yposition Zposition Zrotation Xrotation Yrotation" } else { "3 Zrotation Xrotation Yrotation" };
        let _ = writeln!(text, "{indent}{kind} {}\n{indent}{{\n{indent}  OFFSET {} {} {}\n{indent}  CHANNELS {channels}", names[node], at.x, at.y, at.z);
        stack.push((node, depth, true));
        stack.extend(children[node].iter().rev().map(|&child| (child, depth + 1, false)));
    }
    let _ = writeln!(text, "MOTION\nFrames: {}\nFrame Time: {frame_time}", frames.len());
    for frame in &turned {
        let mut numbers: Vec<String> = Vec::with_capacity(written.len() * 6);
        for &node in &written {
            if moves[node] {
                let at = placed(frame, node);
                numbers.extend([at.x, at.y, at.z].map(|n| n.to_string()));
            }
            // Turned from its parent: Z, then X, then Y, as the channels say.
            let own = match parent(node) {
                Some(p) => frame[p].0.inverse() * frame[node].0,
                None => frame[node].0,
            };
            let (z, x, y) = own.normalize().to_euler(glam::EulerRot::ZXY);
            numbers.extend([z, x, y].map(|angle| angle.to_degrees().to_string()));
        }
        let _ = writeln!(text, "{}", numbers.join(" "));
    }
    text
}

/// The words of a BVH file: what is between spaces, with braces words of their own.
struct Words<'a> {
    rest: &'a str,
    peeked: Option<&'a str>,
}

impl<'a> Words<'a> {
    fn new(text: &'a str) -> Self {
        Self { rest: text, peeked: None }
    }

    fn take(&mut self) -> Option<&'a str> {
        let text = self.rest.trim_start();
        if text.is_empty() {
            self.rest = text;
            return None;
        }
        let end = if text.starts_with(['{', '}']) {
            1
        } else {
            text.find(|c: char| c.is_whitespace() || c == '{' || c == '}').unwrap_or(text.len())
        };
        let (word, rest) = text.split_at(end);
        self.rest = rest;
        Some(word)
    }

    fn next(&mut self) -> Option<&'a str> {
        self.peeked.take().or_else(|| self.take())
    }

    fn peek(&mut self) -> Option<&'a str> {
        if self.peeked.is_none() {
            self.peeked = self.take();
        }
        self.peeked
    }

    fn expect(&mut self, wanted: &str) -> anyhow::Result<()> {
        match self.next() {
            Some(word) if word.eq_ignore_ascii_case(wanted) => Ok(()),
            Some(word) => anyhow::bail!("`{word}` where `{wanted}` was expected"),
            None => anyhow::bail!("the file ends where `{wanted}` was expected"),
        }
    }

    fn number(&mut self) -> anyhow::Result<f32> {
        let word = self.next().ok_or_else(|| anyhow::anyhow!("the file ends where a number was expected"))?;
        let number: f32 = word.parse().map_err(|_| anyhow::anyhow!("`{word}` where a number was expected"))?;
        anyhow::ensure!(number.is_finite(), "`{word}` is no finite number");
        Ok(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hips that move and turn, a leg below them and an arm to the side, the leg's turns in
    /// another order than the hips'.
    const WALK: &str = "HIERARCHY
ROOT Hips
{
  OFFSET 0.0 0.0 0.0
  CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
  JOINT Left Leg
  {
    OFFSET 10.0 -40.0 0.0
    CHANNELS 3 Xrotation Yrotation Zrotation
    End Site
    {
      OFFSET 0.0 -40.0 0.0
    }
  }
  JOINT Arm{
    OFFSET -20.0 50.0 0.0
    CHANNELS 3 Zrotation Xrotation Yrotation
    End Site {OFFSET -30.0 0.0 0.0}
  }
}
MOTION
Frames: 3
Frame Time: 0.5
0 90 0  0 0 0   0 0 0   0 0 0
10 92 5 90 0 0  90 0 0  0 0 45
20 90 10 0 0 90 0 90 0  0 45 0
";

    fn walk() -> Recording {
        parse(WALK, "walk").unwrap()
    }

    #[test]
    fn a_recording_is_its_joints_parents_first_resting_at_their_offsets() {
        let recording = walk();
        let skeleton = &recording.skeleton;
        assert_eq!(skeleton.names, ["Hips", "Left Leg", "Left Leg_end", "Arm", "Arm_end"]);
        assert_eq!(skeleton.parents, [None, Some(0), Some(1), Some(0), Some(3)]);
        assert_eq!(skeleton.rest[1].0, Vec3::new(10.0, -40.0, 0.0));
        assert_eq!(skeleton.rest[4].0, Vec3::new(-30.0, 0.0, 0.0));
        assert!(skeleton.rest.iter().all(|(_, turn, scale)| *turn == Quat::IDENTITY && *scale == Vec3::ONE));
        // Every joint binds, as it rests.
        assert_eq!(skeleton.joints, [0, 1, 2, 3, 4]);
        let globals = skeleton.globals(&skeleton.rest);
        for (global, inverse) in globals.iter().zip(&skeleton.inverse_bind) {
            assert!((*global * *inverse).abs_diff_eq(Mat4::IDENTITY, 1e-5));
        }
    }

    #[test]
    fn its_clip_plays_the_frames_at_the_frame_time() {
        let recording = walk();
        let clip = &recording.clip;
        assert_eq!(clip.name, "walk");
        assert_eq!(clip.duration, 1.0);
        let mut pose = recording.skeleton.rest.clone();

        clip.sample(0.5, &mut pose);
        // The hips go where the frame says, and turn about Z.
        assert!(pose[0].0.abs_diff_eq(Vec3::new(10.0, 92.0, 5.0), 1e-4));
        assert!(pose[0].1.abs_diff_eq(Quat::from_rotation_z(90f32.to_radians()), 1e-5));
        // A joint that doesn't move from place to place stays at its offset.
        assert_eq!(pose[1].0, Vec3::new(10.0, -40.0, 0.0));
        assert!(pose[1].1.abs_diff_eq(Quat::from_rotation_x(90f32.to_radians()), 1e-5));
        assert!(pose[3].1.abs_diff_eq(Quat::from_rotation_y(45f32.to_radians()), 1e-5));

        // Halfway between frames, halfway between their places.
        clip.sample(0.75, &mut pose);
        assert!(pose[0].0.abs_diff_eq(Vec3::new(15.0, 91.0, 7.5), 1e-4));
    }

    #[test]
    fn turns_are_made_in_the_order_the_file_lists_them() {
        // The last frame, at the very end of the clip (sampled looped, it would be the first).
        let last = |recording: &Recording| -> Vec<(Vec3, Quat, Vec3)> {
            let skeleton = &recording.skeleton;
            (0..skeleton.names.len()).map(|node| recording.clip.sample_node(node, 1.0, skeleton.rest[node])).collect()
        };
        let pose = last(&walk());
        let degrees = |d: f32| d.to_radians();
        // The hips list Z, X, Y: turned 90 about Y only.
        assert!(pose[0].1.abs_diff_eq(Quat::from_rotation_y(degrees(90.0)), 1e-5));
        // The leg lists X, Y, Z: 90 about Y.
        assert!(pose[1].1.abs_diff_eq(Quat::from_rotation_y(degrees(90.0)), 1e-5));
        // The arm lists Z, X, Y and is turned 45 about X: of two turns at once, the first is outermost.
        let both = parse(&WALK.replace("20 90 10 0 0 90 0 90 0  0 45 0", "20 90 10 0 0 90 0 90 0  30 45 0"), "walk").unwrap();
        let pose = last(&both);
        let expected = Quat::from_rotation_z(degrees(30.0)) * Quat::from_rotation_x(degrees(45.0));
        assert!(pose[3].1.abs_diff_eq(expected, 1e-5));
    }

    #[test]
    fn its_figure_has_a_bone_to_each_child_moved_by_the_parent() {
        let recording = walk();
        let (mesh, weights) = recording.figure().unwrap();
        // Four bones (hips to leg and to arm, leg and arm to their ends), eight faces each.
        assert_eq!(mesh.indices.len(), 4 * 8 * 3);
        assert_eq!(weights.joints.len(), mesh.vertices.len());
        // At the leg's joint, the bone from the hips ends, moved by the hips, and the bone to
        // the leg's end begins, moved by the leg; each wholly.
        let leg = Vec3::new(10.0, -40.0, 0.0);
        let mut there: Vec<u16> = (0..mesh.vertices.len())
            .filter(|&i| Vec3::from(mesh.vertices[i].position).abs_diff_eq(leg, 1e-4))
            .inspect(|&i| assert_eq!(weights.weights[i], [1.0, 0.0, 0.0, 0.0]))
            .map(|i| weights.joints[i][0])
            .collect();
        there.dedup();
        assert_eq!(there, [0, 1]);
        // A skeleton of one joint has no bones to draw.
        let lone = parse("HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 0 } MOTION Frames: 1 Frame Time: 0.1", "lone").unwrap();
        assert!(lone.figure().is_none());
    }

    #[test]
    fn what_is_not_a_recording_says_why() {
        let wrong = |text: &str| parse(text, "x").unwrap_err().to_string();
        assert!(wrong("").contains("HIERARCHY"));
        assert!(wrong("HIERARCHY MOTION").contains("no ROOT"));
        assert!(wrong("HIERARCHY ROOT A { CHANNELS 1 Wrotation } MOTION").contains("`Wrotation`"));
        assert!(wrong("HIERARCHY ROOT A { OFFSET 0 0 } MOTION").contains("number"));
        assert!(wrong("HIERARCHY ROOT A { OFFSET 0 0 0 MOTION").contains("closed"));
        // Fewer numbers than the frames need.
        assert!(wrong("HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 2 Frame Time: 0.1 5").contains("frame 1"));
        assert!(wrong("HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 1 Frame Time: 0 5").contains("Frame Time"));
        assert!(wrong("HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 1 Xrotation } MOTION Frames: 1 Frame Time: 0.1 nan").contains("finite"));
    }

    /// A skeleton turned at rest, as glTF rigs are, under a scaled root, as Blender's are.
    fn turned_rig() -> Skeleton {
        let rest = vec![
            (Vec3::new(0.0, 0.0, 0.0), Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2), Vec3::splat(0.01)),
            (Vec3::new(0.0, 0.0, 95.0), Quat::from_rotation_z(0.3), Vec3::ONE),
            (Vec3::new(0.0, 40.0, 0.0), Quat::from_rotation_y(0.7), Vec3::ONE),
            (Vec3::new(10.0, 0.0, 0.0), Quat::from_rotation_x(1.1), Vec3::ONE),
        ];
        Skeleton {
            names: ["Armature", "Hips", "Spine", "Left Arm"].map(String::from).to_vec(),
            parents: vec![None, Some(0), Some(1), Some(2)],
            rest,
            order: vec![0, 1, 2, 3],
            joints: Vec::new(),
            inverse_bind: Vec::new(),
        }
    }

    #[test]
    fn a_recording_written_and_read_again_moves_every_joint_as_it_moved() {
        let rig = turned_rig();
        // Three frames: the hips travel and turn, the spine bends, the arm reaches out.
        let poses: Vec<Vec<(Vec3, Quat, Vec3)>> = (0..3)
            .map(|frame| {
                let f = frame as f32;
                let mut pose = rig.rest.clone();
                pose[1].0 += Vec3::new(5.0 * f, 0.0, 2.0 * f);
                pose[1].1 = Quat::from_rotation_z(0.3 + 0.4 * f) * Quat::from_rotation_x(0.2 * f);
                pose[2].1 *= Quat::from_rotation_x(-0.5 * f);
                pose[3].0 = Vec3::new(10.0 + 3.0 * f, 0.0, 0.0);
                pose
            })
            .collect();
        let frames: Vec<Vec<Mat4>> = poses.iter().map(|pose| rig.globals(pose)).collect();
        let text = write(&rig, &frames, 0.25);
        assert!(text.contains("JOINT Left_Arm"), "names others can read");
        let read = parse(&text, "take").unwrap();
        assert_eq!(read.skeleton.names, ["Armature", "Hips", "Spine", "Left_Arm", "Left_Arm_end"]);
        assert_eq!(read.clip.duration, 0.5);

        // Read again, it rests where the rig rests.
        let places = |globals: &[Mat4]| globals.iter().map(|global| global.w_axis.truncate()).collect::<Vec<_>>();
        let rested = places(&read.skeleton.globals(&read.skeleton.rest));
        for (node, at) in places(&rig.globals(&rig.rest)).iter().enumerate() {
            assert!(rested[node].abs_diff_eq(*at, 1e-3), "joint {node} rests at {}, not {at}", rested[node]);
        }
        // And each frame, every joint is where it was, turned from its rest as it was.
        for (frame, globals) in frames.iter().enumerate() {
            let pose: Vec<_> = (0..read.skeleton.names.len())
                .map(|node| read.clip.sample_node(node, frame as f32 * 0.25, read.skeleton.rest[node]))
                .collect();
            let again = read.skeleton.globals(&pose);
            let rest = rig.globals(&rig.rest);
            for node in 0..4 {
                let (_, turn, at) = globals[node].to_scale_rotation_translation();
                let (_, turn_again, at_again) = again[node].to_scale_rotation_translation();
                assert!(at_again.abs_diff_eq(at, 1e-3), "frame {frame}, joint {node}: {at_again} for {at}");
                let (_, rest_turn, _) = rest[node].to_scale_rotation_translation();
                let from_rest = turn * rest_turn.inverse();
                assert!(turn_again.dot(from_rest).abs() > 1.0 - 1e-5, "frame {frame}, joint {node} turned otherwise");
            }
        }
        // Only what moves from place to place is written with positions.
        assert!(text.contains("ROOT Armature\n{\n  OFFSET 0 0 0\n  CHANNELS 6"));
        assert!(text.contains("JOINT Spine\n    {\n      OFFSET") && text.contains("CHANNELS 3 Zrotation"));
    }
}
