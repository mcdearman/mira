//! The camera: over the traveller's shoulder, or through their eyes. It hangs on a boom that
//! is followed out from the head step by step, so that when the traveller stands in the
//! doorway the camera is in whichever of the two spaces the boom has led it to.

use mira::{
    glam::{Vec2, Vec3},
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
    focus: Option<Vec3>,
    pub shake: f32,
    /// How much further off it hangs than when one walks.
    pub back: f32,
}

/// How far one may stand off from a thing, the camera's own size.
const ROOM: f32 = 0.16;

impl Orbit {
    pub fn new(yaw: f32) -> Self {
        Self { yaw, pitch: -0.06, first: false, space: Space::Outside, long: 3.0, focus: None, shake: 0.0, back: 0.0 }
    }

    pub fn way(&self) -> Vec3 {
        let (sin, cos) = self.pitch.sin_cos();
        Vec3::new(self.yaw.sin() * cos, sin, self.yaw.cos() * cos)
    }

    /// The ground has been struck so hard.
    pub fn knock(&mut self, hard: f32) {
        self.shake = self.shake.max((hard - 0.5).max(0.0) * 0.5);
    }

    pub fn turn(&mut self, by: Vec2) {
        self.yaw = (self.yaw - by.x).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch - by.y).clamp(-1.25, 1.2);
    }

    /// Whether the camera may be at a place in a space.
    fn free(p: Vec3, space: Space, leaf: f32, ground: &dyn Fn(Vec2) -> f32) -> bool {
        let q = Vec2::new(p.x, p.z);
        match space {
            Space::Outside => {
                let over = p.y > case::SILL + case::TALL + ROOM;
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
        let near = 1.0 - (-14.0 * dt).exp();
        let focus = self.focus.map_or(head, |f| if f.distance(head) > 1.5 { head } else { f.lerp(head, near) });
        self.focus = Some(focus);
        let side = way.cross(Vec3::Y).normalize_or(Vec3::X);
        // Over the right shoulder.
        let aim = focus + side * 0.42 + Vec3::Y * 0.12;
        let want = if space == Space::Room { 2.9 } else { 3.5 } + self.back;
        let mut at = focus;
        // It trails behind the head, so for a moment it is still on the other side of the door.
        let mut here = passage.follow(space, head, focus);
        let mut reach = 0.0;
        let step = 0.05;
        // Out to the shoulder first, then back along the boom.
        let mut path: Vec<(Vec3, f32)> = (1..=8).map(|i| (focus.lerp(aim, i as f32 / 8.0), 0.0)).collect();
        let steps = (want / step) as usize;
        path.extend((1..=steps).map(|i| (aim - way * step * i as f32, step * i as f32)));
        let mut places = vec![(focus, here, 0.0)];
        for (next, long) in path {
            let mut then = here;
            if passage.crosses(at, next) {
                if passage.leaf < 0.6 {
                    break;
                }
                then = passage.follow(here, at, next);
            }
            // In the plane of the doorway itself a thing is on one side of it or the other.
            if !Self::free(next, then, passage.leaf, ground) && passage.before(next).abs() > 0.3 {
                break;
            }
            (at, here, reach) = (next, then, long);
            places.push((at, here, reach));
        }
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
}
