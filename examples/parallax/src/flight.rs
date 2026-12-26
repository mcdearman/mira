//! How the ship is flown: from high over a planet down to its ground, and up again. It goes where
//! it is steered and hangs where it is let go, as fast as it is high, so that nothing takes long
//! and nothing goes by too quickly to be seen.

use mira::glam::{DMat3, DQuat, DVec2, DVec3, Vec2, Vec3};

use crate::{
    globe::{Frame, Globe},
    land::Land,
    noise::smoothstep,
};

/// No nearer to the ground than this, in metres, until it sets down.
pub const HOVERS: f64 = 3.0;
/// It can be asked to set down when it is no higher than this.
const LOW: f64 = 45.0;
/// How long it takes to set down.
const SETS: f32 = 3.4;
/// Higher than this the painted sky is not seen, and it goes no lower while one is being painted.
pub const AIRLESS: f64 = 15_000.0;

/// What is asked of it: right, up and ahead, each from -1 to 1, by the way one looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Steer {
    pub go: Vec3,
    pub fast: bool,
}

/// Setting itself down.
pub struct Setting {
    from: Frame,
    pub to: Frame,
    pub t: f32,
}

/// The ship off the ground.
pub struct Flight {
    /// Where it is, upright.
    pub level: Frame,
    /// How it moves, by its own level axes, in metres a second.
    pub velocity: DVec3,
    /// How high over the ground or the water under it.
    pub over: f64,
    pub setting: Option<Setting>,
}

/// How fast it goes along and how fast up or down, in metres a second, so high over the ground.
fn speeds(over: f64, fast: bool) -> (f64, f64, f64) {
    let quick = if fast { 2.4 } else { 1.0 };
    (((9.0 + over * 0.5) * quick).min(400_000.0), (7.0 + over * 0.24) * quick, (2.2 + (over - HOVERS).max(0.0) * 0.2) * quick)
}

impl Frame {
    /// This frame moved by so much along its own axes, and stood upright again there.
    pub fn flown(self, by: DVec3) -> Self {
        let at = self.at + self.turn * by;
        let lean = DQuat::from_rotation_arc((self.turn * DVec3::Y).normalize(), at.normalize());
        // Kept square, however many times this is done.
        let turn = DMat3::from_quat(lean) * self.turn;
        let y = at.normalize();
        let x = turn.y_axis.cross(turn.z_axis);
        let x = (x - y * x.dot(y)).normalize();
        Self { at, turn: DMat3::from_cols(x, y, x.cross(y)) }
    }

    /// This frame leaning forward by so many radians, over what lies before its door.
    pub fn tipped(self, by: f64) -> Self {
        Self { turn: self.turn * DMat3::from_rotation_x(by), ..self }
    }

    /// Part of the way from one frame to another.
    fn between(self, to: Self, t: f64) -> Self {
        let (a, b) = (DQuat::from_mat3(&self.turn), DQuat::from_mat3(&to.turn));
        Self { at: self.at.lerp(to.at, t), turn: DMat3::from_quat(a.slerp(b, t)) }
    }

    pub fn high(&self, globe: &Globe) -> f64 {
        self.at.length() - globe.radius
    }
}

/// How far it leans over the planet so high up: from space its door looks out on the world, and
/// near the ground it stands upright.
fn leans(high: f64) -> f64 {
    0.62 * smoothstep(60_000.0, 420_000.0, high as f32) as f64
}

impl Flight {
    pub fn new(level: Frame) -> Self {
        Self { level, velocity: DVec3::ZERO, over: 1e9, setting: None }
    }

    /// Hanging over a spot, as high as one goes to see a whole side of the planet.
    pub fn over_all(land: &Land, by: Frame) -> Self {
        let up = by.at.normalize();
        Self::new(Frame { at: up * land.globe.radius * 1.19, ..by })
    }

    /// The highest it goes, over the round of the planet.
    fn most(globe: &Globe) -> f64 {
        globe.radius * 1.2
    }

    /// Whether it hangs still, and one may step out of it.
    pub fn still(&self) -> bool {
        self.setting.is_none() && self.velocity.length() < 0.35 + self.over * 1e-4
    }

    /// Where the ship is.
    pub fn frame(&self, globe: &Globe) -> Frame {
        match &self.setting {
            Some(setting) => {
                let t = (setting.t / SETS).clamp(0.0, 1.0);
                // Over the place first, and then down on it, softly.
                let (over, down) = (smoothstep(0.0, 0.6, t) as f64, smoothstep(0.25, 1.0, t) as f64);
                let mut at = setting.from.between(setting.to, over);
                let high = setting.from.high(globe) + (setting.to.high(globe) - setting.from.high(globe)) * down;
                at.at = at.at.normalize() * (globe.radius + high);
                at
            }
            None => self.level.tipped(leans(self.level.high(globe))),
        }
    }

    /// Begins to set down on a place, unless it is too high up.
    pub fn may_set_down(&self) -> bool {
        self.setting.is_none() && self.over < LOW
    }

    pub fn set_down(&mut self, to: Frame) {
        self.setting = Some(Setting { from: self.level, to, t: 0.0 });
        self.velocity = DVec3::ZERO;
    }

