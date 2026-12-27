//! The camera: over the traveller's shoulder, or through their eyes. It hangs on a boom that
//! is followed out from the head step by step, so that when the traveller stands in the
//! doorway the camera is in whichever of the two spaces the boom has led it to.

use mira::{
    glam::{Mat4, Vec2, Vec3},
    prelude::*,
    render::{Passage, Space},
};

use crate::{case, hall};

pub struct Orbit {
    /// Which way it looks, turning from +z toward +x, and up.
    pub yaw: f32,
    pub pitch: f32,
    /// Through the eyes.
    pub first: bool,
    pub space: Space,
    /// How long the boom is now.
    long: f32,
    /// The point it turns about, and where the head was then.
    focus: Option<(Vec3, Vec3)>,
    pub shake: f32,
    /// How much further off it hangs than when one walks.
    pub back: f32,
    /// How far the boom is swung from where it is wanted, round and up, to find room.
    swing: Vec2,
    /// The ship is far away, and its case is not in the way of anything.
    pub alone: bool,
}

/// How far one may stand off from a thing, the camera's own size.
const ROOM: f32 = 0.16;
/// Nearer than this it looks for somewhere better.
const NEAR: f32 = 1.3;

/// How fast the point it turns about comes up to the head, and how far behind it may be.
const CLOSE: f32 = 14.0;
const BEHIND: f32 = 0.7;

impl Orbit {
    pub fn new(yaw: f32) -> Self {
        Self { yaw, pitch: -0.06, first: false, space: Space::Outside, long: 3.0, focus: None, shake: 0.0, back: 0.0, swing: Vec2::ZERO, alone: false }
    }

    pub fn way(&self) -> Vec3 {
        self.toward(Vec2::ZERO)
    }

    /// The way it looks if it is swung so far aside.
    fn toward(&self, swing: Vec2) -> Vec3 {
        let (yaw, pitch) = (self.yaw + swing.x, (self.pitch + swing.y).clamp(-1.35, 1.3));
        let (sin, cos) = pitch.sin_cos();
        Vec3::new(yaw.sin() * cos, sin, yaw.cos() * cos)
    }

    /// The ground has been struck so hard.
    pub fn knock(&mut self, hard: f32) {
        self.shake = self.shake.max((hard - 0.5).max(0.0) * 0.5);
    }

    /// The scene has been moved, and it with it.
    pub fn shift(&mut self, by: Mat4) {
        let ahead = by.transform_vector3(Vec3::Z);
        self.yaw = (self.yaw + ahead.x.atan2(ahead.z)).rem_euclid(std::f32::consts::TAU);
        self.focus = self.focus.map(|(p, head)| (by.transform_point3(p), by.transform_point3(head)));
    }

