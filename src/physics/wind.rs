//! The air: one wind that everything blown reads, and fans that blow where they are put.
//!
//! [`Wind`] is the day's wind: how fast, which way, how gusty and how much it swirls. Put one in a
//! scene and it is the wind; with none, the [`Sky`]'s wind is, and with neither a light breeze.
//! [`WindZone`] blows harder, or another way, inside its box or ball: a fan, a draught through a
//! door, an updraft over a fire. [`Air`] is both of them together, worked out each step, and is
//! what cloth, ropes, smoke and dust ask: `air.velocity(at, time)`.
//!
//! A gust is a lump of faster air carried along by the wind itself, so the same gust reaches a
//! flag and the grass behind it one after the other, as it does outdoors.

use glam::Vec3;

use crate::{
    ecs::{Component, Query, Res, ResMut},
    noise::gradient3,
    reflect::Reflect,
    render::Sky,
    sim::SimClock,
    transform::GlobalTransform,
};

/// How fast the air moves with no wind and no sky set, in metres a second.
pub const BREEZE: f32 = 4.0;
/// The fastest wind taken, in metres a second: a hurricane's.
pub const MOST_WIND: f32 = 80.0;

/// The day's wind. There is one: the first is it, wherever its entity is.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Wind", default)]
pub struct Wind {
    /// Metres a second, on average. A breeze is 3 to 5, a gale 20.
    pub speed: f32,
    /// Which way it blows, in degrees clockwise from -Z as seen from above (as a sky's does).
    pub toward: f32,
    /// How much it rises and falls in gusts: 0 steady, 1 gusts twice as fast as the average and
    /// lulls of nearly nothing.
    pub gusts: f32,
    /// How much it swirls and changes direction, 0 to 1.
    pub turbulence: f32,
    /// How big a gust is, in metres along the wind.
    pub gust_size: f32,
}

impl Component for Wind {}

impl Default for Wind {
    fn default() -> Self {
        Self { speed: BREEZE, toward: 70.0, gusts: 0.45, turbulence: 0.3, gust_size: 24.0 }
    }
}

impl Wind {
    /// No wind at all.
    pub fn still() -> Self {
        Self { speed: 0.0, ..Self::default() }
    }

    /// A gale: twenty metres a second, in hard gusts.
    pub fn gale() -> Self {
        Self { speed: 20.0, gusts: 0.7, turbulence: 0.45, gust_size: 40.0, ..Self::default() }
    }

    fn sound(&self) -> Self {
        let usual = Self::default();
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        Self {
            speed: within(self.speed, 0.0, MOST_WIND, usual.speed),
            toward: within(self.toward, -1e4, 1e4, usual.toward),
            gusts: within(self.gusts, 0.0, 1.0, usual.gusts),
            turbulence: within(self.turbulence, 0.0, 1.0, usual.turbulence),
            gust_size: within(self.gust_size, 1.0, 1e4, usual.gust_size),
        }
    }
}

/// The shape a [`WindZone`] blows in, round its entity.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.WindShape")]
pub enum WindShape {
    /// A box with these half sizes, turned as the entity is.
    Box { half: Vec3 },
    /// A ball of this radius.
    Ball { radius: f32 },
}

/// How a [`WindZone`] blows.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.WindKind")]
pub enum WindKind {
    /// Along the entity's forward (-Z), as a fan does.
    Along,
    /// Out from its middle (in, if `speed` is less than nothing).
    Out,
    /// Round its up axis, as a whirlwind does, and a little up.
    Round,
}

/// Air that moves otherwise inside a box or a ball: a fan, a draught, an updraft. It adds to the
/// day's wind, fading from its full speed at the middle to nothing at its edge as `falloff` says.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.WindZone", default)]
pub struct WindZone {
    pub shape: WindShape,
    pub kind: WindKind,
    /// Metres a second, at its middle.
    pub speed: f32,
    /// How much of the way to its edge it keeps its full speed: 1 all the way, 0 only at its middle.
    pub falloff: f32,
    /// Whether the day's wind blows inside it too, or it is sheltered: 0 sheltered, 1 not.
    pub outside: f32,
    /// How much it flutters, 0 to 1.
    pub flutter: f32,
}

