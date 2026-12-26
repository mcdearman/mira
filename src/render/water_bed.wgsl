// The water about the player drawn from straight above, for the ripples to know where there is
// any: how deep it is, and how high it stands. See water.rs.

struct Bed {
    // The first three rows of the piece's model matrix.
    rows: array<vec4<f32>, 3>,
    // From the scene to the grid: x across, y down, each a way over x and z and a place
    across: vec4<f32>,
    down: vec4<f32>,
    // x: the height that levels are measured from
    level: vec4<f32>,
};

@group(0) @binding(0) var<storage, read> beds: array<Bed>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) bed: vec2<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(11) color: vec3<f32>, @builtin(instance_index) which: u32) -> Out {
    let bed = beds[which];
    let p = vec4<f32>(position, 1.0);
    let at = vec3<f32>(dot(bed.rows[0], p), dot(bed.rows[1], p), dot(bed.rows[2], p));
    var out: Out;
    let u = dot(bed.across.xy, at.xz) + bed.across.z;
    let v = dot(bed.down.xy, at.xz) + bed.down.z;
    out.clip = vec4<f32>(u * 2.0 - 1.0, 1.0 - v * 2.0, 0.5, 1.0);
    out.bed = vec2<f32>(color.r, at.y - bed.level.x);
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    // Where the sheet goes down from one pool to the next it is in the wall between them.
    let falls = abs(dpdx(in.bed.y)) + abs(dpdy(in.bed.y));
    return vec4<f32>(select(in.bed.x, -1.0, falls > 0.02), in.bed.y, 0.0, 1.0);
}
