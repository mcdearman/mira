//! Checks of the playback cache that need no world: the file, chunks, sampling and shutter
//! samples. What needs a running simulation is in `tests/takes.rs`.

use super::*;
use crate::sim::{FrameRate, SimClock};

/// A pose at `x` along X, turned `turn` radians about Y.
fn pose(x: f32, turn: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, 1.0, -2.0),
        rotation: Quat::from_rotation_y(turn),
        scale: Vec3::ONE,
        linear_velocity: Vec3::new(x * 2.0, 0.0, 0.0),
        angular_velocity: Vec3::new(0.0, turn, 0.0),
        teleport: false,
    }
}

fn track(key: u32, born: u64, gone: Option<u64>) -> Track {
    Track { key, name: Some(format!("track {key}")), look: TrackLook::default(), born, gone }
}

/// A take of `tracks`, sampled every `every` ticks from `first` up to `last` in chunks of
/// `chunk_ticks`, where each track is where `at(key, tick)` says while it is there.
fn take_of(every: u32, chunk_ticks: u32, first: u64, last: u64, tracks: Vec<Track>, at: impl Fn(u32, u64) -> Pose) -> Take {
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut tick = first;
    let mut sampled = first;
    while tick <= last {
        let start = first + (tick - first) / u64::from(chunk_ticks) * u64::from(chunk_ticks);
        if chunks.last().is_none_or(|c| c.start != start) {
            chunks.push(Chunk { start, end: start + u64::from(chunk_ticks), frames: Vec::new() });
        }
        let poses = tracks.iter().filter(|t| tick >= t.born && t.gone.is_none_or(|g| tick < g)).map(|t| (t.key, at(t.key, tick))).collect();
        chunks.last_mut().unwrap().frames.push(Frame { tick, poses });
        sampled = tick;
        tick += u64::from(every);
    }
    Take {
        header: TakeHeader {
            format_version: FORMAT_VERSION,
            units: UNITS.into(),
            solver_version: SOLVER_VERSION.into(),
            fingerprint: 0x1234_5678_9abc_def0,
            hz: 240,
            sample_every: every,
            chunk_ticks,
            first_tick: first,
            last_tick: sampled,
            complete: true,
        },
        tracks,
        chunks,
    }
}

/// Two tracks moving a metre a tick; the second is born at 4 and gone at 8.
fn simple(every: u32, chunk_ticks: u32) -> Take {
    take_of(every, chunk_ticks, 0, 23, vec![track(0, 0, None), track(1, 4, Some(8))], |key, tick| pose(tick as f32 + key as f32 * 100.0, tick as f32 * 0.01))
}

fn at(tick: u64, fraction: f64) -> Sample {
    Sample { tick, fraction }
}

/// Whether two quaternions turn the same way, to within a few millionths. (`angle_between`
/// goes through an arc cosine near 1, which loses half the digits.)
fn same_turn(a: Quat, b: Quat) -> bool {
    (a - b).length() < 1e-5 || (a + b).length() < 1e-5
}

fn bits(t: Transform) -> [u32; 10] {
    let [a, b, c] = t.translation.to_array();
    let [d, e, f, g] = t.rotation.to_array();
    let [h, i, j] = t.scale.to_array();
    [a, b, c, d, e, f, g, h, i, j].map(f32::to_bits)
}

/// A take with everything the file holds: names and none, every shape, a broken face, stuff, a
/// gone tick, a teleport.
fn full() -> Take {
    let mut take = simple(1, 8);
    take.tracks[0].look = TrackLook {
        shapes: vec![
            (Vec3::ZERO, Quat::IDENTITY, TrackShape::Sphere { radius: 0.5 }),
            (Vec3::X, Quat::from_rotation_z(0.3), TrackShape::Cuboid { half: Vec3::new(0.1, 0.2, 0.3) }),
            (Vec3::Y, Quat::IDENTITY, TrackShape::Capsule { half_height: 0.4, radius: 0.2 }),
            (
                Vec3::Z,
                Quat::IDENTITY,
                TrackShape::Convex {
                    faces: vec![vec![Vec3::ZERO, Vec3::X, Vec3::Y], vec![Vec3::ZERO, Vec3::Z, Vec3::X], vec![Vec3::X, Vec3::Z, Vec3::Y]],
                    cut: vec![false, true, false],
                },
            ),
        ],
        color: [0.1, 0.2, 0.3],
        inside: [0.4, 0.5, 0.6],
        stuff: Some("Stone".into()),
    };
    take.tracks[1].name = None;
    take.chunks[1].frames[2].poses[0].1.teleport = true;
    take
}

