//! A doorway between two spaces that lie in the same place: a room that is bigger than what
//! it stands in.
//!
//! Every surface is either outside or in the room (its entity's [`Within`]), and the room may
//! reach anywhere behind the doorway's plane, through walls and hills alike. Which of the two
//! the eye sees at a pixel is decided there, by one question: does the straight line from the
//! eye to the surface pass through the opening? A surface in the eye's own space is seen where
//! the line does not, and one in the other space where it does. There is one view, one depth
//! buffer and one set of coordinates, so the parallax is right by construction, and walking
//! through is only walking.
//!
//! Light asks the same question: the sun reaches a point in the room if the line toward it
//! passes out of the opening, and a lamp in the room lights the grass outside by the same rule.
//!
//! The opening may have a leaf hung in it. Seen from outside, whatever is looked at through
//! the leaf is the outside: a shut glass door shows the scenery behind it, and opening it
//! uncovers the room. From the room the leaf hides nothing.
//!
//! The room may have a [`Porthole`] as well: a bubble of glass let into its wall, through which
//! the eye in the room sees the outside from where the window is. From outside there is no
//! window, no more than there is a room.
//!
//! One [`Passage`] at a time, as a resource; without one nothing here costs anything. It is
//! not for scenes with hardware ray tracing: those rays know one space only.

use glam::{Vec2, Vec3};

use crate::{ecs::Component, reflect::Reflect};

/// Which of the two spaces something is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.Space", default)]
pub enum Space {
    #[default]
    Outside,
    Room,
}

impl Space {
    pub fn other(self) -> Self {
        match self {
            Self::Outside => Self::Room,
            Self::Room => Self::Outside,
        }
    }
}

/// Which space an entity's mesh, or its light, is in. What has none is outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.Within", default)]
pub enum Within {
    #[default]
    Outside,
    Room,
    /// Standing in the doorway: each part of it is on the side of the plane it is on.
    Both,
}

impl Component for Within {}

impl From<Space> for Within {
    fn from(space: Space) -> Self {
        match space {
            Space::Outside => Self::Outside,
            Space::Room => Self::Room,
        }
    }
}

impl Within {
    /// What the shaders know it as.
    pub(crate) fn number(self) -> f32 {
        match self {
            Self::Outside => 0.0,
            Self::Room => 1.0,
            Self::Both => 2.0,
        }
    }

    /// The spaces it casts shadows in, a bit for each: 1 the outside, 2 the room.
    pub(crate) fn mask(self) -> u32 {
        match self {
            Self::Outside => 1,
            Self::Room => 2,
            Self::Both => 3,
        }
    }
}

/// A bubble of glass in the room's wall: a ball the wall cuts through, of which the part beyond
/// the wall is glass. One can stand in it. Without a radius there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.Porthole", default)]
pub struct Porthole {
    /// The middle of the ball, and how large it is.
    pub middle: Vec3,
    pub radius: f32,
    /// The way it faces, out of the room.
    pub way: Vec3,
    /// Where the wall cuts it: how far from its middle, along `way`; and the radius of the round
    /// hole there.
    pub wall: f32,
    pub hole: f32,
    /// The height of its floor, below which it is not glass; and how far into the room from the
    /// wall that floor goes on, for the sun does not shine up through it.
    pub floor: f32,
    pub ledge: f32,
}

impl Porthole {
    /// Where the straight line from a point in the room to another leaves by the glass, as a
    /// part of its length; none if it doesn't. The same sum as `window_exit` in `passage.wgsl`.
    pub fn exit(&self, from: Vec3, to: Vec3) -> Option<f32> {
        if self.radius <= 0.0 {
            return None;
        }
        let (o, d) = (from - self.middle, to - from);
        let (a, b, c) = (d.dot(d), o.dot(d), o.dot(o) - self.radius * self.radius);
        let under = b * b - a * c;
        if under < 0.0 || a < 1e-12 {
            return None;
        }
        let t = (under.sqrt() - b) / a;
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let out = o + d * t;
        if out.dot(self.way) < self.wall || out.y + self.middle.y < self.floor {
            return None;
        }
        let before = o.dot(self.way) - self.wall;
        if before >= 0.0 {
            // Beyond the wall, only what is in the ball is in the room.
            return (c <= 0.0).then_some(t);
        }
        let at = o + d * (-before / d.dot(self.way));
        (at.distance(self.way * self.wall) <= self.hole).then_some(t)
    }
}

