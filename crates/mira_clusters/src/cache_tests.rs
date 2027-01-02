use std::path::PathBuf;

use super::tests::ball;
use super::*;

/// A folder of its own for one test, empty, removed again when the test is done with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("mira_clusters-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Where in an encoding the first cluster is: after the header's magic, version and counts.
const FIRST_CLUSTER: usize = 8 + 4 + 4 * 4;

fn set_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn a_mesh_read_back_from_its_bytes_is_the_mesh_that_was_written() {
    let (positions, indices) = ball(4);
    let mesh = ClusterMesh::build(&positions, &indices);
    let back = ClusterMesh::from_bytes(&mesh.to_bytes()).expect("its own bytes read back");
    assert_eq!(back.clusters, mesh.clusters);
    assert_eq!(back.groups, mesh.groups);
    assert_eq!(back.indices, mesh.indices);
}

#[test]
fn an_empty_mesh_reads_back_empty() {
    let mesh = ClusterMesh::default();
    let back = ClusterMesh::from_bytes(&mesh.to_bytes()).expect("an empty mesh reads back");
    assert!(back.clusters.is_empty() && back.groups.is_empty() && back.indices.is_empty());
}

#[test]
fn bytes_cut_short_anywhere_are_no_mesh() {
    let (positions, indices) = ball(2);
    let bytes = ClusterMesh::build(&positions, &indices).to_bytes();
    for length in 0..bytes.len() {
        assert!(
            ClusterMesh::from_bytes(&bytes[..length]).is_none(),
            "{length} of {} bytes read as a mesh",
            bytes.len()
        );
    }
}

#[test]
fn bytes_with_more_after_the_mesh_are_no_mesh() {
    let (positions, indices) = ball(1);
    let mut bytes = ClusterMesh::build(&positions, &indices).to_bytes();
    bytes.push(0);
    assert!(ClusterMesh::from_bytes(&bytes).is_none());
}

#[test]
fn bytes_of_another_format_version_are_no_mesh() {
    let (positions, indices) = ball(1);
    let mut bytes = ClusterMesh::build(&positions, &indices).to_bytes();
    bytes[8] ^= 1;
    assert!(ClusterMesh::from_bytes(&bytes).is_none());
}

#[test]
fn bytes_that_are_not_clusters_at_all_are_no_mesh() {
    let (positions, indices) = ball(1);
    let mut bytes = ClusterMesh::build(&positions, &indices).to_bytes();
    bytes[0] = b'X';
    assert!(ClusterMesh::from_bytes(&bytes).is_none());
}

#[test]
fn a_cluster_whose_triangles_run_past_the_indices_is_no_mesh() {
    let (positions, indices) = ball(2);
    let mesh = ClusterMesh::build(&positions, &indices);
    let bytes = mesh.to_bytes();
    // A cluster's first index is its seventh number, its triangles its eighth.
    let mut past = bytes.clone();
    set_u32(&mut past, FIRST_CLUSTER + 6 * 4, mesh.indices.len() as u32);
    assert!(ClusterMesh::from_bytes(&past).is_none());
    let mut too_many = bytes.clone();
    set_u32(&mut too_many, FIRST_CLUSTER + 7 * 4, u32::MAX);
    assert!(ClusterMesh::from_bytes(&too_many).is_none());
    let mut wrapping = bytes;
    set_u32(&mut wrapping, FIRST_CLUSTER + 6 * 4, u32::MAX - 2);
    assert!(ClusterMesh::from_bytes(&wrapping).is_none());
}

#[test]
fn a_cluster_in_a_group_that_is_not_there_is_no_mesh() {
    let (positions, indices) = ball(2);
    let mesh = ClusterMesh::build(&positions, &indices);
    let bytes = mesh.to_bytes();
    let mut group = bytes.clone();
    set_u32(&mut group, FIRST_CLUSTER + 4 * 4, mesh.groups.len() as u32);
    assert!(ClusterMesh::from_bytes(&group).is_none());
    // Made from a group that is not there either, though ORIGINAL itself is allowed.
    let mut refined = bytes;
    set_u32(
        &mut refined,
        FIRST_CLUSTER + 5 * 4,
        mesh.groups.len() as u32,
    );
    assert!(ClusterMesh::from_bytes(&refined).is_none());
}

#[test]
fn counts_too_large_for_the_bytes_are_no_mesh_and_ask_for_no_memory() {
    let (positions, indices) = ball(1);
    let mut bytes = ClusterMesh::build(&positions, &indices).to_bytes();
    // The cluster count: reading must check it against the bytes before making room for it.
    set_u32(&mut bytes, 12, u32::MAX);
    assert!(ClusterMesh::from_bytes(&bytes).is_none());
}

#[test]
fn a_key_changes_when_one_index_does() {
    let (positions, mut indices) = ball(2);
    let before = cache_key(&positions, &indices);
    assert_eq!(before, cache_key(&positions, &indices));
    indices.swap(0, 1);
    assert_ne!(before, cache_key(&positions, &indices));
}

#[test]
fn a_key_changes_when_one_position_does() {
    let (mut positions, indices) = ball(2);
    let before = cache_key(&positions, &indices);
    positions[7][1] += 1e-6;
    assert_ne!(before, cache_key(&positions, &indices));
}

