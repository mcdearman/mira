//! A planet's surface, and where things are on it.
//!
//! Six charts cover it, one to a side of a cube round it, each measured in metres along the
//! ground from its middle: near the middle a chart is as true as a plan of a field, and at its
//! edges it is drawn out by less than a third. Places are in 64-bit numbers, which are good to
//! far less than a millimetre on any planet. What is drawn is measured from a [`Frame`].

use mira::glam::{DMat3, DQuat, DVec2, DVec3, Vec2, Vec3};

/// The two ways along each chart, and out of the ground, in the planet's own axes. The third
/// is the first turned about the second by the right hand.
const SIDES: [(DVec3, DVec3); 6] = [(DVec3::X, DVec3::Y), (DVec3::Z, DVec3::X), (DVec3::Y, DVec3::Z), (DVec3::X, DVec3::NEG_Y), (DVec3::Z, DVec3::NEG_X), (DVec3::Y, DVec3::NEG_Z)];

/// How far past its edge a chart still counts, in metres: there the land is of both.
const BLEND: f64 = 1500.0;

/// A place on the ground: which chart, and where on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub side: u8,
    pub at: DVec2,
}

impl Spot {
    pub fn new(side: u8, at: DVec2) -> Self {
        Self { side, at }
    }
}

/// The ball itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Globe {
    pub radius: f64,
}

impl Globe {
    /// How far a chart goes from its middle to its edge.
    pub fn half(&self) -> f64 {
        self.radius * std::f64::consts::FRAC_PI_4
    }

    /// The way out of the ground at a spot, from the middle of the planet.
    pub fn way(&self, spot: Spot) -> DVec3 {
        let (u, n) = SIDES[spot.side as usize];
        let v = u.cross(n);
        (n + u * (spot.at.x / self.radius).tan() + v * (spot.at.y / self.radius).tan()).normalize()
    }

    /// Where on one chart a way out leads, if it is before that chart at all.
    fn on(&self, way: DVec3, side: u8) -> Option<DVec2> {
        let (u, n) = SIDES[side as usize];
        let out = way.dot(n);
        (out > 0.2).then(|| DVec2::new((way.dot(u) / out).atan(), (way.dot(u.cross(n)) / out).atan()) * self.radius)
    }

    /// The spot a way out leads to, on the chart that is its own.
    pub fn spot(&self, way: DVec3) -> Spot {
        let side = (0..6).max_by(|a, b| way.dot(SIDES[*a].1).total_cmp(&way.dot(SIDES[*b].1))).unwrap() as u8;
        Spot { side, at: self.on(way, side).unwrap_or(DVec2::ZERO) }
    }

    /// The charts that say what a place is like, and how much each counts: one, but for near
    /// its edge two, and in a corner three.
    pub fn charts(&self, spot: Spot, mut each: impl FnMut(Spot, f32)) {
        let half = self.half();
        if spot.at.abs().max_element() < half - BLEND {
            return each(spot, 1.0);
        }
        let way = self.way(spot);
        let counts = |at: DVec2| ((half + BLEND - at.abs().max_element()) / (2.0 * BLEND)).clamp(0.0, 1.0) as f32;
        let mut all = [(spot, 0.0f32); 6];
        let mut sum = 0.0;
        for (side, one) in all.iter_mut().enumerate() {
            if let Some(at) = self.on(way, side as u8) {
                let much = counts(at);
                *one = (Spot { side: side as u8, at }, much * much * (3.0 - 2.0 * much));
                sum += one.1;
            }
        }
        for (spot, much) in all {
            if much > 0.0 {
                each(spot, much / sum);
            }
        }
    }

    /// The spot some metres from another, over the edge of the chart if need be.
    pub fn beside(&self, spot: Spot, by: DVec2) -> Spot {
        self.settled(Spot { at: spot.at + by, ..spot })
    }

    /// The same place on the chart that is its own.
    pub fn settled(&self, spot: Spot) -> Spot {
        if spot.at.abs().max_element() <= self.half() { spot } else { self.spot(self.way(spot)) }
    }