/// The doorway. Insert it as a resource.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.Passage", default)]
pub struct Passage {
    /// The middle of the sill.
    pub sill: Vec3,
    /// Level, out of the room.
    pub outward: Vec3,
    /// The opening: a rectangle `width` by `height`, with the rounded top `crown` metres
    /// higher in the middle (nought for a square one).
    pub width: f32,
    pub height: f32,
    pub crown: f32,
    /// How far the leaf stands open, in radians: nought is shut. It swings outward.
    pub leaf: f32,
    /// Which jamb it hangs on: 1 for the one on the right as seen from the room, -1 the left.
    pub hinge: f32,
    /// Which space the camera is in: see [`Passage::follow`].
    pub eye: Space,
    /// How bright the room is as the outside sees it through the opening, for the glow on
    /// the ground before it.
    pub glow: Vec3,
    /// How much of the outside's sky comes in at the opening: 1 as it is.
    pub daylight: f32,
    /// Multiplies the light the room's walls give back (its [`RoomLight`](super::RoomLight)),
    /// as its lamps are turned up and down.
    pub lamplight: f32,
    /// A window in the room besides, looking out on the same outside.
    pub window: Porthole,
}

impl Default for Passage {
    fn default() -> Self {
        Self {
            sill: Vec3::ZERO,
            outward: Vec3::Z,
            width: 1.0,
            height: 2.0,
            crown: 0.0,
            leaf: 0.0,
            hinge: 1.0,
            eye: Space::Outside,
            glow: Vec3::ZERO,
            daylight: 1.0,
            lamplight: 1.0,
            window: Porthole::default(),
        }
    }
}

impl Passage {
    /// To the right as one looks out of the room.
    pub fn across(&self) -> Vec3 {
        self.outward.cross(Vec3::Y)
    }

    /// How far in front of the doorway's plane a point is; behind it, less than nought.
    pub fn before(&self, point: Vec3) -> f32 {
        (point - self.sill).dot(self.outward)
    }

    /// Whether a place in the plane, across and up from the sill's middle, is in the opening.
    fn opens(&self, at: Vec2) -> bool {
        let half = self.width * 0.5;
        if at.x.abs() > half || at.y < -0.02 {
            return false;
        }
        let round = (1.0 - (at.x / half).powi(2)).max(0.0).sqrt();
        at.y < self.height + self.crown * round
    }

    /// Whether the straight line between two points passes through the opening. The same sum
    /// as `passes` in `pbr.wgsl`.
    pub fn crosses(&self, a: Vec3, b: Vec3) -> bool {
        let (da, db) = (self.before(a), self.before(b));
        if (da > 0.0) == (db > 0.0) {
            return false;
        }
        let at = a + (b - a) * (da / (da - db)) - self.sill;
        self.opens(Vec2::new(at.dot(self.across()), at.y))
    }

    /// Where the leaf is: its hinge at the sill, and the way it stretches from there.
    pub fn leaf_line(&self) -> (Vec3, Vec3) {
        let across = self.across() * self.hinge;
        let (sin, cos) = self.leaf.sin_cos();
        (self.sill + across * self.width * 0.5, -across * cos + self.outward * sin)
    }

