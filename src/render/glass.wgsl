// Clear glass: see glass.rs. Drawn after the rest of the scene, over a copy of it, so what is
// behind a pane is seen through it, bent.
#import mira::pbr

struct Pane {
    // The first three rows of its model matrix.
    rows: array<vec4<f32>, 3>,
    // rgb: what a metre of the glass lets through, w: how thick the pane is, in metres
    tint: vec4<f32>,
    // x: how much its faces ripple, y: dust and smears, z: which space it is in (see
    // passage.rs), w: how rough it is
    look: vec4<f32>,
};

@group(1) @binding(0) var behind: texture_2d<f32>;
#ifdef MSAA
@group(1) @binding(1) var behind_depth: texture_depth_multisampled_2d;
#else
@group(1) @binding(1) var behind_depth: texture_depth_2d;
#endif
@group(1) @binding(2) var<storage, read> panes: array<Pane>;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) @interpolate(flat) pane: u32,
};

@vertex
fn vs_main(vertex: VertexInput, @builtin(instance_index) at: u32) -> VertexOutput {
    let rows = panes[at].rows;
    let model = transpose(mat4x4<f32>(rows[0], rows[1], rows[2], vec4<f32>(0.0, 0.0, 0.0, 1.0)));
    let world = model * vec4<f32>(vertex.position, 1.0);
    var out: VertexOutput;
    out.clip_position = view.view_proj * world;
    out.world_position = world.xyz;
    out.world_normal = (model * vec4<f32>(vertex.normal, 0.0)).xyz;
    out.pane = at;
    return out;
}

// How the drawn glass's faces lean: long shallow waves, and here and there a tighter one.
fn ripples(p: vec3<f32>, n: vec3<f32>, amount: f32) -> vec3<f32> {
    let e = 0.03;
    let h = noise3d(p * 1.7) + 0.25 * noise3d(p * 5.3);
    let slope = vec3<f32>(
        noise3d((p + vec3<f32>(e, 0.0, 0.0)) * 1.7) + 0.25 * noise3d((p + vec3<f32>(e, 0.0, 0.0)) * 5.3) - h,
        noise3d((p + vec3<f32>(0.0, e, 0.0)) * 1.7) + 0.25 * noise3d((p + vec3<f32>(0.0, e, 0.0)) * 5.3) - h,
        noise3d((p + vec3<f32>(0.0, 0.0, e)) * 1.7) + 0.25 * noise3d((p + vec3<f32>(0.0, 0.0, e)) * 5.3) - h,
    ) / e;
    return normalize(n - (slope - n * dot(slope, n)) * amount * 0.012);
}

struct Seen {
    // What is drawn over the picture, and how much of the picture it replaces.
    @location(0) color: vec4<f32>,
};

@fragment
fn fs_main(in: VertexOutput) -> Seen {
    let pane = panes[in.pane];
    if passage_hides(pane.look.z, in.world_position) {
        discard;
    }
    let p = in.world_position;
    let v = normalize(view.camera_position.xyz - p);
    var flat_normal = normalize(in.world_normal);
    if dot(flat_normal, v) < 0.0 {
        flat_normal = -flat_normal;
    }
    let n = ripples(p, flat_normal, pane.look.x);
    let n_dot_v = saturate(dot(n, v));

    // Through a pane with even faces a ray comes out as it went in, moved aside by how thick
    // it is; the ripples turn it a little as well.
    let inside = refract(-v, n, 1.0 / 1.52);
    let path = pane.tint.w / max(-dot(inside, flat_normal), 0.2);
    let aside = inside * path + v * (path * dot(-v, inside));
    let bent = refract(refract(-v, n, 1.0 / 1.52), flat_normal, 1.0);
    let turned = (bent - refract(-v, flat_normal, 1.0 / 1.52)) * 1.52;
    let size = view.viewport.xy;
    let own = in.clip_position.xy;
    let depth_here = in.clip_position.z;
    // What stands about a couple of metres beyond is a fair guess at what the turn is seen by.
    let to = view.view_proj * vec4<f32>(p + aside - v * 2.5 + turned * 2.5, 1.0);
    let straight = view.view_proj * vec4<f32>(p - v * 2.5, 1.0);
    let shift = (to.xy / to.w - straight.xy / straight.w) * vec2<f32>(0.5, -0.5) * size;
    var taken = clamp(own + clamp(shift, vec2<f32>(-40.0), vec2<f32>(40.0)), vec2<f32>(0.5), size - 0.5);
    // Not something that stands before the pane.
    if textureLoad(behind_depth, vec2<i32>(taken), 0) > depth_here {
        taken = own;
    }
    let seen = textureSampleLevel(behind, sky_sampler, taken * view.viewport.zw, 0.0).rgb;

    // Fresnel, for both faces of the pane together.
    let once = 0.043 + 0.957 * pow(1.0 - n_dot_v, 5.0);
    let mirrored_part = 2.0 * once / (1.0 + once);
    let r = reflect(-v, n);
    var mirrored: vec3<f32>;
    if here > 0.5 {
        mirrored = room_mirrored(p, r, pane.look.w);
    } else {
        // Below the horizon it is the ground that is mirrored, lit as a dull surface is.
        let ground = (view.sun_color.rgb * saturate(view.sun_direction.y) / PI + sky_irradiance(vec3<f32>(0.0, 1.0, 0.0))) * vec3<f32>(0.2, 0.19, 0.17);
        mirrored = mix(ground, sample_sky(vec3<f32>(r.x, abs(r.y), r.z), pane.look.w * 6.0), smoothstep(-0.03, 0.03, r.y));
    }
    let found = traced_reflection(p + n * 0.02, r, 0.0);
    // Within a room a ray that barely turns at the pane goes on to the glass beyond, which the
    // last picture shows in shreds: there what the room is known to look like serves better.
    let barely = select(0.0, smoothstep(-0.1, 0.35, dot(r, -v)), here > 0.5);
    mirrored = mix(mirrored, found.rgb, found.w * view.screen.z * (1.0 - barely));
    var sun = 0.0;
    let l = view.sun_direction.xyz;
    if dot(n, l) > 0.0 {
        sun = sun_visibility(p, n);
        let h = normalize(l + v);
        let a = max(pane.look.w * pane.look.w, 0.0006);
        mirrored += view.sun_color.rgb * min(d_ggx(saturate(dot(n, h)), a) * v_smith(max(n_dot_v, 1e-3), saturate(dot(n, l)), a) * dot(n, l), 400.0) * sun;
    }

    let clear = pow(max(pane.tint.rgb, vec3<f32>(1e-4)), vec3<f32>(path)) * (1.0 - mirrored_part);

    // Dust, thicker toward the foot of the pane and in the wiped arcs' edges: it takes a
    // little of what is behind and glows a little in the light.
    let grain = noise3d(p * 9.0) * 0.6 + noise3d(p * 31.0) * 0.4;
    let smear = smoothstep(0.5, 0.85, noise3d(vec3<f32>(p.x * 1.3 + p.y * 0.7, p.y * 2.9, p.z * 1.3)));
    let dust = saturate(pane.look.y * (0.012 + 0.05 * smear * grain)) / max(n_dot_v, 0.25);
    let around = select(sky_irradiance(flat_normal), room_irradiance(p, flat_normal), here > 0.5);
    let lit = (view.sun_color.rgb * sun * (0.25 + 1.6 * pow(saturate(dot(-v, l)), 6.0)) / PI + around) * 0.6;

    let color = seen * clear * (1.0 - dust) + mirrored * mirrored_part + lit * dust;
    var out: Seen;
    out.color = vec4<f32>(color, 1.0);
    return out;
}
