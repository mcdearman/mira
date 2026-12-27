//! Writes down how the traveller moves, joint by joint, for set pieces: to be looked at from the
//! side and laid over people's own curves. `parallax gait <file>`.

use std::{fmt::Write, path::Path};

use mira::glam::{Vec2, Vec3};

use crate::motion::{joints, Ground, Traveller, Wish};

pub fn write(path: &Path) -> std::io::Result<()> {
    const DT: f32 = 1.0 / 60.0;
    const GOING: f32 = 0.295;
    let ahead = |run| Wish { go: Vec2::Y, run, ..Default::default() };
    let still = Wish::default();
    let leap = |wish: Wish| Wish { leap: true, ..wish };
    let pieces: [(&str, bool, Vec<(Wish, f32)>); 8] = [
        ("walk", false, vec![(still, 0.5), (ahead(false), 4.0), (still, 1.5)]),
        ("run", false, vec![(still, 0.3), (ahead(true), 3.2), (still, 1.7)]),
        ("about", false, vec![(ahead(false), 1.5), (Wish { go: Vec2::NEG_Y, ..still }, 2.0), (still, 1.0), (Wish { go: Vec2::X, ..still }, 1.2)]),
        ("run-about", false, vec![(ahead(true), 1.8), (Wish { go: Vec2::NEG_Y, run: true, ..still }, 2.2)]),
        ("jump", false, vec![(still, 0.5), (leap(still), 1.6)]),
        ("leap", false, vec![(ahead(true), 1.5), (leap(ahead(true)), 1.8)]),
        ("fly", false, vec![(still, 0.3), (leap(Wish { rise: 1.0, ..still }), 1.8), (still, 1.0), (ahead(false), 1.6), (ahead(true), 1.6), (still, 1.6), (Wish { rise: -1.0, ..still }, 5.0)]),
        ("stairs", true, vec![(ahead(false), 9.0)]),
    ];
    let mut out = String::new();
    for (name, stairs, parts) in pieces {
        let up = move |p: Vec2| if stairs { (((p.y - 1.0) / GOING).floor().clamp(-1.0, 9.0) + 1.0) * 0.19 } else { 0.0 };
        let ground = Ground {
            water: &|_| None,
            floor: &move |p, _| up(p),
            free: &|_, _| 9.0,
            clear: &|_| 9.0,
            tread: &move |p, _| {
                let k = ((p.y - 1.0) / GOING).floor();
                (stairs && (0.0..9.0).contains(&k)).then(|| (Vec2::new(p.x, 1.0 + (k + 0.5) * GOING), GOING))
            },
        };
        let mut who = Traveller::new(Vec3::ZERO, 0.0);
        for (wish, long) in parts {
            for i in 0..(long / DT) as usize {
                who.step(DT, Wish { leap: wish.leap && i == 0, ..wish }, &ground);
                let pose = who.pose(DT);
                let _ = write!(out, "{name}");
                for (b, j) in joints().into_iter().enumerate() {
                    let p = who.on(&pose, b, j);
                    let _ = write!(out, " {:.4} {:.4} {:.4}", p.x, p.y, p.z);
                }
                // The heel and the toe's end of each foot, and the top of the head.
                for (b, d) in [(12, Vec3::new(0.0, -0.095, -0.07)), (15, Vec3::new(0.0, -0.095, -0.07)), (20, Vec3::new(0.0, -0.02, 0.09)), (21, Vec3::new(0.0, -0.02, 0.09)), (3, Vec3::new(0.0, 0.26, 0.0))] {
                    let p = who.on(&pose, b, joints()[b] + d);
                    let _ = write!(out, " {:.4} {:.4} {:.4}", p.x, p.y, p.z);
                }
                let _ = writeln!(out, " {:.4} 0 0", who.phase());
            }
        }
    }
    std::fs::write(path, out)
}

/// Looks for shores: places on a world where the ground goes under the water, the nearest first.
/// `parallax shores <world>`.
pub fn shores(choice: crate::worlds::Choice, least: f32) {
    use crate::{globe::Spot, land::{Land, HOME}};
    use mira::glam::DVec2;
    let land = Land::new(choice);
    let over = |at: DVec2| {
        let stand = land.stand(land.globe.settled(Spot { at, ..HOME }), 0.0);
        stand.water.map_or(-99.0, |water| water - stand.high)
    };
    let mut found = 0;
    for ring in 1..4000 {
        let r = if ring < 400 { ring as f64 * 2.0 } else { 800.0 * 1.012f64.powi(ring - 400) };
        if r > 3.0e6 || found > 24 {
            break;
        }
        for k in 0..24 {
            let way = DVec2::from_angle(k as f64 * std::f64::consts::TAU / 24.0 + ring as f64 * 0.37);
            let deep = over(way * r);
            if deep > least && (0..8).all(|i| over(way * (r + i as f64)) > least * 0.4) {
                // Back to where it begins.
                let mut at = way * r;
                while over(at) > 0.0 && at.length() > 1.0 {
                    at -= way * 0.5;
                }
                println!("{r:.0} m off: the shore at ({:.1}, {:.1}), {:.2} m deep 10 m out and {:.2} at 30, {:.1} high 20 m in", at.x, at.y, over(at + way * 10.0), over(at + way * 30.0), -over(at - way * 20.0));
                found += 1;
                break;
            }
        }
    }
}