    /// Whether the line from a point outside to one behind the opening meets the leaf on its
    /// way. The same sum as `behind_leaf` in `pbr.wgsl`.
    pub fn behind_leaf(&self, outside: Vec3, inside: Vec3) -> bool {
        let (hinge, along) = self.leaf_line();
        let facing = along.cross(Vec3::Y);
        let (da, db) = ((outside - hinge).dot(facing), (inside - hinge).dot(facing));
        if (da > 0.0) == (db > 0.0) {
            return false;
        }
        let t = da / (da - db);
        let at = outside + (inside - outside) * t;
        // Only before the line has come to the opening.
        let place = at - hinge;
        self.before(at) > -1e-3 && (0.0..=self.width).contains(&place.dot(along)) && (-0.02..self.height + self.crown).contains(&place.y)
    }

    /// The space something is in after going straight from one point to another: the other
    /// one, if that took it through the opening. For a walker, and for a camera, from the
    /// head of whoever it follows.
    pub fn follow(&self, space: Space, from: Vec3, to: Vec3) -> Space {
        // From the room, only what is behind the plane can leave by it, and the other way.
        let started_behind = self.before(from) <= 0.0;
        match self.crosses(from, to) && started_behind == (space == Space::Room) {
            true => space.other(),
            false => space,
        }
    }

    /// Whether the eye sees a point in the given space. The same as the shaders decide.
    pub fn sees(&self, eye: Vec3, point: Vec3, space: Space) -> bool {
        let through = match self.eye {
            Space::Outside => self.crosses(eye, point) && self.before(eye) > 0.0 && !self.behind_leaf(eye, point),
            Space::Room => (self.crosses(eye, point) && self.before(eye) <= 0.0) || self.window.exit(eye, point).is_some(),
        };
        (space == self.eye) != through
    }

    /// Whether nothing of the room, nor of its light, can be seen by the eye: it is outside
    /// and the leaf is shut.
    pub(crate) fn hidden(&self) -> bool {
        self.eye == Space::Outside && self.leaf <= 1e-3
    }

    /// Which spaces the eye may see any of, a bit for each as in [`Within::mask`]: its own,
    /// and the other if the opening is in view.
    pub(crate) fn seen(&self, planes: &[(Vec3, f32)]) -> u32 {
        let own = Within::from(self.eye).mask();
        let middle = self.sill + Vec3::Y * (self.height + self.crown) * 0.5;
        let radius = Vec2::new(self.width, self.height + self.crown).length() * 0.5;
        let shows = |middle: Vec3, radius: f32| planes.iter().all(|(normal, d)| normal.dot(middle) + d >= -radius);
        let in_view = shows(middle, radius) || (self.eye == Space::Room && self.window.radius > 0.0 && shows(self.window.middle, self.window.radius));
        if in_view && !self.hidden() { 3 } else { own }
    }

    /// For the view uniform; must match `Passage` in `pbr.wgsl`.
    pub(crate) fn uniform(&self) -> [[f32; 4]; UNIFORM] {
        let glass = self.window;
        let (hinge, along) = self.leaf_line();
        [
            [self.sill.x, self.sill.y, self.sill.z, 1.0],
            [self.outward.x, self.outward.y, self.outward.z, (self.eye == Space::Room) as u32 as f32],
            [self.width * 0.5, self.height, self.crown, self.lamplight],
            [hinge.x, hinge.y, hinge.z, self.width],
            [along.x, along.y, along.z, self.daylight],
            [self.glow.x, self.glow.y, self.glow.z, 0.0],
            [glass.middle.x, glass.middle.y, glass.middle.z, glass.radius],
            [glass.way.x, glass.way.y, glass.way.z, glass.wall],
            [glass.hole, glass.floor, glass.ledge, 0.0],
        ]
    }
}

/// How many rows of four a [`Passage`] is to the shaders.
pub(crate) const UNIFORM: usize = 9;

#[cfg(test)]
mod tests {
    use super::*;

    /// At the origin, opening toward +z, a metre wide and two high.
    fn door() -> Passage {
        Passage { leaf: 1.9, ..Default::default() }
    }