    pub fn turn(&mut self, by: Vec2) {
        self.yaw = (self.yaw - by.x).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch - by.y).clamp(-1.25, 1.2);
    }

    /// Whether the camera may be at a place in a space.
    fn free(p: Vec3, space: Space, leaf: f32, alone: bool, ground: &dyn Fn(Vec2) -> f32) -> bool {
        let q = Vec2::new(p.x, p.z);
        match space {
            Space::Outside => {
                let over = alone || p.y > case::SILL + case::TALL + ROOM;
                p.y > ground(q) + 0.22 && (over || case::bump(q, leaf) > ROOM)
            }
            Space::Room => hall::clear(p) > ROOM,
        }
    }

    /// Where the camera is, looking from `head`, which is in `space`.
    pub fn place(&mut self, dt: f32, head: Vec3, eyes: Vec3, space: Space, passage: &Passage, ground: &dyn Fn(Vec2) -> f32) -> Transform {
        let way = self.way();
        if self.first {
            self.focus = None;
            let at = eyes + Vec3::new(way.x, 0.0, way.z).normalize_or_zero() * 0.13;
            // The eyes go before the feet: at the threshold they are through it first.
            self.space = passage.follow(space, head, at);
            return self.shaken(at, way);
        }
        // The point it turns about follows the head, a little behind.
        // How far behind is worked out as if the head had moved evenly since the last frame, so
        // that it is the same however long the frames are, and it is never further than so much:
        // one who flies fast would otherwise be let go of and caught up with, over and over.
        let left = (-CLOSE * dt).exp();
        let focus = match self.focus {
            Some((focus, was)) if dt > 0.0 && was.distance(head) < 1.0 + 250.0 * dt => {
                let behind = (was - focus) * left + (head - was) * ((1.0 - left) / (CLOSE * dt));
                head - behind.clamp_length_max(BEHIND)
            }
            Some((focus, was)) if was == head => focus,
            _ => head,
        };
        self.focus = Some((focus, head));
        let want = if space == Space::Room { 2.9 } else { 3.5 } + self.back;
        // It trails behind the head, so for a moment it is still on the other side of the door.
        let here = passage.follow(space, head, focus);
        let alone = self.alone;
        let boom = |way: Vec3| Self::boom(focus, here, way, want, alone, passage, ground);
        let long = |places: &[(Vec3, Space, f32)]| places.last().map_or(0.0, |p| p.2);
        // With a wall close behind, it swings aside or over until there is room, and is never
        // so near as to be within the one it follows.
        let mut swing = Vec2::ZERO;
        if long(&boom(way)) < NEAR {
            let mut most = 0.0;
            'found: for out in 1..=7 {
                let turns = if out < 4 { 8 } else { 12 };
                for k in 0..turns {
                    let turn = Vec2::from_angle(std::f32::consts::TAU * k as f32 / turns as f32) * out as f32 * 0.3;
                    // What it is doing already is kept to while it serves.
                    let turn = if out == 1 && k == 0 { self.swing } else { turn };
                    let room = long(&boom(self.toward(turn)));
                    if room > most + 0.05 {
                        (most, swing) = (room, turn);
                    }
                    if room >= NEAR {
                        break 'found;
                    }
                }
            }
        }
        self.swing += (swing - self.swing) * (1.0 - (-9.0 * dt).exp());
        let way = self.toward(self.swing);
        let places = boom(way);
        let (at, here, reach) = places[places.len() - 1];
        // In at once when something is in the way, out again gently.
        let quick = if reach < self.long { 22.0 } else { 3.0 };
        self.long += (reach - self.long) * (1.0 - (-quick * dt).exp());
        let long = self.long.min(reach);
        let (mut spot, mut here) = (at, here);
        for pair in places.windows(2) {
            let ((a, s, from), (b, t, to)) = (pair[0], pair[1]);
            if to >= long && to > 0.0 {
                let k = ((long - from) / (to - from).max(1e-4)).clamp(0.0, 1.0);
                spot = a.lerp(b, k);
                here = if passage.crosses(a, spot) { t } else { s };
                break;
            }
        }
        self.space = here;
        self.shaken(spot, way)
    }

    /// The places the camera may be along its boom: out to the shoulder first, as far as there is
    /// room to, and then back. With each, which space it is in and how far back.
    fn boom(focus: Vec3, mut here: Space, way: Vec3, want: f32, alone: bool, passage: &Passage, ground: &dyn Fn(Vec2) -> f32) -> Vec<(Vec3, Space, f32)> {
        let side = way.cross(Vec3::Y).normalize_or(Vec3::X);
        let shoulder = side * 0.42 + Vec3::Y * 0.12;
        let step = 0.05;
        let mut at = focus;
        let mut places = vec![(focus, here, 0.0)];
        let mut go = |places: &mut Vec<(Vec3, Space, f32)>, by: Vec3, long: f32| {
            let next = at + by;
            let mut then = here;
            if passage.crosses(at, next) {
                if passage.leaf < 0.6 {
                    return false;
                }
                then = passage.follow(here, at, next);
            }
            // In the plane of the doorway itself a thing is on one side of it or the other.
            if !Self::free(next, then, passage.leaf, alone, ground) && passage.before(next).abs() > 0.3 {
                return false;
            }
            (at, here) = (next, then);
            places.push((at, here, long));
            true
        };
        for _ in 0..8 {
            if !go(&mut places, shoulder / 8.0, 0.0) {
                break;
            }
        }
        for i in 1..=(want / step) as usize {
            if !go(&mut places, -way * step, step * i as f32) {
                break;
            }
        }
        places
    }

    fn shaken(&self, at: Vec3, way: Vec3) -> Transform {
        Transform::from_translation(at).looking_at(at + way, Vec3::Y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever walks through the door is followed by a camera that is, at every frame, in the
    /// space it says it is: behind the plane in the room and before it outside.
    #[test]
    fn the_camera_knows_which_side_of_the_door_it_is_on() {
        for (first, dt) in [(false, 1.0 / 60.0), (false, 1.0 / 25.0), (true, 1.0 / 60.0)] {
            for way in [-1.0f32, 1.0] {
                let mut orbit = Orbit::new(if way < 0.0 { std::f32::consts::PI } else { 0.0 });
                orbit.first = first;
                let passage = Passage { leaf: 1.75, ..case::passage() };
                let mut at = Vec3::new(0.05, case::SILL, -way * 2.4);
                let mut space = if way < 0.0 { Space::Outside } else { Space::Room };
                for frame in 0..(5.0 / dt) as usize {
                    let next = at + Vec3::Z * way * 1.6 * dt;
                    space = passage.follow(space, at + Vec3::Y, next + Vec3::Y);
                    at = next;
                    let camera = orbit.place(dt, at + Vec3::Y * 1.5, at + Vec3::new(0.0, 1.66, 0.09 * way), space, &passage, &|_| 0.0);
                    let before = passage.before(camera.translation);
                    let right = if orbit.space == Space::Room { before <= 1e-3 } else { before >= -1e-3 };
                    assert!(right, "frame {frame} going {way}, first {first}: {:?} at {}", orbit.space, camera.translation);
                }
                assert_eq!(orbit.space, if way < 0.0 { Space::Room } else { Space::Outside });
            }
        }
    }

    /// Flying about the hall, close along its walls and up into its crown, with the camera
    /// turned every way: it is never so near that it is within the one it follows.
    #[test]
    fn the_camera_keeps_its_distance_in_the_hall() {
        let passage = Passage { leaf: 1.75, ..case::passage() };
        let mut dice = crate::noise::Dice::new(5);
        let (mut tried, mut near) = (0, vec![]);
        while tried < 4000 {
            let feet = hall::MIDDLE + Vec3::new(dice.unit() - 0.5, dice.unit() * 0.4, dice.unit() - 0.5) * 32.0;
            if hall::solid(feet + Vec3::Y * 0.95) < 0.0 || hall::floor(Vec2::new(feet.x, feet.z), feet.y) > feet.y {
                continue;
            }
            tried += 1;
            let mut orbit = Orbit::new(dice.unit() * std::f32::consts::TAU);
            orbit.pitch = dice.unit() * 2.2 - 1.1;
            orbit.space = Space::Room;
            let mut at = Vec3::ZERO;
            for _ in 0..40 {
                at = orbit.place(0.05, feet + Vec3::Y * 1.5, feet + Vec3::Y * 1.66, Space::Room, &passage, &|_| 0.0).translation;
            }
            // From the line up the middle of the body.
            let up = (at.y - feet.y).clamp(0.2, 1.7);
            let away = at.distance(feet + Vec3::Y * up);
            if away < 0.45 {
                near.push((feet, orbit.yaw, orbit.pitch, away));
            }
        }
        assert!(near.is_empty(), "{} of {tried}: {:?}", near.len(), &near[..near.len().min(5)]);
    }

    /// At any speed, and however many frames there are, whoever is followed keeps their place on
    /// the screen: the camera neither leaps ahead of them nor drops back.
    #[test]
    fn one_who_flies_fast_is_followed_without_a_jump() {
        let passage = case::passage();
        for frames in [[60.0, 60.0], [30.0, 30.0], [20.0, 20.0], [12.0, 12.0], [36.0, 18.0]] {
            for speed in [8.0f32, 16.0, 18.5, 40.0, 120.0] {
                let mut orbit = Orbit::new(0.0);
                orbit.alone = true;
                let (mut head, mut was, mut worst, mut t) = (Vec3::new(0.0, 60.0, 0.0), None, 0.0f32, 0.0);
                for k in 0..120 {
                    let dt = 1.0 / frames[k % 2];
                    t += dt;
                    head += Vec3::new(0.0, 0.2, 0.98) * speed * dt;
                    let at = orbit.place(dt, head, head, Space::Outside, &passage, &|_| 0.0).translation;
                    let off = at - head;
                    if let Some(was) = was.replace(off).filter(|_| t > 1.5) {
                        worst = worst.max(off.distance(was));
                    }
                }
                assert!(worst < 0.02, "at {speed} m/s and {frames:?} frames a second it moves {worst} m from one frame to the next");
            }
        }
    }
}
