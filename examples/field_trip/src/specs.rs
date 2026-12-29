//! What each vehicle is: its size, its weight and where it is carried, its wheels, and what
//! drives it. The models are made to these sizes and the physics goes by them.
//!
//! Everything is measured from the point on the ground under the middle of the weight, facing
//! -Z: a front axle has a `z` below nought.

use mira::{glam::Vec3, physics::vehicle::Vehicle};

/// Two wheels, one either side (or two pairs, where `twin`).
#[derive(Clone, Copy, Debug)]
pub struct Axle {
    pub z: f32,
    /// From the middle to where the tyre meets the ground (between the two of a pair).
    pub half_track: f32,
    pub steers: bool,
    pub drives: bool,
    /// Two tyres on each side: when one bursts the other still carries.
    pub twin: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub name: &'static str,
    /// From the front bumper to the back, across, and up from the ground.
    pub front: f32,
    pub back: f32,
    pub width: f32,
    pub height: f32,
    /// From the ground to the underside of the body.
    pub clearance: f32,
    pub mass: f32,
    /// How high the middle of the weight is.
    pub weight_at: f32,
    pub axles: [Axle; 2],
    pub wheel_radius: f32,
    pub wheel_width: f32,
    /// Watts at the wheels, and the most they push with, in newtons.
    pub power: f32,
    pub pull: f32,
    /// How far the front wheels turn, in radians, and how fast they get there, a second.
    pub lock: f32,
    pub steering: f32,
    /// The body on its springs: bounces a second, how much of that is taken out (1: all of
    /// it), and how far a wheel can drop or rise.
    pub bounce: f32,
    pub damping: f32,
    pub travel: f32,
    /// Bars across each axle against leaning, as a part of the springs' own stiffness.
    pub anti_roll: f32,
    /// Tyre grip against the common car's.
    pub grip: f32,
}

impl Spec {
    pub fn length(&self) -> f32 {
        self.back - self.front
    }

    /// The same, as the engine's vehicles have it.
    pub fn settings(&self) -> Vehicle {
        let axle = |n: usize| {
            let Axle { z, half_track, steers, drives, .. } = self.axles[n];
            mira::physics::vehicle::Axle { z, track: half_track * 2.0, steers, drives, handbrake: n == 1 }
        };
        Vehicle {
            size: Vec3::new(self.width, self.height, self.length()),
            clearance: self.clearance,
            mass: self.mass,
            weight_height: self.weight_at,
            weight_forward: (self.front + self.back) * 0.5,
            axles: vec![axle(0), axle(1)],
            wheel_radius: self.wheel_radius,
            wheel_width: self.wheel_width,
            power: self.power,
            pull: self.pull,
            engine_brake: 0.0,
            lock: self.lock,
            steering: self.steering,
            bounce: self.bounce,
            damping: self.damping,
            travel: self.travel,
            anti_roll: self.anti_roll,
            grip: self.grip,
            // The police have a hand on the roof of their own, that lets go when they are hit.
            steadiness: 0.0,
            ..Vehicle::car()
        }
    }
}

const fn axle(z: f32, half_track: f32, steers: bool, drives: bool, twin: bool) -> Axle {
    Axle { z, half_track, steers, drives, twin }
}

/// A full-size school bus with a long nose, the engine ahead of the driver and the back
/// hanging well behind its axle.
pub const BUS: Spec = Spec {
    name: "bus",
    front: -4.9,
    back: 5.7,
    width: 2.44,
    height: 3.15,
    clearance: 0.45,
    mass: 10_400.0,
    weight_at: 1.18,
    axles: [axle(-3.7, 1.02, true, false, false), axle(2.5, 0.93, false, true, true)],
    wheel_radius: 0.5,
    wheel_width: 0.28,
    power: 215_000.0,
    pull: 46_000.0,
    lock: 0.62,
    steering: 1.5,
    bounce: 1.25,
    damping: 0.24,
    travel: 0.2,
    anti_roll: 0.35,
    grip: 0.92,
};

/// The county police's usual car: tall, heavy and quick.
pub const CRUISER: Spec = Spec {
    name: "cruiser",
    front: -2.45,
    back: 2.6,
    width: 1.98,
    height: 1.78,
    clearance: 0.24,
    mass: 2_250.0,
    weight_at: 0.68,
    axles: [axle(-1.45, 0.84, true, true, false), axle(1.55, 0.84, false, true, false)],
    wheel_radius: 0.38,
    wheel_width: 0.26,
    power: 270_000.0,
    pull: 17_000.0,
    lock: 0.6,
    steering: 3.4,
    bounce: 1.7,
    damping: 0.36,
    travel: 0.15,
    anti_roll: 0.5,
    grip: 1.05,
};

/// A pickup with a ram bar, for pushing.
pub const PICKUP: Spec = Spec {
    name: "pickup",
    front: -2.9,
    back: 3.0,
    width: 2.03,
    height: 1.92,
    clearance: 0.3,
    mass: 2_900.0,
    weight_at: 0.76,
    axles: [axle(-1.75, 0.86, true, true, false), axle(1.95, 0.86, false, true, false)],
    wheel_radius: 0.42,
    wheel_width: 0.29,
    power: 290_000.0,
    pull: 21_000.0,
    lock: 0.58,
    steering: 3.0,
    bounce: 1.6,
    damping: 0.34,
    travel: 0.18,
    anti_roll: 0.5,
    grip: 1.02,
};

/// The armoured truck, with a hatch in its roof for whoever shoots.
pub const ARMOUR: Spec = Spec {
    name: "armour",
    front: -3.05,
    back: 3.35,
    width: 2.42,
    height: 2.75,
    clearance: 0.42,
    mass: 8_200.0,
    weight_at: 1.12,
    axles: [axle(-1.95, 1.0, true, true, false), axle(1.95, 1.0, false, true, false)],
    wheel_radius: 0.55,
    wheel_width: 0.36,
    power: 330_000.0,
    pull: 52_000.0,
    lock: 0.55,
    steering: 2.2,
    bounce: 1.4,
    damping: 0.32,
    travel: 0.2,
    anti_roll: 0.6,
    grip: 1.0,
};