    /// Metres between two spots, as the crow flies through the ground.
    pub fn apart(&self, a: Spot, b: Spot) -> f64 {
        self.way(a).distance(self.way(b)) * self.radius
    }
}

/// What the scene is measured from: a place, and the way its axes point, `y` up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Where the scene's nought is, from the middle of the planet.
    pub at: DVec3,
    /// From the scene's axes to the planet's.
    pub turn: DMat3,
}

impl Frame {
    /// Standing upright at a spot, `high` metres over the round of the planet, with the scene's
    /// `x` and `z` along the chart's two ways, turned to the left by `heading`.
    pub fn standing(globe: &Globe, spot: Spot, high: f64, heading: f64) -> Self {
        let up = globe.way(spot);
        let (u, _) = SIDES[spot.side as usize];
        let x = (u - up * u.dot(up)).normalize();
        let z = x.cross(up);
        let (sin, cos) = heading.sin_cos();
        let (x, z) = (x * cos - z * sin, x * sin + z * cos);
        Self { at: up * (globe.radius + high), turn: DMat3::from_cols(x, up, z) }
    }

    /// The frame at a place on this one's level, turned no more than standing upright there
    /// asks for, and as high over the round of the planet.
    pub fn gone(&self, globe: &Globe, to: Vec2) -> Self {
        let high = self.at.length() - globe.radius;
        let there = self.to_planet(Vec3::new(to.x, 0.0, to.y));
        let up = there.normalize();
        let lean = DQuat::from_rotation_arc(self.turn * DVec3::Y, up);
        Self { at: up * (globe.radius + high), turn: DMat3::from_quat(lean) * self.turn }
    }

    pub fn to_planet(&self, p: Vec3) -> DVec3 {
        self.at + self.turn * p.as_dvec3()
    }

    pub fn to_scene(&self, p: DVec3) -> DVec3 {
        self.turn.transpose() * (p - self.at)
    }

    /// How a thing that is turned one way on the planet is turned in the scene.
    pub fn turned(&self) -> DQuat {
        DQuat::from_mat3(&self.turn.transpose())
    }

    /// The middle of the planet, from the scene's nought.
    pub fn middle(&self) -> DVec3 {
        self.to_scene(DVec3::ZERO)
    }

    /// The spot under a place in the scene, and how high the place is over the round of the
    /// planet.
    pub fn under(&self, globe: &Globe, p: Vec3) -> (Spot, f64) {
        let p = self.to_planet(p);
        (globe.spot(p), p.length() - globe.radius)
    }

    /// The spot under a place on the scene's level, and how high the scene's level is there
    /// over the round of the planet: more, the further off, as the ground falls away.
    pub fn over(&self, globe: &Globe, p: Vec2) -> (Spot, f64) {
        self.under(globe, Vec3::new(p.x, 0.0, p.y))
    }

    /// The spots under places near one another, by what is straight there: exact at `p`, and
    /// good to a millimetre for some tens of metres round it.
    pub fn chart(&self, globe: &Globe, p: Vec2) -> Near {
        let (spot, _) = self.over(globe, p);
        // A long way round for a small difference, so that it is not lost in the numbers.
        const E: f64 = 16.0;
        let to = |by: Vec2| {
            let way = self.to_planet(Vec3::new(p.x + by.x, 0.0, p.y + by.y));
            globe.on(way.normalize(), spot.side).unwrap_or(spot.at)
        };
        let e = E as f32;
        let x = (to(Vec2::X * e) - to(Vec2::X * -e)) / (2.0 * E);
        let y = (to(Vec2::Y * e) - to(Vec2::Y * -e)) / (2.0 * E);
        Near { spot, x, y }
    }
}

/// A frame's plan laid on a chart, about one place: see [`Frame::chart`].
#[derive(Clone, Copy, Debug)]
pub struct Near {
    pub spot: Spot,
    pub x: DVec2,
    pub y: DVec2,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::Dice;

    const EARTH: Globe = Globe { radius: 6_371_000.0 };

    fn anywhere(dice: &mut Dice) -> Spot {
        let half = EARTH.half();
        let c = |d: &mut Dice| (d.unit() as f64 * 2.0 - 1.0) * half;
        Spot::new((dice.next() % 6) as u8, DVec2::new(c(dice), c(dice)))
    }