#[test]
fn a_take_reads_back_as_it_was_written() {
    let take = full();
    let bytes = take.to_bytes();
    assert_eq!(Take::from_bytes(&bytes).unwrap(), take);

    let dir = crate::private_temp::private_temp(&format!("mira-take-unit-{}", std::process::id())).unwrap();
    let path = dir.join("round trip.take");
    take.write(&path).unwrap();
    assert_eq!(Take::read(&path).unwrap(), take);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file and the bytes differ");
    // Written again over itself: the same.
    take.write(&path).unwrap();
    assert_eq!(Take::read(&path).unwrap(), take);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_incomplete_take_says_so() {
    let mut take = full();
    take.header.complete = false;
    let read = Take::from_bytes(&take.to_bytes()).unwrap();
    assert!(!read.header.complete);
    assert_eq!(read, take);
}

#[test]
fn a_file_cut_off_mid_chunk_reads_up_to_the_last_whole_chunk() {
    let take = full();
    assert_eq!(take.chunks.len(), 3);
    let bytes = take.to_bytes();
    // Where the third chunk starts: the whole file less that chunk.
    let third = {
        let mut out = Vec::new();
        format::write_chunk(&take.chunks[2], &mut out).unwrap();
        bytes.len() - out.len()
    };
    for cut in [third + 1, third + 20, third + 40, bytes.len() - 1] {
        let read = Take::from_bytes(&bytes[..cut]).unwrap_or_else(|e| panic!("cut at {cut}: {e}"));
        assert!(!read.header.complete, "a cut-off file reads as complete");
        assert_eq!(read.chunks, take.chunks[..2], "cut at {cut}");
        assert_eq!(read.header.last_tick, 15);
        assert_eq!(read.tracks, take.tracks);
    }
    // Cut exactly between chunks: two whole chunks.
    let read = Take::from_bytes(&bytes[..third]).unwrap();
    assert_eq!(read.chunks, take.chunks[..2]);
    assert!(!read.header.complete);
}

#[test]
fn a_file_cut_off_anywhere_never_panics_and_keeps_whole_chunks_only() {
    let take = full();
    let bytes = take.to_bytes();
    for cut in 0..bytes.len() {
        if let Ok(read) = Take::from_bytes(&bytes[..cut]) {
            assert!(!read.header.complete, "cut at {cut} reads as complete");
            assert_eq!(read.chunks, take.chunks[..read.chunks.len()], "cut at {cut}");
        }
    }
}

#[test]
fn another_file_or_version_is_refused() {
    let mut bytes = full().to_bytes();
    assert!(matches!(Take::from_bytes(b""), Err(TakeError::NotATake)));
    assert!(matches!(Take::from_bytes(b"MIRATAK"), Err(TakeError::NotATake)));
    let mut wrong = bytes.clone();
    wrong[0] = b'N';
    assert!(matches!(Take::from_bytes(&wrong), Err(TakeError::NotATake)));
    bytes[8..12].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
    assert!(matches!(Take::from_bytes(&bytes), Err(TakeError::Version(v)) if v == FORMAT_VERSION + 1));
}

#[test]
fn a_pose_of_no_track_is_corrupt() {
    let mut take = simple(1, 8);
    take.chunks[0].frames[0].poses[0].0 = 7;
    assert!(matches!(Take::from_bytes(&take.to_bytes()), Err(TakeError::Corrupt(_))));
}

#[test]
fn chunks_are_found_by_tick_range() {
    let take = simple(1, 8);
    assert_eq!(take.chunks.iter().map(|c| (c.start, c.end)).collect::<Vec<_>>(), [(0, 8), (8, 16), (16, 24)]);
    for tick in 0..24 {
        let chunk = take.chunk_of(tick).unwrap();
        assert!(chunk.start <= tick && tick < chunk.end, "tick {tick} in {}..{}", chunk.start, chunk.end);
        assert_eq!(take.frame(tick).unwrap().tick, tick);
    }
    assert!(take.chunk_of(24).is_none());
    assert!(take.frame(24).is_none());
}

#[test]
fn sampling_every_few_ticks() {
    let take = simple(3, 6);
    assert_eq!(take.chunks.iter().map(|c| (c.start, c.end, c.frames.len())).collect::<Vec<_>>(), [(0, 6, 2), (6, 12, 2), (12, 18, 2), (18, 24, 2)]);
    assert_eq!(take.header.last_tick, 21);
    assert_eq!(take.frame(6).unwrap().tick, 6);
    assert!(take.frame(7).is_none());
    // A sampled tick is exact; between them, a blend of the two either side.
    assert_eq!(bits(take.sample(0, at(6, 0.0)).unwrap()), bits(pose(6.0, 0.06).transform()));
    for (tick, fraction) in [(6, 0.5), (7, 0.5), (8, 0.0), (11, 0.0), (20, 0.25)] {
        let x = take.sample(0, at(tick, fraction)).unwrap().translation.x;
        assert!((x - (tick as f32 + fraction as f32)).abs() < 1e-5, "{tick} + {fraction}: {x}");
    }
    // Across a chunk's end (samples at 9 and 12, chunks 6..12 and 12..18).
    let x = take.sample(0, at(10, 0.5)).unwrap().translation.x;
    assert!((x - 10.5).abs() < 1e-5, "{x}");
    // Past the last sample, nothing.
    assert!(take.sample(0, at(21, 0.5)).is_none());
}

#[test]
fn a_sampled_tick_is_exact() {
    let take = simple(1, 8);
    for tick in 0..24 {
        assert_eq!(bits(take.sample(0, at(tick, 0.0)).unwrap()), bits(pose(tick as f32, tick as f32 * 0.01).transform()), "tick {tick}");
        let p = take.sample_pose(0, at(tick, 0.0)).unwrap();
        assert_eq!(p, pose(tick as f32, tick as f32 * 0.01));
    }
}

#[test]
fn between_two_samples_is_half_of_each() {
    let take = take_of(1, 8, 0, 10, vec![track(0, 0, None)], |_, tick| pose(tick as f32 * 2.0, tick as f32 * 0.5));
    for tick in 0..10 {
        let p = take.sample_pose(0, at(tick, 0.5)).unwrap();
        let want = tick as f32 * 2.0 + 1.0;
        assert!((p.translation.x - want).abs() < 1e-5, "tick {tick}.5: x {} not {want}", p.translation.x);
        assert!((p.linear_velocity.x - want * 2.0).abs() < 1e-4);
        let turn = Quat::from_rotation_y(tick as f32 * 0.5 + 0.25);
        assert!(same_turn(p.rotation, turn), "tick {tick}.5: turned {:?}", p.rotation);
        assert!(!p.teleport);
    }
    // A quarter of the way.
    let x = take.sample(0, at(4, 0.25)).unwrap().translation.x;
    assert!((x - 8.5).abs() < 1e-5, "{x}");
    // Across a chunk's end (7 is the last of 0..8, 8 the first of 8..16).
    let x = take.sample(0, at(7, 0.5)).unwrap().translation.x;
    assert!((x - 15.0).abs() < 1e-5, "{x}");
}

#[test]
fn a_turn_goes_the_short_way_round() {
    // From 170° to -170° about Y is 20° through 180°, not 340° back through 0°.
    let take = take_of(1, 8, 0, 1, vec![track(0, 0, None)], |_, tick| pose(0.0, if tick == 0 { 170f32.to_radians() } else { -170f32.to_radians() }));
    let half = take.sample(0, at(0, 0.5)).unwrap().rotation;
    assert!(same_turn(half, Quat::from_rotation_y(std::f32::consts::PI)), "{half:?}");
    // The same turn given as the other of its two quaternions blends to itself.
    let q = Quat::from_rotation_x(0.7);
    let take = take_of(1, 8, 0, 1, vec![track(0, 0, None)], |_, tick| Pose { rotation: if tick == 0 { q } else { -q }, ..pose(0.0, 0.0) });
    let half = take.sample(0, at(0, 0.5)).unwrap().rotation;
    assert!(same_turn(half, q), "{half:?}");
    assert!((half.length() - 1.0).abs() < 1e-5);
}

#[test]
fn a_track_is_there_from_its_birth_until_it_is_gone() {
    for every in [1, 2, 4] {
        let take = simple(every, 8);
        assert!(take.sample(1, at(3, 0.0)).is_none(), "every {every}");
        assert!(take.sample(1, at(3, 0.99)).is_none(), "every {every}");
        assert_eq!(take.sample(1, at(4, 0.0)).unwrap().translation.x, 104.0, "every {every}");
        assert!(take.sample(1, at(7, 0.99)).is_some(), "every {every}");
        assert!(take.sample(1, at(8, 0.0)).is_none(), "every {every}");
        assert!(take.sample(1, at(20, 0.0)).is_none(), "every {every}");
        assert_eq!(take.sample_all(at(4, 0.0)).len(), 2);
        assert_eq!(take.sample_all(at(8, 0.0)).len(), 1);
    }
    // Outside the take, nothing.
    let take = simple(1, 8);
    assert!(take.sample(0, at(23, 0.0)).is_some());
    assert!(take.sample(0, at(23, 0.5)).is_none());
    assert!(take.sample(0, at(40, 0.0)).is_none());
    assert!(take.sample(9, at(5, 0.0)).is_none());
    // A fraction past a whole tick is the tick after.
    assert_eq!(take.sample(0, at(5, 1.5)), take.sample(0, at(6, 0.5)));
    assert_eq!(take.sample(0, at(6, -0.5)), take.sample(0, at(5, 0.5)));
}

#[test]
fn a_teleport_is_not_blended_into() {
    let mut take = simple(1, 8);
    // Track 0 jumps to x = 1000 at tick 5 and moves on from there.
    for chunk in &mut take.chunks {
        for frame in &mut chunk.frames {
            for (key, p) in &mut frame.poses {
                if *key == 0 && frame.tick >= 5 {
                    p.translation.x += 1000.0;
                    p.teleport = frame.tick == 5;
                }
            }
        }
    }
    // Before the jump: where it was, right up to the jump.
    for fraction in [0.0, 0.25, 0.5, 0.999] {
        let x = take.sample(0, at(4, fraction)).unwrap().translation.x;
        assert_eq!(x, 4.0, "at 4 + {fraction}");
    }
    assert_eq!(take.sample(0, at(5, 0.0)).unwrap().translation.x, 1005.0);
    assert!(take.sample_pose(0, at(5, 0.0)).unwrap().teleport);
    // After it, blended as ever.
    let x = take.sample(0, at(5, 0.5)).unwrap().translation.x;
    assert!((x - 1005.5).abs() < 1e-3, "{x}");
    // A sample every other tick: the jump at 6 holds 4's pose until it.
    let mut take = simple(2, 8);
    take.chunks[0].frames[3].poses[0].1.teleport = true;
    assert_eq!(take.chunks[0].frames[3].tick, 6);
    assert_eq!(take.sample(0, at(5, 0.5)).unwrap().translation.x, 4.0);
    assert_eq!(take.sample(0, at(6, 0.0)).unwrap().translation.x, 6.0);
}

#[test]
fn shutter_samples_spread_over_the_open_shutter() {
    let clock = SimClock::new(240);
    let rate = FrameRate::new(24, 1);
    let ticks = |frame, angle, count| shutter_samples(&clock, frame, rate, angle, count).iter().map(|s| s.tick as f64 + s.fraction).collect::<Vec<_>>();
    let close = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);

    // One sample is the frame's own moment.
    assert!(close(&ticks(10, 180.0, 1), &[100.0]));
    // 180° at 24 fps is open 1/48 s, five ticks at 240 Hz, centred on the frame: 97.5..102.5,
    // split into four even parts, each sampled at its middle.
    let half = ticks(10, 180.0, 4);
    assert!(close(&half, &[98.125, 99.375, 100.625, 101.875]), "{half:?}");
    // 360° is open the whole frame, ten ticks: 95..105, and frame after frame the samples are
    // evenly spaced with none repeated.
    let full = ticks(10, 360.0, 5);
    assert!(close(&full, &[96.0, 98.0, 100.0, 102.0, 104.0]), "{full:?}");
    let run: Vec<f64> = (5..8).flat_map(|frame| ticks(frame, 360.0, 5)).collect();
    assert!(run.windows(2).all(|w| (w[1] - w[0] - 2.0).abs() < 1e-9), "{run:?}");
    // The moments are whole ticks and fractions of the next.
    let samples = shutter_samples(&clock, 10, rate, 180.0, 4);
    assert_eq!((samples[0].tick, samples[0].fraction), (98, 0.125));
    assert!(samples.iter().all(|s| (0.0..1.0).contains(&s.fraction)));
    // 0° is a closed shutter: every sample at the frame's moment.
    assert!(ticks(10, 0.0, 3).iter().all(|t| *t == 100.0));
    // 23.976 fps: centred on where the frame lands, not on a rounded frame length.
    let ntsc = shutter_samples(&clock, 239, FrameRate::new(24_000, 1001), 180.0, 1);
    assert_eq!(ntsc[0].tick, 2392);
    assert!((ntsc[0].fraction - 0.39).abs() < 1e-9);
}

#[test]
fn a_fingerprint_is_the_same_for_the_same_bytes() {
    let mut a = Fingerprint::default();
    let mut b = Fingerprint::default();
    a.add(b"scene").add_u64(7).add_f32s(&[1.0, -0.0]);
    b.add(b"scene").add_u64(7).add_f32s(&[1.0, -0.0]);
    assert_eq!(a.get(), b.get());
    let mut c = Fingerprint::default();
    c.add(b"scene").add_u64(7).add_f32s(&[1.0, 0.0]);
    assert_ne!(a.get(), c.get());
    // FNV-1a of nothing, and of "a": the same on every machine.
    assert_eq!(Fingerprint::default().get(), 0xcbf2_9ce4_8422_2325);
    assert_eq!(Fingerprint::default().add(b"a").get(), 0xaf63_dc4c_8601_ec8c);
}
