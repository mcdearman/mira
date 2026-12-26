//! The way the ship's door moves. It opens for whoever comes to it, sooner and faster the faster
//! they come, so that it is out of their way by the time they are there, and further when they
//! come from the side it swings to. It never closes on anyone.

use mira::glam::{Vec2, Vec3};

use crate::case::{self, SILL, TALL, WIDE, WIDTH};

pub struct Door {
    /// How far it is turned, in radians.
    pub turned: f32,
    /// Whether it is wanted open.
    pub wanted: bool,
    /// Whether that was asked for by hand, and is left at that.
    pub held: bool,
    rate: f32,
    /// How far it opens this time.
    full: f32,
}

/// Turned so far, one goes in past it.
pub const PASSABLE: f32 = 0.95;
/// Turned so far, it is clear of one who comes straight in.
const CLEAR: f32 = 1.3;
/// It can be laid back so far.
const BACK: f32 = 2.9;
/// It starts to open for one who will be there in so many seconds.
const SOON: f32 = 1.5;
/// As fast as it ever turns, in radians a second.
const FAST: f32 = 16.0;

/// Someone about the door: where their feet are, how they move, and whether they are in the hall.
#[derive(Clone, Copy, Debug)]
pub struct Comer {
    pub at: Vec3,
    pub going: Vec3,
    pub within: bool,
}

impl Comer {
    fn side(&self) -> f32 {
        if self.within { -1.0 } else { 1.0 }
    }

    /// In how many seconds they will be in the doorway if they go on as they do, and how far
    /// from the middle of it, if that is where they are going.
    pub fn arrives(&self) -> Option<(f32, Vec3)> {
        let toward = -self.going.z * self.side();
        let away = self.at.z * self.side();
        if toward < 0.4 || away < -0.2 {
            return None;
        }
        let t = away.max(0.0) / toward;
        let there = self.at + self.going * t;
        let meant = there.x.abs() < WIDTH * 0.5 + 0.7 && (-1.5..SILL + TALL).contains(&there.y);
        (t < 6.0 && meant).then_some((t, there))
    }

    fn from_hinge(&self) -> Vec2 {
        Vec2::new(self.at.x + WIDTH * 0.5, self.at.z - 0.03)
    }

    /// What to change their way by, a second, to go in through the middle of the doorway and
    /// neither over nor into its frame. Nothing while they are well on their way in.
    pub fn led(&self, flying: bool) -> Vec3 {
        let Some((t, there)) = self.arrives().filter(|(t, _)| *t < 1.3) else { return Vec3::ZERO };
        let (near, quick) = (t.max(0.12), 5.0);
        let aside = there.x - there.x.clamp(-0.16, 0.16);
        // As low as the sill and as high as the head goes under the frame.
        let up = if flying { there.y - there.y.clamp(SILL + 0.06, SILL + 0.3) } else { 0.0 };
        Vec3::new(-aside, -up, 0.0) / near * quick
    }
}

impl Default for Door {
    fn default() -> Self {
        Self { turned: 0.0, wanted: false, held: false, rate: 0.0, full: WIDE }
    }
}

impl Door {
    pub fn passable(&self) -> bool {
        self.turned > PASSABLE
    }