    #[test]
    fn a_line_crosses_only_through_the_opening() {
        let door = door();
        let out = |x: f32, y: f32| Vec3::new(x, y, 3.0);
        assert!(door.crosses(out(0.0, 1.0), Vec3::new(0.0, 1.0, -3.0)));
        assert!(!door.crosses(out(2.0, 1.0), Vec3::new(2.0, 1.0, -3.0)), "beside it");
        assert!(!door.crosses(out(0.0, 3.0), Vec3::new(0.0, 3.0, -3.0)), "over it");
        assert!(!door.crosses(out(0.0, 1.0), Vec3::new(0.0, 1.0, 1.0)), "short of it");
        assert!(!door.crosses(Vec3::new(-1.0, 1.0, 1.0), Vec3::new(1.0, 1.0, 1.0)), "along it");
        // Slantwise, it is where the line meets the plane that counts.
        assert!(door.crosses(Vec3::new(3.0, 1.0, 3.0), Vec3::new(-3.0, 1.0, -3.0)));
        assert!(!door.crosses(Vec3::new(3.0, 1.0, 3.0), Vec3::new(1.0, 1.0, -3.0)));
        // A rounded top takes in the middle and not the corners.
        let round = Passage { crown: 0.5, ..door };
        assert!(round.crosses(out(0.0, 2.4), Vec3::new(0.0, 2.4, -1.0)));
        assert!(!round.crosses(out(0.45, 2.4), Vec3::new(0.45, 2.4, -1.0)));
    }

    #[test]
    fn walking_in_and_out_changes_the_space_and_walking_round_does_not() {
        let door = door();
        let (before, within) = (Vec3::new(0.1, 1.0, 0.2), Vec3::new(0.1, 1.0, -0.2));
        let mut space = Space::Outside;
        space = door.follow(space, before, within);
        assert_eq!(space, Space::Room);
        // Stopping in the doorway changes nothing.
        assert_eq!(door.follow(space, within, within), Space::Room);
        assert_eq!(door.follow(space, within, before), Space::Outside);
        // Round the back, behind the plane but outside, and through from behind: that way it
        // is no door.
        assert_eq!(door.follow(Space::Outside, Vec3::new(3.0, 1.0, 1.0), Vec3::new(3.0, 1.0, -4.0)), Space::Outside);
        assert_eq!(door.follow(Space::Outside, within, before), Space::Outside);
    }

    #[test]
    fn the_eye_sees_the_room_through_the_opening_and_the_outside_past_it() {
        let door = door();
        let eye = Vec3::new(0.0, 1.0, 4.0);
        let (through, beside) = (Vec3::new(0.2, 1.0, -6.0), Vec3::new(4.0, 1.0, -6.0));
        assert!(door.sees(eye, through, Space::Room) && !door.sees(eye, through, Space::Outside));
        assert!(door.sees(eye, beside, Space::Outside) && !door.sees(eye, beside, Space::Room));
        // From behind there is no room to be seen, however the line goes.
        let back = Vec3::new(0.0, 1.0, -4.0);
        assert!(door.sees(back, eye, Space::Outside) && !door.sees(back, eye, Space::Room));
        // And from the room, the outside is what is through the opening.
        let door = Passage { eye: Space::Room, ..door };
        assert!(door.sees(back, eye, Space::Outside) && !door.sees(back, eye, Space::Room));
        assert!(door.sees(back, beside, Space::Room) && !door.sees(back, beside, Space::Outside));
    }

    /// A room behind the door with a window let into its far wall, at z = -10.
    fn windowed() -> Passage {
        let window = Porthole { middle: Vec3::new(0.0, 5.0, -10.5), radius: 2.0, way: Vec3::NEG_Z, wall: -0.5, hole: 1.9, floor: 4.0, ledge: 1.0 };
        Passage { eye: Space::Room, window, ..door() }
    }

