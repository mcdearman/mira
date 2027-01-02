//! How a dense mesh comes out as clusters, and how many triangles views at different
//! distances need from it: `cargo run --release -p mira_clusters --example numbers [level]`.
//! Level 9 is a ball of 5.2 million triangles. With a folder after the level
//! (`numbers 9 /tmp/clusters`), it also keeps the clusters there and times reading them back.

use std::{collections::HashMap, time::Instant};

use mira_clusters::{ClusterMesh, View};

/// A closed ball of `20 · 4^level` triangles sharing their vertices, bumpy so that
/// simplifying it has something to lose.
pub fn ball(level: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut positions: Vec<[f32; 3]> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .to_vec();
    let mut indices: Vec<u32> = vec![
        0, 11, 5, 0, 5, 1, 0, 1, 7, 0, 7, 10, 0, 10, 11, 1, 5, 9, 5, 11, 4, 11, 10, 2, 10, 7, 6, 7,
        1, 8, 3, 9, 4, 3, 4, 2, 3, 2, 6, 3, 6, 8, 3, 8, 9, 4, 9, 5, 2, 4, 11, 6, 2, 10, 8, 6, 7, 9,
        8, 1,
    ];
    for _ in 0..level {
        let mut middles = HashMap::new();
        let mut middle = |a: u32, b: u32, positions: &mut Vec<[f32; 3]>| {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let (p, q) = (positions[a as usize], positions[b as usize]);
                positions.push([
                    (p[0] + q[0]) / 2.0,
                    (p[1] + q[1]) / 2.0,
                    (p[2] + q[2]) / 2.0,
                ]);
                positions.len() as u32 - 1
            })
        };
        let mut finer = Vec::with_capacity(indices.len() * 4);
        for tri in indices.chunks(3) {
            let (a, b, c) = (tri[0], tri[1], tri[2]);
            let ab = middle(a, b, &mut positions);
            let bc = middle(b, c, &mut positions);
            let ca = middle(c, a, &mut positions);
            finer.extend_from_slice(&[a, ab, ca, b, bc, ab, c, ca, bc, ab, bc, ca]);
        }
        indices = finer;
    }
    for p in &mut positions {
        let length = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        let bump = 1.0 + 0.05 * (p[0] * 7.0 / length).sin() * (p[1] * 5.0 / length).cos();
        *p = [
            p[0] / length * bump,
            p[1] / length * bump,
            p[2] / length * bump,
        ];
    }
    (positions, indices)
}

fn main() {
    let level: u32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(9);
    let (positions, indices) = ball(level);
    let source = indices.len() / 3;
    let started = Instant::now();
    let mesh = ClusterMesh::build(&positions, &indices);
    let built = started.elapsed();
    if let Some(dir) = std::env::args().nth(2) {
        let dir = std::path::Path::new(&dir);
        // The first call may find nothing there and build; the second always reads.
        let started = Instant::now();
        let first = ClusterMesh::build_cached(&positions, &indices, Some(dir));
        let first_took = started.elapsed();
        let started = Instant::now();
        let key = mira_clusters::cache_key(&positions, &indices);
        let keyed = started.elapsed();
        let read = ClusterMesh::build_cached(&positions, &indices, Some(dir));
        let read_took = started.elapsed();
        assert_eq!(read.indices, mesh.indices, "the cache gave other clusters");
        assert_eq!(first.clusters.len(), mesh.clusters.len());
        let size = std::fs::metadata(dir.join(format!("{key}.clusters"))).map_or(0, |m| m.len());
        println!(
            "cached in {}: first call {:.2} s, then read back in {:.3} s \
             ({:.3} s of it the key), {:.1} MB",
            dir.display(),
            first_took.as_secs_f32(),
            read_took.as_secs_f32(),
            keyed.as_secs_f32(),
            size as f64 / 1e6
        );
    }
    let levels = mesh.groups.iter().map(|g| g.depth).max().unwrap_or(0) + 1;
    let stored = mesh.indices.len() / 3;
    println!("source: {source} triangles, {} vertices", positions.len());
    println!(
        "built in {:.2} s: {} clusters in {} groups over {levels} levels",
        built.as_secs_f32(),
        mesh.clusters.len(),
        mesh.groups.len()
    );
    println!(
        "all levels together hold {stored} triangles ({:.2}x the source)",
        stored as f32 / source as f32
    );
    println!();
    println!(
        "{:>10} {:>12} {:>10} {:>10}",
        "distance", "triangles", "clusters", "select ms"
    );
    for distance in [1.05f32, 1.5, 3.0, 10.0, 30.0, 100.0, 300.0, 1000.0] {
        let view = View {
            eye: [0.0, 0.0, distance],
            projection: 1.0 / 30f32.to_radians().tan(),
            height: 1080.0,
            near: 0.01,
            pixels: 1.0,
        };
        let started = Instant::now();
        let chosen = mesh.select(&view);
        let took = started.elapsed();
        println!(
            "{distance:>10} {:>12} {:>10} {:>10.2}",
            mesh.triangles(&chosen),
            chosen.len(),
            took.as_secs_f64() * 1e3
        );
    }
}