    /// Moves it on by a moment; `lowest` is as low as it may go over the round of the planet for now.
    /// Whether it has set down.
    pub fn step(&mut self, dt: f32, land: &Land, steer: Steer, yaw: f32, lowest: f64) -> bool {
        if let Some(setting) = &mut self.setting {
            setting.t += dt;
            if setting.t >= SETS {
                self.level = setting.to;
                return true;
            }
            return false;
        }
        let globe = &land.globe;
        // In short steps where frames are long: near the ground it slows as it goes.
        let parts = (dt * 60.0).ceil().max(1.0) as usize;
        for _ in 0..parts {
            let dt = (dt / parts as f32) as f64;
            let ground = Self::ground(land, &self.level, DVec2::ZERO, self.over);
            let high = self.level.high(globe);
            self.over = high - ground;
            let (along, up, down) = speeds(self.over.max(HOVERS), steer.fast);
            let ahead = Vec2::new(yaw.sin(), yaw.cos());
            let go = ahead * steer.go.z + Vec2::new(-ahead.y, ahead.x) * steer.go.x;
            let rise = if steer.go.y > 0.0 { up } else { down } * steer.go.y as f64;
            let want = DVec3::new(go.x as f64 * along, rise, go.y as f64 * along);
            self.velocity += (want - self.velocity) * (1.0 - (-2.6 * dt).exp());
            // Land that rises before it lifts it.
            let soon = DVec2::new(self.velocity.x, self.velocity.z) * 0.8;
            let least = ground.max(Self::ground(land, &self.level, soon, self.over)) + HOVERS;
            let least = least.max(lowest);
            let next = high + self.velocity.y * dt;
            let next = if next >= least { next } else if high > least { least } else { (high + (along * 0.9 + 12.0) * dt).min(least).max(next) };
            let next = next.min(Self::most(globe));
            if next < least + 0.01 || next >= Self::most(globe) {
                self.velocity.y = if steer.go.y < 0.0 { self.velocity.y.max(0.0) } else { self.velocity.y };
            }
            let mut level = self.level.flown(DVec3::new(self.velocity.x, 0.0, self.velocity.z) * dt);
            // And whatever is there is under it.
            let ground = Self::ground(land, &level, DVec2::ZERO, self.over);
            let next = next.max(ground + HOVERS * 0.5);
            level.at = level.at.normalize() * (globe.radius + next);
            self.level = level;
            self.over = next - ground;
        }
        false
    }

    /// How high the ground or the water is near by, over the round of the planet.
    fn ground(land: &Land, level: &Frame, by: DVec2, over: f64) -> f64 {
        let way = level.at.normalize() + level.turn * DVec3::new(by.x, 0.0, by.y) / land.globe.radius;
        // From high up only the great shapes matter.
        let stand = land.stand(land.globe.spot(way.normalize()), (over.min(1e7) as f32 * 0.02).min(20_000.0));
        stand.water.unwrap_or(f32::MIN).max(stand.high) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{land::HOME, worlds::Choice};

    fn over(world: usize) -> (Land, Flight) {
        let land = Land::new(Choice { world, late: false, seed: 7 });
        let flight = Flight::over_all(&land, Frame::standing(&land.globe, HOME, 0.0, 0.4));
        (land, flight)
    }

    /// From the height of space to just over the ground takes about a minute, and half that in a hurry.
    #[test]
    fn it_comes_down_in_about_a_minute() {
        for world in 0..4 {
            for (fast, most) in [(false, 90.0), (true, 45.0)] {
                for dt in [1.0 / 60.0, 1.0 / 12.0] {
                    let (land, mut flight) = over(world);
                    let mut t = 0.0;
                    while flight.over > 6.0 && t < 200.0 {
                        flight.step(dt, &land, Steer { go: Vec3::NEG_Y, fast }, 0.0, -1e9);
                        t += dt;
                    }
                    assert!(t > 15.0 && t < most, "world {world}: {t} s");
                    assert!(flight.may_set_down() && flight.over > 1.0, "{}", flight.over);
                    // Straight down is where it was over.
                    let spot = land.globe.spot(flight.level.at.normalize());
                    assert!(land.globe.apart(spot, HOME) < 1.0);
                }
            }
        }
    }

    /// Low over broken country it goes over what is before it, and never into the ground.
    #[test]
    fn it_never_goes_into_the_ground() {
        for world in 0..4 {
            let (land, mut flight) = over(world);
            flight.level.at = flight.level.at.normalize() * (land.globe.radius + 800.0);
            for k in 0..3000 {
                let down = if k % 700 < 300 { -1.0 } else { 0.0 };
                flight.step(1.0 / 25.0, &land, Steer { go: Vec3::new(0.0, down, 1.0), fast: k % 900 > 500 }, 0.3, -1e9);
                let spot = land.globe.spot(flight.level.at.normalize());
                let ground = land.height(spot, 1.0) as f64;
                assert!(flight.level.high(&land.globe) > ground + 0.3, "world {world}, step {k}: {} over {ground}", flight.level.high(&land.globe));
                let y = flight.level.turn * DVec3::Y;
                assert!(y.distance(flight.level.at.normalize()) < 1e-9 && (flight.level.turn.determinant() - 1.0).abs() < 1e-9);
            }
        }
    }

    /// Let go it hangs still, and while a sky is being made it waits above the air.
    #[test]
    fn it_hangs_where_it_is_let_go() {
        let (land, mut flight) = over(0);
        flight.step(1.0, &land, Steer { go: Vec3::Z, fast: true }, 0.0, -1e9);
        assert!(!flight.still());
        for _ in 0..200 {
            flight.step(0.1, &land, Steer::default(), 0.0, -1e9);
        }
        assert!(flight.still());
        for _ in 0..4000 {
            flight.step(0.05, &land, Steer { go: Vec3::NEG_Y, fast: true }, 0.0, AIRLESS);
        }
        assert!((flight.level.high(&land.globe) - AIRLESS).abs() < 60.0, "{}", flight.level.high(&land.globe));
    }
}
