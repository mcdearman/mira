// Whether a sphere is hidden behind what a depth pyramid (depth_pyramid.wgsl) holds: a piece
// of WGSL for any pass to put before its own (the cluster pass does), with no bindings of its
// own. The pass binds the pyramid, all its levels, as a texture_2d<f32> and passes it in with
// the `Occlusion` the pyramid's depth was drawn with.

// Must match `GpuOcclusion` in gpu.rs.
struct Occlusion {
    // World space to clip space, as the depth in the pyramid was drawn: for two-pass culling,
    // the matrix of the frame whose depth it is.
    view_proj: mat4x4<f32>,
    // The size of the depth the pyramid was made from, in pixels.
    screen: vec2<f32>,
    // 1 for reversed depth (1 at the near plane, 0 at infinity), 0 for ordinary (0 near, 1 far).
    reversed: u32,
    _pad: u32,
}

// True only when every pixel the sphere could cover already holds something nearer than any
// point of it. A sphere that reaches past the near plane or behind the eye, or lies wholly off
// the picture, is never hidden: those are for the frustum to decide.
fn occluded(pyramid: texture_2d<f32>, o: Occlusion, center: vec3<f32>, radius: f32) -> bool {
    let reversed = o.reversed != 0u;
    // The corners of the box around the sphere, in clip space. A perspective projection keeps
    // a box in front of the eye convex, so the corners' extent holds the whole sphere's, and
    // depth, which grows or shrinks with distance along the view, is nearest at a corner.
    let mid = o.view_proj * vec4<f32>(center, 1.0);
    let along = array<vec4<f32>, 3>(
        o.view_proj[0] * radius,
        o.view_proj[1] * radius,
        o.view_proj[2] * radius,
    );
    var lo = vec2<f32>(3.0e38);
    var hi = vec2<f32>(-3.0e38);
    var nearest = select(3.0e38, -3.0e38, reversed);
    for (var i = 0u; i < 8u; i++) {
        let sx = select(-1.0, 1.0, (i & 1u) != 0u);
        let sy = select(-1.0, 1.0, (i & 2u) != 0u);
        let sz = select(-1.0, 1.0, (i & 4u) != 0u);
        let p = mid + along[0] * sx + along[1] * sy + along[2] * sz;
        // Behind the eye, where dividing by w turns the picture around.
        if p.w <= 0.0 {
            return false;
        }
        // A corner nearer than the near plane is nearer than anything drawn, so a sphere
        // reaching past it is never hidden, with no test of its own.
        let z = p.z / p.w;
        let ndc = p.xy / p.w;
        lo = min(lo, ndc);
        hi = max(hi, ndc);
        nearest = select(min(nearest, z), max(nearest, z), reversed);
    }
    // To pixels, y running down the picture.
    let a = vec2<f32>(lo.x * 0.5 + 0.5, 0.5 - hi.y * 0.5) * o.screen;
    let b = vec2<f32>(hi.x * 0.5 + 0.5, 0.5 - lo.y * 0.5) * o.screen;
    if any(b < vec2<f32>(0.0)) || any(a >= o.screen) {
        return false;
    }
    // Every pixel with a point or a sample inside the rectangle, or an edge on it.
    let top = o.screen - 1.0;
    let p0 = vec2<u32>(clamp(floor(a), vec2<f32>(0.0), top));
    let p1 = vec2<u32>(clamp(floor(b), vec2<f32>(0.0), top));
    // The level where a texel, 2^(level + 1) pixels wide, is wider than the rectangle, so the
    // rectangle touches at most two texels each way; or the one below, finer and so hiding
    // more, when the rectangle happens to fall on at most two of its texels too.
    let extent = max(p1.x - p0.x, p1.y - p0.y);
    var at = select(0u, u32(firstLeadingBit(extent)), extent > 0u);
    if at > 0u && all((p1 >> vec2<u32>(at)) - (p0 >> vec2<u32>(at)) <= vec2<u32>(1u)) {
        at -= 1u;
    }
    at = min(at, textureNumLevels(pyramid) - 1u);
    let size = textureDimensions(pyramid, at);
    let shift = vec2<u32>(at + 1u);
    let t0 = min(p0 >> shift, size - 1u);
    let t1 = min(p1 >> shift, size - 1u);
    // Only if the pyramid is too short for the picture; reading fewer would not be safe.
    if any(t1 - t0 > vec2<u32>(1u)) {
        return false;
    }
    var farthest = textureLoad(pyramid, t0, at).r;
    for (var y = t0.y; y <= t1.y; y++) {
        for (var x = t0.x; x <= t1.x; x++) {
            let d = textureLoad(pyramid, vec2<u32>(x, y), at).r;
            farthest = select(max(farthest, d), min(farthest, d), reversed);
        }
    }
    return select(nearest > farthest, nearest < farthest, reversed);
}