    #[test]
    fn a_window_shows_the_outside_whichever_way_one_looks_through_it() {
        let room = windowed();
        let glass = room.window;
        // Standing in it: up, down, along and back over the wall alike.
        let eye = glass.middle + Vec3::new(0.2, 0.3, -0.6);
        for way in [Vec3::NEG_Z, Vec3::new(0.0, 1.0, -0.3), Vec3::new(1.0, 0.1, -0.2), Vec3::new(-1.0, -0.2, -0.6), Vec3::new(0.3, 0.9, 0.0)] {
            let far = eye + way * 300.0;
            assert!(room.sees(eye, far, Space::Outside) && !room.sees(eye, far, Space::Room), "{way}");
            // What is this side of the glass is the room still.
            let near = eye + way * 0.3;
            assert!(room.sees(eye, near, Space::Room) && !room.sees(eye, near, Space::Outside), "{way}");
        }
        // Across the room, through the hole and not beside it, nor through the floor.
        let eye = Vec3::new(0.0, 4.5, -3.0);
        assert!(room.sees(eye, Vec3::new(0.0, 5.5, -60.0), Space::Outside));
        assert!(room.sees(eye, Vec3::new(30.0, 5.5, -60.0), Space::Room));
        assert!(!room.sees(Vec3::new(0.0, 9.0, -3.0), Vec3::new(0.0, -20.0, -30.0), Space::Outside));
        // Back into the room from the window is not out of it.
        assert!(room.sees(glass.middle, Vec3::new(0.0, 5.0, -2.0), Space::Room));
    }

    #[test]
    fn from_outside_there_is_no_window() {
        let room = Passage { eye: Space::Outside, ..windowed() };
        let (eye, within) = (Vec3::new(0.0, 5.0, -30.0), room.window.middle);
        assert!(room.sees(eye, within, Space::Outside) && !room.sees(eye, within, Space::Room));
        assert!(room.window.exit(eye, Vec3::new(0.0, 5.0, -60.0)).is_none());
    }

    #[test]
    fn the_outside_is_drawn_when_only_the_window_is_in_view() {
        // All that is beyond z = -8 is in view: the window, and not the door.
        let planes = [(Vec3::NEG_Z, -8.0)];
        assert_eq!(windowed().seen(&planes), 3);
        assert_eq!(Passage { window: Porthole::default(), ..windowed() }.seen(&planes), 2);
        assert_eq!(Passage { eye: Space::Outside, ..windowed() }.seen(&planes), 1);
    }

    #[test]
    fn the_other_space_is_left_out_when_the_opening_is_out_of_view() {
        let door = door();
        let (before, away) = ([(Vec3::Z, 1.0)], [(Vec3::X, -20.0)]);
        assert_eq!((door.seen(&before), door.seen(&away)), (3, 1));
        assert_eq!(Passage { eye: Space::Room, ..door }.seen(&away), 2);
        // Shut, the room is hidden from outside; from the room the door is seen through.
        let shut = Passage { leaf: 0.0, ..door };
        assert_eq!(shut.seen(&before), 1);
        assert_eq!(Passage { eye: Space::Room, ..shut }.seen(&before), 3);
    }

    #[test]
    fn a_shut_leaf_hides_the_room_from_outside_only() {
        let shut = Passage { leaf: 0.0, ..Default::default() };
        let (outside, inside) = (Vec3::new(0.3, 1.0, 4.0), Vec3::new(0.0, 1.0, -4.0));
        assert!(!shut.sees(outside, inside, Space::Room) && shut.sees(outside, inside, Space::Outside));
        let from_room = Passage { eye: Space::Room, ..shut };
        assert!(from_room.sees(inside, outside, Space::Outside));
        // Half open, one side of the opening is uncovered and the other still hidden.
        let ajar = Passage { leaf: 0.8, ..Default::default() };
        let eye = Vec3::new(0.0, 1.0, 5.0);
        let seen: Vec<bool> = [-0.45, 0.45].map(|x| ajar.sees(eye, Vec3::new(x, 1.0, 0.0) + (Vec3::new(x, 1.0, 0.0) - eye) * 0.5, Space::Room)).to_vec();
        assert_ne!(seen[0], seen[1], "{seen:?}");
    }
}
