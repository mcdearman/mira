//! Drives the bus by itself: behind the title, for pictures and frame rates, and in tests,
//! which want a whole chase and nobody to play it.

use mira::{glam::Vec2, physics::RigidBody, prelude::*};

use crate::{
    chase::Bus,
    land::{self, Kind},
    vehicle::{self, lean, Input, Vehicle},
};

/// How it drives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Across the fields, wandering.
    Fields,
    /// Along the nearest road, whatever is on it.
    Road,
    /// Hard over, and held there.
    Over(f32),
    /// Straight on.
    #[cfg(test)]
    Straight,
}

/// The pilot, if it is the one driving. A resource.
#[derive(Clone, Copy, Debug)]
pub struct Pilot {
    pub way: Way,
    pub pace: f32,
}

/// What it would do now.
pub fn decide(pilot: Pilot, time: f32, at: &Transform, body: &RigidBody) -> Input {
    let here = Vec2::new(at.translation.x, at.translation.z);
    let nose = Vec2::new(at.forward().x, at.forward().z).normalize_or(Vec2::NEG_Y);
    let side = Vec2::new(-nose.y, nose.x);
    let speed = Vec2::new(body.linear_velocity.x, body.linear_velocity.z).dot(nose);
    let mut steer = match pilot.way {
        Way::Over(steer) => return Input { throttle: 1.0, steer, handbrake: false },
        #[cfg(test)]
        Way::Straight => 0.0,
        Way::Fields => {
            // A course that bends this way and that, and gets round what is in the way.
            let course = 0.5 + (time * 0.11).sin() * 0.9 + (time * 0.037 + 1.0).sin() * 1.1;
            let mut turn = (course - vehicle::heading(at.rotation) + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            turn = turn.clamp(-0.7, 0.7) * 1.1;
            let (i, j) = land::section(here + nose * 30.0);
            for prop in land::props(i, j) {
                let to = prop.at - here;
                let (on, aside) = (to.dot(nose), to.dot(side));
                let room = 3.6 + if matches!(prop.kind, Kind::Barn | Kind::House) { 9.0 } else { 0.0 };
                if (0.0..60.0).contains(&on) && aside.abs() < room {
                    turn -= if aside >= 0.0 { 1.0 } else { -1.0 } * (1.0 - on / 70.0) * 1.3;
                }
            }
            turn
        }
        Way::Road => {
            let ahead = here + nose * (8.0 + speed.max(0.0) * 0.75);
            match land::nearest_road(here) {
                Some(near) => {
                    let toward = near.line.toward(near.line.along(here));
                    let along = toward.dot(nose) >= 0.0;
                    let off = near.line.off(ahead);
                    // More to the right is more X on a north road going north.
                    off * if near.line.north { if along { 0.1 } else { -0.1 } } else if along { -0.1 } else { 0.1 }
                }
                None => 0.0,
            }
        }
    };
    // It feels the bus go, and lets the wheel off, and turns the way it is falling.
    let leaning = lean(at.rotation);
    let rolling = body.angular_velocity.dot(at.forward());
    steer += (leaning + rolling * 0.35) * 2.6 * ((leaning.abs() - 0.07) / 0.1).clamp(0.0, 1.0);
    Input { throttle: if speed < pilot.pace { 1.0 } else { 0.0 }, steer: steer.clamp(-1.0, 1.0), handbrake: false }
}

pub fn drive(pilot: Option<Res<Pilot>>, time: Res<Time>, mut bus: Query<(&Transform, &RigidBody, &mut Vehicle), With<Bus>>) {
    let Some(pilot) = pilot else { return };
    for (at, body, mut vehicle) in &mut bus {
        vehicle.input = decide(*pilot, time.elapsed_secs(), at, body);
    }
}