    /// Moves it on by a moment. `near` is whether someone stands by it, and `may` whether it may
    /// be opened at all.
    pub fn step(&mut self, dt: f32, comer: Comer, near: bool, may: bool) {
        let coming = comer.arrives().filter(|(t, _)| *t < SOON);
        if !near && coming.is_none() {
            self.held = false;
        }
        if !self.held {
            self.wanted = near || coming.is_some();
        }
        self.wanted &= may;

        let hinge = comer.from_hinge();
        let (far, round) = (hinge.length(), hinge.y.atan2(hinge.x));
        let before = !comer.within && hinge.y > 0.0 && comer.at.y < case::TOP;
        if self.wanted && self.turned < WIDE {
            // Laid back as far as it takes, for one who comes from where it swings to.
            self.full = if before && far < 30.0 && round > WIDE - 0.55 { (round + 0.6).clamp(WIDE, BACK) } else { WIDE };
        }
        // Someone in its way as it closes stops it.
        let within_reach = before && far < WIDTH + 0.35 && round < self.turned + 0.4;
        let want = if self.wanted {
            self.full
        } else if within_reach && may {
            self.turned
        } else {
            0.0
        };

        // It swings with weight: quick in the middle, slow at both ends.
        let left = want - self.turned;
        let mut pace = (2.4 * left.abs().sqrt()).clamp(0.12, 2.2);
        let turned = self.turned;
        let mut in_time = |(needs, reach): (f32, f32)| {
            if turned < needs {
                pace = pace.max((needs - turned) / (reach - 0.05).max(0.03)).min(FAST);
            }
        };
        if let Some((t, _)) = coming.filter(|_| left > 0.0) {
            let reach = if comer.within { t - 0.12 } else { t };
            in_time((CLEAR, reach));
        }
        let closing = -(comer.going.x * hinge.x + comer.going.z * hinge.y) / far.max(0.1);
        if left > 0.0 && before && closing > 0.3 {
            // Out of the way before they are within its sweep.
            in_time((if self.full > WIDE { self.full - 0.1 } else { CLEAR }, (far - WIDTH - 0.6) / closing));
        }
        let want_rate = pace * left.signum() * if left.abs() < 1e-4 { 0.0 } else { 1.0 };
        // Its weight is felt unless there is no time for it.
        self.rate = if want_rate > 2.0 { want_rate } else { self.rate + (want_rate - self.rate) * (1.0 - (-9.0 * dt).exp()) };
        let went = self.rate * dt;
        self.turned = if went.abs() >= left.abs() && went * left >= 0.0 {
            self.rate = 0.0;
            want
        } else {
            (self.turned + went).clamp(0.0, BACK)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever comes, at a walk, at a run or flying, from before it or from either side, finds
    /// it open when they are there, and is not met by it on the way.
    #[test]
    fn it_is_open_by_the_time_they_come() {
        for frames in [60.0f32, 30.0, 15.0] {
            for speed in [0.8f32, 1.55, 4.4, 8.0, 16.0, 40.0] {
                for (from, within) in [(-1.15f32, false), (-0.8, false), (0.0, false), (0.6, false), (1.15, false), (0.0, true), (-0.1, true), (0.1, true)] {
                    let mut door = Door::default();
                    let side = if within { -1.0 } else { 1.0 };
                    let way = Vec3::new(from.sin(), 0.0, from.cos() * side);
                    let far = 4.0 + speed * 2.5;
                    let dt = 1.0 / frames;
                    let mut gone = 0.0;
                    while gone < far {
                        gone += speed * dt;
                        let at = way * (far - gone).max(0.0) + Vec3::Y * SILL;
                        let comer = Comer { at, going: -way * speed, within };
                        door.step(dt, comer, at.with_y(0.0).length() < 3.1, true);
                        let (sin, cos) = door.turned.sin_cos();
                        let foot = comer.from_hinge();
                        let on = foot.dot(Vec2::new(cos, sin)).clamp(0.0, WIDTH);
                        let off = foot.distance(Vec2::new(cos, sin) * on);
                        let case = format!("{speed} m/s from {from} in the hall: {within}, at {frames} frames a second, {at}, door at {}", door.turned);
                        assert!(within || off > 0.24 || at.z < 0.1, "it is in the way: {off} m, {case}");
                        assert!(at.z.abs() > 0.45 || door.passable(), "it is not open: {case}");
                    }
                }
            }
        }
    }

    /// It stays shut for one who goes by, and for one who flies over.
    #[test]
    fn it_opens_for_nobody_else() {
        let mut door = Door::default();
        for k in 0..200 {
            let t = k as f32 * 0.02;
            door.step(0.02, Comer { at: Vec3::new(-20.0 + 16.0 * t, 0.0, 6.0), going: Vec3::X * 16.0, within: false }, false, true);
            assert_eq!(door.turned, 0.0);
            door.step(0.02, Comer { at: Vec3::new(0.0, 8.0, 30.0 - 16.0 * t), going: Vec3::NEG_Z * 16.0, within: false }, false, true);
            assert_eq!(door.turned, 0.0);
        }
    }

    /// And it does not close on one who stands in its way.
    #[test]
    fn it_never_closes_on_anyone() {
        let mut door = Door::default();
        let stands = Comer { at: Vec3::new(0.3, SILL, 0.9), going: Vec3::ZERO, within: false };
        (0..200).for_each(|_| door.step(0.02, stands, true, true));
        assert_eq!(door.turned, WIDE);
        (door.held, door.wanted) = (true, false);
        (0..200).for_each(|_| door.step(0.02, stands, true, true));
        assert!(door.turned > 1.0, "{}", door.turned);
        let gone = Comer { at: Vec3::new(0.3, SILL, 9.0), ..stands };
        (0..200).for_each(|_| door.step(0.02, gone, false, true));
        assert_eq!(door.turned, 0.0);
    }

    /// Those who aim a little wrong are led in through the middle.
    #[test]
    fn one_is_led_in() {
        for (x, y, speed, frames) in [(1.0f32, 0.9f32, 16.0f32, 25.0f32), (-0.9, 1.4, 16.0, 60.0), (0.7, 0.0, 4.4, 30.0), (0.0, 1.2, 8.0, 20.0)] {
            let mut comer = Comer { at: Vec3::new(x, y, speed * 1.6), going: Vec3::NEG_Z * speed, within: false };
            while comer.at.z > 0.2 {
                comer.going += comer.led(true) / frames;
                comer.at += comer.going / frames;
            }
            assert!(comer.at.x.abs() < 0.4 && (SILL - 0.05..SILL + 0.45).contains(&comer.at.y), "{comer:?}");
        }
    }
}