impl Component for WindZone {}

impl Default for WindZone {
    fn default() -> Self {
        Self { shape: WindShape::Box { half: Vec3::new(1.5, 1.5, 4.0) }, kind: WindKind::Along, speed: 8.0, falloff: 0.5, outside: 1.0, flutter: 0.3 }
    }
}

impl WindZone {
    /// A fan: a column of air four metres long blowing forward.
    pub fn fan() -> Self {
        Self::default()
    }

    /// Hot air rising over a fire: a column three metres tall going up.
    pub fn updraft() -> Self {
        Self { shape: WindShape::Box { half: Vec3::new(1.0, 3.0, 1.0) }, kind: WindKind::Round, speed: 3.0, falloff: 0.3, ..Self::default() }
    }

    /// Still air: a room, a cave, a lee.
    pub fn shelter(half: Vec3) -> Self {
        Self { shape: WindShape::Box { half }, speed: 0.0, outside: 0.0, flutter: 0.0, ..Self::default() }
    }
}

/// One [`WindZone`] as a step takes it.
#[derive(Clone, Copy, Debug)]
struct Zone {
    at: Vec3,
    turn: glam::Quat,
    shape: WindShape,
    kind: WindKind,
    speed: f32,
    falloff: f32,
    outside: f32,
    flutter: f32,
}

/// The air, as it is this step: the day's wind and every zone. Worked out each step; read it, don't
/// set it (set [`Wind`] and [`WindZone`]s instead).
#[derive(Clone, Debug)]
pub struct Air {
    /// The day's wind, as a velocity on average, in metres a second.
    pub average: Vec3,
    gusts: f32,
    turbulence: f32,
    gust_size: f32,
    zones: Vec<Zone>,
    /// Seconds, for the gusts.
    pub time: f32,
}

impl Default for Air {
    fn default() -> Self {
        Self::from_wind(&Wind::default(), 0.0)
    }
}

impl Air {
    /// The air of one wind and no zones.
    pub fn from_wind(wind: &Wind, toward_north: f32) -> Self {
        let wind = wind.sound();
        let (sin, cos) = (wind.toward + toward_north).to_radians().sin_cos();
        Self {
            average: Vec3::new(sin, 0.0, -cos) * wind.speed,
            gusts: wind.gusts,
            turbulence: wind.turbulence,
            gust_size: wind.gust_size,
            zones: Vec::new(),
            time: 0.0,
        }
    }

    /// No air moving anywhere.
    pub fn still() -> Self {
        Self::from_wind(&Wind::still(), 0.0)
    }

    /// The day's wind at a place and time: the average, carried gusts and swirls.
    pub fn wind_at(&self, at: Vec3, time: f32) -> Vec3 {
        let speed = self.average.length();
        if speed < 1e-4 {
            return Vec3::ZERO;
        }
        let along = self.average / speed;
        // Gusts are carried along with the wind: the noise is looked up where the air now at `at`
        // was when the day began.
        let carried = (at - self.average * time) / self.gust_size;
        let gust = gradient3(carried, 0x51ed) * 1.4 + gradient3(carried * 2.3 + Vec3::splat(17.0), 0x51ee) * 0.6;
        let strength = (1.0 + self.gusts * gust * 1.4).max(0.05);
        let swirl = carried * 1.7 + Vec3::new(0.0, time * 0.15, 0.0);
        let aside = Vec3::new(gradient3(swirl, 0x5a1), gradient3(swirl, 0x5a2) * 0.35, gradient3(swirl, 0x5a3));
        let aside = aside - along * aside.dot(along);
        (along + aside * self.turbulence * 1.2) * speed * strength
    }