#[test]
fn a_key_tells_apart_where_the_positions_end_and_the_indices_begin() {
    // The same numbers in the same order, split differently between the two: two positions
    // and six indices, or no positions and the positions' bits as six more indices.
    let positions = [[1.0f32, 2.0, 3.0], [4.0, 5.0, 6.0]];
    let indices = [0u32, 1, 0, 1, 0, 1];
    let mut moved: Vec<u32> = positions.iter().flatten().map(|f| f.to_bits()).collect();
    moved.extend(indices);
    assert_ne!(cache_key(&positions, &indices), cache_key(&[], &moved));
}

#[test]
fn the_builder_named_in_the_key_is_the_meshoptimizer_in_the_lock_file() {
    // The key carries the meshopt version by hand, so an upgrade that forgets to change it
    // would go on reading clusters an older builder made. This holds the two together.
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
        .expect("the workspace's lock file");
    let version = locked_version(&lock, "meshopt").expect("meshopt in the lock file");
    assert!(
        BUILDER.contains(&format!("meshopt {version}")),
        "the lock file has meshopt {version}; change BUILDER and CLUSTER_FORMAT's key with it"
    );
}

/// The version the lock file holds for a package, read line by line so a Windows checkout's
/// CRLF endings read the same.
fn locked_version<'a>(lock: &'a str, name: &str) -> Option<&'a str> {
    let wanted = format!("name = \"{name}\"");
    let mut lines = lock.lines().map(str::trim_end);
    while let Some(line) = lines.next() {
        if line == wanted {
            return lines
                .take_while(|l| !l.is_empty())
                .find_map(|l| l.strip_prefix("version = "))
                .map(|v| v.trim_matches('"'));
        }
    }
    None
}

#[test]
fn a_lock_file_with_windows_line_endings_reads_the_same() {
    let lock = "[[package]]\nname = \"meshopt-sys\"\nversion = \"9.9.9\"\n\n[[package]]\nname = \"meshopt\"\nversion = \"0.7.0\"\n";
    assert_eq!(locked_version(lock, "meshopt"), Some("0.7.0"));
    assert_eq!(
        locked_version(&lock.replace('\n', "\r\n"), "meshopt"),
        Some("0.7.0")
    );
    assert_eq!(locked_version(lock, "absent"), None);
}

#[test]
fn building_with_a_cache_writes_a_file_that_a_second_build_reads() {
    let folder = Folder::new("second-read");
    let (positions, indices) = ball(3);
    let built = ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
    let path = folder
        .0
        .join(format!("{}.clusters", cache_key(&positions, &indices)));
    assert!(path.exists(), "nothing written at {}", path.display());
    // Put a different, still valid mesh under the same key: if a second build hands that
    // back, it read the file rather than building again.
    let (small_positions, small_indices) = ball(0);
    let other = ClusterMesh::build(&small_positions, &small_indices);
    std::fs::write(&path, other.to_bytes()).unwrap();
    let again = ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
    assert_eq!(again.clusters, other.clusters);
    assert_eq!(again.indices, other.indices);
    assert_ne!(again.clusters, built.clusters);
}

#[test]
fn building_with_a_cache_gives_what_building_without_one_does() {
    let folder = Folder::new("same-result");
    let (positions, indices) = ball(3);
    let plain = ClusterMesh::build(&positions, &indices);
    for _ in 0..2 {
        let cached = ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
        assert_eq!(cached.clusters, plain.clusters);
        assert_eq!(cached.groups, plain.groups);
        assert_eq!(cached.indices, plain.indices);
    }
}

#[test]
fn a_cached_file_that_is_no_mesh_is_built_again_and_replaced() {
    let folder = Folder::new("bad-file");
    let (positions, indices) = ball(2);
    let path = folder
        .0
        .join(format!("{}.clusters", cache_key(&positions, &indices)));
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(&path, b"not clusters").unwrap();
    let mesh = ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
    assert_eq!(
        mesh.clusters,
        ClusterMesh::build(&positions, &indices).clusters
    );
    let written = ClusterMesh::from_bytes(&std::fs::read(&path).unwrap()).expect("rewritten");
    assert_eq!(written.clusters, mesh.clusters);
}

#[test]
fn a_cached_file_pointing_past_the_vertices_is_built_again() {
    let folder = Folder::new("past-vertices");
    let (positions, indices) = ball(0);
    let path = folder
        .0
        .join(format!("{}.clusters", cache_key(&positions, &indices)));
    let (big_positions, big_indices) = ball(2);
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(
        &path,
        ClusterMesh::build(&big_positions, &big_indices).to_bytes(),
    )
    .unwrap();
    let mesh = ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
    assert!(mesh.indices.iter().all(|&i| (i as usize) < positions.len()));
    assert_eq!(mesh.clusters.len(), 1);
}

#[test]
fn building_with_a_cache_that_cannot_be_written_still_builds() {
    let folder = Folder::new("unwritable");
    // A file where the folder should be: nothing can be written under it.
    std::fs::write(&folder.0, b"in the way").unwrap();
    let (positions, indices) = ball(2);
    let mesh = ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
    assert_eq!(
        mesh.clusters,
        ClusterMesh::build(&positions, &indices).clusters
    );
    let _ = std::fs::remove_file(&folder.0);
}

#[test]
fn writing_the_cache_leaves_no_partial_files_behind() {
    let folder = Folder::new("no-partials");
    let (positions, indices) = ball(2);
    ClusterMesh::build_cached(&positions, &indices, Some(&folder.0));
    let names: Vec<_> = std::fs::read_dir(&folder.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![format!("{}.clusters", cache_key(&positions, &indices))]
    );
}
