use std::collections::HashMap;

use super::*;

/// A closed ball of `20 · 4^level` triangles sharing their vertices, bumpy so that
/// simplifying it has something to lose.
pub(crate) fn ball(level: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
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

fn view_from(distance: f32) -> View {
    View {
        eye: [0.0, 0.0, distance],
        projection: 1.0 / 30f32.to_radians().tan(),
        height: 1080.0,
        near: 0.1,
        pixels: 1.0,
    }
}

/// Every edge of the chosen triangles, with how many of them it borders.
fn edges(mesh: &ClusterMesh, chosen: &[u32]) -> HashMap<(u32, u32), u32> {
    let mut edges = HashMap::new();
    for &c in chosen {
        let cluster = mesh.clusters[c as usize];
        let start = cluster.first_index as usize;
        for tri in mesh.indices[start..start + cluster.triangles as usize * 3].chunks(3) {
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
    }
    edges
}

#[test]
fn a_view_from_close_by_draws_the_mesh_as_it_was_given() {
    let (positions, indices) = ball(5);
    let mesh = ClusterMesh::build(&positions, &indices);
    let chosen = mesh.select(&View {
        pixels: 1e-6,
        ..view_from(1.5)
    });
    assert_eq!(mesh.triangles(&chosen), indices.len() / 3);
    assert!(chosen
        .iter()
        .all(|&c| mesh.clusters[c as usize].refined == ORIGINAL));
}

#[test]
fn clusters_hold_no_more_than_the_most_triangles() {
    let (positions, indices) = ball(5);
    let mesh = ClusterMesh::build(&positions, &indices);
    assert!(mesh
        .clusters
        .iter()
        .all(|c| c.triangles > 0 && c.triangles as usize <= MAX_TRIANGLES));
}

#[test]
fn a_view_from_far_away_draws_far_fewer_triangles() {
    let (positions, indices) = ball(6);
    let mesh = ClusterMesh::build(&positions, &indices);
    let far = mesh.triangles(&mesh.select(&view_from(200.0)));
    assert!(
        far * 20 < indices.len() / 3,
        "{far} of {}",
        indices.len() / 3
    );
}

#[test]
fn fewer_triangles_are_drawn_the_further_the_view_is() {
    let (positions, indices) = ball(6);
    let mesh = ClusterMesh::build(&positions, &indices);
    let counts: Vec<usize> = [2.0, 8.0, 32.0, 128.0, 512.0]
        .iter()
        .map(|&d| mesh.triangles(&mesh.select(&view_from(d))))
        .collect();
    assert!(counts.windows(2).all(|w| w[1] <= w[0]), "{counts:?}");
    assert!(counts[4] < counts[0], "{counts:?}");
}

#[test]
fn what_a_view_chooses_joins_up_with_no_cracks_at_any_distance() {
    let (positions, indices) = ball(6);
    let mesh = ClusterMesh::build(&positions, &indices);
    // From near the surface the near side wants full detail and the far side less, so the
    // choice mixes levels: the case where a crack would show.
    let mut mixed = false;
    for distance in [1.2, 1.5, 3.0, 10.0, 40.0, 160.0, 1000.0] {
        let chosen = mesh.select(&view_from(distance));
        let depths: std::collections::BTreeSet<u32> = chosen
            .iter()
            .map(|&c| mesh.groups[mesh.clusters[c as usize].group as usize].depth)
            .collect();
        mixed |= depths.len() > 1;
        let open: Vec<_> = edges(&mesh, &chosen)
            .into_iter()
            .filter(|&(_, n)| n != 2)
            .collect();
        assert!(
            open.is_empty(),
            "from {distance}: {} edges not shared by two triangles",
            open.len()
        );
    }
    assert!(mixed, "no view mixed levels, so no crack could have shown");
}

#[test]
fn a_simpler_version_is_never_more_exact_than_the_one_it_was_made_from() {
    let (positions, indices) = ball(6);
    let mesh = ClusterMesh::build(&positions, &indices);
    for cluster in &mesh.clusters {
        if cluster.refined != ORIGINAL {
            let own = mesh.groups[cluster.group as usize];
            let from = mesh.groups[cluster.refined as usize];
            assert!(own.error >= from.error, "{own:?} made from {from:?}");
            assert!(own.depth > from.depth);
        }
    }
}

#[test]
fn a_mesh_smaller_than_a_cluster_is_one_cluster_drawn_from_anywhere() {
    let (positions, indices) = ball(0);
    let mesh = ClusterMesh::build(&positions, &indices);
    assert_eq!(mesh.clusters.len(), 1);
    for distance in [1.5, 100.0, 1e6] {
        assert_eq!(mesh.select(&view_from(distance)), vec![0]);
    }
}

#[test]
fn a_coarse_version_keeps_under_the_triangles_asked_for_and_stays_closed() {
    let (positions, indices) = ball(6);
    let mesh = ClusterMesh::build(&positions, &indices);
    for most in [200, 2_000, 5_000, 20_000] {
        let coarse = mesh.coarse(most);
        assert!(
            coarse.len() / 3 <= most,
            "{} triangles for at most {most}",
            coarse.len() / 3
        );
        assert!(
            coarse.len() / 3 * 4 > most.min(indices.len() / 3) / 4,
            "{} is far under {most}",
            coarse.len() / 3
        );
        let mut edges = HashMap::new();
        for tri in coarse.chunks(3) {
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        assert!(
            edges.values().all(|&n| n == 2),
            "at most {most}: the coarse version has holes"
        );
    }
}