    /// How fast and which way the air moves at a place and time, in metres a second: the day's wind
    /// and every zone there.
    pub fn velocity(&self, at: Vec3, time: f32) -> Vec3 {
        let mut outside = 1.0f32;
        let mut moved = Vec3::ZERO;
        for zone in &self.zones {
            let local = zone.turn.inverse() * (at - zone.at);
            // How far toward its edge, 0 at its middle and 1 at the edge.
            let out = match zone.shape {
                WindShape::Box { half } => (local.abs() / half.max(Vec3::splat(1e-3))).max_element(),
                WindShape::Ball { radius } => local.length() / radius.max(1e-3),
            };
            if out >= 1.0 {
                continue;
            }
            let full = zone.falloff.clamp(0.0, 1.0);
            let strength = if out <= full { 1.0 } else { 1.0 - crate::noise::smoothstep(full, 1.0, out) };
            outside = outside.min(1.0 - (1.0 - zone.outside) * strength);
            let flutter = 1.0 + zone.flutter * gradient3(local * 0.8 + Vec3::new(0.0, 0.0, time * 3.1), 0xfa0) * 0.8;
            let way = match zone.kind {
                WindKind::Along => zone.turn * Vec3::NEG_Z,
                WindKind::Out => (at - zone.at).normalize_or_zero(),
                WindKind::Round => {
                    let up = zone.turn * Vec3::Y;
                    let from = at - zone.at;
                    let flat = from - up * from.dot(up);
                    (up.cross(flat).normalize_or_zero() + up * 0.35).normalize_or_zero()
                }
            };
            moved += way * zone.speed * strength * flutter;
        }
        self.wind_at(at, time) * outside + moved
    }

    /// The air here as it moves now (at [`Air::time`]).
    pub fn now(&self, at: Vec3) -> Vec3 {
        self.velocity(at, self.time)
    }

    /// Puts a zone in it, as the step does for each [`WindZone`]: for tests and for a game that keeps
    /// its own air.
    pub fn with_zone(mut self, zone: &WindZone, at: Vec3, turn: glam::Quat) -> Self {
        self.zones.push(Zone { at, turn, shape: zone.shape, kind: zone.kind, speed: if zone.speed.is_finite() { zone.speed.clamp(-MOST_WIND, MOST_WIND) } else { 0.0 }, falloff: zone.falloff, outside: zone.outside.clamp(0.0, 1.0), flutter: zone.flutter.clamp(0.0, 1.0) });
        self
    }
}

/// Works out the air for this step from the wind, the sky and the zones.
pub(crate) fn blow(clock: Option<Res<SimClock>>, winds: Query<&Wind>, skies: Query<&Sky>, zones: Query<(&WindZone, &GlobalTransform)>, mut air: ResMut<Air>, particles: Option<ResMut<crate::render::Particles>>) {
    // The simulation's own seconds: gusts come at the same tick whatever the frame rate, and in
    // a run with no frames at all.
    let now = clock.map_or(0.0, |clock| clock.seconds() as f32);
    let sky = skies.iter().next();
    let mut next = match (winds.iter().next(), sky) {
        (Some(wind), sky) => Air::from_wind(wind, sky.map(|s| s.north).unwrap_or(0.0)),
        (None, Some(sky)) => Air::from_wind(&Wind { speed: sky.wind, toward: sky.wind_toward, ..Wind::default() }, sky.north),
        (None, None) => Air::default(),
    };
    for (zone, place) in &zones {
        let (_, turn, at) = place.0.to_scale_rotation_translation();
        next = next.with_zone(zone, at, turn);
    }
    next.time = now;
    // What drifts (smoke, dust) goes with the day's wind where one is set.
    if let Some(mut particles) = particles.filter(|_| winds.iter().next().is_some()) {
        particles.wind = next.average;
    }
    *air = next;
}