    #[test]
    fn every_spot_is_found_again_and_every_way_has_one() {
        let mut dice = Dice::new(1);
        for _ in 0..2000 {
            let spot = anywhere(&mut dice);
            let again = EARTH.spot(EARTH.way(spot));
            assert!(again.side == spot.side && again.at.distance(spot.at) < 1e-4, "{spot:?} {again:?}");
        }
    }

    #[test]
    fn a_metre_on_a_chart_is_about_a_metre_on_the_ground() {
        let mut dice = Dice::new(2);
        for k in 0..2000 {
            let spot = if k == 0 { Spot::new(0, DVec2::ZERO) } else { anywhere(&mut dice) };
            let long = |by: DVec2| EARTH.apart(spot, Spot::new(spot.side, spot.at + by)) / by.length();
            for by in [DVec2::X, DVec2::Y] {
                let long = long(by * 100.0);
                assert!((0.68..1.001).contains(&long), "{spot:?} {long}");
                assert!(k > 0 || (long - 1.0).abs() < 1e-6, "true in the middle: {long}");
            }
        }
    }

    #[test]
    fn what_two_charts_say_passes_from_one_to_the_other() {
        // Across an edge, and through a corner: no chart's part changes by a jump, and all of
        // them come to one.
        let half = EARTH.half();
        for (from, by) in [(DVec2::new(half - 4000.0, 1234.0), DVec2::X), (DVec2::new(half - 4000.0, half - 3900.0), DVec2::ONE)] {
            let mut last = [0.0f32; 6];
            for i in 0..800 {
                let spot = EARTH.settled(Spot::new(2, from + by * i as f64 * 10.0));
                let (mut now, mut sum) = ([0.0f32; 6], 0.0);
                EARTH.charts(spot, |one, much| {
                    now[one.side as usize] = much;
                    sum += much;
                    assert!(EARTH.way(one).distance(EARTH.way(spot)) * EARTH.radius < 1e-3, "the same place");
                });
                assert!((sum - 1.0).abs() < 1e-5);
                if i > 0 {
                    for (a, b) in now.iter().zip(last) {
                        assert!((a - b).abs() < 0.02, "at {i}: {now:?} after {last:?}");
                    }
                }
                last = now;
            }
            assert!(last[2] == 0.0, "it has gone over: {last:?}");
        }
    }

    #[test]
    fn a_frame_stands_upright_and_gives_back_what_it_is_given() {
        let mut dice = Dice::new(3);
        for _ in 0..200 {
            let spot = anywhere(&mut dice);
            let frame = Frame::standing(&EARTH, spot, 120.0, dice.unit() as f64 * 6.0);
            assert!((frame.turn.determinant() - 1.0).abs() < 1e-9, "right-handed");
            assert!((frame.turn * DVec3::Y).distance(EARTH.way(spot)) < 1e-12);
            let p = Vec3::new(dice.between(-3000.0, 3000.0), dice.between(-10.0, 500.0), dice.between(-3000.0, 3000.0));
            assert!(frame.to_scene(frame.to_planet(p)).as_vec3().distance(p) < 1e-3);
            let (under, high) = frame.over(&EARTH, Vec2::ZERO);
            assert!(EARTH.apart(under, spot) < 1e-3 && (high - 120.0).abs() < 1e-6);
            // The ground falls away under the level: 8 cm in the first kilometre.
            let (_, high) = frame.over(&EARTH, Vec2::X * 1000.0);
            assert!((high - 120.0 - 0.0785).abs() < 0.001, "{high}");
        }
        // In the middle of the first chart the scene's axes are the chart's.
        let frame = Frame::standing(&EARTH, Spot::new(0, DVec2::ZERO), 0.0, 0.0);
        let near = frame.chart(&EARTH, Vec2::new(30.0, -20.0));
        assert!(near.spot.at.distance(DVec2::new(30.0, -20.0)) < 1e-3 && near.x.distance(DVec2::X) < 1e-4 && near.y.distance(DVec2::Y) < 1e-4, "{near:?}");
    }
}
